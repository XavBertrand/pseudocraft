#!/usr/bin/env python3
"""Public ACC V2 preservation scorer; no reference is provided to Rust."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
from score_b1 import (SHA, NAMES, classify_preservation, digest, key, load,
                      rows_overlapping)

LABELS={"sensitive_account_id","state","postcode","employee_id"}


def contains(a,b):
    return a["start"]<=b["start"] and b["end"]<=a["end"]


def classify(a, refs, text):
    sensitive=[r for r in refs if r["status"]=="sensitive" and rows_overlapping(a,r)]
    preserve=[r for r in refs if r["status"]=="preserve" and contains(r,a)]
    if not sensitive and preserve:
        natures={classify_preservation(text,r) for r in preserve}
        return "explicit_preserve_only", next(iter(natures)) if len(natures)==1 else "preserve_nature_unknown"
    if sensitive:
        cats={r["category"] for r in sensitive}
        nature=next(iter(cats)) if len(cats)==1 else "multiple_sensitive_categories"
        return "sensitive_overlap",nature
    return "not_established","unknown_not_negative"


def role_procedural(x,text):
    left=text[:x["start"]].decode("utf-8").rsplit("\n",1)[-1].strip().casefold()
    right=text[x["end"]:].decode("utf-8").split("\n",1)[0].strip()
    if left in {"pièce","pièce n°","référence de pièce :","référence de pièce:"} and not right:
        return "line_piece_declaration"
    if re.search(r"(?<!\w)repère$",left):
        return "prose_document_marker"
    return "other_procedural_reference_context"


def score(capture,blind,refs,text):
    if "blocked" in blind:
        return {"b1_plan":"blocked_"+blind["blocked"]}
    target_pres=Counter()
    final=Counter()
    provisional=Counter()
    pending=blind["pending"]
    conditions=Counter()
    for r in capture["projected_neural"]:
        label=r["label"]
        if label in LABELS:
            status,nature=classify(r,refs,text)
            provisional[f"{label}:{status}:{nature}"]+=1
    for r in blind["native_dispositions"]:
        label=r["label"]
        if label not in LABELS:
            continue
        status,nature=classify(r,refs,text)
        final[f"{label}:{status}:{nature}"]+=1
        exact=[p for p in pending if key(p["span"])==key(r)]
        if len(exact)==1:
            target_pres[f"{label}:{status}:{nature}"]+=1
            if label=="sensitive_account_id" and status=="explicit_preserve_only":
                conditions[f"{label}:{nature}:{role_procedural(r,text)}"]+=1
    preserve_count=sum(classify(p["span"],refs,text)[0]=="explicit_preserve_only" for p in pending)
    suggestions=Counter()
    seen=set()
    for p in blind["b_research_proposals"]:
        ix=p["pending_index"]
        span=pending[ix]["span"]
        if ix in seen or span["start"]!=p["start"] or span["end"]!=p["end"]:
            raise ValueError("unbound proof proposal")
        seen.add(ix)
        status,nature=classify(span,refs,text)
        suggestions[f"{status}:{nature}:{p['proof']}"]+=1
    return {
        "b1_plan":"prepared",
        "nominal_policy":"none",
        "preserve_only_rows":preserve_count,
        "b1_pending_rows":len(pending),
        "captured_projected_neural_overlap_by_label":dict(provisional),
        "captured_final_native_overlap_by_label":dict(final),
        "captured_final_native_exact_b1_pending_by_label":dict(target_pres),
        "preserved_account_identifier_context_exact_pending":dict(conditions),
        "b_proposals_by_reference_after_replay":dict(suggestions),
        "b_proposals":len(seen),
        "automatic_rows_removed":0,
        "permission_to_export":False,
        "gestures_measured":None,
    }


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture",type=Path,required=True)
    parser.add_argument("--corpus",type=Path,required=True)
    parser.add_argument("--blind-sidecar",type=Path,required=True)
    args=parser.parse_args()
    raw=args.capture.read_bytes()
    if digest(raw)!=SHA:
        raise ValueError("fixed public capture required")
    cap=json.loads(raw)
    side=load(args.blind_sidecar)
    if side["schema"]!=1 or side["capture_sha256"]!=SHA:
        raise ValueError("unbound sidecar")
    manifest_path=args.corpus/"manifest.json"
    if digest(manifest_path.read_bytes())!=cap["corpus_manifest_sha256"]:
        raise ValueError("unbound corpus")
    manifest=load(manifest_path)
    if [x["id"] for x in cap["documents"]]!=NAMES or [x["document"] for x in side["documents"]]!=NAMES:
        raise ValueError("unexpected document list/order")
    out={"schema":1,"scope":"six_public_ACC_v2_existing_captures",
         "reference_revision":"0ffd0511464133e0e5d624ef0c43ecaac0d62c23",
         "capture_sha256":SHA,"documents":{}}
    for c,b,m in zip(cap["documents"],side["documents"],manifest["documents"],strict=True):
        name=c["id"]
        text=(args.corpus/f"{name}.txt").read_bytes()
        annotation=(args.corpus/f"{name}.json").read_bytes()
        if (m["id"]!=name or c["source_sha256"]!=digest(text) or b["source_sha256"]!=digest(text)
            or m["ground_truth_sha256"]!=digest(annotation)):
            raise ValueError("fingerprint mismatch")
        refs=json.loads(annotation)["spans"]
        if not all(text[r["start"]:r["end"]].decode("utf-8")==r["surface"] for r in refs):
            raise ValueError("non-exact gold offsets")
        out["documents"][name]=score(c,b,refs,text)
    totals={}
    for d in out["documents"].values():
        for k,v in d.items():
            if isinstance(v,dict):
                totals.setdefault(k,Counter()).update(v)
    out["totals"]=totals
    out["b_proposals"]=sum(d.get("b_proposals",0) for d in out["documents"].values())
    out["preserve_only_rows"]=sum(d.get("preserve_only_rows",0) for d in out["documents"].values())
    out["automatic_rows_removed"]=0
    print(json.dumps(out,indent=2,sort_keys=True))


if __name__=="__main__":
    main()
