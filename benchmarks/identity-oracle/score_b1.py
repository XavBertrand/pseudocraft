#!/usr/bin/env python3
"""Public ACC V2 post-replay scorer. Rust receives no annotations."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import unicodedata

SHA = "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
B1 = "0ffd0511464133e0e5d624ef0c43ecaac0d62c23"
NAMES = [f"ACC-{i:02}" for i in range(1, 7)]
LABELS = {"person_name":"person", "first_name":"person", "last_name":"person",
          "organization_name":"organization", "company_name":"organization"}
CATS = set(LABELS.values())
TITLE = re.compile(r"^(?:m\.|mme|me|monsieur|madame|mlle|mademoiselle)\s+")


def load(path):
    return json.loads(path.read_bytes())


def digest(data):
    return hashlib.sha256(data).hexdigest()


def key(row):
    return row["category"], row["start"], row["end"]


def owner(row):
    if row.get("possible_identities"):
        return None
    return row.get("identity")


def norm(s):
    s = "".join(c for c in unicodedata.normalize("NFKD", s.casefold()) if not unicodedata.combining(c))
    return " ".join(s.translate(str.maketrans("‐‑–—’‘", "----''")).split())


def tokens(surface):
    return TITLE.sub("", norm(surface)).split()


def full_key(parts):
    if len(parts) != 2 or not all(len(p.rstrip(".")) >= 2 for p in parts) or any("." in p for p in parts):
        return None
    # Inversion is only a structural proposal, never a production decision.
    return tuple(sorted(parts))


def compatible_shape(parts, primary):
    if not parts or len(parts) > 2:
        return False
    if full_key(parts) is not None:
        return full_key(parts) == primary
    if len(parts) == 1:
        return parts[0] in primary
    first, last = sorted(parts, key=lambda x: (len(x.rstrip(".")), x))
    return (len(first.rstrip(".")) == 1 and last in primary
            and any(p != last and p.startswith(first.rstrip(".")) for p in primary))


def rows_overlapping(row, other):
    return row["start"] < other["end"] and other["start"] < row["end"]


def classify_preservation(source, row):
    """Recognize only fixed public ACC generator patterns; not production code."""
    surface=row["surface"]
    if re.fullmatch(r"[TFC]-[0-9]{2}",surface):
        return "procedural_piece_or_reference"
    if re.fullmatch(r"[0-9]{1,2} (?:février|mars|avril) 2025",surface):
        return "procedural_text_date"
    if re.fullmatch(r"[0-9]{2}",surface):
        left=source[max(0,row["start"]-80):row["start"]].decode("utf-8","ignore").casefold()
        right=source[row["end"]:row["end"]+100].decode("utf-8","ignore").casefold()
        if left.endswith("le numéro ") and right.startswith(" est imprimé dans la colonne du département"):
            return "department_code"
        if left.endswith("le département ") and right.startswith("."):
            return "department_code"
        if left.endswith("la rubrique ") and right.startswith(" mentionnent le département "):
            return "rubrique_number"
        if left.endswith("le lot ") and right.startswith(", non sous le nom du prestataire"):
            return "lot_code"
        if left.endswith("le folio "):
            return "folio_number"
    return "business_preserve_unclassified"


def nature_counts(blind, refs, source):
    out=Counter()
    sensitivity=[r for r in refs if r["status"]=="sensitive"]
    preserve=[r for r in refs if r["status"]=="preserve"]
    for row in blind["pending"]:
        span=row["span"]
        if any(rows_overlapping(r,span) for r in sensitivity):
            continue
        options=[r for r in preserve if r["start"]<=span["start"] and span["end"]<=r["end"]]
        if not options:
            continue
        categories={classify_preservation(source,r) if r["category"]=="business"
                    else "other_preserve_annotation_category" for r in options}
        out[next(iter(categories)) if len(categories)==1 else "unknown_multiple_reference_natures"]+=1
    return dict(out)


def score_doc(capture, blind, refs, source=None):
    names = [r for r in refs if r["status"] == "sensitive" and r["category"] in CATS]
    known = [r for r in names if owner(r)]
    captured_keys = {(LABELS[r["label"]], r["start"], r["end"])
                     for r in capture["entities"] if r["label"] in LABELS}
    cohort = [r for r in known if key(r) in captured_keys]
    # Structurally comparable but unknown Gold rows can veto a grouping.
    observed_names = [r for r in names if key(r) in captured_keys]
    known_groups = defaultdict(list)
    for r in cohort:
        known_groups[(r["category"], owner(r))].append(r)
    if "blocked" in blind:
        return {"capture_exact_known":len(cohort), "capture_exact_owners":len(known_groups),
                "capture_cohort_excess":len(cohort)-len(known_groups),
                "status":"blocked_b1_"+blind["blocked"], "levels":None}
    pending = defaultdict(list)
    active = defaultdict(list)
    for r in blind["pending"]:
        pending[key(r["span"])].append(r)
    for r in blind["entities"]:
        active[key(r["span"])].append(r)

    ref_owners = {key(r):owner(r) for r in names}
    anchor_sets = defaultdict(set)
    for row_k, rows in active.items():
        for r in rows:
            if r["automatic"]:
                anchor_sets[(row_k[0],r["group"])].add(ref_owners.get(row_k))

    def pure_anchors(r):
        return {gid for (cat,gid), o in anchor_sets.items() if cat == r["category"] and o == {owner(r)}}

    # Mixed geometry/independent constraints are never part of a proposed group action.
    preserves = [r for r in refs if r["status"] == "preserve"]
    observation_disposition = defaultdict(set)
    for obs in blind["native_dispositions"]:
        observation_disposition[key(obs)].add(obs["disposition"])

    def disposition(r):
        k = key(r)
        p = pending[k]
        yes = [x for x in active[k] if x["automatic"]]
        if len(p) > 1 or len(yes) > 1 or (p and yes):
            return "multiple_or_conflicting_b1", None
        if yes:
            return ("automatic_pure_anchor" if (k[0],yes[0]["group"]) in anchor_sets
                    and anchor_sets[(k[0],yes[0]["group"])] == {owner(r)}
                    else "automatic_anchor_unverified_or_conflicting"), None
        if p:
            if p[0]["span"]["rule_source"]:
                return "pending_independent_rule", p[0]
            if any(rows_overlapping(r,x) for x in preserves) or any(
                key(r) != key(x) and rows_overlapping(r,x) for x in names
            ):
                return "pending_overlap_veto", p[0]
            return "pending_nominal", p[0]
        if active[k]:
            return "entity_without_automatic_replacement", None
        if any(rows_overlapping(r,x["span"]) for x in blind["pending"]+blind["entities"]):
            return "no_exact_b1_disposition_overlap", None
        return "absent_b1", None

    disp = {key(r):disposition(r) for r in cohort}

    def rep_priority(r):
        # One representative per (category, owner); never count its own
        # grouping action as a saving. Prefer a proven anchor over a pending.
        d, _ = disp[key(r)]
        priority = {"automatic_pure_anchor":0, "pending_nominal":1}.get(d,2)
        return priority,r["start"],r["end"]

    representatives = {k:min(group,key=rep_priority) for k,group in known_groups.items()}
    excess = Counter()
    joint = Counter()
    joint_details = defaultdict(Counter)
    for group_id, group in known_groups.items():
        rep = representatives[group_id]
        for r in group:
            k=key(r)
            d,p=disp[k]
            joint[d]+=1
            if r is rep:
                continue
            excess[d]+=1
            joint_details[d]["identical_to_representative" if r["surface"]==rep["surface"] else "different_from_representative"]+=1
            joint_details[d]["known_pure_b1_anchor" if pure_anchors(r) else "no_known_pure_b1_anchor"]+=1
            if p:
                cs=set(p["candidates"])
                good=cs & pure_anchors(r)
                joint_details[d]["one_compatible_proven_anchor" if len(good)==1 and len(cs)==1
                              else "multiple_or_unverified_candidate" if cs
                              else "no_compatible_candidate"]+=1
                joint_details[d]["no_candidates_offered" if p["candidate_count"]==0
                              else "candidates_offered"]+=1
            ds=observation_disposition[k]
            for state in (sorted(ds) if ds else ["no_exact_disposition"]):
                joint_details[d]["native_tag:"+state]+=1

    # Whole proposed bucket is vetoed if a competing truth or unknown appears.
    def partition(level):
        buckets=defaultdict(list)
        unresolved=[]
        strong=sorted({full_key(tokens(r["surface"])) for r in observed_names if r["category"]=="person"
                       and full_key(tokens(r["surface"])) is not None})
        for r in observed_names:
            cat=r["category"];surface=r["surface"]
            if level=="O1":
                g=(cat,surface)
            elif level=="O2" or (level=="O3" and cat=="organization"):
                g=(cat,norm(surface))
            elif level=="O3":
                parts=tokens(surface)
                matches=[x for x in strong if compatible_shape(parts,x)]
                if len(matches)==1:
                    g=("person","structural",matches[0])
                elif not matches:
                    g=("person","literal",norm(surface))
                else:
                    unresolved.append(r)
                    continue
            else:
                g=(cat,owner(r)) if owner(r) else (cat,"unknown",r["start"],r["end"])
            buckets[g].append(r)
        counts=Counter()
        groups=[]
        for bucket in buckets.values():
            if len(bucket)<2:
                counts["singletons"]+=len(bucket)
                continue
            owners={owner(r) for r in bucket}
            if len(owners)>1 or None in owners:
                counts["veto_buckets"]+=1
                counts["veto_rows"]+=len(bucket)
            else:
                groups.append(bucket)
                counts["groups"]+=1
                counts["rows_in_consistent_groups"]+=len(bucket)
                counts["possible_links_beyond_one_representative"]+=len(bucket)-1
        counts["structural_multiple_anchors_rows"]=len(unresolved)
        return dict(counts),groups

    levels={}
    for level in ("O1","O2","O3","O4"):
        v,groups=partition(level)
        eligible_groups=0
        confirmed_group_rows=0
        avoided=0
        for group in groups:
            n=sum(disp.get(key(r),("",None))[0]=="pending_nominal" for r in group)
            if n>1:
                eligible_groups+=1
                confirmed_group_rows+=n
                avoided+=n-1
        v.update({
            "b1_baseline_pending_rows":len(blind["pending"]),
            "b1_candidate_confirmation_groups":eligible_groups,
            "b1_pending_rows_in_confirmation_groups":confirmed_group_rows,
            "actions_avoided_theoretical":avoided,
            "remaining_actions_lower_bound":len(blind["pending"])-avoided,
        })
        levels[level]=v

    # For O5 the pending row count in Rust is unchanged. Assume one
    # indivisible confirmation / owner; an existing proven anchor saves
    # creation but not the confirmation. Without a trusted anchor one
    # group creation/confirmation is needed. Exclude unsafely scoped rows.
    action=Counter()
    for group in known_groups.values():
        ps=[r for r in group if disp[key(r)][0]=="pending_nominal"]
        if not ps:
            continue
        action["nominal_rows_eligible"]+=len(ps)
        action["theoretical_group_interventions"]+=1
        action["requires_creation_or_separately_proven_anchor" if not pure_anchors(ps[0])
               else "proven_pure_anchor_available"]+=1
        action["actions_avoided_theoretical"]+=len(ps)-1
        shared=set(disp[key(ps[0])][1]["candidates"])
        for r in ps[1:]:
            shared &= set(disp[key(r)][1]["candidates"])
        unique=shared & pure_anchors(ps[0])
        if len(ps)>1 and len(unique)==1 and len(shared)==1:
            action["groups_with_one_shared_proven_candidate"]+=1
            action["rows_with_one_shared_proven_candidate"]+=len(ps)
            action["actions_avoided_on_shared_candidate_groups_bound"]+=len(ps)-1
    action["b1_total_pending_without_reclassification"] = len(blind["pending"])
    action["b1_pending_outside_eligible_exact_cohort"] = len(blind["pending"])-action["nominal_rows_eligible"]
    action["remaining_actions_lower_bound"] = len(blind["pending"])-action["actions_avoided_theoretical"]
    levels["O5"]=dict(action)
    if levels["O4"]["remaining_actions_lower_bound"] != action["remaining_actions_lower_bound"]:
        raise ValueError("O4 perfect-owner confirmation projection and O5 action bound disagree")
    return {
        "status":"measured_plan_only",
        "capture_exact_known":len(cohort), "capture_exact_owners":len(known_groups),
        "capture_cohort_excess":len(cohort)-len(known_groups),
        "b1_disposition_all_exact":dict(joint), "b1_disposition_excess_only":dict(excess),
        "b1_excess_detail":{k:dict(v) for k,v in joint_details.items()},
        "annotated_nominal_owner_indeterminate":len(names)-len(known),
        "levels":levels, "actual_gestures":None, "production_equivalence":None,
        "explicit_preserve_only_pending_by_generator_nature":(
            nature_counts(blind,refs,source) if source is not None else None),
        "export_authorized":None, "o5_bound_does_not_clear_export_blockers":True,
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
         "reference_revision":B1,"capture_sha256":SHA,"documents":{}}
    totals=defaultdict(Counter)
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
        result=score_doc(c,b,refs,text)
        out["documents"][name]=result
        if result["levels"]:
            for level,v in result["levels"].items():
                totals[level].update(v)
            totals["preserve_only_pending_by_generator_nature"].update(
                result["explicit_preserve_only_pending_by_generator_nature"])
    out["levels_sums_on_measured_docs"]={k:dict(v) for k,v in totals.items()}
    out["measured_documents"]=sum(v["levels"] is not None for v in out["documents"].values())
    out["capture_cohort_excess"]=sum(v["capture_cohort_excess"] for v in out["documents"].values())
    if out["capture_cohort_excess"]!=464:
        raise ValueError("frozen oracle cohort changed")
    print(json.dumps(out,indent=2,sort_keys=True))


if __name__=="__main__":
    main()
