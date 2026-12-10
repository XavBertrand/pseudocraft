#!/usr/bin/env python3
"""N2 A/B and optional B/C: pinned GLiNER2 FP32 CPU with synthetic witnesses."""

import argparse
from contextlib import contextmanager, nullcontext
import hashlib
from importlib import import_module
from importlib.metadata import version
import json
import os
from pathlib import Path
import subprocess
import sys
import types

NE_MO = "9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9"
REVISION = "59894c087cb2923b01f337d4ee72f6ff84d5bdd6"
MODEL = "fastino/gliner2-privacy-filter-PII-multi"
LABELS = [
    "first_name", "last_name", "person", "city", "organization",
    "user_name", "username", "state", "postcode", "bank_routing_number",
    "credit_debit_card", "email",
]
THRESHOLD = 0.30
LOGIT_ATOL = 1e-4
LOGIT_RTOL = 1e-4
SCORE_ATOL = 2.5e-5


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_snapshot(snapshot, pins):
    observed = {p.relative_to(snapshot).as_posix() for p in snapshot.rglob("*") if p.is_file()}
    if observed != set(pins):
        raise RuntimeError(f"snapshot file inventory mismatch: missing={sorted(set(pins) - observed)}, unexpected={sorted(observed - set(pins))}")
    verified = {}
    for relative, (size, digest) in sorted(pins.items()):
        path = snapshot / relative
        if path.stat().st_size != size or sha(path) != digest:
            raise RuntimeError(f"asset size/SHA-256 mismatch: {relative}")
        verified[relative] = {"bytes": size, "sha256": digest}
    return verified


def witnesses():
    # Entirely synthetic, including non-routable .example domains.
    name = "Maître Josée D’Anjou-Laurent"
    return [
        "",
        "…?!",
        f"🧪 {name} rencontre M. Jacque\N{COMBINING ACUTE ACCENT}s; avis@exemple.example",
        "L’av0cate Émile Dupré et Rosa de la Croix, code 75001.",
        "Prénom: Nour\nUtilisatrice: fictive_17\nVille: Paris",
        ("marge " * 111) + name + " " + ("note " * 211) + "Luc Martin",
    ]


def record_entities(rows, texts):
    return [
        [
            {
                "label": str(entity.label),
                "char": list(entity.span),
                "utf8": [len(text[:i].encode("utf-8")) for i in entity.span],
                "score": entity.score,
                "near_threshold": abs(entity.score - THRESHOLD) <= SCORE_ATOL,
            }
            for entity in entities
        ]
        for entities, text in zip(rows, texts, strict=True)
    ]


def compare_entities(a, b):
    discrepancies = []
    for doc, (left, right) in enumerate(zip(a, b, strict=True)):
        ak = [(r["label"], tuple(r["char"])) for r in left]
        bk = [(r["label"], tuple(r["char"])) for r in right]
        if ak != bk:
            for tag, order, other in [("A_only", ak, set(bk)), ("B_only", bk, set(ak))]:
                entries = left if tag == "A_only" else right
                discrepancies.extend(
                    {"doc": doc, "kind": tag, "entity": row}
                    for key, row in zip(order, entries, strict=True) if key not in other
                )
            if set(ak) == set(bk):
                discrepancies.append({"doc": doc, "kind": "order"})
        for key in set(ak) & set(bk):
            av, bv = left[ak.index(key)]["score"], right[bk.index(key)]["score"]
            if abs(av - bv) > SCORE_ATOL:
                discrepancies.append({"doc": doc, "kind": "score", "key": key, "A": av, "B": bv})
    return discrepancies


@contextmanager
def export_span_unfold(torch):
    """Lower only the pinned head's dynamic-width view during legacy ONNX export."""
    from torch.onnx.symbolic_helper import _get_const, _get_tensor_rank

    def unfold(g, value, dim, size, step):
        args = tuple(_get_const(v, "i", name) for v, name in
                     ((dim, "dimension"), (size, "size"), (step, "step")))
        if _get_tensor_rank(value) != 3 or args != (1, 8, 1):
            raise RuntimeError("expected rank-3 aten::unfold(dim=1, size=8, step=1) in GLiNER2 head")

        def const(v):
            return g.op("Constant", value_t=torch.tensor(v, dtype=torch.int64))

        # L is the padded length, so there are L-7 windows. Indices [L-7, 8]
        # gather to [B, L-7, 8, H], then transpose to torch.unfold's [B, L-7, H, 8].
        length = g.op("Gather", g.op("Shape", value), const(1), axis_i=0)
        end = g.op("Sub", length, const(7))
        starts = g.op("Range", const(0), end, const(1))
        offsets = const([list(range(8))])
        indices = g.op("Add", g.op("Unsqueeze", starts, const([1])), offsets)
        windows = g.op("Gather", value, indices, axis_i=1)
        return g.op("Transpose", windows, perm_i=[0, 1, 3, 2])

    torch.onnx.register_custom_op_symbolic("aten::unfold", unfold, 17)
    try:
        yield
    finally:
        torch.onnx.unregister_custom_op_symbolic("aten::unfold", 17)


def run(args, report):
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1",
                      HF_HUB_DISABLE_TELEMETRY="1", HF_HUB_DISABLE_IMPLICIT_TOKEN="1")
    for package, expected in {"gliner2": "2.1.0", "onnx": "1.20.1", "onnxruntime": "1.24.3"}.items():
        if version(package) != expected:
            raise RuntimeError(f"{package} {expected} required")
    if args.snapshot.name != REVISION or args.snapshot.parent.name != "snapshots":
        raise RuntimeError("supply the Hugging Face cache snapshot at the exact pinned revision")
    manifest = json.loads(args.assets.read_text(encoding="utf-8"))
    pin = manifest["gliner2"]
    if manifest["schema"] != 1 or (pin["repo"], pin["revision"]) != (MODEL, REVISION):
        raise RuntimeError("asset manifest differs from qualification pin")
    assets = verify_snapshot(args.snapshot, pin["files"])
    git = lambda *cmd: subprocess.check_output(
        ["git", "-C", str(args.nemo_src), *cmd], text=True
    ).strip()
    if git("rev-parse", "HEAD") != NE_MO or git("status", "--porcelain", "--untracked-files=no"):
        raise RuntimeError("clean NeMo checkout at the pinned revision required")
    # The upstream detector intentionally supports top-level imports in its
    # isolated server environment; do not install the NeMo client stack here.
    source = args.nemo_src / "src/anonymizer/engine/local_inference/gliner2"
    sys.path.insert(0, str(source))
    backend = import_module("backend")
    if Path(backend.__file__).resolve() != (source / "backend.py").resolve():
        raise RuntimeError("incorrect NeMo backend module")
    import onnx
    import onnxruntime as ort
    import torch
    from gliner2 import GLiNER2

    torch.set_num_threads(1)
    model = GLiNER2.from_pretrained(args.snapshot, map_location="cpu").eval()
    if any(p.is_floating_point() and p.dtype != torch.float32 for p in model.parameters()):
        raise RuntimeError("non-FP32 model parameters")
    if (backend.MODEL_ID, backend.MODEL_REVISION) != (MODEL, REVISION):
        raise RuntimeError("NeMo checkpoint differs from qualification pin")
    report.update(
        checkpoint={"model": MODEL, "revision": REVISION, "assets": assets,
                    "manifest_sha256": sha(args.assets)},
        versions={n: version(n) for n in ("gliner2", "torch", "transformers", "tokenizers", "onnx", "onnxruntime")},
        nemo=NE_MO, dtype="float32", provider="CPUExecutionProvider", threshold=THRESHOLD,
        logit_atol=LOGIT_ATOL, logit_rtol=LOGIT_RTOL, score_atol=SCORE_ATOL,
        cases=[], tensor_diffs=[], graphs={}, verified_consumption_batches=0, expected_head_pairs=0,
    )

    class Encoder(torch.nn.Module):
        def __init__(self):
            super().__init__()
            self.encoder = model.encoder

        def forward(self, ids, mask):
            return self.encoder(input_ids=ids, attention_mask=mask).last_hidden_state

    class Head(torch.nn.Module):
        def __init__(self):
            super().__init__()
            self.count_pred = model.count_pred
            self.count_embed = model.count_embed
            self.span_rep = model.span_rep

        def forward(self, tokens, schema):
            # For entities, official runtime consumes only the first causal
            # count step (if argmax > 0). Compute the count logits separately.
            count_logits = self.count_pred(schema[:1])
            queries = self.count_embed(schema[1:], 1)
            logits = self.span_rep.score_queries(tokens.unsqueeze(0), queries, mask_invalid=True)
            return count_logits, logits[0]

    options = ort.SessionOptions()
    options.intra_op_num_threads = 1
    options.inter_op_num_threads = 1
    options.graph_optimization_level = ort.GraphOptimizationLevel.ORT_DISABLE_ALL
    sessions, official_batches, official_heads = {}, [], []
    original_encoder = model.encode_tokens
    original_head = model._compute_direct_span_logits_batched

    def session(name, wrapper, inputs, input_names, output_names, axes):
        if name not in sessions:
            report["stage"] = "export_" + name
            save_report(args.output, report)
            path = args.output / f"{name}.onnx"
            lowering = export_span_unfold(torch) if name == "head" else nullcontext()
            with lowering:
                torch.onnx.export(wrapper.eval(), inputs, str(path), opset_version=17,
                                  dynamo=False, input_names=input_names, output_names=output_names,
                                  dynamic_axes=axes, external_data=False)
            report["stage"] = "validate_" + name
            save_report(args.output, report)
            onnx.checker.check_model(str(path))
            graph = onnx.load(path, load_external_data=False)
            for weight in graph.graph.initializer:
                if weight.data_type in (onnx.TensorProto.FLOAT16, onnx.TensorProto.BFLOAT16):
                    raise RuntimeError(f"non-FP32 weight in {name}")
            report["graphs"][name] = {
                "sha256": sha(path),
                "operators": sorted({f"{n.domain or 'ai.onnx'}:{n.op_type}" for n in graph.graph.node}),
                "inputs": input_names, "outputs": output_names,
            }
            del graph
            report["stage"] = "load_" + name
            save_report(args.output, report)
            sessions[name] = ort.InferenceSession(str(path), sess_options=options,
                                                  providers=["CPUExecutionProvider"])
        report["stage"] = "run_" + name
        return [
            torch.from_numpy(v) for v in sessions[name].run(None, dict(zip(input_names, (x.numpy() for x in inputs), strict=True)))
        ]

    def tensor_diff(label, a, b):
        if a.shape != b.shape or a.dtype != b.dtype:
            report["tensor_diffs"].append({"stage": label, "error": "shape_dtype", "A": [list(a.shape), str(a.dtype)], "B": [list(b.shape), str(b.dtype)]})
            return
        finite = torch.isfinite(a)
        if not (torch.equal(finite, torch.isfinite(b)) and torch.equal(a[~finite], b[~finite])):
            report["tensor_diffs"].append({"stage": label, "error": "nonfinite_mask"})
            return
        if not torch.allclose(a[finite], b[finite], atol=LOGIT_ATOL, rtol=LOGIT_RTOL):
            report["tensor_diffs"].append({"stage": label, "error": "numeric", "max_abs": (a[finite] - b[finite]).abs().max().item()})

    def tensor_measure(a, b):
        if a.shape != b.shape or a.dtype != b.dtype:
            raise RuntimeError("operator contrast changed shape or dtype")
        finite = torch.isfinite(a)
        if not (torch.equal(finite, torch.isfinite(b)) and torch.equal(a[~finite], b[~finite])):
            raise RuntimeError("operator contrast changed nonfinite mask")
        av, bv = a[finite], b[finite]
        delta = (av - bv).abs()
        return {
            "max_abs": float(delta.max().item()) if delta.numel() else 0.0,
            "outside_tolerance": int((~torch.isclose(av, bv, atol=LOGIT_ATOL, rtol=LOGIT_RTOL)).sum().item()),
        }

    def batch_trace(batch):
        return {
            "ids": batch.input_ids.tolist(),
            "mask": batch.attention_mask.tolist(),
            "schema_tokens": batch.schema_tokens_list,
            "window_model_text": batch.original_texts,
            "text_word_indices": batch.text_word_indices.tolist(),
            "text_word_mask": batch.text_word_mask.tolist(),
            "schema_special_indices": batch.schema_special_indices,
            "query_marker_indices": batch.query_marker_indices.tolist(),
            "query_marker_mask": batch.query_marker_mask.tolist(),
            "text_tokens": batch.text_tokens,
            "start": batch.start_mappings,
            "end": batch.end_mappings,
        }

    def encode_a(_self, batch, hidden_states=None):
        value = original_encoder(batch, hidden_states)
        official_batches.append((batch_trace(batch), value))
        return value

    def head_a(_self, batch, tokens, schemas):
        value = original_head(batch, tokens, schemas)
        direct_inputs = [
            (t, torch.stack(s[0])) if t.numel() else None
            for t, s in zip(tokens, schemas, strict=True)
        ]
        official_heads.append((value, direct_inputs))
        return value

    enc_index = head_index = 0

    def encode_b(_self, batch, hidden_states=None):
        nonlocal enc_index
        if hidden_states is not None:
            raise RuntimeError("unexpected external hidden_states")
        trace, reference = official_batches[enc_index]
        enc_index += 1
        if trace != batch_trace(batch):
            raise RuntimeError("Python preprocessing changed across A/B")
        # Re-run the actual pinned processor gather on unique position tags.
        # This verifies the consumption map independently for every batch.
        word_positions, schema_positions = checked_consumer_positions(torch, model.processor, batch)
        report["verified_consumption_batches"] += 1
        (value,) = session("encoder", Encoder(), (batch.input_ids, batch.attention_mask),
                           ["ids", "mask"], ["hidden"],
                           {"ids": {0: "B", 1: "T"}, "mask": {0: "B", 1: "T"}, "hidden": {0: "B", 1: "T"}})
        prior = len(report["tensor_diffs"])
        tensor_diff("encoder", reference, value)
        if args.rust_executable is not None:
            current_tensors.append([tensor_proof(value), []])
        if len(report["tensor_diffs"]) > prior and report["tensor_diffs"][-1]["error"] == "numeric":
            diff = report["tensor_diffs"][-1]
            diff.update(
                case_index=len(report["cases"]) - 1, batch_index=enc_index - 1,
                shape=list(reference.shape),
                profile=encoder_error_profile(torch, reference, value, batch.attention_mask),
            )
            finite = torch.isfinite(reference) & torch.isfinite(value)
            mismatches = finite & ~torch.isclose(reference, value, atol=LOGIT_ATOL, rtol=LOGIT_RTOL)
            diff.update(classify_encoder_violations(
                mismatches.nonzero().tolist(), word_positions, schema_positions,
            ))
            if "first_encoder_wrapper_check" not in report:
                # The exact inputs and the same weights, before any ONNX conversion.
                eager = Encoder().eval()(batch.input_ids, batch.attention_mask)
                report["first_encoder_wrapper_check"] = {
                    "case_index": diff["case_index"], "batch_index": diff["batch_index"],
                    "bit_exact": torch.equal(reference, eager),
                    "max_abs": float((reference - eager).abs().max().item()),
                }
        return value

    def head_b(_self, batch, tokens, schemas):
        nonlocal head_index
        (ref_logits, ref_counts), ref_inputs = official_heads[head_index]
        head_index += 1
        logits, counts = [], []
        for i in range(len(batch)):
            if list(batch.task_types[i]) != ["entities"]:
                raise RuntimeError("N2 adapter only supports one entities schema")
            if (ref_inputs[i] is None) != (tokens[i].numel() == 0):
                raise RuntimeError("A/B head input coverage mismatch")
            if tokens[i].numel() == 0:
                counts.append([0])
                logits.append([None])
                continue
            schema = torch.stack(schemas[i][0])
            ref_tokens, ref_schemas = ref_inputs[i]
            for label, a, b in (("word_embeddings", ref_tokens, tokens[i]), ("schema_embeddings", ref_schemas, schema)):
                check = tensor_measure(a, b)
                group = report.setdefault("head_input_checks", {}).setdefault(
                    label, {"tensors": 0, "outside_tolerance": 0, "max_abs": 0.0})
                group["tensors"] += 1
                group["outside_tolerance"] += check["outside_tolerance"]
                group["max_abs"] = max(group["max_abs"], check["max_abs"])
            count_logits, raw = session(
                "head", Head(), (tokens[i], schema), ["tokens", "schema"], ["count_logits", "span_logits"],
                {"tokens": {0: "W"}, "schema": {0: "schema_tokens"}, "span_logits": {0: "labels", 1: "W"}},
            )
            count = int(count_logits.argmax(dim=-1).item())
            if args.rust_executable is not None:
                current_tensors[head_index - 1][1].append({
                    "count": count, "count_logits": tensor_proof(count_logits),
                    "span_logits": tensor_proof(raw),
                    "threshold_bytes_sha256": hashlib.sha256(
                        (raw.sigmoid() >= THRESHOLD).to(torch.uint8).numpy().tobytes()
                    ).hexdigest(),
                })
            counts.append([count])
            value = raw.unsqueeze(0) if count > 0 else None
            logits.append([value])
            reference = ref_logits[i][0]
            is_first_failure_sample = "first_head_operator_contrast" not in report and any(
                entry.get("stage") == "encoder" and entry.get("case_index") == len(report["cases"]) - 1
                and entry.get("batch_index") == head_index - 1
                and any(position["batch"] == i for position in entry.get("violating_coordinates", []))
                for entry in report["tensor_diffs"]
            )
            if is_first_failure_sample and reference is not None:
                # Fix both inputs to A for the official -> eager wrapper -> ORT contrast.
                original_inputs = (ref_tokens, ref_schemas)
                wrapped_count, wrapped_logits = Head().eval()(*original_inputs)
                ort_count, ort_logits = session("head", Head(), original_inputs,
                                               ["tokens", "schema"], ["count_logits", "span_logits"], {})
                report["first_head_operator_contrast"] = {
                    "case_index": len(report["cases"]) - 1, "batch_index": head_index - 1, "sample_index": i,
                    "official_to_eager_wrapper": tensor_measure(reference, wrapped_logits.unsqueeze(0)),
                    "eager_wrapper_to_ort": tensor_measure(wrapped_logits, ort_logits),
                    "eager_count_to_ort": tensor_measure(wrapped_count, ort_count),
                    "count_argmax": [ref_counts[i][0], int(wrapped_count.argmax().item()), int(ort_count.argmax().item())],
                }
            if reference is not None and value is not None:
                tensor_diff("span_logits", reference, value)
                mask = torch.isfinite(reference) & torch.isfinite(value)
                pa, pb = reference[mask].sigmoid(), value[mask].sigmoid()
                crossing = (pa >= THRESHOLD) != (pb >= THRESHOLD)
                if crossing.any():
                    # Window-local tensor coordinates: count slot, label, word start, width offset.
                    indices = torch.nonzero(mask)[crossing].tolist()
                    report["tensor_diffs"].extend(
                        {"stage": "span_logits", "error": "threshold_crossing", "coordinates": pos,
                         "A": av, "B": bv}
                        for pos, av, bv in zip(indices, pa[crossing].tolist(), pb[crossing].tolist(), strict=True)
                    )
        if counts != ref_counts:
            report["tensor_diffs"].append({"stage": "head", "error": "count_argmax", "A": ref_counts, "B": counts})
        return logits, counts

    docs = witnesses()
    report["fixtures"] = [{"sha256": hashlib.sha256(doc.encode()).hexdigest(),
                           "chars": len(doc), "utf8_bytes": len(doc.encode())}
                          for doc in docs]
    report["windows"] = [
        {"document": window.text_index,
         "char": [window.offset, window.offset + len(window.text)],
         "utf8": [len(doc[:pos].encode()) for pos in (window.offset, window.offset + len(window.text))]}
        for i, doc in enumerate(docs)
        for window in backend._create_text_chunks(i, doc, 128, 32, model.processor.word_splitter)
    ]
    # Both single and mixed padded encoder batches, with a second label order
    # to exercise alias fan-out and the dynamic head label dimension.
    with torch.inference_mode():
        for size, labels in ((1, LABELS), (32, LABELS), (3, list(reversed(LABELS[:-3])))):
            official_batches.clear()
            official_heads.clear()
            current_tensors = []
            enc_index = head_index = 0
            kwargs = dict(labels=labels, threshold=THRESHOLD, chunk_length=128,
                          overlap=32, flat_ner=False, inference_batch_size=size)
            report["stage"] = "reference_A"
            save_report(args.output, report)
            model.encode_tokens = types.MethodType(encode_a, model)
            model._compute_direct_span_logits_batched = types.MethodType(head_a, model)
            a = record_entities(backend.detect_entities_for_texts(model, docs, **kwargs), docs)
            case = {"inference_batch_size": size, "labels": labels,
                    "A": a, "B": None, "differences": None,
                    "preprocessing": [trace for trace, _ in official_batches]}
            report["cases"].append(case)
            report["stage"] = "conversion_B"
            save_report(args.output, report)
            model.encode_tokens = types.MethodType(encode_b, model)
            model._compute_direct_span_logits_batched = types.MethodType(head_b, model)
            b = record_entities(backend.detect_entities_for_texts(model, docs, **kwargs), docs)
            if (enc_index, head_index) != (len(official_batches), len(official_heads)):
                raise RuntimeError("A/B batch coverage mismatch")
            report["expected_head_pairs"] += sum(
                pair is not None for _, inputs in official_heads for pair in inputs
            )
            case.update(B=b, differences=compare_entities(a, b))
            if args.rust_executable is not None:
                case["B_tensors"] = current_tensors
    exercised = (
        set(sessions) == {"encoder", "head"}
        and any(any(case["A"]) for case in report["cases"])
        and any(len(batch["ids"]) > 1 for case in report["cases"] for batch in case["preprocessing"])
    )
    report["exercised_required_graphs_and_batches"] = exercised
    report.update(parity_verdict(report))
    # Compatibility alias; consumers should read the explicitly named gates.
    report["qualified_ab"] = report["qualified_ab_functional"]
    if args.rust_executable is not None and report["qualified_ab_functional"]:
        # Drop the Python ORT sessions before the child opens the same FP32 graphs.
        sessions.clear()
        official_batches.clear()
        official_heads.clear()
        report["stage"] = "rust_BC"
        save_report(args.output, report)
        qualify_bc(args, report, docs, ort)
    report["stage"] = "completed"


def tensor_proof(tensor):
    import numpy as np

    array = np.ascontiguousarray(tensor.numpy(), dtype="<f4")
    return {
        "shape": list(array.shape),
        "sha256_f32le": hashlib.sha256(array.tobytes()).hexdigest(),
        "nonfinite": [int(mask.sum()) for mask in
                      (np.isnan(array), np.isneginf(array), np.isposinf(array))],
    }


def compare_native_path(official, native):
    differences = []
    windows = [
        {"document": w["document"], "char": w["char"], "utf8": w["byte"]}
        for w in native["windows"]
    ]
    if official["windows"] != windows:
        differences.append({"stage": "windows", "B": official["windows"], "C": windows})
    if len(official["cases"]) != len(native["cases"]):
        differences.append({"stage": "case_count"})
        return differences
    for i, (b, c) in enumerate(zip(official["cases"], native["cases"], strict=True)):
        if len(b["preprocessing"]) != len(c["preprocessing"]):
            differences.append({"case": i, "stage": "batch_count"})
        for j, (bt, ct) in enumerate(zip(b["preprocessing"], c["preprocessing"])):
            for field in sorted(set(bt) | set(ct)):
                if bt.get(field) != ct.get(field):
                    differences.append({"case": i, "batch": j, "stage": "preprocessing", "field": field})
        if len(b["B_tensors"]) != len(c["tensors"]):
            differences.append({"case": i, "stage": "tensor_batch_count"})
        for j, (bt, ct) in enumerate(zip(b["B_tensors"], c["tensors"])):
            if bt[0] != ct[0]:
                differences.append({"case": i, "batch": j, "stage": "encoder_tensor", "B": bt[0], "C": ct[0]})
            if len(bt[1]) != len(ct[1]):
                differences.append({"case": i, "batch": j, "stage": "head_count"})
            for k, (bh, ch) in enumerate(zip(bt[1], ct[1])):
                for field in sorted(set(bh) | set(ch)):
                    if bh.get(field) != ch.get(field):
                        differences.append({"case": i, "batch": j, "row": k, "stage": "head",
                                            "field": field, "B": bh.get(field), "C": ch.get(field)})
        if len(b["B"]) != len(c["entities"]):
            differences.append({"case": i, "stage": "document_count"})
            continue
        differences.extend({"case": i, "stage": "entity", "detail": detail}
                           for detail in compare_entities(b["B"], c["entities"]))
        for j, (docs_b, docs_c) in enumerate(zip(b["B"], c["entities"], strict=True)):
            if [r["utf8"] for r in docs_b] != [r["utf8"] for r in docs_c]:
                differences.append({"case": i, "doc": j, "stage": "entity_utf8"})
    return differences


def qualify_bc(args, report, docs, ort):
    # Both processes must link the exact same wheel's CPU library.
    shared_libs = sorted((Path(ort.__file__).parent / "capi").glob("libonnxruntime.so.1.24.3"))
    if len(shared_libs) != 1 or ort.__version__ != "1.24.3":
        raise RuntimeError("pinned Linux ONNX Runtime 1.24.3 shared library required")
    request_path = args.output / "rust-input.json"
    native_path = args.output / "rust-output.json"
    request_path.write_text(json.dumps({
        "docs": docs,
        "cases": [{k: case[k] for k in ("inference_batch_size", "labels")} for case in report["cases"]],
    }, ensure_ascii=False), encoding="utf-8")
    command = [str(args.rust_executable.resolve()), str(args.snapshot / "tokenizer.json"),
               str(request_path), str(native_path), str(args.output), str(shared_libs[0])]
    subprocess.run(command, check=True, timeout=600)
    native = json.loads(native_path.read_text(encoding="utf-8"))
    differences = compare_native_path(report, native)
    report["B_C"] = {
        "qualified": not differences, "differences": differences,
        "ort_shared_library_sha256": sha(shared_libs[0]),
        "rust_executable_sha256": sha(args.rust_executable),
        "windows": len(native["windows"]),
        "cases": [{"batches": len(case["tensors"]),
                   "head_rows": sum(len(hed) for _, hed in case["tensors"]),
                   "entities": sum(map(len, case["entities"]))}
                  for case in native["cases"]],
        "C_output_sha256": sha(native_path),
    }


def checked_consumer_positions(torch, processor, batch):
    """Prove the official first-subtoken/schema footprint for these exact inputs."""
    if processor.token_pooling != "first":
        raise RuntimeError("unverified encoder consumer: expected first-subtoken pooling")
    rows, width = batch.input_ids.shape
    if not 0 < rows * width < 2**24:
        raise RuntimeError("cannot prove unique FP32 position tags")
    tagged = torch.arange(rows * width, dtype=torch.float32, device=batch.input_ids.device)
    words, schemas = processor.extract_embeddings_from_batch(
        tagged.reshape(rows, width, 1), batch.input_ids, batch,
    )
    if len(words) != rows or len(schemas) != rows:
        raise RuntimeError("official processor returned unexpected batch size")
    word_positions, schema_positions = [], []
    for i, (words_i, schemas_i) in enumerate(zip(words, schemas, strict=True)):
        start = i * width
        expected_words = batch.text_word_indices[i][batch.text_word_mask[i]].tolist()
        expected_groups = batch.schema_special_indices[i]
        # Check the ordered results, not just sets, including row-local shape.
        actual_words = words_i.flatten().tolist()
        actual_groups = [[token.item() for token in group] for group in schemas_i]
        if (words_i.shape != (len(expected_words), 1)
                or actual_words != [start + pos for pos in expected_words]
                or actual_groups != [[start + pos for pos in group] for group in expected_groups]):
            raise RuntimeError("official processor consumption map does not match the trace")
        word_positions.append(set(expected_words))
        schema_positions.append({pos for group in expected_groups for pos in group})
    return word_positions, schema_positions


def classify_encoder_violations(coordinates, word_positions, schema_positions):
    positions = [
        {"batch": i, "token": j, "feature": k,
         "word_gather": j in word_positions[i], "schema_gather": j in schema_positions[i]}
        for i, j, k in coordinates
    ]
    return {"violating_coordinates": positions, "violating_count": len(positions),
            "consumption_verified": True,
            "consumed_violating_count": sum(row["word_gather"] or row["schema_gather"] for row in positions)}


def parity_verdict(report):
    """Keep the original complete-tensor result; fail closed on missing proof."""
    differences = report["tensor_diffs"]
    exercised = report["exercised_required_graphs_and_batches"]
    candidates_ok = all(case["differences"] == [] for case in report["cases"])
    blockers = []
    if not exercised:
        blockers.append("missing_required_graph_or_batch")
    if not candidates_ok:
        blockers.append("candidate_differences")
    expected_batches = sum(len(case["preprocessing"]) for case in report["cases"])
    if not expected_batches or report.get("verified_consumption_batches") != expected_batches:
        blockers.append("unverified_encoder_consumption")
    expected_pairs = report.get("expected_head_pairs", 0)
    for name in ("word_embeddings", "schema_embeddings"):
        check = report.get("head_input_checks", {}).get(name, {})
        if not expected_pairs or check.get("tensors") != expected_pairs or check.get("outside_tolerance") != 0:
            blockers.append(name)
    for entry in differences:
        raw_only = (
            entry["stage"] == "encoder" and entry["error"] == "numeric"
            and entry.get("consumption_verified") is True
            and entry.get("violating_count", 0) > 0
            and entry.get("violating_count") == len(entry.get("violating_coordinates", ()))
            and entry.get("consumed_violating_count") == 0
            and all(row.get("word_gather") is False and row.get("schema_gather") is False
                    for row in entry.get("violating_coordinates", ()))
        )
        if not raw_only:
            blockers.append(entry["stage"] + ":" + entry["error"])
    return {
        "raw_encoder_within_tolerance": not any(d["stage"] == "encoder" for d in differences),
        "qualified_ab_full_tensors": exercised and candidates_ok and not differences,
        "qualified_ab_functional": not blockers,
        "functional_blockers": blockers,
    }


def encoder_error_profile(torch, reference, converted, attention_mask):
    """Describe exceeded tolerances without changing the strict A/B decision."""
    if reference.shape != converted.shape or reference.ndim != 3:
        raise ValueError("encoder diagnostic expects matching [batch, token, hidden] tensors")
    if attention_mask.shape != reference.shape[:2]:
        raise ValueError("attention mask must match encoder token dimensions")
    valid = attention_mask.to(torch.bool).unsqueeze(-1).expand_as(reference)
    finite = torch.isfinite(reference) & torch.isfinite(converted)
    abs_error = (reference - converted).abs()
    # torch.allclose uses its second (converted) argument for the relative term.
    bound = LOGIT_ATOL + LOGIT_RTOL * converted.abs()
    exceeds = finite & (abs_error > bound)
    result = {}
    for key, group in (("visible", valid), ("padding", ~valid)):
        scope = group & finite
        group_abs = abs_error.masked_fill(~scope, -1)
        numeric = int(scope.sum().item())
        stats = {"finite_values": numeric, "out_of_tolerance": int((exceeds & scope).sum().item())}
        if numeric:
            largest = tuple(x.item() for x in torch.unravel_index(group_abs.argmax(), reference.shape))
            stats.update(
                max_abs=float(group_abs[largest].item()), max_abs_at=largest,
                reference_at_max=float(reference[largest].item()),
                converted_at_max=float(converted[largest].item()),
                max_tolerance_ratio=float((abs_error / bound).masked_fill(~scope, -1).max().item()),
            )
        result[key] = stats
    return result


def save_report(output, report):
    staging = output / "ab-report.json.tmp"
    staging.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    staging.replace(output / "ab-report.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nemo-src", type=Path, required=True)
    parser.add_argument("--snapshot", type=Path, required=True)
    parser.add_argument("--assets", type=Path, default=Path(__file__).with_name("assets.json"))
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--rust-executable", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    report = {"qualified_ab": False, "stage": "provisioning"}
    try:
        run(args, report)
    except Exception as error:
        report["failure"] = {"type": type(error).__name__, "detail": str(error)}
        raise
    finally:
        save_report(args.output, report)
    print(json.dumps({key: report[key] for key in
                      ("qualified_ab_full_tensors", "raw_encoder_within_tolerance",
                       "qualified_ab_functional", "functional_blockers")}, indent=2))
    if args.rust_executable is not None:
        print(json.dumps(report.get("B_C"), indent=2))
    return 0 if (report["qualified_ab_functional"] and
                 (args.rust_executable is None or report.get("B_C", {}).get("qualified"))) else 1


if __name__ == "__main__":
    sys.exit(main())
