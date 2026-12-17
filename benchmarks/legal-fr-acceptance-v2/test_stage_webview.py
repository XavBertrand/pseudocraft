"""Portable checks of the dense WebView2 test-only overlay; no model executed."""
from __future__ import annotations

import ast
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest

import stage_webview as overlay


class StageWebviewTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.temp = Path(temporary.name)
        self.corpus = self.temp / "corpus"
        subprocess.run(
            [sys.executable, "-B", str(Path(__file__).with_name("corpus.py")), "build",
             "--out", str(self.corpus)], check=True, stdout=subprocess.DEVNULL,
        )

    def test_stage_exact_frozen_fixture_and_untouched_base(self):
        destination = self.temp / "staging"
        overlay.stage(overlay.ROOT, self.corpus, destination)
        for name, digest in overlay.SOURCES.items():
            source = overlay.source_path(overlay.ROOT, name).read_bytes().replace(b"\r\n", b"\n")
            self.assertEqual(overlay.sha(source), digest, name)
            staged = (destination / name).read_bytes()
            if name in overlay.REPLACEMENTS:
                self.assertNotEqual(source, staged, name)
                self.assertNotIn(b"ACC-01", staged, name)
                self.assertNotIn(overlay.OLD_TEXT.encode(), staged, name)
            else:
                self.assertEqual(source, staged, name)
            if name.endswith(".py"):
                ast.parse(staged, filename=name)
        self.assertEqual(overlay.sha((destination / "fixture/ACC-02.txt").read_bytes()),
                         overlay.TEXT_PIN)
        self.assertEqual(overlay.sha((destination / "fixture/ACC-02.json").read_bytes()),
                         overlay.GOLD_PIN)

    def test_refuse_tampered_fixture_before_creating_staging(self):
        destination = self.temp / "staging"
        with (self.corpus / "ACC-02.json").open("ab") as stream:
            stream.write(b"\n")
        with self.assertRaisesRegex(ValueError, "do not match frozen"):
            overlay.stage(overlay.ROOT, self.corpus, destination)
        self.assertFalse(destination.exists())

    def test_refuse_tampered_v1_probe_before_creating_staging(self):
        destination = self.temp / "staging"
        root = self.temp / "fake"
        source_path = next(iter(overlay.SOURCES))
        path = overlay.source_path(root, source_path)
        path.parent.mkdir(parents=True)
        path.write_bytes(overlay.source_path(overlay.ROOT, source_path).read_bytes() + b"\n")
        with self.assertRaisesRegex(ValueError, "v1 probe changed"):
            overlay.stage(root, self.corpus, destination)
        self.assertFalse(destination.exists())


    def test_typed_ui_evidence_distinguishes_refusal_and_unavailable_counts(self):
        destination = self.temp / "staging"
        overlay.stage(overlay.ROOT, self.corpus, destination)
        path = destination / "scripts/windows-legal-acceptance/run.py"
        spec = importlib.util.spec_from_file_location("staged_legal_ui", path)
        probe = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(probe)

        refused = SimpleNamespace(script=lambda _: {"preparationRefused": True})
        with self.assertRaisesRegex(probe.ProductFailure, "replacement_preparation_refused"):
            probe.decision_state(refused)
        unavailable = SimpleNamespace(script=lambda _: None)
        with self.assertRaises(RuntimeError) as error:
            probe.decision_state(unavailable)
        self.assertNotIsInstance(error.exception, probe.ProductFailure)
        unrelated_alert = SimpleNamespace(script=lambda _: {
            "active": 0, "remaining": 1, "error": True, "preparationRefused": False})
        with self.assertRaises(RuntimeError) as error:
            probe.decision_state(unrelated_alert)
        self.assertNotIsInstance(error.exception, probe.ProductFailure)

        args = SimpleNamespace(evidence=self.temp / "cache.json")
        probe.terminal(args, "product_failure", "replacement_preparation_refused")
        report = json.loads((self.temp / overlay.REPORT).read_bytes())
        self.assertEqual(report["verdict"], "product_failure")
        self.assertFalse(report["passed"])
        self.assertEqual(report["schema"], 1)
        self.assertEqual(report["failure_reason"], "replacement_preparation_refused")
        probe.terminal(args, "infrastructure_failure", "unclassified_probe_failure")
        report = json.loads((self.temp / overlay.REPORT).read_bytes())
        self.assertEqual(report["verdict"], "infrastructure_failure")
        self.assertFalse(report["passed"])
