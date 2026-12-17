#!/usr/bin/env python3
"""Read or reproduce the compact, immutable, synthetic N1 replay tape."""
import argparse
import base64
import gzip
import hashlib
import json
from pathlib import Path
import textwrap

ARCHIVE_SHA256 = "f892332e02a4a1331e15fc6eb26beb713305b946a897c3678f8e1d06a4ede0d5"
TAPE = Path(__file__).with_name("fixtures") / "n46-n1-replay.json.gz.b64"
MAX_TAPE_BYTES = 500_000


def compact(data):
    if data["synthetic"] is not True or data["n1_archive_sha256"] != ARCHIVE_SHA256:
        raise ValueError("This utility only accepts the verified synthetic N1 tape")
    return json.dumps(data, ensure_ascii=False, separators=(",", ":"), sort_keys=True).encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--encode", type=Path, help="optionally arm a freshly reproduced N1 JSON tape")
    args = parser.parse_args()
    if args.encode:
        canonical = compact(json.loads(args.encode.read_bytes()))
        encoded = base64.b64encode(gzip.compress(canonical, mtime=0)).decode()
        with args.out.open("x", encoding="ascii") as output:
            output.write(hashlib.sha256(canonical).hexdigest() + "\n")
            output.write("\n".join(textwrap.wrap(encoded, width=76)) + "\n")
    else:
        claimed, *payload = TAPE.read_text(encoding="ascii").splitlines()
        compressed = base64.b64decode("".join(payload), validate=True)
        from io import BytesIO

        with gzip.GzipFile(fileobj=BytesIO(compressed), mode="rb") as file:
            content = file.read(MAX_TAPE_BYTES + 1)
        if len(content) > MAX_TAPE_BYTES or hashlib.sha256(content).hexdigest() != claimed:
            raise ValueError("Invalid N1 replay tape or digest")
        compact(json.loads(content))
        with args.out.open("xb") as output:
            output.write(content)


if __name__ == "__main__":
    main()
