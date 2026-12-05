#!/usr/bin/env python3
"""Stage the pinned public OCR release outside Git; never uploads files."""

import argparse
import importlib.util
import json
from pathlib import Path
from shutil import copyfile
from urllib.request import build_opener

HERE = Path(__file__).resolve().parent
MANIFEST = HERE / "ocr-model-release.json"
spec = importlib.util.spec_from_file_location("offline", HERE / "prepare-offline-models.py")
offline = importlib.util.module_from_spec(spec)
spec.loader.exec_module(offline)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    args.destination.mkdir(parents=True, exist_ok=True)
    opener = build_opener(offline.HttpsRedirect())
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    for item in manifest["assets"]:
        where = args.destination / item["file"]
        offline.fetch(opener, where, item["source"], item["bytes"], item["sha256"])
    copyfile(MANIFEST, args.destination / MANIFEST.name)
    copyfile(HERE / "licenses/OCR-MODEL-NOTICE.md", args.destination / "OCR-MODEL-NOTICE.md")
    copyfile(HERE / "licenses/GLiNER-Apache-2.0.txt", args.destination / "Apache-2.0.txt")


if __name__ == "__main__":
    main()
