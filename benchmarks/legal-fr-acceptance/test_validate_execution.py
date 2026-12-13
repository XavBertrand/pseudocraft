import copy
import unittest

from validate_execution import (
    FROZEN_CANDIDATE_SHA, REFERENCE_SHA, SCENARIOS, arms, validate_report, validate_ui,
)


def blocked_report():
    return {
        "execution_contract": 1, "execution_complete": True, "all_documents_completed": False,
        "documents": [
            {"id": id_, "execution_status": "product_blocked", "completed": False,
             "exported": False, "restored_exact": False, "failed_stage": "review",
             "failure_kind": "mixed_unresolved_ranges"}
            for id_ in sorted(SCENARIOS)
        ],
    }


class EvidenceContract(unittest.TestCase):
    def test_completed_measurement_can_find_every_document_blocked(self):
        report = blocked_report()
        validate_report(report["documents"], report)
        self.assertFalse(report["all_documents_completed"])

    def test_missing_or_unclassified_native_scenario_is_infrastructure_failure(self):
        report = blocked_report()
        for change in ({"execution_status": "infrastructure_error"}, {"failure_kind": ""},
                       {"execution_status": "completed"}, {"restored_exact": True}):
            broken = copy.deepcopy(report)
            broken["documents"][0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_report(broken["documents"], broken)
        with self.assertRaises(ValueError):
            validate_report(report["documents"][:-1], report)

    def test_ui_product_refusal_requires_trusted_observation(self):
        ui = {"schema": 1, "document": "ACC-01", "scenario": "s2_offline_native_webview2",
              "candidate_sha": FROZEN_CANDIDATE_SHA, "application_sha256": "a" * 64,
              "verdict": "product_failure", "passed": False, "failure_reason": "mixed_unresolved_ranges"}
        self.assertEqual(validate_ui(ui, 1, FROZEN_CANDIDATE_SHA), "product_failure")
        for change in ({"verdict": "infrastructure_failure"}, {"failure_reason": "webdriver_timeout"},
                       {"application_sha256": ""}, {"candidate_sha": REFERENCE_SHA},
                       {"verdict": "pass", "passed": True}, {"stage": "complete", "passed": True}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_ui({**ui, **change}, 1, FROZEN_CANDIDATE_SHA)

    def test_exact_dynamic_candidate_does_not_change_frozen_references(self):
        candidate = "d" * 40
        result = arms(candidate)
        self.assertEqual(result["s2-candidate"], (candidate, "s2"))
        self.assertEqual({value[0] for key, value in result.items() if key != "s2-candidate"}, {REFERENCE_SHA})
        with self.assertRaises(ValueError):
            arms("some-moving-branch")


if __name__ == "__main__":
    unittest.main()
