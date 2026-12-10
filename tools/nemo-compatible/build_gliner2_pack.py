#!/usr/bin/env python3
"""Stage exact GLiNER2 graphs for private qualification, optionally as a ZIP."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import stat
import tempfile
import zipfile


HERE = Path(__file__).resolve().parent
GITHUB_ASSET_LIMIT = 2 * 1024**3


def checked_copy(source: Path, destination: Path, pin: dict) -> int:
    digest = hashlib.sha256()
    size = 0
    maximum = pin["max_bytes"]
    if not stat.S_ISREG(source.lstat().st_mode):
        raise ValueError(f"{source.name}: not a plain file")
    with source.open("rb") as reader, destination.open("xb") as writer:
        while chunk := reader.read(1024 * 1024):
            size += len(chunk)
            if size > maximum:
                raise ValueError(f"{source.name}: size exceeds qualification limit")
            digest.update(chunk)
            writer.write(chunk)
    if size != pin.get("bytes", size) or digest.hexdigest() != pin["sha256"]:
        raise ValueError(f"{source.name}: differs from pinned input")
    return size


def package_files(graphs: Path, checkpoint: Path, staged: Path) -> dict:
    pin = json.loads((HERE / "gliner2-native-pack.json").read_text(encoding="utf-8"))
    upstream = json.loads((HERE / "assets.json").read_text(encoding="utf-8"))["gliner2"]
    if upstream["revision"] != pin["source_revision"]:
        raise ValueError("pinned GLiNER2 revisions disagree")
    inventory = {}
    for item in pin["files"]:
        name = item["name"]
        source = (checkpoint if name == "tokenizer.json" else graphs) / name
        inventory[name] = {
            "bytes": checked_copy(source, staged / name, item),
            "sha256": item["sha256"],
        }
    size, digest = upstream["files"]["README.md"]
    checked_copy(
        checkpoint / "README.md",
        staged / "UPSTREAM-MODEL-CARD.md",
        {"bytes": size, "max_bytes": size, "sha256": digest},
    )
    shutil.copyfile(
        HERE / "licenses/Apache-2.0.txt", staged / "LICENSE-Apache-2.0.txt"
    )
    shutil.copyfile(HERE / "licenses/Microsoft-DeBERTa-MIT.txt", staged / "LICENSE-DeBERTa-MIT.txt")
    shutil.copyfile(HERE / "licenses/GLiNER2-conversion-NOTICE.txt", staged / "NOTICE.txt")
    return inventory


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--graphs", type=Path, required=True, help="N2 exporter output")
    parser.add_argument("--checkpoint", type=Path, required=True, help="private pinned HF snapshot")
    parser.add_argument("--output", type=Path, required=True, help="new directory, or .zip path")
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists():
        raise FileExistsError(output)
    with tempfile.TemporaryDirectory(prefix=".gliner2-pack-", dir=output.parent) as temp:
        temp = Path(temp)
        staged = temp / "pack"
        staged.mkdir()
        inventory = package_files(args.graphs, args.checkpoint, staged)
        if output.suffix == ".zip":
            archive = temp / "pack.zip"
            with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_STORED) as zipped:
                for file in sorted(staged.iterdir()):
                    # Stable DOS timestamp and normalized permissions, independent
                    # of the workstation that ran the graph conversion.
                    entry = zipfile.ZipInfo(file.name)
                    entry.create_system = 3
                    entry.external_attr = 0o100644 << 16
                    entry.file_size = file.stat().st_size
                    with file.open("rb") as stream, zipped.open(entry, "w") as member:
                        shutil.copyfileobj(stream, member)
            if archive.stat().st_size >= GITHUB_ASSET_LIMIT:
                raise ValueError("pack ZIP reaches the 2 GiB GitHub per-asset limit")
            with archive.open("rb") as stream:
                report = {
                    "bytes": archive.stat().st_size,
                    "sha256": hashlib.file_digest(stream, "sha256").hexdigest(),
                }
            archive.rename(output)
        else:
            report = {}
            staged.rename(output)
    print(json.dumps({"archive": report, "files": inventory}, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
