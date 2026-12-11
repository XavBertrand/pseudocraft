#!/usr/bin/env python3
"""Stage two transport parts of the pinned, unchanged Qwen3 evaluation GGUF."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import urllib.request
import zipfile


HERE = Path(__file__).resolve().parent
REPO = "XavBertrand/pseudocraft"
TAG = "model-nemo-qwen3-4b-instruct-2507-q4-k-m-v1"
PART_SIZE = 1_500_000_000
DOCS = (
    (
        "LICENSE",
        "Qwen/Qwen3-4B-Instruct-2507",
        "b79a0e62a051eebdd801742a4a70bbaac6b38747",
        "LICENSE",
        11343,
        "832dd9e00a68dd83b3c3fb9f5588dad7dcf337a0db50f7d9483f310cd292e92e",
    ),
    (
        "QWEN-MODEL-CARD.md",
        "Qwen/Qwen3-4B-Instruct-2507",
        "b79a0e62a051eebdd801742a4a70bbaac6b38747",
        "README.md",
        8168,
        "8e3dd0c3b5b11897cc71092ccfe517bb7a9783479baa3665aad73c8d1a2041cd",
    ),
    (
        "BARTOWSKI-MODEL-CARD.md",
        "bartowski/Qwen_Qwen3-4B-Instruct-2507-GGUF",
        "ae44f08e1392f39c0e474af10c3ff8355c8b6688",
        "README.md",
        13946,
        "139ebb15c2601ca66b0d2820127b1bfaf491b084a582f9fa08286ba7daeeea82",
    ),
)


def split_model(source: Path, dest: Path, pin: dict) -> list[dict]:
    entries = []
    digest = hashlib.sha256()
    with source.open("rb") as reader:
        for index, expected in enumerate((PART_SIZE, pin["bytes"] - PART_SIZE), 1):
            if not 0 < expected < 2 * 1024**3:
                raise ValueError("invalid pinned part size")
            part = f"{pin['file']}.part{index:02}"
            part_hash = hashlib.sha256()
            remaining = expected
            with (dest / part).open("xb") as writer:
                while remaining:
                    data = reader.read(min(1024 * 1024, remaining))
                    if not data:
                        raise ValueError("truncated source GGUF")
                    writer.write(data)
                    digest.update(data)
                    part_hash.update(data)
                    remaining -= len(data)
            entries.append(
                {"repository": REPO, "tag": TAG, "file": part,
                 "bytes": expected, "sha256": part_hash.hexdigest()}
            )
        if reader.read(1) or digest.hexdigest() != pin["sha256"]:
            raise ValueError("source GGUF does not match the exact pinned file")
    return entries


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gguf", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    pin = json.loads((HERE / "qwen3-4b-2507.json").read_text(encoding="utf-8"))
    parts = split_model(args.gguf, args.out, pin)
    distribution = {"schema": 1, "parts": parts}
    with (args.out / "qwen3-eval-distribution.json").open("x", encoding="utf-8") as file:
        json.dump(distribution, file, indent=2)
        file.write("\n")
    with zipfile.ZipFile(args.out / "qwen3-model-licenses.zip", "x", zipfile.ZIP_STORED) as zipped:
        for name, repo, revision, path, size, digest in DOCS:
            url = f"https://huggingface.co/{repo}/raw/{revision}/{path}"
            with urllib.request.urlopen(url, timeout=60) as response:
                data = response.read(size + 1)
            if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
                raise ValueError(f"{name}: upstream notice changed")
            zipped.writestr(zipfile.ZipInfo(name), data)
        zipped.writestr(
            zipfile.ZipInfo("NOTICE.txt"),
            "Qwen3-4B-Instruct-2507 by Qwen; Apache License 2.0.\n"
            "GGUF derivative quantized by bartowski using llama.cpp b6096.\n"
            f"Quantization snapshot: {pin['repo']} at {pin['revision']}.\n"
            "PseudoCraft has not modified the model, tokenizer or template; "
            "the model is split only for transport.\n"
            f"Verified complete GGUF: {pin['file']}, {pin['bytes']} bytes, "
            f"SHA-256 {pin['sha256']}.\n",
        )
        zipped.writestr(zipfile.ZipInfo("MODEL-PIN.json"), json.dumps(pin, indent=2) + "\n")
    print(json.dumps(distribution, indent=2))


if __name__ == "__main__":
    main()
