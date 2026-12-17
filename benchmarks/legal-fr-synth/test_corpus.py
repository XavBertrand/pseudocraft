"""Standard-library contract tests; no detector or model required."""
from pathlib import Path
import tempfile
import unittest

from corpus import parse, validate


def sample(text, **overrides):
    return {"id": "REG-91", "family": "reg-unit", "kind": "test", "tags": [],
            "text": text, **overrides}


class CorpusContracts(unittest.TestCase):
    def test_offsets_are_bytes_and_text_is_not_normalized(self):
        data, oracle = parse(sample("À l'audience : [[P:p|Éva ‑ Sorel]].\n[[B:_|25°]]"), "reg")
        self.assertEqual(data, "À l'audience : Éva ‑ Sorel.\n25°\n".encode())
        a, b = oracle["spans"]
        self.assertEqual(a["start"], len("À l'audience : ".encode()))
        self.assertEqual(data[a["start"]:a["end"]].decode(), "Éva ‑ Sorel")
        self.assertEqual(b["status"], "preserve")

    def test_homonyms_are_distinct_and_ambiguity_can_be_sensitive(self):
        _, truth = parse(sample("[[P:a|André Rive]] [[P:b|ANDRÉ RIVE]] [[A:a,b|Rive]]"), "reg")
        self.assertEqual(truth["homonyms"], {"andré rive": ["a", "b"]})
        self.assertEqual(truth["spans"][-1]["possible_identities"], ["a", "b"])
        self.assertTrue(truth["spans"][-1]["critical"])
        self.assertNotIn("identity", truth["spans"][-1])

    def test_forbid_invalid_refs_and_delimiters(self):
        for text in ["[[P:a|Anne]] [[A:a,b|Anne]]", "[[P:a|X]] [[O:a|SAS X]]",
                     "[[P:a|X]] [[B:_|incomplet", "[[N:ref|son]] [[P:a|Jean]]",
                     "[[P:a|Y]] [[A:a,a|Y]]", "[[P:a|Y ]]"]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                parse(sample(text), "reg")

    def test_reject_cross_split_source_and_non_nfc(self):
        with self.assertRaises(ValueError):
            parse(sample("[[P:a|Éva]]", family="val-unit"), "reg")
        with self.assertRaises(ValueError):
            parse(sample("[[P:a|E\u0301va]]"), "reg")

    def test_check_reports_changed_and_unexpected_files(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            (folder/"corpus.txt").write_bytes(b"same")
            validate(folder, {"corpus.txt": b"same"})
            with self.assertRaisesRegex(ValueError, "content"):
                validate(folder, {"corpus.txt": b"other"})
            (folder/"unexpected.txt").write_text("extra", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "unexpected"):
                validate(folder, {"corpus.txt": b"same"})


if __name__ == "__main__":
    unittest.main()
