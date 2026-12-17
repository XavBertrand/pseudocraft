"""Download and verify the already-published, frozen Windows CPU model packs."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import shutil
import zipfile
from urllib.parse import urlparse
from urllib.request import build_opener, HTTPRedirectHandler, Request


class HttpsOnly(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if urlparse(newurl).scheme != "https":
            raise ValueError("Non-HTTPS redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check(path, sha, length=None):
    if (length is not None and path.stat().st_size != length) or digest(path) != sha:
        raise ValueError(f"Pin mismatch: {path.name}")


def download(url, output, sha, length=None):
    if urlparse(url).hostname not in ("github.com", "files.pythonhosted.org"):
        raise ValueError("Unexpected original download host")
    if urlparse(url).scheme != "https":
        raise ValueError("HTTPS required")
    with build_opener(HttpsOnly()).open(Request(url, headers={"Accept-Encoding": "identity"}), timeout=120) as stream:
        with output.open("xb") as target:
            limit = length if length is not None else 128 * 1024 * 1024
            while chunk := stream.read(1024 * 1024):
                limit -= len(chunk)
                if limit < 0:
                    raise ValueError("Download exceeds pinned limit")
                target.write(chunk)
    check(output, sha, length)


def release(pin):
    if pin["repository"] != "XavBertrand/pseudocraft" or not all(
        re.fullmatch(r"[a-zA-Z0-9._-]+", pin[k]) for k in ("tag", "file")
    ):
        raise ValueError("Unexpected model release pin")
    return f'https://github.com/{pin["repository"]}/releases/download/{pin["tag"]}/{pin["file"]}'


def extract(archive, directory, pins):
    directory.mkdir()
    with zipfile.ZipFile(archive) as package:
        for member, sha, size in pins:
            if len([name for name in package.namelist() if name == member]) != 1:
                raise ValueError("Missing or duplicate pinned member")
            out = directory / PurePosixPath(member).name
            if (size is not None and package.getinfo(member).file_size != size
                    or package.getinfo(member).file_size > 2 * 1024**3):
                raise ValueError("Unexpected uncompressed size")
            with package.open(member) as reader, out.open("xb") as writer:
                shutil.copyfileobj(reader, writer)
            check(out, sha, size)
    archive.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir()

    def pins(name):
        return json.loads((args.source / name).read_text(encoding="utf-8"))

    gliner = pins("tools/m3b/model-release.json")
    archive = args.output / "gliner1.zip"
    download(release(gliner), archive, gliner["sha256"], gliner["bytes"])
    legacy = dict(line.split()[::-1] for line in (args.source / "tools/m2/local-model.sha256").read_text().splitlines() if line.strip())
    extract(archive, args.output / "gliner1", [(name, legacy[name], None) for name in ("model.onnx", "tokenizer.json")])

    model = pins("tools/nemo-compatible/gliner2-native-pack.json")
    archive = args.output / "gliner2.zip"
    pin = model["release"]
    download(release(pin), archive, pin["sha256"], pin["bytes"])
    extract(archive, args.output / "gliner2", [(f["name"], f["sha256"], f["bytes"]) for f in model["files"]])

    runtime = pins("tools/m2/runtime-assets.json")["windows"]
    archive = args.output / "ort.whl"
    download(runtime["url"], archive, runtime["archive_sha256"])
    extract(archive, args.output / "ort", [(path, sha, None) for path, sha in runtime["files"].items()])


if __name__ == "__main__":
    main()
