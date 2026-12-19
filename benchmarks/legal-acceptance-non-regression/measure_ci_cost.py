"""Summarize elapsed job-minutes from a saved GitHub jobs response (not billing)."""
from argparse import ArgumentParser
from collections import defaultdict
from datetime import datetime
import json
from pathlib import Path


def summarize(receipt):
    jobs = receipt.get("jobs")
    if not isinstance(jobs, list) or type(receipt.get("total_count")) is not int:
        raise ValueError("not a jobs response with total_count")
    if receipt["total_count"] != len(jobs):
        raise ValueError("all jobs of the selected attempt must be supplied")
    seen, totals = set(), defaultdict(lambda: {"jobs": 0, "job_seconds": 0})
    pending = skipped = 0
    intervals = []
    for job in jobs:
        jid = job["id"]
        if type(jid) is not int or jid in seen:
            raise ValueError("invalid or duplicate job identifier")
        seen.add(jid)
        if job.get("conclusion") == "skipped":
            skipped += 1
            continue
        if job.get("status") != "completed":
            pending += 1
            continue
        labels = job.get("labels", [])
        platforms = {s.split("-", 1)[0] for s in labels
                     if isinstance(s, str) and s.split("-",1)[0] in ("ubuntu", "windows", "macos")}
        if len(platforms) != 1:
            raise ValueError("runner operating system is not uniquely attested by the job labels")
        if not job.get("started_at") or not job.get("completed_at"):
            raise ValueError("a completed non-skipped job has missing timestamps")
        start, end = [datetime.fromisoformat(job[k].replace("Z","+00:00"))
                      for k in ("started_at","completed_at")]
        if start.utcoffset() is None or end.utcoffset() is None or start>end:
            raise ValueError("invalid elapsed interval")
        row = totals[platforms.pop()]
        row["jobs"] += 1
        row["job_seconds"] += (end-start).total_seconds()
        intervals.append((start,end))
    return {"by_platform":{k:{**v,"job_minutes":round(v["job_seconds"]/60,3)}
                           for k,v in sorted(totals.items())},
            "jobs_pending":pending,"jobs_skipped":skipped,
            "completed_jobs_span_seconds":
                (max(e for _,e in intervals)-min(s for s,_ in intervals)).total_seconds()
                if intervals else None,
            "complete":pending==0}


if __name__=="__main__":
    cli=ArgumentParser(description=__doc__)
    cli.add_argument("jobs_json",type=Path,help="All jobs in the exact workflow attempt, via the GitHub jobs endpoint")
    arg=cli.parse_args()
    print(json.dumps(summarize(json.loads(arg.jobs_json.read_text(encoding="utf-8"))),
                     ensure_ascii=False,indent=2))
