import copy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from privacy_gate import evaluate


CAUSES = dict.fromkeys(("ignored", "partial_mask", "detected_not_replaced",
                        "replacement_retains_surface"), 0)


def row(key, *, critical=False, corpus="synthetic", status="exported", gold=None, leaks=None,
        visible=None):
    gold = gold or {}
    leaks = leaks or {}
    visible = leaks if visible is None else visible
    exported = status == "exported"
    return dict(id=key, corpus=corpus, status=status, critical=critical, expected_review=False,
                exact_restore=True if exported else None, dictionary_integrity=True if exported else None,
                retention_errors=0, retained_checks=1, identity_pairs=1, identity_merges=0,
                by_category={k: dict(gold=n, exported_gold=n if exported else 0,
                                     residual=leaks.get(k, 0), literal_visible=visible.get(k, 0),
                                     residual_causes=CAUSES.copy()) for k, n in gold.items()})


def report(*items, revision="a"):
    return dict(version=1, profile="full", revision=revision * 40, corpus_sha256="b" * 64,
                os="linux", arch="x86_64", optimized=True, rows=list(items),
                model_identity={"model_manifest_sha256": "c" * 64, "ort_sha256": "d" * 64})


class PrivacyGateTests(unittest.TestCase):
    def compare_rows(self, previous, current):
        return evaluate(report(*previous), report(*current, revision="e"))

    def test_existing_leaks_and_errors_do_not_block_without_regression(self):
        old = row("nir", gold={"nir": 2}, leaks={"nir": 2})
        new = row("nir", gold={"nir": 2}, leaks={"nir": 1})
        error = row("old-error", status="error")
        result = self.compare_rows([old, error], [new, error])
        self.assertTrue(result["passed"])
        self.assertEqual(result["historical"]["critical_unworsened_exports"], 1)
        self.assertEqual(result["historical"]["unchanged_technical_errors"], 1)

    def test_blocks_new_export_with_critical_leak_even_when_coverage_improves(self):
        result = self.compare_rows(
            [row("new", status="review_required", gold={"driving_licence": 1})],
            [row("new", gold={"driving_licence": 1}, leaks={"driving_licence": 1})],
        )
        self.assertFalse(result["passed"])
        self.assertEqual(result["blocking_counts"], {"critical_new_export": 1})
        self.assertEqual(result["coverage"]["baseline"]["review_required"], 1)
        self.assertEqual(result["coverage"]["candidate"]["exported"], 1)

    def test_new_category_cannot_be_offset_by_historical_improvement(self):
        gold = {"identity_card": 1, "nir": 2}
        result = self.compare_rows([row("id", gold=gold, leaks={"nir": 2})],
                                   [row("id", gold=gold, leaks={"identity_card": 1})])
        self.assertEqual(result["blocking_documents"][0]["rules"],
                         {"critical_regression": ["identity_card"]})

    def test_recognizes_combination_and_does_not_confuse_generic_date_with_birth_date(self):
        for corpus, gold, is_critical in [
            ("synthetic", {"person": 1, "email": 1}, True),
            ("fr-pii-bench", {"date": 1, "address": 1}, True),
            ("openpii-fr", {"date": 1, "address": 1}, False),
        ]:
            with self.subTest(corpus=corpus, gold=gold):
                result = self.compare_rows([row("id", corpus=corpus, gold=gold)],
                                           [row("id", corpus=corpus, gold=gold, leaks=gold)])
                self.assertEqual("critical_regression" in result["blocking_counts"], is_critical)

    def test_bigger_literal_exposure_fails_even_when_residual_count_is_stable(self):
        gold = leaks = {"credit_card": 1}
        result = self.compare_rows([row("id", gold=gold, leaks=leaks, visible={})],
                                   [row("id", gold=gold, leaks=leaks)])
        self.assertEqual(result["blocking_counts"], {"critical_regression": 1})

    def test_retention_coverage_restore_integrity_and_expected_review(self):
        old_export = row("first")
        new_review = row("first", status="review_required")
        old_tech = row("tech", status="review_required")
        new_tech = row("tech", status="error")
        old_gate = row("gate", status="review_required") | {"expected_review": True}
        new_gate = row("gate") | {"expected_review": True, "exact_restore": False,
                                  "dictionary_integrity": False, "retention_errors": 1,
                                  "identity_merges": 1}
        counts = self.compare_rows([old_export, old_tech, old_gate],
                                   [new_review, new_tech, new_gate])["blocking_counts"]
        self.assertEqual(counts, {"export_coverage_loss": 1, "technical_regression": 1,
                                  "review_bypassed": 1, "restoration_failure": 1,
                                  "dictionary_integrity_failure": 1, "protected_text_regression": 1,
                                  "identity_merge_regression": 1})

    def test_incomplete_or_unmatched_evidence_fails_closed(self):
        baseline = report(row("id", gold={"nir": 1}))
        candidate = report(row("id", gold={"nir": 1}), revision="e")
        for mutation in [
            lambda r: r["rows"].clear(),
            lambda r: r["rows"].append(r["rows"][0]),
            lambda r: r["rows"][0].update(id="other"),
            lambda r: r["rows"][0].update(exact_restore=None),
            lambda r: r["rows"][0]["by_category"].clear(),
            lambda r: r.update(corpus_sha256="e" * 64),
            lambda r: r["model_identity"].update(ort_sha256="e" * 64),
            lambda r: r["rows"][0]["by_category"]["nir"].update(exported_gold=0),
            lambda r: r["rows"][0]["by_category"]["nir"].update(residual_causes={}),
        ]:
            broken = copy.deepcopy(candidate)
            mutation(broken)
            with self.assertRaises(ValueError):
                evaluate(baseline, broken)
        with self.assertRaisesRegex(ValueError, "empreinte"):
            evaluate(baseline, candidate, "e" * 64)

    def test_cli_writes_evidence_even_when_failing(self):
        script = Path(__file__).with_name("privacy_gate.py")
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            base, head, result, summary = [directory / name for name in
                                           ("base.json", "head.json", "verdict.json", "verdict.md")]
            base.write_text(json.dumps({"report": report(row("id", gold={"nir": 1}))}), encoding="utf-8")
            cmd = [sys.executable, str(script), str(base), str(head), "--json", str(result),
                   "--markdown", str(summary), "--expect-corpus-sha256", "b" * 64]
            self.assertEqual(subprocess.run(cmd, capture_output=True).returncode, 2)
            self.assertIn("invalid_evidence", json.loads(result.read_text(encoding="utf-8")))
            head.write_text(json.dumps(report(row("id", gold={"nir": 1}, leaks={"nir": 1}),
                                              revision="e")), encoding="utf-8")
            self.assertEqual(subprocess.run(cmd, capture_output=True).returncode, 1)
            self.assertIn("**FAIL**", summary.read_text(encoding="utf-8"))
            head.write_text(base.read_text(encoding="utf-8"), encoding="utf-8")
            self.assertEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
            self.assertTrue(json.loads(result.read_text(encoding="utf-8"))["passed"])


if __name__ == "__main__":
    unittest.main()
