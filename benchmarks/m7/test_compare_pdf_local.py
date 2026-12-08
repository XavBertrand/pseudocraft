"""Synthetic and metadata-only tests: no RealDoc fixtures or user documents."""
import copy
import hashlib
import pathlib
import tempfile
import unittest

from compare_pdf_local import (
    BASELINE, CANDIDATE, COMMON_SHA256, INDIVIDUAL_SHA256, RESTORE_CHECKS, compare, load,
)


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def page(index, **changes):
    return {
        "page_index": index,
        "status": "generated",
        "scope_sha256": "bound",
        "projection_sha256": digest(f"projection:{index}"),
        "covered": True,
        "recognized_lines": 12,
        "recognized_chars": 160,
        "reading_notices": [],
        "structure_notices": [],
        **changes,
    }


def row(index, *, status="exported", residue=2, **changes):
    result = {
        "case_index": index,
        "status": status,
        "unexpected_artifact": False,
        "route": "confined_ocr",
        "source_sha256": digest(f"pdf:{index}"),
        "annotation_sha256": digest(f"annotations:{index}"),
        "source_mentions": 3,
        "expected_pages": 2,
        "pages": [page(0), page(1)],
        "projection_sha256": digest(f"complete projection:{index}"),
        "extraction": {
            "reference_chars": 146,
            "reference_words": 27,
            "character_edits": 3,
            "word_edits": 1,
            "pii_mentions": 3,
            "extraction_missing": 1,
            "reference_decimals": 8,
            "extracted_decimals_matching": 6,
            "extracted_decimals_extra": 1,
            "exported_decimals_matching": 6 if status == "exported" else None,
            "exported_decimals_extra": 1 if status == "exported" else None,
            "original_mentions_visible_after_export": residue if status == "exported" else None,
            "extracted_mentions_visible_after_export": residue if status == "exported" else None,
        },
        **({key: True for key in RESTORE_CHECKS} if status == "exported" else {}),
        **changes,
    }
    for p in result["pages"]:
        if p["scope_sha256"] == "bound":
            p["scope_sha256"] = digest(
                f'm7-pdf-page-v2\0{result["source_sha256"]}\0{result["annotation_sha256"]}\0{p["page_index"]}'
            )
    return result


def report(pair, cases):
    exports = sum(c["status"] == "exported" for c in cases)
    failures = sum(
        c["status"] == "error" or c["unexpected_artifact"] or (
            c["status"] == "exported" and not all(c[key] for key in RESTORE_CHECKS)
        ) for c in cases
    )
    return {
        "schema": 2,
        "synthetic_only": False,
        "worker_pinned": True,
        "exact_surface_case_sensitive": True,
        "observable": "durable_txt_export_native_dpapi",
        "review_mode": "automatic_no_decisions",
        "run_profile": "nominal",
        "source_commit": pair[0],
        "source_tree": pair[1],
        "harness_commit": digest("harness")[:40],
        "documents": len(cases),
        "exported": exports,
        "failures": failures,
        "process_exit_code": int(bool(failures) or not exports),
        "cases": cases,
        **{key: digest(key) for key in COMMON_SHA256},
        **{key: digest(key + pair[0]) for key in INDIVIDUAL_SHA256},
    }


class NativeComparisonTest(unittest.TestCase):
    def single(self, left=None, right=None):
        return compare(
            report(BASELINE, [left or row(0)]),
            report(CANDIDATE, [right or row(0, residue=1)]),
        )

    def test_exact_paired_scope_does_not_depend_on_routing_label(self):
        after = row(0, residue=1, route="strict_native", pages=[
            page(0, status="strict_native"), page(1, status="strict_native"),
        ])
        result = self.single(right=after)
        self.assertEqual(result["exports_communs_comparables"], 1)
        self.assertEqual(result["delta_residus_exacts_exports_communs"], -1)
        self.assertEqual(result["residus_exacts_couverture_equivalente"], {
            "mentions_annotees": 3, "mentions_reconnues": 2, "avant": 2, "apres": 1,
            "avant_parmi_mentions_reconnues": 2, "apres_parmi_mentions_reconnues": 1,
        })
        self.assertNotIn("sha256", repr(result))
        self.assertEqual(result["apres"]["restauration"]["exacte_apres_reouverture"], 1)

    def test_candidate_only_and_baseline_only_do_not_enter_residue_delta(self):
        a = report(BASELINE, [row(0, status="review"), row(1), row(2)])
        b = report(CANDIDATE, [row(0, residue=1), row(1, status="guard"), row(2, residue=2)])
        result = compare(a, b)
        self.assertEqual(result["delta_residus_exacts_exports_communs"], 0)
        self.assertEqual([x["case_index"] for x in result["exports_candidat_uniquement"]], [0])
        self.assertEqual([x["case_index"] for x in result["exports_reference_uniquement"]], [1])
        only = result["exports_candidat_uniquement"][0]
        self.assertEqual(only["apres"]["residus_exacts"], 1)
        self.assertIsNone(only["avant"]["decimaux_presence_exacte_sans_association"]["exportes_correspondants"])
        self.assertEqual(only["apres"]["decimaux_presence_exacte_sans_association"]["exportes_correspondants"], 6)

    def test_changed_page_count_cannot_prove_comparable_coverage(self):
        result = self.single(right=row(0, residue=0, expected_pages=1, pages=[page(0)]))
        self.assertEqual(result["exports_communs"], 1)
        self.assertEqual(result["exports_communs_comparables"], 0)
        self.assertEqual(result["exports_communs_non_comparables"][0]["raison"], "portee_de_pages_differente")
        self.assertIsNone(result["delta_residus_exacts_exports_communs"])

    def test_page_scope_must_bind_the_document_and_gold_annotation(self):
        unrelated = page(1, scope_sha256=digest("different source region"))
        with self.assertRaises(ValueError):
            self.single(right=row(0, pages=[page(0), unrelated]))

    def test_apparent_protection_from_changed_transcript_is_not_a_gain(self):
        after = row(0, residue=0, pages=[page(0), page(1, projection_sha256=digest("other text"))])
        result = self.single(right=after)
        self.assertEqual(result["exports_communs_non_comparables"][0]["raison"], "projection_reconnue_differente")
        self.assertIsNone(result["delta_residus_exacts_exports_communs"])

    def test_incomplete_or_unproven_pages_are_not_paired(self):
        for after in (
            row(0, expected_pages=None, pages=[]),
            row(0, pages=[page(0), page(1, covered=False, scope_sha256=None)]),
        ):
            with self.subTest(after=after["expected_pages"]):
                result = self.single(right=after)
                self.assertEqual(result["exports_communs_non_comparables"][0]["raison"],
                                 "couverture_incomplete_ou_indemontrable")
                self.assertIsNone(result["delta_residus_exacts_exports_communs"])

    def test_missing_page_and_duplicate_page_refuse_report(self):
        for pages in ([page(0)], [page(0), page(0)]):
            with self.subTest(pages=len(pages)), self.assertRaises(ValueError):
                self.single(right=row(0, pages=pages))

    def test_wrong_report_pin_golden_corpus_or_execution_environment_refuses_run(self):
        before = report(BASELINE, [row(0)])
        for field in ("source_commit", "source_tree", "run_environment_sha256", "harness_source_sha256",
                      "pdfium_dll_sha256", "model_assets_sha256", "ort_sha256", "manifest_sha256"):
            after = report(CANDIDATE, [row(0)])
            after[field] = "d" * len(after[field])
            with self.subTest(field=field), self.assertRaises(ValueError):
                compare(before, after)
        for field in ("source_sha256", "annotation_sha256"):
            after = report(CANDIDATE, [row(0, **{field: digest("unmatched")})])
            with self.subTest(field=field), self.assertRaises(ValueError):
                compare(before, after)

    def test_restoration_after_real_reopening_is_a_distinct_gate(self):
        result = self.single(right=row(0, residue=0, restores_after_reopen=False))
        self.assertEqual(result["apres"]["restauration"]["exacte_avant_reouverture"], 1)
        self.assertEqual(result["apres"]["restauration"]["exacte_apres_reouverture"], 0)
        self.assertEqual(result["exports_communs_non_comparables"][0]["raison"],
                         "preuve_integrite_ou_restauration_echouee")
        self.assertIsNone(result["delta_residus_exacts_exports_communs"])

    def test_no_score_or_bad_denominator_does_not_become_zero(self):
        after = copy.deepcopy(row(0))
        after["extraction"]["character_edits"] = None
        result = self.single(right=after)
        self.assertEqual(result["exports_communs_non_comparables"][0]["raison"], "mesures_non_eligibles")
        self.assertIsNone(result["delta_residus_exacts_exports_communs"])
        after["extraction"]["extraction_missing"] = 4
        with self.assertRaises(ValueError):
            self.single(right=after)

    def test_unreadable_or_unexpected_output_is_an_explicit_failure(self):
        after = row(0, artifact_matches_preview=False, restores_exact_projection=False,
                    artifact_verified_after_reopen=False, restores_after_reopen=False)
        after["extraction"]["original_mentions_visible_after_export"] = None
        after["extraction"]["extracted_mentions_visible_after_export"] = None
        after["extraction"]["exported_decimals_matching"] = None
        after["extraction"]["exported_decimals_extra"] = None
        result = self.single(right=after)
        self.assertEqual(result["apres"]["failures"], 1)
        self.assertIsNone(result["exports_communs_non_comparables"][0]["apres"]["residus_exacts"])
        after = row(0, status="guard", unexpected_artifact=True)
        self.assertEqual(self.single(right=after)["apres"]["artefacts_inattendus"], 1)

    def test_inconsistent_metrics_on_identical_projection_refuse_report(self):
        after = copy.deepcopy(row(0))
        after["extraction"]["character_edits"] = 0
        with self.assertRaises(ValueError):
            self.single(right=after)

    def test_legacy_or_forged_counts_are_rejected(self):
        a = report(BASELINE, [row(0)])
        for key, value in (("schema", 1), ("documents", True), ("exported", 0), ("failures", 1)):
            b = report(CANDIDATE, [row(0)])
            b[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                compare(a, b)
        with tempfile.TemporaryDirectory() as tmp:
            p = pathlib.Path(tmp) / "duplicate.json"
            p.write_text('{"schema":2,"schema":1}', encoding="utf-8")
            with self.assertRaises(ValueError):
                load(p)


if __name__ == "__main__":
    unittest.main()
