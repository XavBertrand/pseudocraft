"""Offline summaries. References and occurrence CSV/HTML are private, never upload."""
import bisect
from collections import Counter, defaultdict
import csv
import hashlib
from html import escape
import json
from pathlib import Path
import struct

CUTOFFS = tuple(x/40 for x in range(2, 39))
VERDICTS = {"sensible", "non_sensible", "indecidable"}
ARMS = ("S0", "S1", "S2")
MAX_REFERENCE = 8 * 1024 * 1024
NON_SHARE_LABELS = {
    "age", "health", "medical_condition", "nationality", "political_view", "race_ethnicity",
    "religious_belief", "sexuality", "ssn",
}
REPORT_FILES = (
    "label_statistics", "threshold_analysis", "schema_comparison", "rule_contributions",
    "error_patterns", "count_gate_analysis", "stage_losses", "performance",
)

def f32(n):
    return struct.unpack("<f",struct.pack("<f",n))[0]

def json_file(path, limit):
    with path.open("rb") as f:
        blob=f.read(limit+1)
    if len(blob)>limit:
        raise ValueError("JSON too large")
    return json.loads(blob)

def canonical(txt):
    body=txt.removeprefix(b"\xef\xbb\xbf")
    if len(txt)>1024*1024 or b"\0" in body:
        raise ValueError("invalid input")
    text=body.decode("utf-8")
    offsets=[0]
    for ch in text:
        offsets.append(offsets[-1]+len(ch.encode("utf-8")))
    return body,text,offsets

def reference(txt, private_path):
    body,_,offsets=canonical(txt)
    if private_path is None:
        return {}
    raw=json_file(private_path,MAX_REFERENCE)
    if (raw.get("schema_version")!=1 or raw.get("private") is not True
        or raw.get("kind")!="sensitivity_only"
        or raw.get("source_sha256")!=hashlib.sha256(txt).hexdigest()
        or raw.get("canonical_sha256")!=hashlib.sha256(body).hexdigest()):
        raise ValueError("unbound source reference")
    boundaries=set(offsets)
    result={}
    for row in raw["spans"]:
        a,b,v=row["start"],row["end"],row["verdict"]
        if (type(a) is not int or type(b) is not int or a not in boundaries or b not in boundaries
            or b<=a or v not in VERDICTS or (a,b) in result):
            raise ValueError("invalid source reference")
        result[a,b]=v
    return result

def intersects(a,b):
    return a[0]<b[1] and b[0]<a[1]

def merge(spans):
    result=[]
    for a,b in sorted(set(spans)):
        if result and a<=result[-1][1]:
            result[-1][1]=max(result[-1][1],b)
        else:
            result.append([a,b])
    return result

def coverage(merged, target):
    a,b=target
    i=bisect.bisect_right(merged,[a,2**63])-1
    if i>=0 and merged[i][0]<=a<merged[i][1]:
        return "complete" if b<=merged[i][1] else "partial"
    if i+1<len(merged) and merged[i+1][0]<b:
        return "partial"
    return "absent"

def status(span, refs):
    if span in refs:
        return {"sensible":"exact_positive","non_sensible":"exact_negative",
                "indecidable":"ambiguous"}[refs[span]]
    overlaps=[(r,v) for r,v in refs.items() if intersects(span,r)]
    if not overlaps:
        return "unannotated"
    if all(v=="non_sensible" for _,v in overlaps) and any(r[0]<=span[0]<span[1]<=r[1] for r,_ in overlaps):
        return "within_negative"
    return "partial_or_ambiguous"

def interval(obj):
    s=obj.get("span",obj)
    return (s["start"],s["end"])

def stage_geometry(observation, offsets):
    a,b=observation["start_position"],observation["end_position"]
    if not 0<=a<b<len(offsets):
        raise ValueError("invalid native geometry")
    return (offsets[a],offsets[b])

def band(n):
    # Every released count is a coarse band, not two overlapping exact margins.
    if n==0:
        return 0
    q=max(1,(n//5)*5)
    return f"{q}–{4 if n<5 else q+4}"

def grouped_counts(counter):
    return {k:band(v) for k,v in sorted(counter.items())}

def bool_trace(p):
    # Preserve the non-export state even when no review ranges were returned.
    if p["export"]!="not_attempted" or p["human_decisions"]!="not_loaded":
        raise ValueError("research safety contract changed")

def full_labels(frozen,arm):
    schema=frozen["schemas"][arm]
    labels=schema.get("native_order") or schema["model_order"]
    if len(labels)!=dict(S0=65,S1=68,S2=54)[arm] or len(labels)!=len(set(labels)):
        raise ValueError("invalid frozen labels")
    return frozenset(labels)

def serialize_tables(records, txt, refs, frozen, output, timings):
    body,text,offsets=canonical(txt)
    bounds=set(offsets)
    stages={k:{} for k in REPORT_FILES}
    rowbook={}
    positive={x for x,v in refs.items() if v=="sensible"}
    refcounts=Counter(refs.values())
    baseline_state={}
    for arm in ARMS:
        r=records[arm]
        exp=r["baseline"]
        bool_trace(exp)
        if r["configured_shadow"] is not None:
            bool_trace(r["configured_shadow"])
        labels=full_labels(frozen,arm)
        if r["version"]!=1 or r["private"] is not True or r["score_floor"]!=0.05:
            # 0.05 serialized as an f64 by the Rust contract.
            raise ValueError("incompatible replay")
        gated,ungated={},{}

        def append(span,label,item):
            if span[0] not in bounds or span[1] not in bounds or span[0]>=span[1]:
                raise ValueError("invalid source range")
            rowbook.setdefault((span,arm,label),[]).append(item)

        for column,dst in [("gated",gated),("ungated",ungated)]:
            for n in r[column]:
                p=tuple(n["utf8"])
                key=(p,n["label"])
                if n["label"] not in labels or key in dst or not f32(0.05)<=f32(n["score"])<=1:
                    raise ValueError("invalid experimental neural candidates")
                dst[key]=f32(n["score"])
        if any(ungated.get(k,-1)<v for k,v in gated.items()):
            raise ValueError("count gate outside ungated list")
        lab=defaultdict(list)
        count_deltas=Counter()
        for key,score in ungated.items():
            geom,label=key
            g=gated.get(key)
            state=status(geom,refs)
            lab[label].append((g,score,state,geom))
            append(geom,label,{"stage":"detected_at_or_above_floor","gated_score":g,
                "ungated_score":score,"count_gate_changes_maximum":g!=score,
                "admitted_for_native_baseline":g is not None and g>=f32(0.30)})
            if score>=f32(0.30) and (g is None or g<f32(0.30)):
                count_deltas[state]+=1
        hist={}; grid={}; errors={}
        for label in sorted(labels-NON_SHARE_LABELS):
            data=lab[label]
            # Do not divulge whether a possibly revealing rare native class
            # occurred at all. The closed queried-label inventory is public.
            if len(data)<5:
                continue
            h={}
            arr={}
            for scope,pos in [("gated",0),("ungated",1)]:
                result=Counter()
                valid=[]
                for x in data:
                    z=x[pos]
                    if z is None:continue
                    valid.append((z,x[2],x[3]))
                    result[x[2],min(19,int(z*20))]+=1
                h[scope]={k:[band(result.get((k,i),0)) for i in range(1,20)]
                    for k in ("exact_positive","exact_negative","within_negative","partial_or_ambiguous","ambiguous","unannotated")}
                arr[scope]=[
                    [band(sum(score>=f32(t) and verdict=="exact_positive" for score,verdict,_ in valid)),
                     band(sum(score>=f32(t) and verdict in {"exact_negative","within_negative"} for score,verdict,_ in valid)),
                     band(sum(score>=f32(t) and verdict not in {"exact_positive","exact_negative","within_negative"} for score,verdict,_ in valid))]
                    for t in CUTOFFS
                ]
            hist[label]=h; grid[label]=arr
            # Sensitivity is annotated, native label correctness is not.
            wanted={x[3] for x in data if x[2]=="exact_positive"}
            errors[label]={"high_score_negative":band(sum(x[0] is not None and x[0]>=f32(.75)
                    and x[2] in {"exact_negative","within_negative"} for x in data)),
                "low_score_positive":band(sum(x[0] is not None and x[0]<f32(.30)
                    and x[2]=="exact_positive" for x in data)),
                "support_exact_positive":band(len(wanted))}
        stage_sets={k:set() for k in ("neural","admitted","reconciled","final_nemo","plan","review")}
        stage_sets["neural"].update(p for (p,_),s in gated.items() if s>=f32(.30))
        traces=exp["nemo"]
        seen_seeds={}
        for d in [traces["_seed_detection_result"],*traces["_regex_detection_results"]]:
            for o in d["observations"]:
                p=stage_geometry(o,offsets)
                ref=(d["detection_result_id"],o["observation_id"])
                if ref in seen_seeds:raise ValueError("duplicate native observation")
                seen_seeds[ref]=(p,o["label"])
                append(p,o["label"],{"stage":"seed","source":o["source_instance"],
                    "route":o["admission_route"],"native_score":o["native_score"]})
        for o in traces["_admission_results"]["results"]:
            p,label=seen_seeds[o["observation_ref"]["detection_result_id"],o["observation_ref"]["observation_id"]]
            append(p,label,{"stage":"admission","decision":o["status"],"effective_label":o["effective_label"],"reason":o["reason"]})
        for stage,entities in [
            ("admitted",traces["_admitted_candidates"]["candidates"]),
            ("reconciled",traces["_reconciled_candidates"]["candidates"]),
            ("final_nemo",exp["final_entities"]),
        ]:
            for c in entities:
                p=stage_geometry(c,offsets)
                stage_sets[stage].add(p)
                append(p,c["label"],{"stage":stage,"source":c.get("source"),"lineage":c.get("lineage")})
        product=exp["product"]
        rule_atoms=defaultdict(set)
        other_atoms=set()
        for item in product.get("automatic",[]): 
            p=interval(item)
            stage_sets["plan"].add(p)
            append(p,item["category"],{"stage":"plan","group":item["group"],"source":item["source"]})
            (rule_atoms[item["category"]] if item["source"]=="rule" else other_atoms).add(p)
        for o in product.get("rule_observations",[]):
            append(interval(o),o["category"],{"stage":"product_rule",**o})
        for c in product.get("mapping",[]):
            append(interval(c),c["native_label"],{"stage":"mapping",**c})
        reasons=Counter()
        for item in product.get("pending",[]):
            p=interval(item)
            append(p,item["category"],{"stage":"mandatory_review",**item})
            reasons[item["reason"]]+=1
            stage_sets["review"].add(p)
        baseline_state[arm]=stage_sets
        coverage_by_stage={}
        for name,spans in {**stage_sets,"plan_or_review":stage_sets["plan"]|stage_sets["review"]}.items():
            if product["status"]!="review_ready" and name in {"plan","review","plan_or_review"}:
                coverage_by_stage[name]=None
            else:
                m=merge(spans)
                coverage_by_stage[name]=grouped_counts(Counter(coverage(m,p) for p in positive))
        stage_losses={}
        for upstream,downstream in [("neural","admitted"),("admitted","reconciled"),("reconciled","final_nemo")]:
            x,y=map(merge,(stage_sets[upstream],stage_sets[downstream]))
            stage_losses[upstream+"_to_"+downstream]=grouped_counts(Counter(
                coverage(x,p)+"_to_"+coverage(y,p) for p in positive))
        contrib={}
        u=merge(set().union(*rule_atoms.values(),other_atoms))
        for family,spans in sorted(rule_atoms.items()):
            v=merge(set().union(*[v for k,v in rule_atoms.items() if k!=family],other_atoms))
            contrib[family]={"plan_ranges":band(len(spans)),
                "negative_ranges":band(sum(status(p,refs) in {"exact_negative","within_negative"} for p in spans)),
                "marginal_full_plan_projection":band(sum(coverage(u,p)=="complete" and coverage(v,p)!="complete" for p in positive))}
        stages["label_statistics"][arm]={"bins":hist,"counting":"unique_geometry_per_label","floor":0.05}
        curves={}
        for scope,candidates in [("gated",gated),("ungated",ungated)]:
            curves[scope]=[]
            for t in CUTOFFS:
                geometry=merge([p for (p,_),s in candidates.items() if s>=f32(t)])
                curves[scope].append(grouped_counts(Counter(coverage(geometry,p) for p in positive)))
        stages["threshold_analysis"][arm]={"points":list(CUTOFFS),"columns":["exact_positive","confirmed_negative","other"],
            "counts":grid,"annotated_untyped_coverage_curve":curves,"not_a_ground_truth_for_label_class":True}
        stages["schema_comparison"][arm]={"windows":band(r["windows"]),"review_state":product["status"],
            "annotated_sensitivity":grouped_counts(refcounts),"mandatory_review_by_reason":grouped_counts(reasons),
            "positive_coverage_by_stage":coverage_by_stage,"export":"not_attempted"}
        optional_rules={}
        allow={"siret_labelled","siren_or_rcs_labelled","case_id_labelled","address_domicile","address_number_postcode"}
        for ident,shadow in r["optional_rule_shadows"].items():
            if ident not in allow:raise ValueError("unknown shadow experiment")
            alt=shadow["product"]
            status_key=alt["status"]
            summary={"removed_rule_matches":band(shadow["matched_and_removed"]),"status":status_key}
            if status_key=="review_ready" and product["status"]=="review_ready":
                x=merge(stage_sets["plan"]|stage_sets["review"])
                y=merge([interval(s) for s in alt["automatic"]+alt["pending"]])
                summary["positive_plan_or_review_transitions"]=grouped_counts(Counter(
                    coverage(x,p)+"_to_"+coverage(y,p) for p in positive))
                original=set((interval(p),p["reason"]) for p in product["pending"])
                counter=set((interval(p),p["reason"]) for p in alt["pending"])
                summary["added_reviews"]=grouped_counts(Counter(status(p,refs) for p,_ in counter-original))
                summary["removed_reviews"]=grouped_counts(Counter(status(p,refs) for p,_ in original-counter))
                base_plan=set(interval(q) for q in product["automatic"])
                shadow_plan=set(interval(q) for q in alt["automatic"])
                summary["added_plan_ranges"]=grouped_counts(Counter(status(p,refs) for p in shadow_plan-base_plan))
                summary["removed_plan_ranges"]=grouped_counts(Counter(status(p,refs) for p in base_plan-shadow_plan))
            optional_rules[ident]=summary
        stages["rule_contributions"][arm]={"observation_level":"product_rule_source_and_category",
            "category_projection_not_causal":True,"retained_rule_categories":contrib,
            "optional_rule_one_at_a_time_shadows":optional_rules,
            "scope_limit":"no guard, export, or mandatory rule disabled; other mechanisms not independently ablated"}
        stages["error_patterns"][arm]={"flags_by_label":errors,"annotation_exhaustive":False,
            "exact_label_quality":"unavailable_without_typed_reference"}
        stages["count_gate_analysis"][arm]={"zero_count_windows":band(r["count_gate_zero_windows"]),
            "candidates_lost_at_0_30":grouped_counts(count_deltas)}
        stages["stage_losses"][arm]={"annotated_coverage_transitions":stage_losses,
            "invalid_grounding_positions_at_0_30":grouped_counts(r.get("grounding_invalid_positions",{})),
            "source_or_surface_not_shared":True}
        if r["configured_shadow"] is not None:
            configured=r["configured_shadow"]
            for field in ("_regex_detection_results","_regex_validation_trace"):
                if configured["nemo"][field]!=exp["nemo"][field]:
                    raise ValueError("configured policy affected independent regex evidence")
            geometry=[stage_geometry(c,offsets) for c in configured["final_entities"]]
            baseline_final=merge(stage_sets["final_nemo"])
            new_final=merge(geometry)
            stages["stage_losses"][arm]["configured_shadow_final_nemo"]=grouped_counts(Counter(
                coverage(baseline_final,p)+"_to_"+coverage(new_final,p) for p in positive))
            for c in configured["final_entities"]:
                append(stage_geometry(c,offsets),c["label"],{"stage":"configured_shadow_final_nemo","source":c["source"]})
        stages["performance"][arm]={"cpu_backend":True,"inference_or_capture":timings.get(arm,{}),
            "replay_elapsed_ms":r["timing_ms"]["replay_total"],
            "timing_split_limit":"capture_includes_sessions_assets_and_seal"}

    misses=[]
    covered=[merge(baseline_state[a]["neural"]) for a in ARMS]
    for g,v in refs.items():
        if v=="sensible" and all(coverage(m,g)=="absent" for m in covered):
            misses.append(g)
            for a in ARMS:append_ref_only(rowbook,g,a)
    stages["error_patterns"]["cross_schema"]={
        "annotated_sensitive_absent_from_all_neural":band(len(misses)),
        "unannotated_mentions_missed_by_every_engine_are_not_measurable_automatically":True}
    private=output/"PRIVE_NE_PAS_PARTAGER"
    aggr=output/".agreges-en-preparation"
    private.mkdir(); aggr.mkdir()
    with (private/"occurrences.csv").open("x",encoding="utf-8-sig",newline="") as f:
        w=csv.writer(f)
        w.writerow(["start_utf8","end_utf8","schema","label","surface","contexte","annotation","observations_json"])
        for (span,arm,label),items in sorted(rowbook.items()):
            a,b=span
            w.writerow([a,b,arm,cell(label),cell(body[a:b].decode()),cell(context(body,span)),status(span,refs),
                cell(json.dumps(items,ensure_ascii=False,separators=(",",":")))])
    make_html(private/"occurrences.html",body,rowbook,refs)
    for artifact in REPORT_FILES:
        envelope={"version":1,"aggregate_only":True,"human_identity_decisions":"not_loaded",
            "export":"not_attempted","counts":"0 exact; otherwise 5-wide bands, low counts grouped",
            "data":stages[artifact]}
        with (aggr/(artifact+".json")).open("x",encoding="utf-8") as f:
            json.dump(envelope,f,ensure_ascii=False,separators=(",",":"))
            f.write("\n")
    aggr.rename(output/"AGREGES_SEULEMENT")

def append_ref_only(rows,geom,arm):
    rows.setdefault((geom,arm,""),[]).append({"stage":"annotation_sensitive_absent_in_all_neural"})

def context(body,span):
    a,b=span
    return body[max(0,a-100):a].decode(errors="ignore")+" ⟦"+body[a:b].decode()+"⟧ "+body[b:b+100].decode(errors="ignore")

def cell(s):
    # Avoid formula execution when the private CSV is opened in Excel.
    return ("'"+s) if s.lstrip()[:1] in {"=","+","-","@"} or s[:1] in {"\t","\r","\n"} else s

def make_html(path,body,rows,refs):
    with path.open("x",encoding="utf-8") as f:
        f.write("""<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'none'; form-action 'none'; base-uri 'none'">
<title>PseudoCraft – revue locale privée</title>
<style>body{font:1rem system-ui;max-width:85rem;margin:auto;padding:1rem}li{margin:1rem 0}pre{white-space:pre-wrap;overflow-wrap:anywhere}input{min-width:16rem}</style>
<h1>Revue locale • ne pas partager</h1><p>Aucun export validé. Les occurrences non annotées ne sont pas des faux positifs.</p>
<label>Rechercher dans les occurrences <input id="q" type="search"></label><ul id="rows">""")
        for (span,arm,label),items in sorted(rows.items()):
            title=f"{arm} · {label} · {status(span,refs)} · {span[0]}:{span[1]}"
            payload=json.dumps(items,ensure_ascii=False,indent=2)
            f.write(f"<li><details><summary>{escape(title)}</summary><p>{escape(context(body,span))}</p><pre>{escape(payload)}</pre></details></li>")
        f.write("""</ul><script>
const q=document.getElementById('q');
q.addEventListener('input',()=>{ const s=q.value.toLocaleLowerCase(); for(const row of document.querySelectorAll('#rows>li')) row.hidden=!row.textContent.toLocaleLowerCase().includes(s); });
</script>""")
