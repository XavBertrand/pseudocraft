import unittest

from residual_impact import analyze, evaluate


def rows_for(profile):
    rows = []
    for names, n in profile:
        for i in range(n):
            rows.append(dict(id=f"case-{len(rows)}", status="exported", corpus="fr-pii-bench",
                             by_category={k: dict(gold=1, exact=0, overlap=0, residual=1, exported_gold=1)
                                          for k in names}))
    return rows


class ResidualImpact(unittest.TestCase):
    def test_partial_does_not_recover_a_document_until_all_categories_clear(self):
        rows = rows_for([((), 1), (("date", "nir", "siren"), 2), (("nir",), 1),
                         (("date", "address"), 1), (("address",), 1)])
        rows.append(dict(id="blocked", status="review_required", by_category={}))
        r = analyze(rows, "fr-pii-bench")
        self.assertEqual(r["initial"]["no_projected_residual"], 1)
        self.assertEqual(r["exports"], 6)
        self.assertEqual(r["attempted"], 7)
        self.assertEqual(r["matrix"]["nir"]["date"], 2)
        self.assertEqual(r["matrix"]["nir"]["nir"], 3)
        self.assertEqual(r["cumulative"][1]["no_projected_residual"], 2)
        self.assertEqual(r["cumulative"][2]["no_projected_residual"], 2)
        self.assertEqual(r["cumulative"][3]["no_projected_residual"], 4)
        self.assertEqual(len(r["minimal_max_clean"][0]["axes"]), 4)
        self.assertEqual(r["minimal_max_noncritical"][0]["axes"], ["nir", "birth_date"])

    def test_date_generic_is_not_simulated_as_date_of_birth(self):
        r = analyze(rows_for([(("date", "address"), 1)]), "openpii-fr")
        self.assertEqual(r["initial"]["no_observed_critical"], 1)
        self.assertNotIn("birth_date", r["cumulative"][-1]["axes"])
        self.assertEqual(r["cumulative"][-1]["no_projected_residual"], 0)

    def test_predicted_only_identity_card_does_not_invent_a_gold_residual(self):
        rows = [dict(id="new-category", status="exported", by_category={
            "identity_card": dict(gold=0, exact=0, overlap=0, residual=0, exported_gold=0)
        })]
        r = analyze(rows, "openpii-fr")
        self.assertEqual(r["initial"]["no_projected_residual"], 1)
        self.assertEqual(r["initial"]["no_observed_critical"], 1)

    def test_metadata_must_match_corpus(self):
        with self.assertRaises(ValueError):
            evaluate({"report": dict(version=1, corpus_sha256="one", rows=[])},
                     dict(version=1, materialized_sha256="two"))
