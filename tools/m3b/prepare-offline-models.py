#!/usr/bin/env python3
"""Download exact PseudoCraft model pins locally on an approved computer.

Nothing is uploaded, no certificate checks are disabled, and only packs the
operator explicitly selects are fetched. The application has no Python dependency.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import tempfile
from urllib.parse import urlparse
from urllib.request import build_opener, HTTPRedirectHandler, Request

HERE = Path(__file__).resolve().parent
GLINER = json.loads((HERE / "model-release.json").read_text(encoding="utf-8"))
SPECS = {
    "gliner": (
        (
            GLINER["file"],
            f'https://github.com/{GLINER["repository"]}/releases/download/{GLINER["tag"]}/{GLINER["file"]}',
            GLINER["bytes"],
            GLINER["sha256"],
        ),
    ),
    "ocr": (
        (
            "text-detection.onnx",
            "https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx",
            2499479,
            "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe",
        ),
        (
            "latin_PP-OCRv5_rec_mobile.onnx",
            "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv5/rec/latin_PP-OCRv5_rec_mobile.onnx",
            7904513,
            "b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a",
        ),
    ),
    "orientation": (
        (
            "PP-LCNet_x1_0_doc_ori.onnx",
            "https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/resolve/7330ab7039123e46af2dc03154b9969aa412c61d/inference.onnx",
            6788069,
            "af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92",
        ),
    ),
}


class HttpsRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if urlparse(newurl).scheme != "https":
            raise ValueError("A model endpoint returned an unsafe redirect.")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def verified(path, size, sha):
    if not path.is_file() or path.stat().st_size != size:
        return False
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest() == sha


def fetch(opener, path, url, size, sha):
    if verified(path, size, sha):
        return
    temporary = None
    try:
        with (
            opener.open(Request(url, headers={"Accept-Encoding": "identity"}), timeout=30) as source,
            tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as target,
        ):
            temporary = Path(target.name)
            digest = hashlib.sha256()
            remaining = size
            while remaining:
                chunk = source.read(min(remaining, 1024 * 1024))
                if not chunk:
                    raise ValueError(f"{path.name}: incomplete download")
                target.write(chunk)
                digest.update(chunk)
                remaining -= len(chunk)
            if source.read(1) or digest.hexdigest() != sha:
                raise ValueError(f"{path.name}: unexpected length or SHA-256")
            target.flush()
            os.fsync(target.fileno())
        temporary.replace(path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("packs", choices=SPECS, nargs="+")
    args = parser.parse_args()
    opener = build_opener(HttpsRedirect())
    for pack in dict.fromkeys(args.packs):
        directory = args.destination / pack
        directory.mkdir(parents=True, exist_ok=True)
        for name, url, size, sha in SPECS[pack]:
            where = directory / name
            fetch(opener, where, url, size, sha)
            print(f"Vérifié : {where}")


if __name__ == "__main__":
    main()
