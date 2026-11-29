"""Archive the existing verified M2 model. Run with Python 3.11+."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
from zipfile import ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model_directory", type=Path)
    parser.add_argument("output_directory", type=Path)
    args = parser.parse_args()
    pin = json.loads((HERE / "model-release.json").read_text(encoding="utf-8"))
    files = {}
    for line in (HERE / "../m2/local-model.sha256").read_text(encoding="utf-8").splitlines():
        expected, name = line.split()
        source = args.model_directory / name
        if sha256(source) != expected:
            raise ValueError(f"Model checksum mismatch for {name}")
        files[name] = source
    model_names = set(files)
    licenses = HERE / "licenses"
    for name in ("DeBERTa-MIT.txt", "GLiNER-Apache-2.0.txt", "MODEL-NOTICE.txt"):
        files[f"licenses/{name}"] = licenses / name
    for name in ("local-model.sha256", "measured-graph.json", "source-assets.json"):
        files[name] = HERE / "../m2" / name

    args.output_directory.mkdir(parents=True, exist_ok=True)
    output = args.output_directory / pin["file"]
    with ZipFile(output, "x") as archive:
        for name, source in sorted(files.items()):
            info = ZipInfo(name)  # Fixed ZIP metadata and no recompression.
            info.create_system = 3
            if name not in model_names:
                archive.writestr(info, source.read_bytes().replace(b"\r\n", b"\n"))
                continue
            info.file_size = source.stat().st_size
            with source.open("rb") as reader, archive.open(info, "w") as writer:
                shutil.copyfileobj(reader, writer)
    if output.stat().st_size != pin["bytes"] or sha256(output) != pin["sha256"]:
        raise ValueError(f"Archive differs from the pinned release: {sha256(output)}")
    print(output)


if __name__ == "__main__":
    main()
