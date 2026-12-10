import importlib.util
import copy
from pathlib import Path
import tempfile
import unittest

file = Path(__file__).with_name("qualify-cuda.py")
spec = importlib.util.spec_from_file_location("qualify_cuda", file)
cuda = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cuda)


class Qualification(unittest.TestCase):
    def setUp(self):
        self.input = cuda.prepare()
        self.cpu = dict(
            backends=dict.fromkeys(cuda.WANTED, "cpu"), peak_rss_bytes=10_000_000,
            sampled_vram={}, rows=[dict(id=case["id"], status="exported", exact_restore=True,
                  written_sha256="b" * 64, latency_ms={"detection": 1.0}, preserve_hits=0, identity={},
                  occurrences=[dict(span=t["span"], category=t["category"], critical=t["critical"],
                                    exact_detection=True, actual_coverage="full_typed", residual=False)
                               for t in case["targets"]]) for case in self.input["cases"]])
        self.gpu = copy.deepcopy(self.cpu)
        self.gpu["backends"] = cuda.WANTED.copy()

    def compare(self):
        return cuda.compare(self.cpu, self.gpu, self.input)

    def test_frozen_development_only(self):
        self.assertEqual(tuple(x["id"] for x in self.input["cases"]), cuda.CASES)
        self.assertEqual(self.compare()["result"], "pass")

    def test_runtime_fallback_is_not_gpu_performance(self):
        self.gpu["backends"]["qwen"] = "cpu"
        self.assertEqual(self.compare()["result"], "fail")

    def test_critical_leak_and_restoration_fail(self):
        row = self.gpu["rows"][0]
        next(o for o in row["occurrences"] if o["critical"])["residual"] = True
        row["exact_restore"] = False
        self.assertEqual(len(self.compare()["failures"]), 2)

    def test_do_not_count_blocked_as_masked_or_reversible(self):
        row = self.gpu["rows"][0]
        row.update(status="review_required", written_sha256=None, exact_restore=None)
        for occurrence in row["occurrences"]:
            occurrence.update(residual=None, actual_coverage=None)
        self.assertEqual(self.compare()["result"], "fail")
        row["exact_restore"] = True
        with self.assertRaises(ValueError):
            self.compare()

    def test_reports_different_output_even_if_safe(self):
        self.gpu["rows"][0]["written_sha256"] = "a" * 64
        result = self.compare()
        self.assertEqual(result["result"], "pass")
        self.assertIn("written_sha256", [r.get("field") for r in result["changes"]])

    def test_rejects_missing_case_occurrence(self):
        self.gpu["rows"][0]["occurrences"].pop()
        with self.assertRaises(ValueError):
            self.compare()


if __name__ == "__main__":
    unittest.main()
