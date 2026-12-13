#!/usr/bin/env python3
"""Offline Core V2 developer loop on the frozen public synthetic corpus."""
import argparse
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
CORE = ROOT / "crates/pseudocraft-engine/Cargo.toml"
BENCH = ROOT / "tools/engine-v2-bench/Cargo.toml"
CORPUS_SCRIPT = ROOT / "benchmarks/legal-fr-acceptance-v2/corpus.py"


def run(*args, **kwargs):
    return subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "target/core-v2")
    parser.add_argument("--capture", type=Path, default=ROOT / "benchmarks/core-v2/captures/s2-acceptance-v2.json")
    args = parser.parse_args()
    out, capture = args.out.resolve(), args.capture.resolve()
    if not capture.is_file():
        parser.exit(2, "Capture S2 manquante : exécuter la procédure unique décrite dans le README.\n")
    corpus = out / "corpus"
    if not corpus.exists():
        run(sys.executable, "-B", str(CORPUS_SCRIPT), "build", "--out", str(corpus))
    run(sys.executable, "-B", str(CORPUS_SCRIPT), "check", "--out", str(corpus))
    for manifest in (CORE, BENCH):
        run("cargo", "test", "--offline", "--locked", "--manifest-path", str(manifest))
    report = run(
        "cargo", "run", "--quiet", "--release", "--offline", "--locked",
        "--manifest-path", str(BENCH), "--", "compare", str(corpus), str(capture),
        capture_output=True,
    )
    target = out / "benchmark.json"
    target.write_bytes(report.stdout)
    print(f"Rapport Core V2 : {target}")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        if error.stderr:
            sys.stderr.buffer.write(error.stderr)
        sys.exit(error.returncode)
