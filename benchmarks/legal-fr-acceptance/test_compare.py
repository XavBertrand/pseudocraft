import copy
import unittest

from compare import analyze


def fixture():
    doc = {
        "id": "ACC-01", "completed": True, "exported": True, "restored_exact": True,
        "mandatory_decisions": 3, "active_substitutions": 27,
        "detection": {"reported": 27, "gold_sensitive": 25, "predictions_exact_correct": 24, "gold_exact_correct": 24},
        "output_coverage": {"sensitive_total": 25, "sensitive_complete": 25, "critical_total": 3, "critical_complete": 3, "explicit_non_sensitive_touched": 0},
        "repeated_surface_alias_pairs": {"false_merge": 0, "false_split": 0},
        "review_gestures": {"historical_grouping_savings_upper_bound": 2, "new_oracle_supported_savings_upper_bound": 1},
    }
    return {"documents": [doc]}, {"ACC-01": 1000}


class ProductGate(unittest.TestCase):
    def test_exact_export_and_coverage_pass(self):
        self.assertTrue(analyze(*fixture())["all_checks_pass"])

    def test_preparation_failure_never_counts_as_success(self):
        report, words = fixture()
        row = report["documents"][0]
        row.update(completed=False, exported=False, restored_exact=False, failed_stage="prepare_substitutions", mandatory_decisions=616)
        del row["output_coverage"]
        out = analyze(report, words)
        self.assertFalse(out["all_checks_pass"])
        self.assertEqual(len(out["blocked_documents"]), 1)
        self.assertEqual(out["counts_at_available_stages"]["decisions"], 616)
        self.assertEqual(out["counts_at_available_stages"]["reported"], 27)

    def test_no_active_critical_residue_preserve_or_wrong_owner_are_blocking(self):
        report, words = fixture()
        for parent, key, val in (
            (None, "active_substitutions", 0), ("output_coverage", "critical_complete", 2),
            ("output_coverage", "explicit_non_sensitive_touched", 1),
            ("repeated_surface_alias_pairs", "false_merge", 1),
        ):
            with self.subTest(key=key):
                trial = copy.deepcopy(report)
                row = trial["documents"][0]
                (row[parent] if parent else row)[key] = val
                self.assertFalse(analyze(trial, words)["all_checks_pass"])

    def test_absence_from_denominator_is_not_success(self):
        report, words = fixture()
        words["ACC-02"] = 1000
        with self.assertRaises(ValueError):
            analyze(report, words)


if __name__ == "__main__":
    unittest.main()
