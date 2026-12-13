"""Portable checks of the dense WebView2 test-only overlay; no model executed."""
from __future__ import annotations

import ast
from pathlib import Path
import subprocess
import sys
import tempfile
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
            source = (overlay.ROOT / name).read_bytes().replace(b"\r\n", b"\n")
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
        path = root / source_path
        path.parent.mkdir(parents=True)
        path.write_bytes((overlay.ROOT / source_path).read_bytes() + b"\n")
        with self.assertRaisesRegex(ValueError, "v1 probe changed"):
            overlay.stage(root, self.corpus, destination)
        self.assertFalse(destination.exists())
