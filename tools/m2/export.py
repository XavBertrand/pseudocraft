"""Development-only exporter for the pinned PseudoCraft M2 baseline."""
import argparse
import hashlib
import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent
MODEL = "urchade/gliner_multi_pii-v1"


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def verify_sources(hub):
    manifest = json.loads((ROOT / "source-assets.json").read_text(encoding="utf-8"))
    sources = {}
    for model in manifest["sources"]:
        path = hub / ("models--" + model["repository"].replace("/", "--")) / "snapshots" / model["revision"]
        for filename, expected in model["sha256"].items():
            if digest(path / filename) != expected:
                raise ValueError(f"Source checksum mismatch for {filename}")
        sources[model["repository"]] = (path, model["sha256"])
    return sources


def load_model(hub, scratch, threads):
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TRANSFORMERS_OFFLINE"] = "1"
    os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    os.environ["HF_HUB_DISABLE_IMPLICIT_TOKEN"] = "1"
    os.environ["TOKENIZERS_PARALLELISM"] = "false"
    os.environ["CUDA_VISIBLE_DEVICES"] = ""
    os.environ["HF_HOME"] = str(scratch / "hf")
    os.environ["HF_HUB_CACHE"] = str(scratch / "hf" / "hub")
    from gliner import GLiNER
    import torch

    sources = verify_sources(hub)
    snapshots = {}
    for index, (repository, (path, filenames)) in enumerate(sources.items()):
        directory = scratch / f"source-{index}"
        directory.mkdir()
        for filename in filenames:
            # Read verified assets through existing cache symlinks into private working paths.
            (directory / filename).symlink_to((path / filename).resolve())
        snapshots[repository] = directory
    model_path = snapshots[MODEL]
    config_path = model_path / "gliner_config.json"
    config = json.loads(config_path.read_text(encoding="utf-8"))
    tokenizer_path = snapshots[config["model_name"]]
    # Keep the source files intact while providing explicit local paths to the loader.
    config["model_name"] = str(tokenizer_path)
    export_source = scratch / "local-model"
    export_source.mkdir()
    (export_source / "gliner_config.json").write_text(json.dumps(config), encoding="utf-8")
    (export_source / "pytorch_model.bin").symlink_to((model_path / "pytorch_model.bin").resolve())

    torch.set_num_threads(threads)
    torch.set_num_interop_threads(1)
    return GLiNER.from_pretrained(str(export_source), local_files_only=True, strict=True).to("cpu").eval()


def main():
    from tempfile import TemporaryDirectory

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--hub", type=Path, required=True, help="Local Hugging Face hub cache")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    with TemporaryDirectory(prefix="pseudocraft-m2-export-") as temporary:
        model = load_model(args.hub.resolve(), Path(temporary), 4)
        model.export_to_onnx(args.output, opset=19)
    assets = {}
    for name in ("model.onnx", "tokenizer.json"):
        path = args.output / name
        assets[name] = {"bytes": path.stat().st_size, "sha256": digest(path)}
    (args.output / "integrity.json").write_text(json.dumps(assets, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(assets, indent=2))


if __name__ == "__main__":
    main()
