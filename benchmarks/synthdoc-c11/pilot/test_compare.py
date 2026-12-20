"""Synthetic tests; no data from the field pilot."""
import copy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from compare import EvidenceError, PROTECTED_KEYS, compare

BENCH = Path(__file__).resolve().parent


def diag(pending=50, grouped=30, groups=4):
    return {
        "schema": 2, "scope": "rust_initial_review_before_user_edits",
        "evidence_status": dict.fromkeys((
            "c11_before_s2", "c11_functional_nominal", "post_projection_native",
            "product_and_automatic_family_proofs"), "complete") | {
                "review_origin": "initial", "scope_of_proposals": "initial_plan",
            },
        "rust_initial_review_rows": pending, "rust_initial_automatic_rows": 6,
        "nominal_workload": {"established_full_name_owners": 3},
        "review_counts": {"pending_rows_with_an_individual_only_candidate": 12},
        "frontend_group_projection": {
            "ui_covered_distinct_spans": grouped, "ui_actionable_groups": groups,
            "current_pending_workload": {
                "pending_distinct": pending, "pending_in_usable_group": grouped,
                "pending_never_proposed": pending - grouped - 2,
                "pending_proposed_but_unavailable": 2, "collective_groups": groups,
                "selection_groups": 0, "overlapping_groups": 0,
            },
        },
    }


def manifest(stage="baseline", sha="a" * 40):
    return dict.fromkeys(PROTECTED_KEYS, "f" * 64) | {
        "schema": 1, "stage": stage, "build_sha": sha, "clean_tree": True,
        "entry_point": "c11_raw_before_s2", "capture_complete": True,
        "profile": "c11_experimental_s2", "qwen": False, "new_inference": False,
    }


def outcome(gestures=40):
    return {
       "result": "finished", "quality_equivalent": True, "restoration_exact": True,
       "incorrect_attributions": 0, "attributions_on_must_abstain": 0,
       "unknown_attributions": 0, "new_critical_losses": 0, "ui_gestures": gestures,
       "gesture_evidence": "observed_windows",
    }


class Comparison(unittest.TestCase):
    def test_paired_qualification_reports_observed_gestures_separately(self):
        rows = compare([
            (manifest(), diag(), outcome()),
            (manifest("audit", "b" * 40), diag(46), outcome(35)),
            (manifest("subgroups", "c" * 40), diag(41), None),
        ], diag())["cells"]
        self.assertEqual(rows[1]["change_from_previous"]["theoretical_initial_actions"], -4)
        self.assertEqual(rows[1]["change_from_previous"]["ui_gestures"], -5)
        self.assertIsNone(rows[2]["change_from_previous"]["ui_gestures"])

    def test_different_sources_captures_or_presets_refused(self):
        for key in PROTECTED_KEYS:
            candidate = manifest("audit", "b" * 40)
            candidate[key] = "d" * 64
            with self.subTest(key=key), self.assertRaises(EvidenceError):
                compare([(manifest(), diag(), None), (candidate, diag(), None)], diag())

    def test_partial_review_basis_not_a_complete_capture(self):
        for key, value in (("capture_complete", False), ("entry_point", "review_basis"),
                           ("new_inference", True), ("clean_tree", False)):
            with self.subTest(key=key), self.assertRaises(EvidenceError):
                compare([(manifest() | {key: value}, diag(), None)], diag())

    def test_wrong_baseline_and_count_errors(self):
        for candidate in (diag(49), diag(grouped=31)):
            with self.assertRaises(EvidenceError):
                compare([(manifest(), candidate, None)], diag())
        invalid = diag()
        invalid["frontend_group_projection"]["current_pending_workload"]["pending_never_proposed"] += 1
        with self.assertRaises(EvidenceError):
            compare([(manifest(), invalid, None)], invalid)

    def test_no_gesture_gain_without_equal_outcomes_and_same_mode(self):
        for extra in ({"gesture_evidence": "scripted_browser"}, {"quality_equivalent": False}):
            candidate = outcome() | extra
            rows = compare([(manifest(), diag(), outcome()),
                            (manifest("audit", "b" * 40), diag(), candidate)], diag())["cells"]
            self.assertIsNone(rows[1]["change_from_previous"]["ui_gestures"])
        for bad in ({"new_critical_losses": 1}, {"unknown_attributions": 1},
                    {"restoration_exact": False}, {"result": "blocked"}):
            with self.subTest(bad=bad), self.assertRaises(EvidenceError):
                compare([(manifest(), diag(), outcome() | bad)], diag())

    def test_cli_uses_bound_files_and_does_not_emit_private_values(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            run = root / "case-must-not-leak"
            run.mkdir()
            source = root / "original.txt"
            capture = root / "raw.json"
            source.write_bytes(b"fixture marker, not a document")
            capture.write_bytes(b"synthetic stand-in bytes")
            observed = root / "observed.json"
            stage = run / "diagnostic.json"
            observed.write_text(json.dumps(diag()))
            stage.write_text(json.dumps(diag()))
            def sha(path):
                return hashlib.sha256(path.read_bytes()).hexdigest()
            data = manifest() | {
                "source_sha256": sha(source), "decoded_capture_sha256": sha(capture),
                "diagnostic_sha256": sha(stage), "private_note": "do-not-export",
            }
            (run / "run.json").write_text(json.dumps(data))
            command = [
                sys.executable, "-B", str(BENCH / "compare.py"),
                "--baseline-observed", str(observed), "--source-txt", str(source),
                "--decoded-capture", str(capture), "--stage-dir", str(run),
            ]
            completed = subprocess.run(command, check=True, capture_output=True, text=True)
            self.assertEqual(json.loads(completed.stdout)["cells"][0]["values"]["pending_lines"], 50)
            for value in (str(root), data["source_sha256"], data["decoded_capture_sha256"],
                          "do-not-export", str(source), str(capture)):
                self.assertNotIn(value, completed.stdout)
            modified = copy.deepcopy(diag())
            modified["rust_initial_review_rows"] -= 1
            stage.write_text(json.dumps(modified))
            refused = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(refused.returncode, 2)
            self.assertEqual(refused.stdout, "")
            self.assertNotIn(str(root), refused.stderr)


if __name__ == "__main__":
    unittest.main()
