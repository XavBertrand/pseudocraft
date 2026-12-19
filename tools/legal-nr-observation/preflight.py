"""Metadata-only observational comparator preflight. Never checkout or run a PR."""
import argparse
import json
import os
from pathlib import Path
import re
import urllib.request

REPO = "XavBertrand/pseudocraft"
REPO_ID = 1476746642
API = "https://api.github.com/repos/" + REPO
SHA = re.compile(r"[0-9a-f]{40}\Z")
SUITES = {"legal-acc-v1", "legal-acc-v2"}
EVIDENCE_KEYS = (
    "source_sha", "source_tree", "evaluator_sha", "evaluator_manifest_sha256",
    "suite_id", "suite_manifest_sha256", "oracles_sha256", "runner_fingerprint_sha256",
    "runtime_fingerprint_sha256", "model_profile_sha256", "capture_fingerprint_sha256",
    "execution_kind",
)

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

def exact_sha(value):
    if not isinstance(value, str) or not SHA.fullmatch(value):
        raise ValueError("Expected full lowercase Git SHA")
    return value

def api_get(path):
    if not re.fullmatch(r"/(?:pulls/[1-9][0-9]{0,5}|git/commits/[0-9a-f]{40})", path):
        raise ValueError("Unexpected GitHub metadata endpoint")
    # Public same-repo metadata only. No configured proxy, credentials, or
    # redirects. A 403/rate limit is a blocked preflight, not a bypass.
    http = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    req = urllib.request.Request(API + path, headers={"Accept":"application/vnd.github+json","User-Agent":"pseudocraft-public-observer"})
    with http.open(req,timeout=12) as res:
        data=res.read(768*1024+1)
    if len(data)>768*1024: raise ValueError("Unexpected API response size")
    return json.loads(data)

def validate_arm(info, expected, *, base=False):
    if not isinstance(info,dict) or info.get("sha")!=expected:
        raise ValueError("Live PR source SHA differs from expected exact pin")
    repo=info.get("repo") or {}
    if repo.get("id")!=REPO_ID or repo.get("full_name")!=REPO:
        raise ValueError("Refusing source from another repository or fork")
    if base and info.get("ref")!="develop":
        raise ValueError("Only a PR toward develop is accepted")
    return expected

def observe(pr, base_sha, head_sha, evaluator_sha, suite_id, get=api_get):
    base_sha,head_sha,evaluator_sha=map(exact_sha,(base_sha,head_sha,evaluator_sha))
    if type(pr)!=int or not 1<=pr<=999999 or suite_id not in SUITES:
        raise ValueError("Expected bounded PR number and fixed suite identifier")
    if base_sha==head_sha: raise ValueError("Comparator arms must differ")
    p=get(f"/pulls/{pr}")
    if p.get("number")!=pr or p.get("state")!="open" or p.get("merged") is not False:
        raise ValueError("Expected an open, unmerged PR")
    validate_arm(p.get("base"),base_sha,base=True)
    validate_arm(p.get("head"),head_sha)
    trees={}
    for arm,s in (("base",base_sha),("head",head_sha),("evaluator",evaluator_sha)):
        c=get("/git/commits/"+s)
        if c.get("sha")!=s:raise ValueError("Git object identity mismatch")
        trees[arm]=exact_sha(c.get("tree",{}).get("sha"))
    # Re-check endpoints after tree fetch; a moving head/base requires new pins.
    now=get(f"/pulls/{pr}")
    if now.get("number")!=pr or now.get("state")!="open" or now.get("merged") is not False:
        raise ValueError("PR moved or closed during preflight")
    validate_arm(now.get("base"),base_sha,base=True)
    validate_arm(now.get("head"),head_sha)
    return dict(schema=1,scope="metadata_only",repository=REPO,pr_number=pr,
                base_sha=base_sha,head_sha=head_sha,evaluator_sha=evaluator_sha,
                base_tree=trees["base"],head_tree=trees["head"],evaluator_tree=trees["evaluator"],
                suite_id=suite_id,classification="unmeasured",historical_verdict_changed=False,
                candidate_checked_out=False,windows_started=False,model_calls=0)

def reuse_requirements(expected, evidence, *, trusted_receipt):
    """Eligibility only; caller must authenticate source and capacity separately."""
    if not trusted_receipt:
        return ["untrusted_receipt"]
    reasons=[x for x in EVIDENCE_KEYS if not expected.get(x) or not evidence.get(x) or expected[x]!=evidence[x]]
    if evidence.get("provenance_verified") is not True: reasons.append("provenance_unverified")
    if evidence.get("capacity")!="per_occurrence_producing_stage": reasons.append("capacity_insufficient")
    if evidence.get("complete") is not True: reasons.append("incomplete")
    return reasons

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--pr",type=int,required=True)
    p.add_argument("--base",required=True)
    p.add_argument("--head",required=True)
    p.add_argument("--evaluator",required=True)
    p.add_argument("--suite",required=True)
    p.add_argument("--output",type=Path,required=True)
    cli=p.parse_args()
    if os.environ.get("GITHUB_ACTIONS")=="true":
        if os.environ.get("GITHUB_EVENT_NAME")!="workflow_dispatch" or os.environ.get("GITHUB_REPOSITORY")!=REPO:
            p.error("Network observation must run only from the same repo's manual workflow")
        if cli.evaluator!=os.environ.get("GITHUB_SHA"):
            p.error("Evaluator pin must equal the actual trusted workflow checkout")
    try:
        report=observe(cli.pr,cli.base,cli.head,cli.evaluator,cli.suite)
    except (ValueError,OSError) as exc:
        # Fixed messages only; do not dump API payloads or credentials/URLs.
        if isinstance(exc,ValueError) and type(exc) is ValueError: p.error(str(exc))
        p.error("GitHub metadata unavailable; observation not authorized")
    try:
        with cli.output.open("x", encoding="utf-8") as file:
            file.write(json.dumps(report,indent=2,sort_keys=True)+'\n')
    except OSError:
        p.error("Could not create a fresh metadata receipt")
    print("Source and evaluator pins verified; no non-regression verdict produced.")

if __name__=="__main__":main()

