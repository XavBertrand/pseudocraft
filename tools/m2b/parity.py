"""Check selected exact tensors and near-cutoff decisions against isolated GLiNER 0.2.25."""
import argparse
from hashlib import sha256
from pathlib import Path
import os
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch

from evaluate import FIXTURES, M2, ROOT, load, prompt_config, write
from metrics import decode, f32, key

TENSORS = ("input_ids", "attention_mask", "words_mask", "text_lengths", "span_idx", "span_mask")
SAMPLE_IDS = ("nfd-visa-2", "adresse-multiligne-1", "rh-identite-2", "pv-long-3", "signature-support-2")


def make_probes():
    text = "Une version de travail circule après la séance. " * 16
    address = "18 rue Bleue, bât. B, 00000 Albi"
    return [
        *(c for c in load(FIXTURES / "dev.json") if c["id"] in SAMPLE_IDS),
        dict(id="word-limit-384", text="mot " * 383 + "fin"),
        dict(id="subtoken-near-512", text="xqz9 " * 115),
        dict(id="subtoken-over-512", text="xqz9 " * 146),
        dict(id="internal-address-punctuation", text=text + "Adresse : " + address + ".", target=address),
    ]


def run(args, scratch):
    # Scope every cache to the disposable directory. The Python reference source
    # is imported exclusively from the explicit copy.
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1",
                      HF_HUB_DISABLE_IMPLICIT_TOKEN="1", TOKENIZERS_PARALLELISM="false",
                      CUDA_VISIBLE_DEVICES="", HF_HOME=str(scratch / "hf"),
                      HF_HUB_CACHE=str(scratch / "hf" / "hub"))
    import gliner
    import onnxruntime as ort
    import torch

    cases = make_probes()
    prompt = scratch / "prompts.json"
    corpus = scratch / "corpus.json"
    native = scratch / "native.json"
    write(prompt, prompt_config(["m2"]))
    write(corpus, cases)
    command = [str(args.executable.resolve()), "quality", str(args.assets.resolve()),
               str(args.runtime.resolve()), args.runtime_sha256, str(corpus), str(prompt), str(native)]
    subprocess.run(command, check=True)
    raw = load(native)["runs"]["m2"]

    rejected_text = "mot " * 384 + "fin"
    write(corpus, [dict(id="word-limit-385", text=rejected_text)])
    native.unlink()
    rejection = subprocess.run(command, text=True, capture_output=True, check=False)
    if rejection.returncode != 1 or "word-limit-385" not in rejection.stderr or native.exists():
        raise ValueError("Native word-limit probe failed without the expected all-or-nothing rejection")

    torch.set_num_threads(4)
    torch.set_num_interop_threads(1)
    ort.disable_telemetry_events()
    options = ort.SessionOptions()
    options.intra_op_num_threads = 4
    options.inter_op_num_threads = 1
    options.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
    if ort.__version__ != "1.24.3" or gliner.__version__ != "0.2.25":
        raise ValueError("Expected the isolated M2 Python dependency versions")
    model = gliner.GLiNER.from_pretrained(str(args.assets.resolve()), local_files_only=True,
                                          load_onnx_model=True, onnx_model_file="model.onnx",
                                          session_options=options)
    sys.path.insert(0, str(args.reference_copy.resolve()))
    from transformer_anonymizer import TransformerAnonymizer
    with patch("transformer_anonymizer.GLiNER.from_pretrained", return_value=model):
        wrapper = TransformerAnonymizer(device=-1)

    labels = M2["labels"]
    models = {label: label for label in labels}
    collate = model.data_collator_class(
        model.config, data_processor=model.data_processor, return_tokens=True,
        return_entities=True, return_id_to_classes=True, prepare_labels=False,
    )

    def prepare(text):
        tokens, starts, ends = model.prepare_inputs([text])
        batch = collate(model.prepare_base_input(tokens), entity_types=labels)
        return starts[0], ends[0], batch

    _, _, over_limit_batch = prepare(rejected_text)
    comparisons = {}
    for case in cases:
        text = case["text"]
        record = raw[case["id"]]
        ranges = (wrapper._split_text_smart(text, M2["chunk_characters"])
                  if len(text) > M2["chunk_characters"] else [text])
        if "".join(ranges) != text:
            raise ValueError("Python chunking was not contiguous")
        start = 0
        chunks = []
        for chunk, native_chunk in zip(ranges, record["chunks"], strict=True):
            end = start + len(chunk.encode())
            starts, ends, batch = prepare(chunk)
            digests = [sha256(batch[name].numpy().astype("<i8").tobytes()).hexdigest() for name in TENSORS]
            offsets_match = (start, end) == (native_chunk["start"], native_chunk["end"])
            tensors = {k: a == b for k, a, b in zip(TENSORS, digests, native_chunk["input_sha256"], strict=True)}
            canonical_indices = batch["span_idx"].masked_fill(~batch["span_mask"].unsqueeze(-1), 0)
            masked_indices_match = (sha256(canonical_indices.numpy().astype("<i8").tobytes()).hexdigest()
                                    == native_chunk["input_sha256"][TENSORS.index("span_idx")])
            with torch.no_grad():
                output = model.model(**batch)
            logits = torch.from_numpy(output[0])
            candidates = [p for p in record["spans"] if start <= p["start"] < p["end"] <= end]
            winners = decode(candidates, models, 0.10001, {})
            nearest = min(winners, key=lambda p: abs(p["score"] - 0.55), default=None)
            thresholds = [0.10, 0.20, 0.54999, 0.55, 0.55001, 0.60, 0.80]
            if nearest:
                thresholds += [f32(nearest["score"] - 1e-5), f32(nearest["score"] + 1e-5)]
            decisions = []
            for threshold in sorted(set(thresholds)):
                native_spans = decode(candidates, models, threshold, {})
                spans, = model.decoder.decode(batch["tokens"], batch["id_to_classes"], logits,
                                               span_idx=output.span_idx, span_mask=output.span_mask,
                                               span_logits=output.span_logits, flat_ner=True,
                                               threshold=threshold, multi_label=False)
                expected = {(start + len(chunk[:starts[s.start]].encode()),
                             start + len(chunk[:ends[s.end]].encode()), s.entity_type): float(s.score)
                            for s in spans}
                actual = {key(s): s["score"] for s in native_spans}
                shared = expected.keys() & actual.keys()
                decisions.append(dict(
                    threshold=threshold, native=len(actual), python=len(expected),
                    differing_spans=len(expected.keys() ^ actual.keys()),
                    max_score_delta=max((abs(expected[k] - actual[k]) for k in shared), default=None),
                ))
            chunks.append(dict(
                offsets_match=offsets_match, start=start, end=end, words=native_chunk["words"],
                subtokens=native_chunk["subtokens"], tensor_digests_match=tensors,
                span_indices_match_after_zeroing_masked_slots=masked_indices_match,
                nearest_emitted_score=nearest and nearest["score"],
                nearest_emitted_span_changes_decision=bool(nearest and key(nearest) not in {
                    key(s) for s in decode(candidates, models, f32(nearest["score"] + 1e-5), {})
                }),
                decisions=decisions,
            ))
            start = end
        result = dict(chunks=chunks)
        if "target" in case:
            match = re.search(re.escape(case["target"]), text)
            a, b = [len(text[:i].encode()) for i in match.span()]
            result["example_address_words"] = len(model.prepare_inputs([case["target"]])[0][0])
            result["example_address_crosses_chunk_cut"] = any(a < c["end"] < b for c in chunks)
        comparisons[case["id"]] = result
    chunks = [chunk for result in comparisons.values() for chunk in result["chunks"]]
    seam = comparisons["internal-address-punctuation"]
    if (not all(c["offsets_match"] and c["span_indices_match_after_zeroing_masked_slots"]
                and all(match for name, match in c["tensor_digests_match"].items() if name != "span_idx")
                and all(d["differing_spans"] == 0 and (d["max_score_delta"] or 0) <= 1e-6
                        for d in c["decisions"]) for c in chunks)
            or not seam["example_address_crosses_chunk_cut"]
            or seam["example_address_words"] > M2["max_span_width"]):
        raise ValueError("Unexpected tensor, score, chunk, or decode parity result")
    return dict(
        python_gliner=gliner.__version__, python_ort=ort.__version__, cases=comparisons,
        word_limit_385=dict(native_rejected=True, native_report_written=False,
                            python_input_text_length=int(over_limit_batch["text_lengths"][0, 0])),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("executable", "assets", "runtime", "reference-copy", "output"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--runtime-sha256", required=True)
    args = parser.parse_args()
    reference = Path("/home/xavier/PycharmProjects/AnonymApp")
    if args.reference_copy.resolve().is_relative_to(reference):
        parser.error("--reference-copy must point to a disposable copy outside AnonymApp")
    with TemporaryDirectory(prefix="m2b-parity-") as scratch:
        write(args.output, run(args, Path(scratch)))


if __name__ == "__main__":
    main()
