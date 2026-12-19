import hashlib, importlib.util, json, pathlib, sys
from collections import Counter
sources, blind, corpus, output = map(pathlib.Path,sys.argv[1:])
spec=importlib.util.spec_from_file_location("frozen",sources)
f=importlib.util.module_from_spec(spec); spec.loader.exec_module(f)
packet=json.loads(blind.read_bytes())
assert packet["baseline"]=="0ffd0511464133e0e5d624ef0c43ecaac0d62c23"
assert packet["capture"]=="ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
def family(groups,refs,doc,digest,raw,must_cat):
    counts, reasons = Counter(), Counter()
    seen=set()
    for g in groups:
        rows=[f.item(r,raw) for r in g["members"]]
        assert len(rows)>=2 and len(rows)==len(set(rows)) and all(r[2]==must_cat for r in rows)
        geometric={(doc,digest,a,b) for a,b,c in rows}
        assert not(geometric & seen)
        seen |= geometric
        if g.get("vetoes"):
            counts["vetoed"]+=1
            continue
        state,right,wrong,unknown=f.assess_group(rows,refs)
        counts[state]+=1
        counts["members"]+=len(rows)
        counts["correct_pairs"]+=right
        counts["incorrect_pairs"]+=wrong
        counts["unknown_pairs"]+=unknown
        if state=="pure":
            counts["pure_members"]+=len(rows)
            counts["hypothetical_actions_saved"]+=len(rows)-1
        if state=="unscored":
            counts["unscored_group_members"]+=len(rows)
            for a,b,c in rows:
                exact=[x for x in refs if x["range"]==(a,b)]
                matching=[x for x in exact if x["category"]==c and x["status"]=="sensitive"]
                if len(matching)>1: reason="multiple_sensitive_exact_annotations"
                elif matching and matching[0].get("possible_identities"): reason="ambiguous_reference_owner"
                elif matching and not matching[0].get("identity"): reason="missing_reference_owner"
                elif matching: reason="exact_certain_member_in_unscored_group"
                elif exact: reason="exact_other_category_or_status"
                elif any(x["category"]==c and x["status"]=="sensitive" and f.overlaps(x["range"],(a,b)) for x in refs):
                    reason="overlap_no_exact_sensitive_geometry"
                elif any(f.overlaps(x["range"],(a,b)) for x in refs): reason="other_reference_overlap"
                else: reason="no_reference_coverage"
                reasons[reason]+=1
    return counts,reasons
results={}
witnesses=[]
sums={x:Counter() for x in ["A","A5","A_reasons","A5_reasons","reference"]}
for doc,row in packet["documents"].items():
    raw=(corpus/f"{doc}.txt").read_bytes()
    digest=hashlib.sha256(raw).hexdigest()
    assert digest==row["digest"]
    refs=[dict(g,range=f.span(g,raw),category=f.REFERENCE_CAT.get(g["category"],g["category"]))
          for g in json.loads((corpus/f"{doc}.json").read_bytes())["spans"]]
    pending={f.item(r,raw) for r in row["pending_org"]}
    assert len(pending)==len(row["pending_org"])
    exact_gold={(x["range"][0],x["range"][1],"organization") for x in refs if x["category"]=="organization" and x["status"]=="sensitive" and x.get("identity") and not x.get("possible_identities")}
    proposed={f.item(m,raw) for g in row["arms"]["A5"]["groups"] if not g["vetoes"] for m in g["members"]}
    assert proposed <= pending
    baseline_exact = pending & exact_gold
    reference=Counter(pending_organization=len(pending),baseline_exact_gold=len(baseline_exact),
                      proposed_organization=len(proposed),proposed_in_baseline_exact_gold=len(proposed&baseline_exact),
                      proposed_outside_baseline_exact_gold=len(proposed-baseline_exact),
                      baseline_exact_gold_not_proposed=len(baseline_exact-proposed))
    provenance={(x["start"],x["end"]):x for x in row["organization_provenance"]}
    assert len(provenance)==len(row["organization_provenance"])
    for a,b,category in sorted(proposed-baseline_exact):
        # No document surfaces are written; compare only UTF-8 byte ranges.
        refs_near=[x["range"] for x in refs if x["category"]==category and x["status"]=="sensitive" and f.overlaps(x["range"],(a,b))]
        assert refs_near and (a,b) not in refs_near
        witnesses.append({"id":f"{doc}:{digest}:{a}:{b}","document":doc,"source_sha256":digest,
                          "coordinates":"utf8_bytes_zero_based_half_open","reference_organization_ranges":refs_near,
                          **provenance[(a,b)]})
    group_a=row["a"]
    group_o=row["arms"]["A5"]["groups"]
    a={f.item(m,raw) for g in group_a for m in g["members"]}
    org_peer=proposed
    ag={(doc,digest,i,j) for i,j,c in a}; og={(doc,digest,i,j) for i,j,c in org_peer}
    exact_pairs=ag & og
    overlap_only={(i,j,k,l) for i,j,c in a for k,l,d in org_peer if (i,j)!=(k,l) and f.overlaps((i,j),(k,l))}
    assert not (a & org_peer)
    A,ar=family(group_a,refs,doc,digest,raw,"person")
    O,orr=family(group_o,refs,doc,digest,raw,"organization")
    for k,v in [("A",A),("A5",O),("A_reasons",ar),("A5_reasons",orr),("reference",reference)]: sums[k].update(v)
    saved=A["hypothetical_actions_saved"]+O["hypothetical_actions_saved"]
    # Cross-family coexistence is qualified only if the exact eligible structural proposals do not intersect.
    assert not exact_pairs and not overlap_only
    results[doc]={"pending":row["pending"],"A":dict(A),"A5":dict(O),"A_reasons":dict(ar),"A5_reasons":dict(orr),
                  "cross_family_exact_geometry_intersections":len(exact_pairs),"cross_family_overlap_only_pairs":len(overlap_only),
                  "reference":dict(reference),"combined_potential_actions_saved":saved,
                  "ideal_remaining_actions":row["pending"]-saved}
pending=sum(row["pending"] for row in results.values())
assert pending==733
saved=sum(d["combined_potential_actions_saved"] for d in results.values())
assert len(witnesses)==12 and saved==306
assert Counter(x["document"] for x in witnesses)=={"ACC-01":8,"ACC-02":2,"ACC-03":2}
output.write_text(json.dumps({"protocol":"pr57-a-a5-alt-acc-v2-boundaries-v1",
                              "source_run":50480656590,"engine":"798a3e52586420976648dfd067cfbeb0b63957d8",
                              "capture_sha256":packet["capture"],"witnesses":witnesses},indent=2)+"\n")
