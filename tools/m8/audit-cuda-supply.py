#!/usr/bin/env python3
"""Read only pinned upstream ZIPs and report Windows CUDA dependency evidence.

This tool does not install DLLs, modify PATH, publish packs or authorize use.
Requires GNU objdump (for PE imports). Use only public vendor archives.
"""

import argparse
from hashlib import file_digest
import json
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tempfile
import zipfile


def digest(path):
    with path.open("rb") as file:
        return file_digest(file, "sha256").hexdigest()


def inspect(spec, inputs):
    p = inputs / spec["filename"]
    if p.stat().st_size != spec["bytes"] or digest(p) != spec["sha256"]:
        raise ValueError(f"{spec['filename']}: archive integrity failure")
    with zipfile.ZipFile(p) as archive, tempfile.TemporaryDirectory() as tmp:
        records = []
        expected = set(spec["members"])
        all_matches = {}
        for member in archive.infolist():
            parts = PurePosixPath(member.filename).parts
            if len(parts) < 2 or member.is_dir() or parts[-1] not in expected:
                continue
            if parts[-1] in all_matches:
                raise ValueError(f"{spec['filename']}: duplicate selected member")
            all_matches[parts[-1]] = member
        if set(all_matches) != expected:
            raise ValueError(f"{spec['filename']}: missing selected members {sorted(expected - all_matches.keys())}")
        for name, member in sorted(all_matches.items()):
            # Never extract a caller-controlled path. Only read fixed manifest members.
            destination = Path(tmp) / name
            with archive.open(member) as src, destination.open("xb") as dst:
                shutil.copyfileobj(src, dst, 2**20)
            data = {
                "file": name,
                "member": member.filename,
                "bytes": destination.stat().st_size,
                "sha256": digest(destination),
            }
            if name.endswith(".dll"):
                pe = subprocess.run(
                    ["objdump", "-p", destination],
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                    check=True,
                ).stdout
                if "file format pei-x86-64" not in pe:
                    raise ValueError(f"{name}: not a PE x64 DLL")
                data["direct_imports"] = sorted(set(re.findall(r"^\s*DLL Name:\s*(\S+)", pe, re.M)), key=str.casefold)
            records.append(data)
        return {**spec, "files": records}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    manifest = json.loads(Path(__file__).with_name("cuda-upstream-win-x64.json").read_text())
    output = {"schema": 1, "disposition": "audit_only_not_qualified_for_redistribution", "archives": [
        inspect(item, args.inputs) for item in manifest["archives"]
    ]}
    with args.out.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(output, out, indent=2, ensure_ascii=False)
        out.write("\n")


if __name__ == "__main__":
    main()
