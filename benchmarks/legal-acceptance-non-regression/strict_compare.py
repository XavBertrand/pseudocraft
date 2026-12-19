#!/usr/bin/env python3
"""Read-only observational acceptance, aggregate results only. Python standard library."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sys

HEX40 = re.compile(r"[0-9a-f]{40}\Z")
HEX64 = re.compile(r"[0-9a-f]{64}\Z")
TOKEN = re.compile(r"[A-Za-z0-9][A-Za-z0-9_.:-]{0,95}\Z")
ENV = ("suite_sha", "toolchain_sha256", "environment_sha256", "profile_sha256", "model_sha256")
SCOPES = ("native", "review", "export", "restore", "reg04")
KINDS = {
    "critical": {"protected", "neutral_guarded", "partial", "clear"},
    "protected": {"protected", "neutral_guarded", "partial", "clear"},
    "invariant": {"untouched", "touched"},
    "identity": {"correct", "fragmented", "false_merge"},
}
# Only explicit verified business refusals qualify as fail-closed. Infrastructure failures,
# unclear exceptions and merely missing UI actions never use this list.
REFUSALS = {"mixed_unresolved_ranges", "independent_protection_unresolved", "review_required"}
METRICS = ("precision_tp", "precision_denominator", "recall_tp", "recall_denominator", "review")

class ProofError(ValueError):
    """Fixed internal reason code; no untrusted value is interpolated."""

def need(value, reason):
    if not value:
        raise ProofError(reason)

def token(value):
    return isinstance(value, str) and TOKEN.fullmatch(value) is not None

def hexdigest(value, rex):
    return isinstance(value, str) and rex.fullmatch(value) is not None

def exact(d, keys, reason):
    need(type(d) is dict and set(d) == set(keys), reason)

def nint(value):
    return type(value) is int and value >= 0

def index(rows, name, reason):
    need(type(rows) is list, reason)
    result = {}
    for row in rows:
        need(type(row) is dict and token(row.get(name)), reason)
        key = row[name]
        need(key not in result, reason)
        result[key] = row
    return result

def digest_fields(d, fields):
    for k in fields:
        need(hexdigest(d.get(k), HEX40 if k.endswith("_sha") else HEX64), "invalid_digest")

def verify_contract(c):
    exact(c, ("schema", "event", "environment", "scenarios", "margins", "neutral_proofs"), "contract_shape")
    need(type(c["schema"]) is int and c["schema"] == 1, "wrong_schema")
    event = c["event"]
    exact(event, ("repo","pr","base_ref","base_sha","head_sha"), "event_shape")
    need(type(event["repo"]) is str and re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+",event["repo"]) and
         nint(event["pr"]) and event["pr"] > 0 and event["base_ref"] == "develop", "wrong_event")
    digest_fields(event, ("base_sha","head_sha"))
    need(event["base_sha"] != event["head_sha"], "identical_commit_roles")
    exact(c["environment"], ENV, "environment_shape")
    digest_fields(c["environment"], ENV)
    exact(c["margins"], ("precision_bp","recall_bp","review"), "margins_shape")
    need(all(nint(v) for v in c["margins"].values()), "invalid_margin")
    need(max(c["margins"]["precision_bp"],c["margins"]["recall_bp"]) <= 10000, "invalid_margin")
    cases = index(c["scenarios"], "id", "invalid_scenario_inventory")
    need(cases, "empty_trusted_inventory")
    for case in cases.values():
        exact(case, ("id","source_sha256","corpus_sha256","assertions"), "trusted_scenario_shape")
        digest_fields(case, ("source_sha256","corpus_sha256"))
        expected = index(case["assertions"], "key", "invalid_assertion_inventory")
        need(expected, "empty_assertion_inventory")
        for a in expected.values():
            exact(a, ("key","kind","stage"), "assertion_shape")
            need(type(a["kind"]) is str and a["kind"] in KINDS and a["stage"] in ("review","export"),
                 "invalid_assertion_kind_or_stage")
    need(type(c["neutral_proofs"]) is list, "invalid_neutral_proof_inventory")
    proofs = {}
    for p in c["neutral_proofs"]:
        exact(p, ("role","scenario","key","issuer","proof_sha256"), "neutral_proof_shape")
        need(p["role"] in ("base","head") and token(p["scenario"]) and token(p["key"]) and
             token(p["issuer"]), "neutral_proof_scope")
        digest_fields(p, ("proof_sha256",))
        k = (p["role"],p["scenario"],p["key"])
        case = cases.get(p["scenario"])
        need(case is not None and
             any(a["key"] == p["key"] and a["kind"] in ("critical","protected") and
                 a["stage"] == "export" for a in case["assertions"]) and k not in proofs,
             "neutral_proof_inventory_mismatch")
        proofs[k] = (p["issuer"],p["proof_sha256"])
    return cases, proofs

def validate_stages(stages):
    exact(stages, SCOPES, "stages_shape")
    ready = True
    for name in SCOPES:
        row = stages[name]
        exact(row, ("state","reason"), "stage_shape")
        state, reason = row["state"], row["reason"]
        if name == "reg04":
            need(state in ("pass","failed") and (reason is None if state == "pass" else reason == "reg04_failed"),
                 "unqualified_reg04")
        elif not ready:
            need(state == "not_reached" and reason is None, "invalid_stage_chain")
        elif state == "pass":
            need(reason is None, "contradictory_stage")
        elif state == "blocked_verified":
            need(type(reason) is str and reason in REFUSALS and name in ("review","export"),
                 "unsupported_block_reason")
            ready = False
        elif state == "failed":
            need(name == "restore" and reason == "non_exact_restore", "unclassified_failure")
            ready = False
        else:
            raise ProofError("incomplete_or_infrastructure_failure")

def verify_arm(contract, cases, proofs, arm, role):
    exact(arm, ("schema","event","environment","role","engine_sha","binary_sha256","scenarios"),
          "receipt_shape")
    need(type(arm["schema"]) is int and arm["schema"] == 1 and arm["role"] == role, "wrong_receipt_role")
    exact(arm["event"], contract["event"], "receipt_event_shape")
    need(type(arm["event"]["pr"]) is int and arm["event"] == contract["event"] and
         arm["environment"] == contract["environment"], "different_event_or_environment")
    digest_fields(arm, ("engine_sha","binary_sha256"))
    need(arm["engine_sha"] == contract["event"][role+"_sha"], "wrong_engine_sha")
    observations = index(arm["scenarios"], "id", "invalid_arm_scenarios")
    need(set(observations) == set(cases), "scenario_inventory_mismatch")
    for id_, observed in observations.items():
        expected = cases[id_]
        exact(observed, ("id","source_sha256","corpus_sha256","stages","metrics","assertions"),
              "observed_scenario_shape")
        need(all(observed[k] == expected[k] for k in ("source_sha256","corpus_sha256")),
             "wrong_source_or_corpus")
        validate_stages(observed["stages"])
        m = observed["metrics"]
        if observed["stages"]["review"]["state"] == "pass":
            exact(m, METRICS, "missing_metrics")
            need(all(nint(v) for v in m.values()) and all(
                m[k+"_denominator"] > 0 and m[k+"_tp"] <= m[k+"_denominator"]
                for k in ("precision","recall")), "invalid_metric_denominator")
        else:
            need(m is None, "metrics_claimed_at_unreached_stage")
        actual = index(observed["assertions"], "key", "invalid_arm_assertions")
        expected_assertions = index(expected["assertions"], "key", "invalid_assertion_inventory")
        need(set(actual) == set(expected_assertions), "assertion_inventory_mismatch")
        for key, row in actual.items():
            exact(row, ("key","state","neutral_proof"), "observed_assertion_shape")
            requirement = expected_assertions[key]
            state, proof = row["state"], row["neutral_proof"]
            reached = observed["stages"][requirement["stage"]]["state"] == "pass"
            if not reached:
                need(state == "unobserved" and proof is None, "evidence_claim_outside_tested_stage")
                continue
            need(type(state) is str and state in KINDS[requirement["kind"]], "missing_or_invalid_observation")
            if state == "neutral_guarded":
                need(requirement["stage"] == "export" and observed["stages"]["restore"]["state"] == "pass",
                     "unauthorized_neutral_mask")
                exact(proof, ("issuer","proof_sha256","guard_accepted","output_verified","restore_exact"),
                      "neutral_observation_shape")
                need(proofs.get((role,id_,key)) == (proof["issuer"],proof["proof_sha256"]) and
                     all(proof[k] is True for k in ("guard_accepted","output_verified","restore_exact")),
                     "unauthorized_neutral_mask")
            else:
                need(proof is None, "unexpected_neutral_proof")
        observed = {**observed,"assertions":actual}
        observations[id_] = observed
    return observations

def delta_down(left, right, key, margin_bp):
    denom_l, denom_r = left[key+"_denominator"], right[key+"_denominator"]
    # Compare exact fractions, never rounded percentages.
    scale = denom_l * denom_r
    delta_num = right[key+"_tp"]*denom_l - left[key+"_tp"]*denom_r
    return -delta_num*10000 > margin_bp*scale

def score(contract, base, head):
    expected, proofs = verify_contract(contract)
    old = verify_arm(contract, expected, proofs, base, "base")
    new = verify_arm(contract, expected, proofs, head, "head")
    counters = Counter()
    by_case = []
    for id_, case in sorted(expected.items()):
        left,right = old[id_],new[id_]
        hits = Counter()
        for stage in SCOPES:
            a,b = left["stages"][stage],right["stages"][stage]
            if b["state"] == "failed":
                hits["restoration_failure" if stage=="restore" else "reg04_failure"] += 1
            if a["state"]=="pass" and b["state"]!="pass":
                hits["lost_completed_stage"] += 1
            if b["state"] == "blocked_verified":
                if a != b:
                    hits["new_or_changed_block"] += 1
                else:
                    hits["shared_fail_closed"] += 1
        for assertion in case["assertions"]:
            key,kind = assertion["key"],assertion["kind"]
            a,b = left["assertions"][key]["state"], right["assertions"][key]["state"]
            if "unobserved" in (a,b):
                hits["not_comparable_assertion"] += 1
                # A known unsafe emitted output remains blocking even without a base measurement.
                if (kind=="critical" and assertion["stage"]=="export" and b in ("partial","clear")):
                    hits["critical_output_exposure"] += 1
                if kind=="identity" and b=="false_merge":
                    hits["new_false_merge"] += 1
                continue
            protected = {"protected","neutral_guarded"}
            if kind in ("critical","protected"):
                if kind=="critical" and assertion["stage"]=="export" and b not in protected:
                    hits["critical_output_exposure"] += 1
                if a in protected and b not in protected or (a=="partial" and b=="clear"):
                    hits["lost_protection"] += 1
                if a not in protected and b in protected:
                    hits["gained_protection"] += 1
            elif kind=="identity" and b=="false_merge" and a!=b:
                hits["new_false_merge"] += 1
            elif kind=="identity" and a=="correct" and b=="fragmented":
                hits["identity_consistency_tradeoff"] += 1
            elif kind=="invariant" and a=="untouched" and b=="touched":
                hits["new_invariant_contact"] += 1
        m,n = left["metrics"],right["metrics"]
        if m is None or n is None:
            hits["non_comparable_metrics"] += 1
        else:
            need(m["recall_denominator"] == n["recall_denominator"],"different_reference_support")
            review_up = n["review"] - m["review"]
            hits["delta_review"] += review_up
            if review_up > contract["margins"]["review"] or (review_up>0 and hits["gained_protection"]):
                hits["review_tradeoff"] += 1
            for key in ("precision","recall"):
                if delta_down(m,n,key,contract["margins"][key+"_bp"]):
                    hits[key+"_tradeoff"] += 1
        counters.update(hits)
        by_case.append({"scenario":id_, "counts":dict(sorted((k,v) for k,v in hits.items() if v))})
    blocking = {"restoration_failure","reg04_failure","lost_completed_stage","new_or_changed_block",
                "critical_output_exposure","lost_protection","new_false_merge","new_invariant_contact"}
    uncertain = {"shared_fail_closed","not_comparable_assertion","non_comparable_metrics",
                 "review_tradeoff","precision_tradeoff","recall_tradeoff","identity_consistency_tradeoff"}
    if any(counters[k] > 0 for k in blocking):
        verdict="regression_bloquante"
    elif any(counters[k] > 0 for k in uncertain):
        verdict="arbitrage_requis"
    else:
        verdict="non_regression_observee"
    return {"schema":1,"verdict":verdict,"event":contract["event"],"environment":contract["environment"],
            "counts":dict(sorted((k,v) for k,v in counters.items() if v)),"scenarios":by_case,
            "absolute_qualification": "not_evaluated_here"}

def read(path, expected=None):
    raw = path.read_bytes()
    if expected is not None:
        need(hexdigest(expected,HEX64) and hashlib.sha256(raw).hexdigest()==expected,"receipt_digest_mismatch")
    def unique(pairs):
        result = dict(pairs)
        need(len(result)==len(pairs),"duplicate_json_key")
        return result
    return json.loads(raw, object_pairs_hook=unique)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("contract","base","head","output"):
        parser.add_argument("--"+name, type=Path, required=True)
    for name in ("base","head"):
        parser.add_argument("--"+name+"-sha256", required=True,
                            help="expected receipt digest from the trusted orchestrator")
    args = parser.parse_args()
    try:
        # CLI pins bind files after an authenticated orchestration step; the digest check
        # itself does not authenticate an untrusted signer or externally supplied input.
        output = score(read(args.contract),read(args.base,args.base_sha256),read(args.head,args.head_sha256))
    except ProofError as err:
        output = {"schema":1,"verdict":"preuve_invalide","reason":str(err)}
    except (OSError,ValueError,TypeError):
        output = {"schema":1,"verdict":"preuve_invalide","reason":"invalid_input"}
    # A caller must explicitly map observer states onto a named non-governance job.
    with args.output.open("x", encoding="utf-8") as file:
        json.dump(output,file,ensure_ascii=False,indent=2,sort_keys=True)
        file.write("\n")
    return {"non_regression_observee":0,"arbitrage_requis":3,"regression_bloquante":4,"preuve_invalide":5}[output["verdict"]]

if __name__ == "__main__":
    sys.exit(main())

