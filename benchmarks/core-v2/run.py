#!/usr/bin/env python3
"""Offline Core V2 developer loop on the frozen public synthetic corpus."""
import argparse
import gzip
import hashlib
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
CORE = ROOT / "crates/pseudocraft-engine/Cargo.toml"
BENCH = ROOT / "tools/engine-v2-bench/Cargo.toml"
CORPUS_SCRIPT = ROOT / "benchmarks/legal-fr-acceptance-v2/corpus.py"
FIXTURE = ROOT / "benchmarks/core-v2/captures/s2-acceptance-v2.json.gz"
FIXTURE_SHA256 = "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
MAX_CAPTURE_BYTES = 32 * 1024 * 1024


def run(*args, **kwargs):
    return subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "target/core-v2")
    parser.add_argument("--capture", type=Path, help="override with a local, uncompressed capture")
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.capture is None:
        with gzip.open(FIXTURE, "rb") as stream:
            data = stream.read(MAX_CAPTURE_BYTES + 1)
        if len(data) > MAX_CAPTURE_BYTES or hashlib.sha256(data).hexdigest() != FIXTURE_SHA256:
            parser.exit(2, "La capture S2 archivée ne correspond pas à son empreinte.\n")
        capture = out / "s2-acceptance-v2.json"
        capture.write_bytes(data)
    else:
        capture = args.capture.resolve()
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
