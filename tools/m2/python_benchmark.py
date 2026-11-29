"""Measure the verified checkpoint with the reference wrapper in an isolated Python environment."""
import argparse
import importlib.metadata
import json
import os
from pathlib import Path
import platform
import resource
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns
from unittest.mock import patch

from export import digest, load_model

ROOT = Path(__file__).resolve().parents[2]


def benchmark(args, scratch):
    protocol = json.loads((ROOT / "tools/m2/protocol.json").read_text())
    cases = json.loads(args.dataset.read_text(encoding="utf-8"))
    for key in ("OMP_NUM_THREADS", "MKL_NUM_THREADS", "OPENBLAS_NUM_THREADS"):
        os.environ[key] = str(args.threads)

    start = perf_counter_ns()
    if args.engine == "torch":
        model = load_model(args.hub.resolve(), scratch, args.threads)
    else:
        os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1",
                          HF_HUB_DISABLE_IMPLICIT_TOKEN="1", TOKENIZERS_PARALLELISM="false",
                          CUDA_VISIBLE_DEVICES="", HF_HOME=str(scratch / "hf"),
                          HF_HUB_CACHE=str(scratch / "hf/hub"))
        from gliner import GLiNER
        import onnxruntime as ort
        import torch

        for name, item in json.loads((args.graph / "integrity.json").read_text()).items():
            if digest(args.graph / name) != item["sha256"]:
                raise ValueError("Export integrity mismatch")
        torch.set_num_threads(args.threads)
        torch.set_num_interop_threads(1)
        ort.disable_telemetry_events()
        options = ort.SessionOptions()
        options.intra_op_num_threads = args.threads
        options.inter_op_num_threads = 1
        options.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
        model = GLiNER.from_pretrained(str(args.graph.resolve()), local_files_only=True,
                                      load_onnx_model=True, onnx_model_file="model.onnx",
                                      session_options=options)
    init_ms = (perf_counter_ns() - start) / 1e6

    sys.path.insert(0, str(args.reference_copy.resolve()))
    from transformer_anonymizer import TransformerAnonymizer

    with patch("transformer_anonymizer.GLiNER.from_pretrained", return_value=model):
        wrapper = TransformerAnonymizer(device=-1)
    assert wrapper.gliner_labels == protocol["labels"]
    assert wrapper.gliner_threshold == protocol["threshold"]
    limit = protocol["chunk_characters"]

    def infer(text):
        ranges = wrapper._split_text_smart(text, limit) if len(text) > limit else [text]
        assert "".join(ranges) == text
        spans = []
        offset = 0
        for chunk in ranges:
            for entity in model.predict_entities(chunk, protocol["labels"], threshold=protocol["threshold"]):
                a, b = offset + entity["start"], offset + entity["end"]
                assert text[a:b] == entity["text"]
                spans.append(dict(start=len(text[:a].encode()), end=len(text[:b].encode()),
                                  label=entity["label"], score=float(entity["score"])))
            offset += len(chunk)
        return sorted(spans, key=lambda span: (span["start"], span["end"], span["label"])), len(ranges)

    start = perf_counter_ns()
    infer(cases[0]["text"])
    first_ms = (perf_counter_ns() - start) / 1e6
    records = []
    for case in cases:
        text = case["text"]
        for _ in range(args.warmups):
            infer(text)
        samples = []
        for _ in range(args.repeats):
            start = perf_counter_ns()
            spans, chunks = infer(text)
            samples.append((perf_counter_ns() - start) / 1e6)
        records.append(dict(id=case["id"], bytes=len(text.encode()), chunks=chunks, spans=spans, samples_ms=samples))
    return dict(engine="python-" + args.engine, target=platform.platform(), threads=args.threads,
                warmups=args.warmups, repeats=args.repeats, init_ms=init_ms, first_ms=first_ms,
                peak_rss_bytes=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * 1024, cases=records,
                initialization_scope="imports, source verification, CPU session",
                versions={name: importlib.metadata.version(name) for name in
                          ("gliner", "torch", "transformers", "tokenizers", "onnxruntime", "onnx")})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("engine", choices=["torch", "onnx"])
    parser.add_argument("--hub", type=Path, required=True)
    parser.add_argument("--graph", type=Path, required=True)
    parser.add_argument("--reference-copy", type=Path, required=True,
                        help="Disposable copy of the reference tmp source directory")
    parser.add_argument("--dataset", type=Path, default=ROOT / "tests/fixtures/gliner/fr-synthetic.json")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--threads", type=int, default=4)
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--repeats", type=int, default=7)
    args = parser.parse_args()
    if args.threads < 1 or args.warmups < 1 or args.repeats < 2:
        parser.error("threads and warmups must be positive, repeats must be at least two")
    with TemporaryDirectory(prefix="pseudocraft-m2-bench-") as temporary:
        report = benchmark(args, Path(temporary))
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
