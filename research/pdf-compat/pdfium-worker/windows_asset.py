#!/usr/bin/env python3
"""Stage one verified public Windows PDFium DLL from a local wheel; no networking."""
import argparse
import hashlib
import io
from pathlib import Path, PurePosixPath
import re
import zipfile


WHEEL_MAX = 8 * 1024 * 1024
WHEEL_NAME = "pypdfium2-5.15.2-py3-none-win_amd64.whl"
WHEEL_SHA256 = "74d1bace34fb01c660d0b64344d5a4b7d276942b7c6623c88ab59ea21c5acfbd"
NOTICE_PREFIX = "pypdfium2-5.15.2.dist-info/licenses/"
DLL_NAME = "pypdfium2_raw/pdfium.dll"
DLL_BYTES = 7_835_648
DLL_SHA256 = "42d87f68957d745ce9377dfb1d8d63691e19082a7ec29ff421d22779d3142b29"


def matches(data, digest):
    return hashlib.sha256(data).hexdigest() == digest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wheel", type=Path)
    parser.add_argument("new_directory", type=Path, help="under a private local test directory")
    args = parser.parse_args()
    with args.wheel.open("rb") as source:
        payload = source.read(WHEEL_MAX + 1)
    if args.wheel.name != WHEEL_NAME or len(payload) > WHEEL_MAX or not matches(payload, WHEEL_SHA256):
        parser.error("unexpected wheel or SHA-256")
    with zipfile.ZipFile(io.BytesIO(payload)) as archive:
        members = [member for member in archive.infolist() if member.filename == DLL_NAME]
        if len(members) != 1 or members[0].file_size != DLL_BYTES:
            parser.error("unexpected DLL member")
        dll = archive.read(members[0])
        notices = {}
        for member in archive.infolist():
            if not member.filename.startswith(NOTICE_PREFIX) or member.is_dir():
                continue
            relative = member.filename.removeprefix(NOTICE_PREFIX)
            parts = PurePosixPath(relative).parts
            if (not parts or any(not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.+-]*", p) for p in parts)
                    or relative in notices or member.file_size > 64*1024):
                parser.error("unexpected notice path")
            notices[relative] = archive.read(member)
        if "BUILD_LICENSES/pdfium.txt" not in notices or not 1 <= len(notices) <= 64:
            parser.error("missing pinned PDFium build notices")
    if len(dll) != DLL_BYTES or not matches(dll, DLL_SHA256):
        parser.error("unexpected DLL or SHA-256")
    args.new_directory.mkdir(exist_ok=False)
    with (args.new_directory / "pdfium.dll").open("xb") as target:
        target.write(dll)
    for filename, data in notices.items():
        dest = args.new_directory / "licenses" / filename
        dest.parent.mkdir(parents=True, exist_ok=True)
        with dest.open("xb") as target:
            target.write(data)
    print("Windows x64 PDFium DLL staged and verified; no engine was run.")


if __name__ == "__main__":
    main()
