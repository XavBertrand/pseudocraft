#!/usr/bin/env python3
"""Forensic public ACC A2/A4 score; reads references only after blind runs."""
import argparse
from collections import Counter, defaultdict
import hashlib
from itertools import combinations
import json
from pathlib import Path
import re
from score import assess_group, contains, overlaps, item, require, REFERENCE_CAT

CAPTURE="ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
B1="0ffd0511464133e0e5d624ef0c43ecaac0d62c23"
NAMES=[f"ACC-{i:02}" for i in range(1,7)]
CATS={"person","organization"}
LABELS={"person_name":"person","first_name":"person","last_name":"person",
        "organization_name":"organization","company_name":"organization"}


def known(r):
    return r.get("identity") if not r.get("possible_identities") else None


def owner(r):
    return r["category"],known(r)


def exact_ref(row, refs):
    matches=[r for r in refs if r["status"]=="sensitive" and r["range"]==row[:2] and r["category"]==row[2]]
    return matches[0] if len(matches)==1 else None


def form(r, inventories):
    if r.get("form"):
        return r["form"]
    surface=r["surface"]
    words=surface.split()
    if any(re.fullmatch(r"[^\W\d_]\.",x) for x in words):
        return "initials"
    if len(words)==1:
        others=inventories.get(known(r),{}).get("forms",[])
        prior=surface.casefold()
        for candidate in others:
            ws=candidate.casefold().split()
            if len(ws)>1 and prior==ws[-1]:
                return "surname"
            if len(ws)>1 and prior==ws[0]:
                return "given"
        return "short_untyped"
    return "full_untyped"


def attached_role(text, row):
    """Fixed public synthetic cues; forensic inventory, not production logic."""
    left=text[:row[0]].decode("utf-8").rsplit("\n",1)[-1].casefold()
    tail=text[row[1]:].decode("utf-8").split("\n",1)[0].casefold()
    roles=(
        ("quay_role", r"adjoint au quai"),
        ("health_prevention_role",r"chargée de prévention"),
        ("manager_role",r"régisseur"),
        ("handovers_witness_role",r"témoin (?:des remises|lors des remises)"),
        ("custody_role",r"gardien des scellés"),
        ("control_role",r"technicienne du contrôle"),
    )
    for k,p in roles:
        if re.match(r"^\s*\("+p+r"\)",tail):
            return k,"attached_parenthesis"
        if re.match(r"^\s*,\s*"+p+r"\b",tail):
            return k,"attached_apposition"
        if re.match(r"^\s+exerce la fonction de "+p+r"\b",tail):
            return k,"predicate"
        if re.match(r"^\s+est "+p+r"\s+et non le régisseur\b",tail) and re.search(r"l'autre\s*$",left):
            return k,"predicate_explicit_other"
    return None,"unbound"


def forensic_group(doc,text,group,refs):
    roles=[]; by_owner=defaultdict(Counter); strength=Counter(); cues=Counter()
    for row in group:
        r=exact_ref(row,refs); who=known(r) if r else None
        role,source=attached_role(text,row)
        cues[source]+=1
        by_owner[who or "unknown"][role or "unbound"]+=1
        roles.append((who,role))
        if not role or not who:
            strength["indecidable"]+=1
        elif doc=="ACC-02" and source in {"predicate","predicate_explicit_other"}:
            strength["possible_local_attribution_with_explicit_distinction"]+=1
        elif doc=="ACC-01" and source=="attached_apposition":
            strength["possible_local_attribution_role_bound"]+=1
        else:
            strength["probable_contextual_attribution_only"]+=1
    pair=Counter()
    for (a,x),(b,y) in combinations(roles,2):
        truth="same_owner" if a and a==b else ("different_owner" if a and b else "unknown_owner")
        context="same_role" if x and x==y else ("different_role" if x and y else "unknown_role")
        pair[f"{truth}:{context}"]+=1
    txt=text.decode("utf-8")
    explicit_conflict=(doc=="ACC-02" and "est témoin lors des remises et non le régisseur" in txt)
    documentary_other=(doc=="ACC-01" and "La signataire de la note de prévention est une autre personne" in txt)
    grade=("explicit_other_and_negated_role" if explicit_conflict else
           "other_document_signatory_named_role_link_still_needs_review" if documentary_other else
           "role_distinction_only_not_identity_proof")
    return {"size":len(group),"exact_gold_owner_partitions":sorted(len_ for len_ in (
                sum(x.values()) for k,x in by_owner.items() if k!="unknown")),
            "unknown_gold_members":sum(by_owner.get("unknown",{}).values()),
            "role_cues":dict(cues),"role_partition_without_owners":dict(Counter(x or "unbound" for _,x in roles)),
            "pair_cross_tab":dict(pair),"documentary_distinction_grade":grade,
            "contextual_attribution_grade":dict(strength),
            "source_evidence_scope":"human-review hypothesis only"}


def score_doc(doc,text,ref,blind,capture,oracle):
    refs=[dict(g,range=(g["start"],g["end"]),category=REFERENCE_CAT.get(g["category"],g["category"]))
          for g in ref["spans"]]
    require(all(text[a:r["range"][1]].decode("utf-8")==r["surface"] for r in refs for a in [r["range"][0]]),
            "reference geometry differs")
    sensitive=[r for r in refs if r["status"]=="sensitive"]
    preserve=[r for r in refs if r["status"]=="preserve"]
    names=[r for r in sensitive if r["category"] in CATS]
    a=blind["arms"]["A"]
    base=blind["arms"]["B1"]
    pending={item(r,text):r for r in base["pending"]}
    require(len(pending)==len(base["pending"]) and set(pending)=={item(r,text) for r in a["pending"]},
            "A and B1 pending must be identical")
    exact={row:exact_ref(row,refs) for row in pending}
    groups=[tuple(item(r,text) for r in x["members"]) for x in a["groups"]]
    group_q={}
    membership={}
    contamination=[]
    for i,group in enumerate(groups):
        q,_,_,_=assess_group(group,refs)
        group_q[i]=q
        for row in group:
            require(row not in membership,"row repeated across A groups")
            membership[row]=i
        if q=="contaminated":
            contamination.append(forensic_group(doc,text,group,refs))
    registered_veto={(r["start"],r["end"]):r for r in a["bucket_members"]}
    raw_surface=lambda row:text[row[0]:row[1]].decode("utf-8")
    repeated=Counter((k[2],raw_surface(k)) for k in pending)
    spelling_by_owner=defaultdict(set)
    for row,r in exact.items():
        if r and known(r):
            spelling_by_owner[owner(r)].add(raw_surface(row))
    b_hints={item(r,text) for r in blind["arms"]["B"]["preserve"]}

    def classify_outside(row):
        e=exact[row]
        sens=[r for r in sensitive if overlaps(r["range"],row)]
        pres=[r for r in preserve if overlaps(r["range"],row)]
        if sens and pres:
            return "bad_bounds_mixed_sensitivity_preservation"
        if not sens and any(contains(r["range"],row) for r in pres):
            return "explicit_preserve_false_positive"
        if sens and not e:
            return "bad_bounds_or_category"
        if not sens and pres:
            return "preserve_partial_bad_bounds"
        if not e:
            return "no_reference_overlap_unknown_not_negative"
        if row[2] not in CATS:
            return "sensitive_identifiers_or_other"
        if not known(e):
            return "intrinsic_owner_ambiguity_or_unscored_owner"
        if row[2]=="organization":
            return "organization"
        f=form(e,ref["identities"])
        if f in {"initials","surname","given","short_untyped"}:
            return f
        if f in {"reversed","variant"}:
            return "nominal_variant"
        if repeated[(row[2],raw_surface(row))]>1:
            return "repeat_exact_not_grouped"
        if len(spelling_by_owner[owner(e)])>1:
            return "nominal_variant"
        return "singleton"

    outside=Counter()
    overlays=Counter()
    for row in pending.keys()-membership.keys():
        bucket=classify_outside(row)
        outside[bucket]+=1
        overlays["B_preservation_proposed"]+=int(row in b_hints)
        overlays["independent_rule_source"]+=int(pending[row]["rule_source"])
        if row[:2] in registered_veto:
            for v in set(registered_veto[row[:2]]["member_vetoes"]+registered_veto[row[:2]]["bucket_vetoes"]):
                overlays[f"ineligible_A_bucket:{v}"]+=1

    # Same exact-reference/disposition scope as O5. Grouping by Gold is for
    # diagnostic attribution, not production. Only fully pure A proposals
    # collapse a pending unit; contaminated/unscored proposals stay single.
    native={(r["start"],r["end"],LABELS[r["label"]]) for r in capture["entities"]
            if r["label"] in LABELS}
    eligible=[]
    for row,e in exact.items():
        if row not in native or not e or not known(e) or pending[row]["rule_source"]:
            continue
        if any(overlaps(r["range"],row) for r in preserve):
            continue
        if any(r["range"]!=row[:2] and overlaps(r["range"],row) for r in names):
            continue
        eligible.append(row)
    require(len(eligible)==oracle["nominal_rows_eligible"],"O5 exact cohort drift")
    by_owner=defaultdict(lambda:defaultdict(list))
    for row in eligible:
        group_no=membership.get(row)
        unit=("pure_group",group_no) if group_q.get(group_no)=="pure" else ("individual",row)
        by_owner[owner(exact[row])][unit].append(row)
    gainsA=sum(len(rows)-1 for units in by_owner.values() for rows in units.values())
    require(len(eligible)-len(by_owner)==oracle["actions_avoided_theoretical"],"O5 count drift")
    residual=Counter(); nested=Counter()
    for units in by_owner.values():
        # Prefer an already-pure multi-mention unit; otherwise earliest. Do
        # not treat the one retained group confirmation as a saving.
        rank=lambda pair:(0 if pair[0][0]=="pure_group" and len(pair[1])>1 else 1,
                          -len(pair[1]),min(r[0] for r in pair[1]))
        rep,rep_rows=min(units.items(),key=rank)
        ref_graphy=raw_surface(min(rep_rows))
        for unit, rows in units.items():
            if unit==rep:
                continue
            row=min(rows)
            same=raw_surface(row)==ref_graphy
            mech=(
                ("pure_A_units_split_across_exact_graphies" if not same else "pure_A_units_split_same_graphy")
                if unit[0]=="pure_group" else
                "contaminated_A_member_not_merged" if group_q.get(membership.get(row))=="contaminated" else
                "unscored_A_member_not_merged" if group_q.get(membership.get(row))=="unscored" else
                classify_outside(row)
            )
            residual[mech]+=1
            nested[f"{mech}:{'same_as_representative' if same else 'different_from_representative'}"]+=1
    require(sum(residual.values())==oracle["actions_avoided_theoretical"]-gainsA,"residual units don't partition")
    return {"a2_contaminated_groups":contamination,"a4_outside_A":dict(outside),
            "a4_outside_A_total":sum(outside.values()),"a4_overlapping_diagnostics":dict(overlays),
            "o5_eligible_nominal_rows":len(eligible),"a_pure_action_credit":gainsA,
            "o5_extra_after_pure_A_by_mechanism":dict(residual),
            "o5_extra_after_pure_A_graphy_overlay":dict(nested),
            "o5_extra_after_pure_A_total":sum(residual.values())}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for a in ("blind","oracle","corpus","capture","output"):
        parser.add_argument("--"+a,type=Path,required=True)
    p=parser.parse_args()
    digest=lambda x:hashlib.sha256(x).hexdigest()
    raw_capture=p.capture.read_bytes()
    require(digest(raw_capture)==CAPTURE,"wrong capture bytes")
    capture=json.loads(raw_capture)
    blind=json.loads(p.blind.read_bytes()); oracle=json.loads(p.oracle.read_bytes())
    require(blind["baseline_revision"]==oracle["reference_revision"]==B1,"wrong arm")
    require(blind["capture_sha256"]==oracle["capture_sha256"]==CAPTURE,"wrong capture binding")
    mp=p.corpus/"manifest.json"
    manifest=json.loads(mp.read_bytes())
    require(digest(mp.read_bytes())==capture["corpus_manifest_sha256"],"wrong manifest")
    result={"scope":"six_public_ACC_v2_existing_captures","reference_revision":B1,
            "capture_sha256":CAPTURE,"documents":{}}
    totals=defaultdict(Counter)
    require([d["id"] for d in capture["documents"]]==NAMES and set(blind["documents"])==set(NAMES),"wrong document inventory")
    for d,m in zip(capture["documents"],manifest["documents"],strict=True):
        doc=d["id"]; b=blind["documents"][doc]
        t=(p.corpus/f"{doc}.txt").read_bytes()
        ref=(p.corpus/f"{doc}.json").read_bytes()
        require(m["id"]==doc and digest(t)==d["source_sha256"]==b["source_sha256"]
                and digest(ref)==m["ground_truth_sha256"],"source/ref digest mismatch")
        e=score_doc(doc,t,json.loads(ref),b,d,oracle["documents"][doc]["levels"]["O5"])
        result["documents"][doc]=e
        for k,v in e.items():
            if isinstance(v,dict):
                totals[k].update(v)
    result["totals"]=totals
    docs=result["documents"].values()
    require(sum(d["a4_outside_A_total"] for d in docs)==402,"outside-A rows drift")
    require(sum(d["a_pure_action_credit"] for d in docs)==249,"pure-A score drift")
    require(sum(d["o5_extra_after_pure_A_total"] for d in docs)==182,"O5 residual drift")
    require(sum(len(d["a2_contaminated_groups"]) for d in docs)==3,"contaminated groups drift")
    with p.output.open("x",encoding="utf-8") as o:
        json.dump(result,o,indent=2,sort_keys=True)
        o.write("\n")


if __name__=="__main__":
    main()
