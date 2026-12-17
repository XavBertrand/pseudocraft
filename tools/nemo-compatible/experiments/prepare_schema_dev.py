#!/usr/bin/env python3
"""Verify the frozen DEV partition and optionally emit model-free CLI inputs."""
import argparse
import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
CORPUS = REPO / "benchmarks/legal-fr-synth"
SCHEMAS_SHA = "a643882324dfe71d122b015cb03098b3ed22e4cb428a16a73ffc188218090e8f"
CORPUS_SHA = "b22fe39de5ffaf3465e0eef04e6e1cc712689320b8ffe221ff4f51c408d87956"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def checked(path, expected):
    value = path.read_bytes()
    if sha(value) != expected:
        raise SystemExit(f"Empreinte invalide : {path.name}")
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--verify-only", action="store_true")
    mode.add_argument("--out", type=Path, help="Nouveau dossier pour l'entrée du CLI sans modèle")
    options = parser.parse_args()
    manifest = json.loads(checked(CORPUS / "manifest.json", CORPUS_SHA))
    checked(CORPUS / "corpus.py", manifest["generator_sha256"])
    source = json.loads(checked(
        CORPUS / "sources/dev.json", manifest["source_sha256"]["sources/dev.json"]
    ))
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(CORPUS))
    import corpus

    frozen = json.loads(checked(HERE / "schemas-s0-s1-s2.json", SCHEMAS_SHA))["schemas"]
    cases = []
    for arm, expected_count in (("S0", 65), ("S1", 68), ("S2", 54)):
        subset = frozen[arm]
        labels = subset.get("native_order") or subset["model_order"]
        if len(labels) != expected_count or len(set(labels)) != expected_count:
            raise SystemExit(f"Schéma incohérent : {arm}")
        cases.append({"inference_batch_size": 32, "labels": labels})
    expected = {r["id"]: r for r in manifest["documents"] if r["split"] == "development"}
    if len(source) != 22 or len(expected) != 22 or {r["id"] for r in source} != expected.keys():
        raise SystemExit("Inventaire DEV différent")
    verified = {}
    for row in sorted(source, key=lambda x: x["id"]):
        data, truth = corpus.parse(row, "dev")
        ref = expected[truth["id"]]
        if sha(data) != ref["sha256"] or sha(corpus.encode(truth)) != ref["ground_truth_sha256"]:
            raise SystemExit(f"Paire DEV invalide : {truth['id']}")
        verified[truth["id"]] = data.decode("utf-8")
    if options.out is not None:
        options.out.mkdir(mode=0o700, parents=False, exist_ok=False)
        for document, contents in verified.items():
            path = options.out / f"{document}.input.json"
            with path.open("x", encoding="utf-8", newline="\n") as f:
                json.dump({"docs": [contents], "cases": cases}, f, ensure_ascii=False)
                f.write("\n")
    print(f"{len(verified)} paires DEV vérifiées ; schémas 65/68/54 ; aucune inférence.")


if __name__ == "__main__":
    main()
