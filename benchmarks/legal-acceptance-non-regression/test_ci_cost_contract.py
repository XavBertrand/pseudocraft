from unittest import TestCase
from measure_ci_cost import summarize


def job(i,start,end,label="windows-2025",conclusion="success"):
    return {"id":i,"started_at":start,"completed_at":end,"labels":[label],
            "status":"completed","conclusion":conclusion}


def sample(jobs):
    return {"total_count":len(jobs),"jobs":jobs}


class CostTests(TestCase):
    def test_parallel_jobs_sum_and_failure_still_costs(self):
        rows=[job(1,"2026-01-01T10:00:00Z","2026-01-01T10:06:00Z"),
              job(2,"2026-01-01T10:02:00Z","2026-01-01T10:11:00Z",conclusion="failure"),
              job(3,"2026-01-01T10:00:00Z","2026-01-01T10:00:18Z","ubuntu-24.04"),
              job(4,None,None,conclusion="skipped")]
        result=summarize(sample(rows))
        self.assertEqual(result["by_platform"]["windows"]["job_minutes"],15)
        self.assertEqual(result["by_platform"]["ubuntu"]["job_minutes"],.3)
        self.assertEqual(result["jobs_skipped"],1)
        self.assertEqual(result["completed_jobs_span_seconds"],660)

    def test_missing_page_and_pending_do_not_make_a_complete_budget(self):
        self.assertFalse(summarize(sample([{"id":1,"status":"in_progress"}]))["complete"])
        with self.assertRaises(ValueError):
            summarize({"total_count":1,"jobs":[]})

    def test_unavailable_platform_or_timestamp_is_not_zero(self):
        with self.assertRaises(ValueError):
            summarize(sample([job(1,None,None)]))
        with self.assertRaises(ValueError):
            summarize(sample([job(1,"2026-01-01T10:00:00Z","2026-01-01T10:00:18Z","self-hosted")]))
