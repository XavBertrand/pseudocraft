"""Verify and optionally materialize the frozen fictional TXT resolver panel."""

import argparse
from collections import Counter
import hashlib
import importlib.util
import json
from math import comb
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
BENCHMARKS = HERE.parent
ACCEPTANCE = BENCHMARKS / "legal-fr-acceptance-v2"
SYNTH = BENCHMARKS / "legal-fr-synth"
ACCEPTANCE_IDS = tuple(f"ACC-{index:02d}" for index in range(1, 7))


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def load_corpus(name, root):
    spec = importlib.util.spec_from_file_location(name, root / "corpus.py")
    module = importlib.util.module_from_spec(spec)
    sys.path.insert(0, str(root))
    try:
        spec.loader.exec_module(module)
    finally:
        sys.path.pop(0)
    return module


def frozen_documents():
    acceptance = load_corpus("acceptance_v2_corpus", ACCEPTANCE)
    artifacts = acceptance.artifacts()
    if artifacts["manifest.json"] != (ACCEPTANCE / "manifest.json").read_bytes():
        raise ValueError("Le corpus juridique v2 diffère du manifeste gelé.")
    for case in ACCEPTANCE_IDS:
        yield case, artifacts[f"{case}.txt"], artifacts[f"{case}.json"]

    synth = load_corpus("synthetic_legal_corpus", SYNTH)
    source = json.loads((SYNTH / "sources/reg.json").read_bytes())
    original = next(row for row in source if row["id"] == "REG-04")
    text, annotation = synth.parse(original, "reg")
    gold = synth.encode(annotation)
    frozen = json.loads((SYNTH / "manifest.json").read_bytes())
    row = next(row for row in frozen["documents"] if row["id"] == "REG-04")
    if (sha256(text), sha256(gold)) != (row["sha256"], row["ground_truth_sha256"]):
        raise ValueError("REG-04 diffère du témoin gelé.")
    yield "REG-04", text, gold


def describe(case, text, gold):
    oracle = json.loads(gold)
    if oracle["id"] != case or oracle["text_sha256"] != sha256(text):
        raise ValueError(f"{case} : provenance de l’annotation invalide.")
    owners = Counter()
    forms_by_owner = Counter()
    counts = Counter()
    previous = 0
    for span in oracle["spans"]:
        start, end = span["start"], span["end"]
        if not (previous <= start < end <= len(text)
                and text[start:end].decode("utf-8") == span["surface"]):
            raise ValueError(f"{case} : plage UTF-8 invalide à l’octet {start}.")
        previous = end
        counts[span["status"]] += 1
        counts["critical"] += int(span["critical"])
        if span["status"] != "sensitive":
            continue
        if "possible_identities" in span:
            counts["ambiguous_owner"] += 1
        if "identity" in span:
            key = span["identity"]
            if key not in oracle["identities"] or "possible_identities" in span:
                raise ValueError(f"{case} : attribution oracle invalide à l’octet {start}.")
            owners[key] += 1
            forms_by_owner[key, span["surface"]] += 1

    same_owner = sum(comb(n, 2) for n in owners.values())
    same_surface_and_owner = sum(comb(n, 2) for n in forms_by_owner.values())
    return {
        "id": case,
        "text_sha256": sha256(text),
        "annotation_sha256": sha256(gold),
        "utf8_bytes": len(text),
        "words": len(text.decode("utf-8").split()),
        "sensitive": counts["sensitive"],
        "critical": counts["critical"],
        "explicit_preserve": counts["preserve"],
        "ambiguous_owner": counts["ambiguous_owner"],
        "certain_owners": len(owners),
        "same_owner_pairs": same_owner,
        "same_owner_different_surface_pairs": same_owner - same_surface_and_owner,
        "distinct_owner_pairs": comb(sum(owners.values()), 2) - same_owner,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, help="Nouveau dossier pour les sept couples TXT/JSON.")
    args = parser.parse_args()
    documents = list(frozen_documents())
    report = {"version": 1, "documents": [describe(*document) for document in documents]}
    expected = json.loads((HERE / "expected.json").read_bytes())
    if report != expected:
        raise SystemExit("Le panel fonctionnel diffère des empreintes ou dénominateurs attendus.")
    if args.out:
        args.out.mkdir(parents=True, exist_ok=False)
        for case, text, gold in documents:
            (args.out / f"{case}.txt").write_bytes(text)
            (args.out / f"{case}.json").write_bytes(gold)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
