#!/usr/bin/env python3
"""Measure the shadow resolver using only the eight public developmental cases."""
import argparse
import hashlib
import json
import re
import unicodedata
from pathlib import Path
import tempfile

from compare_oracle import FIXTURES, call_binary, materialize


LEXICAL_CASES = Path(__file__).with_name("lexical_cases.json")
MARK = re.compile(r"\{([1-9][0-9]*|\?|!):([^{}]+)\}")
NAME_PART = re.compile(r"[^\W\d_]+(?:[-‐‑'’][^\W\d_]+)*", re.UNICODE)


def reference_key(value):
    # Independent convenience for binding the hand-listed roles to source
    # spans, not used to compute algorithmic scores or seed either detector.
    value = unicodedata.normalize("NFD", value.casefold().replace("’", "'"))
    return "".join(ch for ch in value if not unicodedata.combining(ch)).translate(
        str.maketrans({"‑": "-", "‐": "-"})
    )


def materialize_lexical(marked, roles, controlled):
    display = bytearray()
    last, negatives = 0, []
    for m in MARK.finditer(marked):
        display.extend(marked[last:m.start()].encode())
        a = len(display)
        display.extend(m[2].encode())
        if m[1] == "!":
            negatives.append({"start": a, "end": len(display)})
        last = m.end()
    display.extend(marked[last:].encode())
    body, gold, exact = materialize(MARK.sub(lambda m: m[2] if m[1] == "!" else m[0], marked))
    if body != display:
        raise ValueError("lexical fixture offsets do not align")
    gold["legal_negative"] = negatives
    manifest = {(reference_key(text), family)
                for label, family in (("given", False), ("family", True))
                for text in roles[label]}
    ref = []
    for m in gold["mentions"]:
        a, b = m["start"], m["end"]
        shown = body[a:b].decode()
        # This small public corpus uses one word per component apart from
        # joined hyphens/apostrophes. Require every marked token to be labeled.
        for term in NAME_PART.finditer(shown):
            value = reference_key(term[0])
            tags = [family for key, family in manifest if key == value]
            if len(tags) != 1:
                raise ValueError("each public fixture component needs an unambiguous gold role")
            start = a + len(shown[:term.start()].encode())
            ref.append({"span": {"start": start, "end": start + len(term[0].encode())},
                        "family": tags[0]})
    gold["components"] = ref
    # Control, not an actual GLiNER miss: expose only the first full name in
    # the exact-span replay, and never tell the algorithm the withheld spans.
    return body, gold, exact[:1] if controlled else exact


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--models", type=Path)
    parser.add_argument("--ort", type=Path)
    parser.add_argument("--lexical", action="store_true")
    parser.add_argument("--ablation-full", action="store_true")
    parser.add_argument("--v4-mask")
    args = parser.parse_args()
    if (args.ablation_full and (not args.lexical or args.models is None)) or (args.v4_mask and not args.ablation_full):
        parser.error("ablations require --lexical and verified --models/--ort")
    if (args.models is None) != (args.ort is None):
        parser.error("--models and --ort must be supplied together")
    binary = args.binary.resolve(strict=True)
    def fingerprint():
        with binary.open("rb") as f:
            return hashlib.file_digest(f, "sha256").hexdigest()
    binary_hash = fingerprint()
    cases, controls = {}, {}
    public = json.loads(FIXTURES.read_bytes())
    suite = [(name, marked, None, False) for name, marked in public.items()]
    if args.lexical:
        fixtures = json.loads(LEXICAL_CASES.read_bytes())
        suite = [(name, marked, fixtures["public_components"][name], False)
                 for name, marked in public.items()]
        suite += [(name, entry["text"], entry, True) for name, entry in fixtures["controls"].items()]
    with tempfile.TemporaryDirectory(prefix="m73-public-shadow-") as work:
        for i, (name, marked, roles, controlled) in enumerate(suite):
            root = Path(work) / str(i)
            root.mkdir(mode=0o700)
            source, gold, oracle = (root / f for f in ("source.txt", "gold.json", "oracle.json"))
            body, reference, exact = (materialize(marked) if roles is None
                                      else materialize_lexical(marked, roles, controlled))
            source.write_bytes(body)
            gold.write_text(json.dumps(reference), encoding="utf-8")
            oracle.write_text(json.dumps(exact), encoding="utf-8")
            modes = {"oracle": ["--oracle", str(oracle)]}
            if args.models is not None:
                modes["onnx"] = ["--models", str(args.models.resolve(strict=True)),
                                 "--ort", str(args.ort.resolve(strict=True))]
            results = {}
            for mode, flags in modes.items():
                target = root / mode
                target.mkdir(mode=0o700)
                if fingerprint() != binary_hash:
                    raise RuntimeError("diagnostic executable changed during the campaign")
                enabled_ablation = mode == "onnx" and args.ablation_full
                call_binary([str(binary), "--txt", str(source), "--gold", str(gold),
                             "--out", str(target), "--shadow",
                             *(["--lexical"] if args.lexical else []),
                             *(["--ablation-full"] if enabled_ablation else []),
                             *(["--v4-mask", args.v4_mask] if enabled_ablation and args.v4_mask else []),
                             *flags])
                if fingerprint() != binary_hash:
                    raise RuntimeError("diagnostic executable changed during the campaign")
                result = json.loads((target / "identity-aggregate.json").read_bytes())
                shadow = result["shadow"]
                if shadow["status"] != "observed":
                    raise RuntimeError("public comparison has incomplete evidence")
                results[mode] = {"counts": result["counts"], **shadow}
                if enabled_ablation:
                    variants = result["lexical_ablations"]
                    expected = {"v1", "v2", "v3"} | ({"v4"} if args.v4_mask else set())
                    if set(variants) != expected:
                        raise RuntimeError("an expected lexical mode is missing")
                    for v in variants.values():
                        if v["counts"]["status"] != "ok" or not v["counts"]["native_execution"] or not v["counts"]["exact_roundtrip"]:
                            raise RuntimeError("native ablation did not execute and restore")
                        rc = v["reference_coverage"]
                        if sum(rc["lexical"][k] for k in ("full", "partial", "uncovered")) != rc["reference_person_mentions"]:
                            raise RuntimeError("ablation denominator differs")
                    results[mode]["lexical_ablations"] = variants
                if args.lexical:
                    for key in ("lexical_experiment", "lexical_exhaustive_experiment"):
                        lex = result[key]
                        if lex["counts"]["status"] != "ok" or not lex["counts"]["exact_roundtrip"]:
                            raise RuntimeError("experimental lexical proof failed")
                        metrics = lex["reference_coverage"]
                        for view in ("historical", "shadow_strict", "shadow_incremental", "lexical"):
                            coverage = metrics[view]
                            if sum(coverage[k] for k in ("full", "partial", "uncovered")) != metrics["reference_person_mentions"]:
                                raise RuntimeError("lexical comparison changed the coverage denominator")
                        results[mode][key] = lex
                    before = result["lexical_exhaustive_experiment"]
                    unified = before["unified"]
                    c = unified["counts"]
                    if c["status"] != "ok" or not c["exact_roundtrip"]:
                        raise RuntimeError("unified lexical proof failed")
                    if c["existing_exhaustive_edits_retained"] != before["counts"]["component_edits"] or c["additional_global_matches"] != 0:
                        raise RuntimeError("unified lexical plan changed propagation")
                    full = unified["reference_coverage"]["lexical"]["full"]
                    if full < before["reference_coverage"]["lexical"]["full"]:
                        raise RuntimeError("unified lexical plan lost reference coverage")
            (controls if controlled else cases)[name] = results
    comparisons = [c["oracle"]["metrics"]["reference_comparison"] for c in cases.values()]
    if sum(c["shadow"]["false_merges"] for c in comparisons) != 0:
        raise RuntimeError("shadow reintroduced a known false merge in the eight public oracle cases")
    if sum(c["correct_links_preserved"] for c in comparisons) < 2:
        raise RuntimeError("previously corroborated public shadow links were lost")
    incremental = [c["oracle"]["incremental"]["metrics"]["reference_comparison"] for c in cases.values()]
    if sum(c["shadow"]["false_merges"] for c in incremental) != 0:
        raise RuntimeError("incremental shadow left a known public homonym merge unresolved")
    if sum(c["correct_links_preserved"] for c in incremental) < sum(c["correct_links_preserved"] for c in comparisons):
        raise RuntimeError("incremental shadow lost publicly corroborated links")
    if controls:
        for c in controls.values():
            measured = c["oracle"]["lexical_exhaustive_experiment"]
            if measured["discovery_and_recovery"]["mentions"]["recovered_from_admitted_model_seed_absence"] < 2:
                raise RuntimeError("targeted seed-only control did not recover its withheld occurrences")
        v = controls["02-common-word-collisions"]["oracle"]["lexical_exhaustive_experiment"]
        if v["reference_coverage"]["lexical"]["annotated_legal_negative_touched"] != 2:
            raise RuntimeError("the exhaustive projection unexpectedly hid its two known false positives")
    print(json.dumps({"schema_version": 1, "diagnostic_sha256": binary_hash,
                      "public_cases": cases, "lexical_controls": controls}, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
