"""Corpus-level integrity checks; no motor, model or private inputs used."""
import json
import re
from collections import Counter
import unittest

from corpus import ROOT, artifacts, base


class DenseCorpusTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.generated = artifacts()
        cls.rows = json.loads(cls.generated["manifest.json"])["documents"]

    def test_exact_published_manifest_and_v1_short_cases(self):
        self.assertEqual(self.generated["manifest.json"], (ROOT / "manifest.json").read_bytes())
        v1 = base.artifacts()
        for row in self.rows[3:]:
            self.assertEqual(row["reused_from"], "v1")
            for key in ("txt", "annotation", "pdf"):
                name = row[key]
                self.assertEqual(self.generated[name], v1[name])

    def test_genuine_sizes_and_rare_owners(self):
        self.assertEqual([r["pages"] for r in self.rows], [24, 22, 22, 3, 3, 3])
        self.assertTrue(all(20_000 <= r["max_same_identity_distance_bytes"] for r in self.rows[:3]))
        for row in self.rows[:3]:
            gold = json.loads(self.generated[row["annotation"]])
            totals = Counter(span.get("identity") for span in gold["spans"])
            people = [totals[i] for i, d in gold["identities"].items() if d["category"] == "person"]
            self.assertGreaterEqual(sum(1 <= n <= 2 for n in people), 2)
            self.assertGreaterEqual(sum(5 <= n <= 15 for n in people), 7)
            txt = self.generated[row["txt"]]
            self.assertTrue(gold["complete_sensitivity"])
            self.assertEqual(base.digest(txt), gold["text_sha256"])
            self.assertNotIn(b"\r", txt)
            self.assertNotIn(b"\x0c", txt)
            self.assertFalse(txt.startswith(b"\xef\xbb\xbf"))
            pdf = self.generated[row["pdf"]]
            self.assertEqual(len(re.findall(rb"/Type /Page\b", pdf)), row["pages"])

    def test_byte_geometry_homonyms_and_explicit_ambiguity(self):
        for row in self.rows[:3]:
            txt = self.generated[row["txt"]]
            gold = json.loads(self.generated[row["annotation"]])
            self.assertGreaterEqual(len(gold["homonyms"]), 1)
            candidates = [s for s in gold["spans"] if "possible_identities" in s]
            self.assertEqual(len(candidates), 1)
            self.assertEqual(candidates[0]["status"], "sensitive")
            self.assertNotIn("identity", candidates[0])
            self.assertNotIn("form", candidates[0])
            self.assertTrue(all(i in gold["identities"] for i in candidates[0]["possible_identities"]))
            for span in gold["spans"]:
                self.assertEqual(txt[span["start"]:span["end"]].decode(), span["surface"])

    def test_no_exactly_duplicated_long_prose_padding(self):
        for row in self.rows[:3]:
            text = self.generated[row["txt"]].decode()
            paragraphs = [p for p in text.split("\n\n") if len(p.split()) >= 20]
            self.assertEqual(len(paragraphs), len(set(paragraphs)))


if __name__ == "__main__":
    unittest.main()
