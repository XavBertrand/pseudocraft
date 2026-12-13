"""Corpus contracts; no runtime, model, network or private input."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from corpus import CASES, ROOT, artifacts


class CorpusTest(unittest.TestCase):
    def test_artifacts_match_frozen_manifest(self):
        generated = artifacts()
        self.assertEqual(generated["manifest.json"], (ROOT / "manifest.json").read_bytes())
        self.assertEqual(len([p for p in generated if p.endswith(".txt")]), 6)
        manifest = json.loads(generated["manifest.json"])
        self.assertEqual([d["pages"] for d in manifest["documents"][:3]], [24, 22, 22])
        self.assertTrue(all(d["max_same_identity_distance_bytes"] > 20_000
                            for d in manifest["documents"][:3]))
        self.assertTrue(all(d["counts"]["sensitive"] >= 40 for d in manifest["documents"][:3]))

    def test_identifying_surfaces_exclude_honorifics_and_cover_homonyms(self):
        data = artifacts()
        gold = json.loads(data["ACC-01.json"])
        self.assertEqual(len(gold["homonyms"]["camille darme-viguet"]), 2)
        unknown = [m for m in gold["spans"] if "possible_identities" in m]
        self.assertEqual(len(unknown), 1)
        self.assertEqual(unknown[0]["status"], "sensitive")
        for doc, *_ in CASES:
            item = json.loads(data[doc + ".json"])
            txt = data[doc + ".txt"]
            self.assertTrue(item["complete_sensitivity"])
            self.assertNotIn(b"\r", txt)
            self.assertNotIn(b"\x0c", txt)
            for span in item["spans"]:
                self.assertEqual(txt[span["start"]:span["end"]].decode(), span["surface"])
                if span["category"] == "person":
                    self.assertFalse(span["surface"].startswith(("Mme ", "Me ", "M. ")))
            for old, new in zip(item["pages"], item["pages"][1:]):
                self.assertEqual(txt[old["end"]:new["start"]], b"\n")

    def test_check_refuses_one_byte_of_content_drift(self):
        with tempfile.TemporaryDirectory() as working:
            folder = Path(working) / "compiled"
            command = [sys.executable, str(ROOT / "corpus.py")]
            suffix = ["--out", str(folder)]
            self.assertEqual(subprocess.run(command + ["build"] + suffix, capture_output=True).returncode, 0)
            target = folder / "ACC-01.txt"
            target.write_bytes(b"X" + target.read_bytes()[1:])
            altered = subprocess.run(command + ["check"] + suffix, capture_output=True)
            self.assertNotEqual(altered.returncode, 0)
            self.assertIn(b"Artifact changed: ACC-01.txt", altered.stderr)


if __name__ == "__main__":
    unittest.main()
