import tempfile
from pathlib import Path
import unittest

import run_m8_abc as abc


class BenchTests(unittest.TestCase):
    def test_selected_partition_verifies_frozen_inputs_without_opening_other_sources(self):
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            (root / "sources").mkdir()
            for f in ("manifest.json", "corpus.py", "sources/dev.json"):
                (root / f).write_bytes((abc.legal.ROOT / f).read_bytes())
            self.assertTrue(all(c["id"].startswith("DEV-") for c in abc.prepare("development", root)["cases"]))
            with self.assertRaisesRegex(ValueError, "explicit"):
                abc.prepare("qualification", root)
            (root / "sources/dev.json").write_text("[]")
            with self.assertRaisesRegex(ValueError, "wrong selected partition"):
                abc.prepare("development", root)

    def test_blocking_is_not_a_gain(self):
        def rows(residual):
            return [{"id": "T-1", "occurrences": [{"span": {"start": 0, "end": 2},
                    "category": "person", "critical": True, "residual": residual}]}]
        self.assertEqual(abc.transitions(rows(True), rows(None))["critical"], {"residual -> not_exported": 1})
