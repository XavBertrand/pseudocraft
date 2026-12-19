import hashlib, importlib.util, json, pathlib, sys
from collections import Counter
sources, blind, corpus, output = map(pathlib.Path,sys.argv[1:])
spec=importlib.util.spec_from_file_location("frozen",sources)
f=importlib.util.module_from_spec(spec); spec.loader.exec_module(f)
manifest=json.loads(blind.read_bytes())
assert manifest["baseline"]=="0ffd0511464133e0e5d624ef0c43ecaac0d62c23"
assert manifest["capture"]=="ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
rows={}
for key, result in manifest["documents"].items():
    raw=(corpus/f"{key}.txt").read_bytes()
    assert result["digest"]==hashlib.sha256(raw).hexdigest()
    refs=[dict(g,range=f.span(g,raw),category=f.REFERENCE_CAT.get(g["category"],g["category"]))
          for g in json.loads((corpus/f"{key}.json").read_bytes())["spans"]]
    result_arms={}
    for arm, payload in result["arms"].items():
        count=Counter()
        reasons, signatures = Counter(), Counter()
        for g in payload["groups"]:
            members=[f.item(r,raw) for r in g["members"]]
            assert len(members)>=2 and len(members)==len(set(members))
            if g["vetoes"]:
                count["vetoed"]+=1
                count["vetoed_members"]+=len(members)
                reasons.update(set(g["vetoes"]))
                signatures["+".join(sorted(set(g["vetoes"])))] += 1
                continue
            assert g["tier"] == ("ExplicitLegalDenomination" if arm=="A4" else "PlausibleUnqualifiedDenomination")
            state, correct, incorrect, unknown=f.assess_group(members,refs)
            count[state]+=1
            count["members"]+=len(members)
            count["correct_pairs"]+=correct
            count["incorrect_pairs"]+=incorrect
            count["unscored_pairs"]+=unknown
            if state=="pure": count["hypothetical_actions_saved"]+=len(members)-1
        result_arms[arm]={"quality":dict(count),"veto_reasons":dict(reasons),"veto_signatures":dict(signatures),"cpu_median_us":payload["median_us"],"trials_us":payload["trials"]}
    rows[key]={"pending":result["pending"],"arms":result_arms}
assert sum(row["pending"] for row in rows.values())==733
output.write_text(json.dumps({"scope":"public ACC V2 frozen observations; seven warm inspections; no export or UI exercised","docs":rows}, indent=2)+"\n")
