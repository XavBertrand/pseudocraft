import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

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

    def test_strict_native_proof_rejects_nonmatching_pr_tree(self):
        candidate = "a" * 40
        base = "b" * 40
        merge = "c" * 40
        required = [
            "Qualify the actual Windows Tauri UI and native WebView2 (synthetic only)",
            "Qualify all pinned model downloads on a clean Windows cache and both Qwen features offline",
            "Require native Windows WebView2 qualification",
            "Require independent Windows model cache scenarios",
        ]
        run = {"path": ".github/workflows/windows-experimental.yml", "status": "completed",
               "conclusion": "success", "head_sha": candidate, "run_attempt": 1,
               "event": "pull_request", "pull_requests": [{"number": 40,
               "head": {"sha": candidate}, "base": {"sha": base}}]}
        jobs = {"jobs": [{"name": "windows-experimental", "conclusion": "success", "html_url": "job",
                 "steps": [{"name": n, "conclusion": "success"} for n in required]}]}
        def fake_git(*args):
            if args[:2] == ("rev-parse", "FETCH_HEAD"):
                return merge
            if args[0] == "rev-list":
                return f"{merge} {base} {candidate}"
            if args[0] == "rev-parse":
                return args[1][0] * 40
            return ""
        with patch.object(abc, "api", side_effect=[run, jobs]), patch.object(abc, "git", side_effect=fake_git):
            with self.assertRaisesRegex(ValueError, "test tree"):
                abc.verify_native(candidate, "1")
