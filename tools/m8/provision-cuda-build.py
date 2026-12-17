#!/usr/bin/env python3
"""Stage a pinned build-only CUDA toolchain. Never run from PseudoCraft."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import shutil
import stat
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import zipfile


def stage(package, destination, temporary):
    archive = temporary / (package["component"] + ".zip")
    digest = hashlib.sha256()
    remaining = package["bytes"]
    with urlopen(package["url"], timeout=60) as response, archive.open("xb") as target:
        while part := response.read(2**20):
            remaining -= len(part)
            if remaining < 0:
                raise ValueError(f"{package['component']}: unexpected size")
            digest.update(part)
            target.write(part)
    if remaining != 0 or digest.hexdigest() != package["sha256"]:
        raise ValueError(f"{package['component']}: integrity failure")
    with zipfile.ZipFile(archive) as source:
        for member in source.infolist():
            parts = PurePosixPath(member.filename).parts[1:]
            if not parts or parts[0] not in {"bin", "include", "lib", "nvvm", "extras"}:
                continue
            if (any(p in {".", ".."} or ":" in p or "\\" in p for p in parts)
                    or stat.S_ISLNK(member.external_attr >> 16)):
                raise ValueError("unexpected archive path")
            if member.is_dir():
                continue
            path = destination.joinpath(*parts)
            path.parent.mkdir(parents=True, exist_ok=True)
            with source.open(member) as incoming, path.open("xb") as outgoing:
                shutil.copyfileobj(incoming, outgoing, 2**20)
    archive.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    args.destination.mkdir()
    manifest = json.loads(Path(__file__).with_name("cuda-worker-toolchain.json").read_text())
    with TemporaryDirectory(dir=args.destination.parent) as tmp:
        for package in manifest["packages"]:
            stage(package, args.destination, Path(tmp))
    if not (args.destination / "bin" / "nvcc.exe").is_file():
        raise ValueError("nvcc.exe was not provisioned")


if __name__ == "__main__":
    main()
