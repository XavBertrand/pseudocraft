"""Public canaries for the independent-corpus gate. Never load holdout texts."""
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from analyze import Invalid
from compare_oracle import materialize
from qualify_holdout import hard_pairs, load_corpus


class HoldoutGateTests(unittest.TestCase):
    def test_hash_gate_rejects_modified_fixture(self):
        names = ["independent-cases.json", "per-case-metadata.json"]
        with TemporaryDirectory() as root:
            folder = Path(root)
            values = [b'{"01-test":"{1:Synthetic}"}', b'{"01-test":{}}']
            for name, value in zip(names, values, strict=True):
                (folder / name).write_bytes(value)
            lock = {"sha256": {name: sha256(value).hexdigest()
                               for name, value in zip(names, values, strict=True)},
                    "counts": {"cases": 1}}
            cases, _ = load_corpus(folder, lock)
            self.assertEqual(len(cases), 1)
            (folder / names[0]).write_bytes(values[0] + b"\n")
            with self.assertRaises(Invalid):
                load_corpus(folder, lock)

    def test_hard_negative_pairs_require_distinct_known_owners(self):
        body, gold, _ = materialize("⚖ {1:Ala Verne}, {1:Verne}, {2:Ala Verne}, {?:Verne}")
        self.assertEqual(len(hard_pairs(gold, body, [[1, 3], [2, 3]])), 2)
        for pairs in ([[1, 2]], [[1, 4]], [[3, 1]], [[1, 3], [1, 3]], [[0, 3]]):
            with self.assertRaises(Invalid):
                hard_pairs(gold, body, pairs)


if __name__ == "__main__":
    unittest.main()
