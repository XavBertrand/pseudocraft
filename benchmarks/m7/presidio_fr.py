#!/usr/bin/env python3
"""Optional local Presidio FR baseline for M7; no production Python dependency.

Provision a separate Python 3.12 venv from presidio-requirements.txt. Then, offline:
    python benchmarks/m7/presidio_fr.py benchmarks/m7/corpus.json /tmp/presidio-m7.json

The interchange contains no input/output surfaces, only opaque case IDs, UTF-8 byte
spans, and version metadata. Use random case IDs for any confidential corpus and
do not publish the interchange. Internal redaction compares actual output with a
reference constructed from predictions, not from gold labels.
"""
from __future__ import annotations

import argparse
import hashlib
from importlib.metadata import version
import json
import logging
from pathlib import Path
import re
import sys
from typing import Any

ENGINE = "presidio-fr"
MODEL = "fr_core_news_md"
PACKAGES = {
    "presidio-analyzer": "2.2.366",
    "presidio-anonymizer": "2.2.366",
    "spacy": "3.8.11",
    MODEL: "3.8.0",
    "phonenumbers": "9.0.45",
    "tldextract": "5.4.0",
    "numpy": "2.4.6",
    "thinc": "8.3.11",
    "blis": "1.3.4",
    "regex": "2026.12.6",
}
# Frozen before scoring. Country-specific source labels are not guessed or
# translated from English identifiers. Unrepresented M7 labels remain misses
# when the scorer requests the full taxonomy.
CATEGORY_MAP = {
    "PERSON": "person",
    "ORGANIZATION": "organization",
    "LOCATION": "location",
    "PHONE_NUMBER": "phone_number",
    "EMAIL_ADDRESS": "email",
    "IBAN_CODE": "iban",
    "DATE_TIME": "date",
    "URL": "url",
}
OPAQUE_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9._:-]{0,127}\Z")
NETWORK_EVENTS = frozenset(
    {
        "socket.connect",
        "socket.getaddrinfo",
        "socket.gethostbyaddr",
        "socket.gethostbyname",
        "socket.gethostbyname_ex",
        "socket.sendto",
        "socket.sendmsg",
        "urllib.Request",
        "subprocess.Popen",
        "os.system",
    }
)


def refuse_network(event: str, _args: tuple[Any, ...]) -> None:
    if event in NETWORK_EVENTS:
        raise PermissionError("M7 Presidio comparator only allows offline inference")


def byte_offsets(text: str) -> list[int]:
    offsets = [0]
    for character in text:
        offsets.append(offsets[-1] + len(character.encode("utf-8")))
    return offsets


def union_ranges(spans: set[tuple[int, int]]) -> list[tuple[int, int]]:
    result: list[tuple[int, int]] = []
    for start, end in sorted(spans):
        if result and start <= result[-1][1]:
            result[-1] = (result[-1][0], max(result[-1][1], end))
        else:
            result.append((start, end))
    return result


def redaction_projection(text: str, ranges: list[tuple[int, int]]) -> str:
    pieces = []
    cursor = 0
    for start, end in ranges:
        pieces.append(text[cursor:start])
        cursor = end
    pieces.append(text[cursor:])
    return "".join(pieces)


def run(corpus: bytes) -> dict[str, Any]:
    import spacy
    import tldextract
    from presidio_analyzer import AnalyzerEngine, RecognizerRegistry
    from presidio_analyzer.nlp_engine import NlpEngineProvider
    from presidio_anonymizer import AnonymizerEngine
    from presidio_anonymizer.entities import OperatorConfig
    from presidio_anonymizer.entities import RecognizerResult as AnonymizerResult

    installed = {name: version(name) for name in PACKAGES}
    if installed != PACKAGES or not spacy.util.is_package(MODEL):
        raise ValueError("use the pinned dependencies and installed local French model")
    spacy.require_cpu()
    # Presidio email validation otherwise initializes tldextract with a network
    # suffix-list refresh. Force the snapshot bundled with the pinned package.
    tldextract.extract = tldextract.TLDExtract(
        suffix_list_urls=(), cache_dir=None, fallback_to_snapshot=True
    )
    schema = json.loads(corpus)
    if schema["version"] != 1 or not isinstance(schema["cases"], list):
        raise ValueError("unsupported corpus schema")

    nlp = NlpEngineProvider(
        nlp_configuration={
            "nlp_engine_name": "spacy",
            "models": [{"lang_code": "fr", "model_name": MODEL}],
            "ner_model_configuration": {
                "model_to_presidio_entity_mapping": {
                    "PER": "PERSON",
                    "LOC": "LOCATION",
                    "ORG": "ORGANIZATION",
                },
                "labels_to_ignore": ["MISC"],
            },
        }
    ).create_engine()
    registry = RecognizerRegistry(supported_languages=["fr"])
    registry.load_predefined_recognizers(languages=["fr"], nlp_engine=nlp, countries=["fr"])
    analyzer = AnalyzerEngine(
        registry=registry, nlp_engine=nlp, supported_languages=["fr"], log_decision_process=False
    )
    observed = set(analyzer.get_supported_entities(language="fr"))
    labels = sorted(observed & CATEGORY_MAP.keys())
    if not {"PERSON", "ORGANIZATION", "LOCATION"} <= set(labels):
        raise ValueError("incomplete French NER configuration")
    anonymizer = AnonymizerEngine()
    cases, ids = [], set()
    for item in schema["cases"]:
        # This is the entire model input. Gold spans, identifiers and labels are
        # deliberately never passed to either engine.
        case_id, text = item["id"], item["text"]
        if not isinstance(case_id, str) or not OPAQUE_ID.fullmatch(case_id) or case_id in ids:
            raise ValueError("invalid or duplicate case ID")
        ids.add(case_id)
        if not isinstance(text, str):
            raise ValueError("invalid corpus text")
        offsets = byte_offsets(text)
        predicted = analyzer.analyze(text=text, language="fr", entities=labels, score_threshold=0.0)
        if any(not (0 <= p.start < p.end <= len(text)) for p in predicted):
            raise ValueError("analyzer returned invalid character offsets")
        typed = sorted({(offsets[p.start], offsets[p.end], CATEGORY_MAP[p.entity_type]) for p in predicted})
        ranges = union_ranges({(p.start, p.end) for p in predicted})
        exported = anonymizer.anonymize(
            text=text,
            analyzer_results=[
                AnonymizerResult(entity_type=p.entity_type, start=p.start, end=p.end, score=p.score)
                for p in predicted
            ],
            operators={"DEFAULT": OperatorConfig("redact", {})},
            merge_entities_with_spaces=False,
        ).text
        verified = exported.encode("utf-8") == redaction_projection(text, ranges).encode("utf-8")
        cases.append({
            "id": case_id,
            "entities": [{"start": a, "end": b, "category": c} for a, b, c in typed],
            "export": {
                "emitted": True,
                "masked": [{"start": offsets[a], "end": offsets[b]} for a, b in ranges] if verified else None,
            },
        })
    return {
        "version": 1,
        "engine": ENGINE,
        "corpus_sha256": hashlib.sha256(corpus).hexdigest(),
        "configuration": {
            "packages": installed,
            "python": sys.version.split()[0],
            "model": MODEL,
            "device": "cpu",
            "language": "fr",
            "countries": ["fr"],
            "score_threshold": 0.0,
            "supported_m7_categories": sorted({CATEGORY_MAP[label] for label in labels}),
            "redaction": "Presidio redact; no forced whitespace merge; source projection checked",
        },
        "cases": cases,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("output", type=Path, help="new file outside the repository")
    args = parser.parse_args()
    logging.disable(logging.CRITICAL)
    sys.addaudithook(refuse_network)
    try:
        # Even span-only interchange is research-local, not a Git/CI asset.
        output = args.output.resolve()
        if output.is_relative_to(Path(__file__).resolve().parents[2]) or output.exists():
            raise ValueError("output must be a new file outside the repository")
        result = run(args.corpus.read_bytes())
        with output.open("x", encoding="utf-8", newline="\n") as stream:
            json.dump(result, stream, indent=2, ensure_ascii=True)
            stream.write("\n")
    except Exception as error:
        # Keep tracebacks and arbitrary dependency errors out of shared logs.
        print(f"M7 Presidio comparator failed ({type(error).__name__}).", file=sys.stderr)
        return 1
    print(f"{ENGINE}: {len(result['cases'])} documents scored locally; no source or output text emitted.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
