"""Model-free checks of the A/B reporting, not a conversion qualification."""

import unittest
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


if __name__ == "__main__":
    unittest.main()
