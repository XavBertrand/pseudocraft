#!/usr/bin/env python3
"""Convert the two pinned, local Microsoft safetensors checkpoints to ONNX.

For build/preparation only. No documents, no network, no runtime Python needed.
Run this with Python 3.12 and the CPU versions documented in m6d-table-review.md.
"""
import argparse
import hashlib
import os
from pathlib import Path
import tempfile

SPECS = {
    "det": ("detector.onnx",
        "ed5b93df2c3a59d473ddea853553a6d545d52bd4e9f8f72bf40b8a974aba4c1d",
        "8f1aa73170102c038d40155e2734b343bf07e0fe12594228a8590943b01dccf7",
        "08395131ef2c46f137d1ae4669038b27a6d69861b474052c2039c07bd307bb99"),
    "structure": ("structure.onnx",
        "17a8a6edfb9e394263fa6ba9b82176ebccdfcc5d6cd29121ec91572c7d6be22c",
        "9df416575a3a36ebd0129342d4f597f14d6e5170268f3d52d28584ab4466a501",
        "d6c7ee9bb7d6044e7fae59fdb5c5b29bfed83c1f0c38060ae47bd8819a300353"),
}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def export(source, destination, roles):
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TRANSFORMERS_OFFLINE"] = "1"
    import onnx
    import torch
    from transformers import TableTransformerForObjectDetection

    class GeometryOnly(torch.nn.Module):
        def __init__(self, model):
            super().__init__()
            self.model = model

        def forward(self, pixel_values):
            result = self.model(pixel_values=pixel_values)
            return result.logits, result.pred_boxes

    torch.set_num_threads(2)
    torch.manual_seed(0)
    destination.mkdir(parents=True, exist_ok=True)
    for role in roles:
        name, config, weights, expected_graph = SPECS[role]
        root = source / role
        if digest(root / "config.json") != config or digest(root / "model.safetensors") != weights:
            raise SystemExit(f"{role}: wrong checkpoint or configuration fingerprint")
        final = destination / name
        if final.exists():
            raise SystemExit(f"{name} already exists; choose an empty destination")
        model, info = TableTransformerForObjectDetection.from_pretrained(
            root, local_files_only=True, use_safetensors=True,
            use_pretrained_backbone=False, attn_implementation="eager",
            output_loading_info=True,
        )
        if info["missing_keys"] or info["mismatched_keys"] or info["error_msgs"] or any(
            not key.endswith(".num_batches_tracked") for key in info["unexpected_keys"]
        ):
            raise RuntimeError(f"{role}: checkpoint is not an exact parameter match")
        example = torch.zeros((1, 3, 384, 512), dtype=torch.float32)
        with tempfile.TemporaryDirectory(dir=destination) as tmp:
            graph = Path(tmp) / name
            with torch.inference_mode():
                torch.onnx.export(
                    GeometryOnly(model.eval()), (example,), str(graph),
                    input_names=["pixel_values"], output_names=["logits", "pred_boxes"],
                    dynamic_axes={"pixel_values": {2: "height", 3: "width"}},
                    opset_version=17, dynamo=False, external_data=False,
                )
            onnx.checker.check_model(graph)
            graph_hash = digest(graph)
            if graph_hash != expected_graph:
                raise RuntimeError(f"{role}: unqualified ONNX export SHA-256 {graph_hash}; check the pinned export toolchain")
            print(f"{name}: {graph.stat().st_size} bytes, SHA-256 {graph_hash}", flush=True)
            graph.rename(final)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True,
                        help="Directory with det/ and structure/ pinned configs and safetensors")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--role", choices=("det", "structure"), action="append")
    args = parser.parse_args()
    export(args.source, args.output, args.role or SPECS)


if __name__ == "__main__":
    main()
