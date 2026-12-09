#!/usr/bin/env python3
"""Measure the shadow resolver using only the eight public developmental cases."""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile

from compare_oracle import FIXTURES, call_binary, materialize


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--models", type=Path)
    parser.add_argument("--ort", type=Path)
    parser.add_argument("--lexical", action="store_true")
    args = parser.parse_args()
    if (args.models is None) != (args.ort is None):
        parser.error("--models and --ort must be supplied together")
    binary = args.binary.resolve(strict=True)
    def fingerprint():
        with binary.open("rb") as f:
            return hashlib.file_digest(f, "sha256").hexdigest()
    binary_hash = fingerprint()
    cases = {}
    with tempfile.TemporaryDirectory(prefix="m73-public-shadow-") as work:
        for i, (name, marked) in enumerate(json.loads(FIXTURES.read_bytes()).items()):
            root = Path(work) / str(i)
            root.mkdir(mode=0o700)
            source, gold, oracle = (root / f for f in ("source.txt", "gold.json", "oracle.json"))
            body, reference, exact = materialize(marked)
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
                call_binary([str(binary), "--txt", str(source), "--gold", str(gold),
                             "--out", str(target), "--shadow",
                             *(["--lexical"] if args.lexical else []), *flags])
                if fingerprint() != binary_hash:
                    raise RuntimeError("diagnostic executable changed during the campaign")
                result = json.loads((target / "identity-aggregate.json").read_bytes())
                shadow = result["shadow"]
                if shadow["status"] != "observed":
                    raise RuntimeError("public comparison has incomplete evidence")
                results[mode] = {"counts": result["counts"], **shadow}
                if args.lexical:
                    lex = result["lexical_experiment"]
                    if lex["counts"]["status"] != "ok" or not lex["counts"]["exact_roundtrip"]:
                        raise RuntimeError("experimental lexical proof failed")
                    metrics = lex["reference_coverage"]
                    for view in ("historical", "shadow_strict", "shadow_incremental", "lexical"):
                        coverage = metrics[view]
                        if sum(coverage[key] for key in ("full", "partial", "uncovered")) != metrics["reference_person_mentions"]:
                            raise RuntimeError("lexical comparison changed the coverage denominator")
                    results[mode]["lexical_experiment"] = lex
            cases[name] = results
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
    print(json.dumps({"schema_version": 1, "diagnostic_sha256": binary_hash, "public_cases": cases}, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
