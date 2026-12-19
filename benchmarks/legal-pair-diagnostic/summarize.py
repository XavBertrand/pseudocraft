#!/usr/bin/env python3
"""Sanitize paired diagnostics. This is not the strict qualification receipt."""
import argparse, hashlib, json, re
from collections import Counter
from pathlib import Path
from coordinator import BASE,HEAD

LABEL=re.compile(r"[a-z][a-z0-9_]{0,80}\Z")
SHA=re.compile(r"[a-f0-9]{64}\Z")
SCENARIOS={f"ACC-{i:02}" for i in range(1,7)}
STATES={"protected","neutral_guarded","partial","clear","untouched","touched","correct","fragmented","false_merge","unobserved"}
def require(check):
    if not check: raise ValueError("unverified or structurally incomplete arm observation")
def load(p):
    def nodups(items):
        d=dict(items);require(len(d)==len(items));return d
    return json.loads(p.read_bytes(),object_pairs_hook=nodups)
def label(value):
    return value if type(value) is str and LABEL.fullmatch(value) else None
def digest(value):
    require(type(value) is str and SHA.fullmatch(value))
    return value
def arm(role,v1,v2,reg04,native):
    pin={"base":BASE,"head":HEAD}[role]
    result={"role":role,"engine_sha":pin,"v1":None,"v2":None,"reg04":None}
    path=v1/"v1-observation.json"
    if path.is_file():
        row=load(path)
        require(row.get("role")==role and row.get("engine_sha")==pin)
        proof=row.get("webview_receipt_sha256")
        if proof is not None:
            receipt=(v1/"v1-webview-aggregate.json")
            require(hashlib.sha256(receipt.read_bytes()).hexdigest()==digest(proof))
            observed=load(receipt)
            result["v1"]={
                **{k:label(observed.get(k)) for k in ("stage","verdict","failure_reason")},
                "source":digest(row["corpus_manifest_sha256"]),
                "probe":hashlib.sha256(json.dumps(row["probe_sha256"],sort_keys=True).encode()).hexdigest(),
                "native_dpapi_restart":row.get("dpapi_workspace_restart")=="pass",
                # A standalone workspace custody test cannot imply WebView DPAPI.
                "webview_dpapi_restart":"unknown",
            }
    if v2.is_file():
        tap=load(v2)
        require(tap.get("schema")==1 and tap.get("suite")=="V2" and tap.get("sha")==pin and tap.get("profile")=="s2")
        docs=tap["documents"]; require(len(docs)==6 and {x["id"] for x in docs}==SCENARIOS)
        result["v2"]={}
        for d in docs:
            rows=d.get("assertions",[])+d.get("identity",[])
            counts=Counter(r["state"] for r in rows if r["state"] in STATES)
            require(sum(counts.values())==len(rows))
            keys=[r["key"] for r in rows]
            require(len(set(keys))==len(keys))
            require(all(type(k) is str and SHA.fullmatch(k) for k in keys))
            require(type(d.get("exported")) is bool and type(d.get("restored_exact")) is bool)
            require(not d["restored_exact"] or d["exported"])
            result["v2"][d["id"]]={
                 **{k:label(d.get(k)) for k in ("execution_status","failed_stage","failure_kind")},
                 "source":digest(d["source_sha256"]),"oracle":digest(d["oracle_sha256"]),
                 "exported":d["exported"],"restored_exact":d["restored_exact"],
                 "assertions":dict(sorted(zip(keys,[r["state"] for r in rows]))),"counts":dict(counts),
                 "geometry_keys":sorted(r["key"] for r in d["assertions"]),
            }
    report=native/"s2-candidate.json"
    provenance=native/"s2-candidate.provenance.json"
    if result["v2"] is not None and report.is_file() and provenance.is_file():
        n,p=load(report),load(provenance)
        require(n.get("git_sha")==pin and n.get("profile")=="s2" and n.get("version")==2)
        require(p.get("engine_sha")==pin and p.get("profile")=="s2" and p.get("corpus_version")==2
                and p.get("cpu_only") is True and p.get("qwen") is False
                and p.get("name")=="s2-candidate")
        corpus=digest(p.get("corpus_manifest_sha256"))
        require(len(n["documents"])==6 and {x["id"] for x in n["documents"]}==SCENARIOS)
        result["v2_provenance"]={"corpus_sha256":corpus,
            "report_sha256":hashlib.sha256(report.read_bytes()).hexdigest(),
            "receipt_sha256":hashlib.sha256(provenance.read_bytes()).hexdigest()}
        for raw in n["documents"]:
            observed=result["v2"][raw["id"]]
            require(all(raw.get(k)==observed[k] for k in ("execution_status","exported","restored_exact")))
            d=raw.get("detection",{})
            values={k:d.get(source) for k,source in (
                ("precision_tp","predictions_exact_correct"),("precision_denominator","reported"),
                ("recall_tp","gold_exact_correct"),("recall_denominator","gold_sensitive"))}
            values["review"]=raw.get("mandatory_decisions")
            require(all(v is None or type(v) is int and v>=0 for v in values.values()))
            observed["review_metrics"]=values
    if reg04.is_file():
        r=load(reg04)
        require(r.get("git_sha")==pin and type(r.get("passed")) is bool and
                r.get("execution_status") in ("completed","product_blocked") and
                r["passed"]==(r["execution_status"]=="completed"))
        result["reg04"]=r["passed"]
    return result
def pair(left,right):
    for role,arm_,pin in (("base",left,BASE),("head",right,HEAD)):
        require(arm_.get("role")==role and arm_.get("engine_sha")==pin)
    a,b=left.get("v1"),right.get("v1")
    out={"strict_comparison":"not_evaluated","can_merge":False,"v1_same_observed_blocker":None,
         "v2":None,"reg04":{"base":left.get("reg04"),"head":right.get("reg04")}}
    if a and b and all(a.get(k) and a[k]==b.get(k) for k in ("source","probe")):
        out["v1_same_observed_blocker"]=a["verdict"]=="product_failure" and all(
            a.get(k) and a[k]==b.get(k) for k in ("stage","verdict","failure_reason"))
    if left.get("v2") is not None and right.get("v2") is not None:
        out["v2"]={}
        for id_ in sorted(SCENARIOS):
            c,d=left["v2"][id_],right["v2"][id_]
            require(all(c[k]==d[k] for k in ("source","oracle")) and c["geometry_keys"]==d["geometry_keys"])
            tr=Counter()
            for key in sorted(set(c["assertions"]) | set(d["assertions"])):
                old=c["assertions"].get(key,"unobserved")
                new=d["assertions"].get(key,"unobserved")
                tr["unobserved"]+=("unobserved" in (old,new))
                tr["stable_measured"]+=(old==new and old!="unobserved")
                tr["differing_measured"]+=(old!=new and "unobserved" not in (old,new))
            out["v2"][id_]={"counts":dict(tr),"base_exported":c["exported"],"head_exported":d["exported"],
                            "base_restored_exact":c["restored_exact"],"head_restored_exact":d["restored_exact"]}
    return out
def main():
    p=argparse.ArgumentParser(description=__doc__); sub=p.add_subparsers(dest="mode",required=True)
    s=sub.add_parser("arm"); s.add_argument("--role",choices=("base","head"),required=True)
    for k in ("v1","v2","reg04","native","out"): s.add_argument("--"+k,type=Path,required=True)
    s=sub.add_parser("pair")
    for k in ("base","head","out"): s.add_argument("--"+k,type=Path,required=True)
    a=p.parse_args()
    try:
        result=arm(a.role,a.v1,a.v2,a.reg04,a.native) if a.mode=="arm" else pair(load(a.base),load(a.head))
    except (OSError,ValueError,TypeError,KeyError):
        print("Legal pair diagnostic evidence invalid or incomplete.")
        return 5
    with a.out.open("x",encoding="utf-8") as file: json.dump(result,file,sort_keys=True)
    return 0
if __name__=="__main__":
    raise SystemExit(main())
