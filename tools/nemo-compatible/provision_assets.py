#!/usr/bin/env python3
"""Verify (default) or fetch the two frozen assets, separately from any inference."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import tempfile
from urllib.request import urlopen


def verified(path: Path, size: int, digest: str) -> bool:
    if not path.is_file() or path.stat().st_size != size:
        return False
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest() == digest


def materialize(path: Path, url: str, size: int, digest: str, fetch: bool) -> None:
    if verified(path, size, digest):
        return
    if not fetch:
        raise ValueError(f"{path.name}: missing or invalid; provision separately with --fetch")
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temp:
        staging = Path(temp.name)
        try:
            sha = hashlib.sha256()
            count = 0
            with urlopen(url, timeout=90) as response:
                if not response.geturl().startswith("https://"):
                    raise ValueError("refusing non-HTTPS asset")
                while chunk := response.read(1024 * 1024):
                    count += len(chunk)
                    if count > size:
                        raise ValueError(f"{path.name}: exceeds expected size")
                    sha.update(chunk)
                    temp.write(chunk)
            if count != size or sha.hexdigest() != digest:
                raise ValueError(f"{path.name}: size or SHA-256 inconsistent with pin")
            temp.flush()
            os.fsync(temp.fileno())
            temp.close()
            os.replace(staging, path)
        finally:
            temp.close()
            staging.unlink(missing_ok=True)


def materialize_hub_tree(cache: Path, manifest: dict, fetch: bool) -> None:
    # Hub 1.33 requires this exact tree for an offline snapshot_download by SHA.
    expected = {"format_version": 1, "files": manifest["hub_tree"]}
    pins = manifest["files"]
    if set(expected["files"]) != set(pins) or any(
        entry["size"] != pins[name][0] or entry.get("lfs_sha256", pins[name][1]) != pins[name][1]
        for name, entry in expected["files"].items()
    ):
        raise ValueError("Hub tree and asset pins disagree")
    target = cache / "trees" / (manifest["revision"] + ".json")
    if target.is_file():
        try:
            if json.loads(target.read_text(encoding="utf-8")) == expected:
                return
        except (ValueError, UnicodeError):
            pass
    if not fetch:
        raise ValueError("missing or invalid offline Hugging Face tree; provision separately with --fetch")
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=target.parent, delete=False) as temp:
        staging = Path(temp.name)
        try:
            json.dump(expected, temp, sort_keys=True, separators=(",", ":"))
            temp.flush()
            os.fsync(temp.fileno())
            temp.close()
            os.replace(staging, target)
        finally:
            temp.close()
            staging.unlink(missing_ok=True)


def main() -> None:
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("destination", type=Path)
    args.add_argument("--fetch", action="store_true", help="permit HTTPS provision; never used during inference")
    args.add_argument("--only", choices=["all", "gliner2", "qwen", "qwen3"], default="all")
    options = args.parse_args()
    base = options.destination.resolve()
    manifest = json.loads(Path(__file__).with_name("assets.json").read_text(encoding="utf-8"))
    g, q = manifest["gliner2"], manifest["qwen"]
    cache = base / "hf" / ("models--" + g["repo"].replace("/", "--"))
    snapshot = cache / "snapshots" / g["revision"]
    if options.only in ("all", "gliner2"):
        for filename, (size, digest) in g["files"].items():
            materialize(snapshot / filename, f"https://huggingface.co/{g['repo']}/resolve/{g['revision']}/{filename}", size, digest, options.fetch)
        materialize_hub_tree(cache, g, options.fetch)
        print(f"GLiNER2 exact snapshot and offline Hub tree verified: {snapshot}")
    if options.only in ("all", "qwen"):
        path = base / q["filename"]
        url = f"https://github.com/XavBertrand/pseudocraft/releases/download/{q['release']}/{q['filename']}"
        materialize(path, url, q["bytes"], q["sha256"], options.fetch)
        print(f"Qwen exact GGUF verified: {path}")
    if options.only == "qwen3":
        q = json.loads(Path(__file__).with_name("qwen3-4b-2507.json").read_text(encoding="utf-8"))
        path = base / q["file"]
        materialize(path, f"https://huggingface.co/{q['repo']}/resolve/{q['revision']}/{q['file']}", q["bytes"], q["sha256"], options.fetch)
        print(f"Qwen3 exact GGUF verified: {path}")


if __name__ == "__main__":
    main()
