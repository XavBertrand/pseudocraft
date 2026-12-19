import hashlib, importlib.util, json, pathlib, sys
from collections import Counter
sources, base, context, corpus, output = map(pathlib.Path,sys.argv[1:])
spec=importlib.util.spec_from_file_location("frozen",sources)
f=importlib.util.module_from_spec(spec); spec.loader.exec_module(f)
baseline=json.loads(base.read_bytes()); candidate=json.loads(context.read_bytes())
assert baseline["capture"]==candidate["capture"] and baseline["baseline"]==candidate["baseline"]
rows={}
for key, result in baseline["documents"].items():
    raw=(corpus/f"{key}.txt").read_bytes()
    target=candidate["documents"][key]
    assert target["digest"]==result["digest"]==hashlib.sha256(raw).hexdigest()
    assert target["pending"]==result["pending"]
    refs=[dict(g,range=f.span(g,raw),category=f.REFERENCE_CAT.get(g["category"],g["category"]))
          for g in json.loads((corpus/f"{key}.json").read_bytes())["spans"]]
    def pairing(g): return tuple(f.item(r,raw) for r in g["members"])
    before={pairing(g):g for g in result["groups"]}
    after={pairing(g):g for g in target["groups"]}
    assert before.keys()==after.keys()
    def summarize(groups):
        counts=Counter()
        for members,g in groups.items():
            state,_,_,_=f.assess_group(members,refs)
            if g["eligible"]: counts["eligible_"+state]+=1
            if g["suspects"]: counts["suspect_"+state]+=1
        return dict(counts)
    rejected=Counter()
    for members,g in after.items():
        if before[members]["eligible"] and not g["eligible"]:
            state,_,_,_=f.assess_group(members,refs)
            rejected[state]+=1
    rows[key]={"pending":result["pending"],"A":summarize(before),"A3":summarize(after),
               "context_rejected":dict(rejected),"A_cpu_median_us":result["median_us"],
               "A3_cpu_median_us":target["median_us"],
               "A_trials_us":result["trials"],"A3_trials_us":target["trials"],
               "typed_context_counts":dict(Counter(g["tier"] for g in after.values())),
               "direct_birth_members":sum(g["direct_birth_members"] for g in after.values())}
output.write_text(json.dumps({"scope":"public ACC V2 frozen observations; seven warmed proposal inspections; no export or UI exercised","docs":rows}, indent=2)+"\n")
