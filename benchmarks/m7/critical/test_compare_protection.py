from unittest import TestCase

from compare_protection import classify, measures, tracked_cohort


def entity(gold, residue, visible=None, predicted=0, overlap=0):
    return {"gold": gold, "residual": residue, "literal_visible": residue if visible is None else visible,
            "predicted": predicted, "exact": overlap, "overlap": overlap}


def row(status="exported", corpus="synthetic", retention=0, **categories):
    return {"status": status, "corpus": corpus, "retention_errors": retention,
            "retained_checks": 1, "by_category": categories,
            "exact_restore": status == "exported", "dictionary_integrity": status == "exported"}


class CompareProtectionTests(TestCase):
    def test_new_leak_does_not_get_offset_by_larger_improvement(self):
        a = row(nir=entity(4, 4), passport=entity(1, 0))
        b = row(nir=entity(4, 0), passport=entity(1, 1))
        self.assertEqual(classify(a, b), "dégradé")
        self.assertEqual(classify(b, row()), "amélioré")

    def test_no_export_does_not_count_as_protected(self):
        a = row(nir=entity(1, 1))
        b = row(status="review_required", nir=entity(1, 0))
        self.assertEqual(classify(a, b), "nouvellement bloqué")
        self.assertEqual(classify(b, a), "nouvellement exportable")
        result = tracked_cohort([(a, b)], "nir", "visible")
        self.assertEqual(result["review_required"], 1)
        self.assertEqual(result["protected_max"], 0)

    def test_bounds_when_only_one_of_two_gold_mentions_leaked(self):
        a, b = row(driving_licence=entity(2, 1)), row(driving_licence=entity(2, 1))
        result = tracked_cohort([(a, b)], "driving_licence", "insufficient")
        self.assertEqual((result["still_leaks_min"], result["still_leaks_max"]), (0, 1))
        self.assertEqual((result["protected_min"], result["protected_max"]), (0, 1))

    def test_cni_gold_projection_is_not_an_unmatched_prediction(self):
        r = row(corpus="m71-identity-card", identity_card=entity(0, 0, predicted=1),
                case_id=entity(1, 0))
        self.assertEqual(measures([r], 0)["nonoverlapping_predictions"], 0)
