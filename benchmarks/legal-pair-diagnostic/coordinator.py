#!/usr/bin/env python3
"""PR57 pair preflight / aggregation only; never launches an engine or downloads data."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys

BASE="ff0e9c078e79e58de6bb948bbc65be653e265c32"
HEAD="39bdf03d1e745a90f789107938557c97590457b4"
OBS="d99410a997f4178698c138585eb7eea2226d0b12"
SUITE="pr57-legal-pair-v1-v2"
REPO="XavBertrand/pseudocraft"
SCORE=Path("benchmarks/legal-acceptance-non-regression/strict_compare.py")

def need(ok):
    if not ok:
        raise ValueError("fixed pair, evaluator, or receipt authorization not verified")

def git(path,*args):
    return subprocess.check_output(["git","-C",str(path),*args],stderr=subprocess.DEVNULL).strip()

def fixed_observer(path):
    need(git(path,"rev-parse","HEAD").decode()==OBS)
    for service in (SCORE,Path("tools/legal-nr-observation/preflight.py")):
        need((path/service).read_bytes()==git_blob(path,service))

def git_blob(path,service):
    return subprocess.check_output(["git","-C",str(path),"show",OBS+":"+service.as_posix()],
                                   stderr=subprocess.DEVNULL)

def unique(rows):
    d=dict(rows)
    need(len(d)==len(rows))
    return d

def load(path):
    return json.loads(path.read_bytes(),object_pairs_hook=unique)

def aggregate(observer, observed, contract, base, head, authorization, output):
    fixed_observer(observer)
    expected={"repo":REPO,"pr":57,"base_ref":"develop","base_sha":BASE,"head_sha":HEAD}
    confirmed=load(observed)
    # Live observation format can differ from scorer contract; accept only its exact pin
    # values and require separately authenticated expected receipt file digests.
    need(confirmed.get("base_sha")==BASE and confirmed.get("head_sha")==HEAD)
    c=load(contract)
    need(c.get("event")==expected and c.get("environment",{}).get("suite_sha")==OBS)
    ids=[doc["id"] for doc in c["scenarios"]]
    need(len(ids)==12 and len(set(ids))==12 and
         set(ids)=={f"v{v}.ACC-{i:02}" for v in (1,2) for i in range(1,7)})
    auth=load(authorization)
    need(set(auth)=={"base_sha256","head_sha256","event","observer_sha","scorer_contract_sha256"} and
         auth["event"]==expected and auth["observer_sha"]==OBS and
         hashlib.sha256(contract.read_bytes()).hexdigest()==auth["scorer_contract_sha256"])
    return subprocess.run([sys.executable,"-B",str(observer/SCORE),
        "--contract",str(contract),"--base",str(base),"--head",str(head),
        "--base-sha256",auth["base_sha256"],"--head-sha256",auth["head_sha256"],
        "--output",str(output)],check=False).returncode

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--observer",required=True,type=Path)
    subs=parser.add_subparsers(dest="mode",required=True)
    p=subs.add_parser("preflight")
    p.add_argument("--output",required=True,type=Path)
    f=subs.add_parser("aggregate")
    for name in ("live","contract","base","head","authorization","output"):
        f.add_argument("--"+name,required=True,type=Path)
    a=parser.parse_args()
    try:
        fixed_observer(a.observer)
        if a.mode=="preflight":
            return subprocess.run([sys.executable,"-B",str(a.observer/"tools/legal-nr-observation/preflight.py"),
                 "--pr","57","--base",BASE,"--head",HEAD,"--evaluator",OBS,
                 "--suite",SUITE,"--output",str(a.output)],check=False).returncode
        return aggregate(a.observer,a.live,a.contract,a.base,a.head,a.authorization,a.output)
    except (OSError,ValueError,TypeError,KeyError,subprocess.CalledProcessError):
        print("PR57 observation: prerequisite or trustworthy receipt unavailable.",file=sys.stderr)
        return 5

if __name__=="__main__":
    sys.exit(main())
