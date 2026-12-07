import hashlib
import json
import unittest

from compare_engines import compare, observe, overlaps


class ComparisonTests(unittest.TestCase):
    def setUp(self):
        self.case = dict(id="sym-1", corpus="synthetic", split="full", text="Éva A.",
                         entities=[dict(start=0, end=4, category="person")])
        self.corpus = json.dumps(dict(version=1, cases=[self.case])).encode()
        digest = hashlib.sha256(self.corpus).hexdigest()
        totals = dict(gold=1, predicted=1, exact=1, overlap=1, residual=0, exported_gold=1)
        self.pc = dict(version=1, profile="full", corpus_sha256=digest, rows=[
            dict(id="sym-1", corpus="synthetic", by_category={"person": totals}, status="exported")
        ])
        self.prediction = dict(id="sym-1", entities=self.case["entities"].copy(),
                               export=dict(emitted=True, masked=[dict(start=0, end=4)]))
        self.presidio = dict(version=1, corpus_sha256=digest, cases=[self.prediction],
                             configuration=dict(supported_m7_categories=["person"]))

    def test_equal_counts_and_same_bytes(self):
        report = compare(self.corpus, self.pc, self.presidio)["corpora"]["synthetic"]
        self.assertEqual(report["f1_delta_pc_minus_presidio"]["exact"], 0)
        self.assertEqual(report["presidio"]["statuses"]["exports_without_uncovered_mention"], 1)
        with self.assertRaises(ValueError):
            compare(self.corpus + b"\n", self.pc, self.presidio)

    def test_unverified_exports_are_not_counted_as_clean(self):
        self.prediction["export"]["masked"] = None
        row, exported = observe(self.case, self.prediction)
        self.assertFalse(exported)
        self.assertEqual(row["person"]["exported_gold"], 0)

    def test_predicting_identity_card_is_scored_without_changing_the_gold(self):
        self.pc["rows"][0]["by_category"]["identity_card"] = dict(
            gold=0, predicted=1, exact=0, overlap=0, residual=0, exported_gold=0)
        report = compare(self.corpus, self.pc, self.presidio)["corpora"]["synthetic"]
        category = report["pseudocraft"]["categories"]["identity_card"]
        self.assertEqual(category["exact"]["fp"], 1)
        self.assertEqual(report["pseudocraft"]["statuses"]["exports_without_uncovered_mention"], 1)

    def test_partial_one_to_one(self):
        self.assertEqual(overlaps([(0, 3), (4, 8)], [(0, 8)]), 1)
        self.assertEqual(overlaps([(2, 6), (0, 2)], [(1, 4), (4, 6)]), 2)


if __name__ == "__main__":
    unittest.main()
