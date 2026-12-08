#!/usr/bin/env python3
"""Measure the shadow resolver using only the eight public developmental cases."""
import argparse
import json
from pathlib import Path
import tempfile

from compare_oracle import FIXTURES, call_binary, materialize


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--models", type=Path)
    parser.add_argument("--ort", type=Path)
    args = parser.parse_args()
    if (args.models is None) != (args.ort is None):
        parser.error("--models and --ort must be supplied together")
    binary = args.binary.resolve(strict=True)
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
                call_binary([str(binary), "--txt", str(source), "--gold", str(gold),
                             "--out", str(target), "--shadow", *flags])
                result = json.loads((target / "identity-aggregate.json").read_bytes())
                shadow = result["shadow"]
                if shadow["status"] != "observed":
                    raise RuntimeError("public comparison has incomplete evidence")
                results[mode] = {"counts": result["counts"], **shadow}
            cases[name] = results
    print(json.dumps({"schema_version": 1, "public_cases": cases}, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
