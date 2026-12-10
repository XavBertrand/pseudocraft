"""Model-free checks of the A/B reporting, not a conversion qualification."""

import unittest
import importlib.util
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace

import gliner2_ab as ab


class ReportingTests(unittest.TestCase):
    def row(self, offset, score=0.312, label="person"):
        return {"label": label, "char": [offset, offset + 1], "score": score}

    def test_utf8_offsets_and_crossing_marker(self):
        actual = ab.record_entities([[SimpleNamespace(label="person", span=(1, 2), score=0.300002)]], ["🧪é"])
        self.assertEqual(actual[0][0]["utf8"], [4, 6])
        self.assertTrue(actual[0][0]["near_threshold"])

    def test_identical(self):
        self.assertEqual(ab.compare_entities([[self.row(0)]], [[self.row(0)]]), [])

    def test_offset_divergence(self):
        changes = ab.compare_entities([[self.row(0)]], [[self.row(1)]])
        self.assertEqual([x["kind"] for x in changes], ["A_only", "B_only"])

    def test_order_and_score_drift(self):
        changes = ab.compare_entities([[self.row(0), self.row(1)]], [[self.row(1), self.row(0, score=0.301)]])
        self.assertEqual({x["kind"] for x in changes}, {"order", "score"})

    def test_asset_pin_checks_every_file_and_inventory(self):
        with TemporaryDirectory() as tmp:
            snapshot = Path(tmp)
            (snapshot / "weights").write_bytes(b"weights")
            (snapshot / "tokenizer").write_bytes(b"tokens")
            pins = {f.name: [f.stat().st_size, ab.sha(f)] for f in snapshot.iterdir()}
            self.assertEqual(set(ab.verify_snapshot(snapshot, pins)), {"weights", "tokenizer"})
            (snapshot / "tokenizer").write_bytes(b"Tokens")
            with self.assertRaisesRegex(RuntimeError, "SHA-256 mismatch: tokenizer"):
                ab.verify_snapshot(snapshot, pins)
            (snapshot / "untrusted").write_text("extra", encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "inventory mismatch"):
                ab.verify_snapshot(snapshot, pins)

    def test_no_hidden_private_data_or_routable_test_email(self):
        docs = ab.witnesses()
        self.assertTrue(any("@exemple.example" in row for row in docs))
        self.assertGreater(len(docs[-1].split()), 320)


class FunctionalGateTests(unittest.TestCase):
    def report(self, entry):
        return {
            "tensor_diffs": [entry], "exercised_required_graphs_and_batches": True,
            "verified_consumption_batches": 1, "expected_head_pairs": 1,
            "head_input_checks": {name: {"tensors": 1, "outside_tolerance": 0}
                                  for name in ("word_embeddings", "schema_embeddings")},
            "cases": [{"differences": [], "preprocessing": [object()]}],
        }

    def test_consumed_error_is_blocking_but_unused_error_remains_visible(self):
        for token, functional in ((2, True), (3, False), (4, False)):
            with self.subTest(token=token):
                entry = {"stage": "encoder", "error": "numeric",
                         **ab.classify_encoder_violations([(0, token, 1)], [{3}], [{4}])}
                result = ab.parity_verdict(self.report(entry))
                self.assertEqual(result["qualified_ab_functional"], functional)
                self.assertFalse(result["qualified_ab_full_tensors"])
                self.assertFalse(result["raw_encoder_within_tolerance"])

    def test_missing_consumption_proof_and_nonfinite_mask_are_blocking(self):
        entry = {"stage": "encoder", "error": "numeric",
                 **ab.classify_encoder_violations([(0, 2, 1)], [{3}], [{4}])}
        report = self.report(entry)
        report["verified_consumption_batches"] = 0
        self.assertFalse(ab.parity_verdict(report)["qualified_ab_functional"])
        report = self.report({**entry, "error": "nonfinite_mask"})
        self.assertFalse(ab.parity_verdict(report)["qualified_ab_functional"])
        report = self.report({**entry, "violating_coordinates": []})
        self.assertFalse(ab.parity_verdict(report)["qualified_ab_functional"])
        report = self.report(entry)
        report["head_input_checks"]["schema_embeddings"]["outside_tolerance"] = 1
        self.assertFalse(ab.parity_verdict(report)["qualified_ab_functional"])


@unittest.skipUnless(
    all(importlib.util.find_spec(p) for p in ("torch", "onnx", "onnxruntime")),
    "conversion-only probe requires Torch, ONNX and ONNX Runtime",
)
class UnfoldLoweringTests(unittest.TestCase):
    def test_encoder_diagnostic_keeps_visible_and_padding_separate(self):
        import torch

        reference = torch.tensor([[[0.0, 0.0], [1.0, 1.0]]])
        converted = torch.tensor([[[0.0, 0.00015], [1.0001, 1.001]]])
        mask = torch.tensor([[1, 0]])
        result = ab.encoder_error_profile(torch, reference, converted, mask)
        self.assertEqual(result["visible"]["out_of_tolerance"], 1)
        self.assertEqual(result["visible"]["max_abs_at"], (0, 0, 1))
        self.assertEqual(result["padding"]["out_of_tolerance"], 1)
        self.assertEqual(result["padding"]["max_abs_at"], (0, 1, 1))

    def test_dynamic_pad_and_unfold_matches_torch_exactly(self):
        import numpy as np
        import onnx
        import onnxruntime as ort
        import torch

        class Probe(torch.nn.Module):
            def forward(self, x):
                padded = torch.nn.functional.pad(x, (0, 0, 0, 7))
                return padded.unfold(1, 8, 1).permute(0, 1, 3, 2)

        model = Probe().eval()
        with TemporaryDirectory() as tmp:
            out = str(Path(tmp) / "probe.onnx")
            with ab.export_span_unfold(torch):
                torch.onnx.export(
                    model, (torch.ones(1, 3, 4),), out,
                    opset_version=17, dynamo=False,
                    input_names=["input"], output_names=["output"],
                    dynamic_axes={"input": {0: "B", 1: "W"}, "output": {0: "B", 1: "W"}},
                )
            onnx.checker.check_model(out)
            session = ort.InferenceSession(out, providers=["CPUExecutionProvider"])
            for batch, words in ((1, 1), (2, 5), (1, 128)):
                with self.subTest(batch=batch, words=words):
                    x = torch.arange(batch * words * 4, dtype=torch.float32).reshape(batch, words, 4)
                    (actual,) = session.run(None, {"input": x.numpy()})
                    expected = model(x).numpy()
                    np.testing.assert_array_equal(actual, expected)


if __name__ == "__main__":
    unittest.main()
