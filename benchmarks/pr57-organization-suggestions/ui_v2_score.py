import json,sys
from collections import Counter
from pathlib import Path
plans, gold, output = map(Path,sys.argv[1:])
key = {d["id"]:d["annotations"] for d in json.loads(gold.read_bytes())["documents"]}
result = {}
for doc,plan in json.loads(plans.read_bytes()).items():
    byspan = {(a["start"],a["end"]):a for a in key[doc]}
    rows = result[doc] = {k:v for k,v in plan.items() if not isinstance(v,list)}
    for group in ("people","organizations"):
        stats=Counter()
        for g in plan[group]:
            stats["candidates"]+=1
            if g["veto_count"] or len(g["members"])<2:
                stats["vetoed_or_insufficient"]+=1
                continue
            refs=[byspan.get(tuple(span),{}) for span in g["members"]]
            owners={a.get("holder") for a in refs}
            stats["eligible"]+=1
            if "tier" in g:
                stats["eligible_tier_"+g["tier"]]+=1
            stats["eligible_members"]+=len(refs)
            stats["max_group_size"]=max(len(refs),stats["max_group_size"])
            if None in owners:
                stats["unscored"]+=1
            elif len(owners)!=1:
                stats["contaminated"]+=1
            else:
                stats["pure"]+=1
                stats["hypothetical_actions_saved"]+=len(refs)-1
                if all(a["text"]=="Lucie Fontenelle" for a in refs):
                    rows["lucie_pure_group_size"]=len(refs)
        rows[group]=dict(stats)
output.write_text(json.dumps(result,indent=2)+"\n")
