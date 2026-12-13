"""Add observed owner consistency to the unchanged v1 acceptance gates."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import sys

_v1_dir = str(Path(__file__).resolve().parents[1] / "legal-fr-acceptance")
sys.path.insert(0, _v1_dir)
try:
    from validate_execution import FROZEN_CANDIDATE_SHA, arms, load, require

    _v1_spec = importlib.util.spec_from_file_location(
        "legal_acceptance_v1_compare", Path(_v1_dir) / "compare.py",
    )
    _v1 = importlib.util.module_from_spec(_v1_spec)
    _v1_spec.loader.exec_module(_v1)
finally:
    sys.path.remove(_v1_dir)
LIMITS, analyze, count = _v1.LIMITS, _v1.analyze, _v1.count


LONG = {"ACC-01", "ACC-02", "ACC-03"}
PAIR_KEYS = (
    "pairs", "same_gold", "distinct_gold", "correct_same", "correct_distinct",
    "false_merge", "false_split", "unobserved_same", "unobserved_distinct",
)
SCORING_SCOPE = "actual exported aliases with proven canonical owners, compared across annotated nominal forms"


def pair_counts(entry):
    row = {key: count(entry, key) for key in PAIR_KEYS}
    if row["pairs"] != row["same_gold"] + row["distinct_gold"]:
        raise ValueError("Invalid pair denominator")
    if row["same_gold"] != row["correct_same"] + row["false_split"] + row["unobserved_same"]:
        raise ValueError("Invalid same-owner partition")
    if row["distinct_gold"] != row["correct_distinct"] + row["false_merge"] + row["unobserved_distinct"]:
        raise ValueError("Invalid distinct-owner partition")
    return row


def add_identity_evidence(arm, docs, expected):
    identity = {}
    failures = arm["failures"]
    for doc in docs:
        id_ = doc["id"]
        ref = expected[id_]
        row = identity[id_] = {"reference": ref, "observed": None}
        if "identity_reference" in doc and doc["identity_reference"] != ref:
            failures.append(f"{id_}: inconsistent identity denominator")
            continue
        if not (doc["completed"] and doc["exported"] and doc["restored_exact"]):
            continue
        trace = doc.get("owner_consistency")
        if not trace or doc.get("identity_reference") != ref:
            failures.append(f"{id_}: no canonical owner observation after export")
            continue
        scopes = {k: pair_counts(trace[k]) for k in ("all", "cross_form", "different_graphy")}
        row["observed"] = scopes
        if scopes["all"]["false_merge"]:
            failures.append(f"{id_}: canonical owner false merge")
        cross = scopes["cross_form"]
        if cross["false_split"]:
            failures.append(f"{id_}: confirmed owner split across nominal forms")
        if id_ in LONG and cross["correct_same"] + cross["false_split"] == 0:
            failures.append(f"{id_}: no observable same-owner pair across nominal forms")
    arm["identity_v2_by_document"] = identity
    arm["identity_metric_scope"] = SCORING_SCOPE
    arm["all_checks_pass"] = not failures


def load_identity_reference(path):
    gold = json.loads(path.read_text(encoding="utf-8"))
    named = [s for s in gold["spans"] if s["status"] == "sensitive" and s["category"] in {"person", "organization"}]
    known = [s for s in named if s.get("identity")]
    return {
        "known_mentions": len(known),
        "ambiguous_mentions": sum(bool(s.get("possible_identities")) for s in named),
        "unannotated_owner_mentions": sum(not s.get("identity") and not s.get("possible_identities") for s in named),
        "distinct_known_identities": len({(s["category"], s["identity"]) for s in known}),
        "person_identities": len({s["identity"] for s in known if s["category"] == "person"}),
        "organization_identities": len({s["identity"] for s in known if s["category"] == "organization"}),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reports", type=Path, required=True)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--candidate-sha", default=FROZEN_CANDIDATE_SHA)
    parser.add_argument("--execution-verdict", type=Path, required=True)
    args = parser.parse_args()
    execution = load(args.execution_verdict)
    require(execution.get("infrastructure_complete") is True and
            execution.get("candidate_sha") == args.candidate_sha and
            execution.get("corpus_version") == 2, "Infrastructure verdict absent or not for this run")
    words = {p.stem: len(p.read_text(encoding="utf-8").split()) for p in args.corpus.glob("ACC-*.txt")}
    if set(words) != {f"ACC-{n:02}" for n in range(1, 7)}:
        raise SystemExit("Expected exactly the six frozen v2 documents")
    expected = {id_: load_identity_reference(args.corpus / f"{id_}.json") for id_ in words}
    digest = hashlib.sha256((args.corpus / "manifest.json").read_bytes()).hexdigest()
    result = {"corpus_version": 2, "corpus_manifest_sha256": digest, "limits": LIMITS, "arms": {}}
    for arm, (sha, profile) in arms(args.candidate_sha).items():
        try:
            proof = json.loads((args.reports / f"{arm}.provenance.json").read_text(encoding="utf-8-sig"))
            report = json.loads((args.reports / f"{arm}.json").read_text(encoding="utf-8-sig"))
            if (proof["corpus_version"], proof["engine_sha"], proof["name"], proof["profile"], proof["corpus_manifest_sha256"]) != (2, sha, arm, profile, digest):
                raise ValueError("unexpected revision, profile or corpus")
            if (report["version"], report["git_sha"], report["profile"]) != (2, sha, profile):
                raise ValueError("unexpected v2 native report")
            row = analyze(report, words)
            add_identity_evidence(row, report["documents"], expected)
            result["arms"][arm] = row
        except (OSError, KeyError, TypeError, ValueError) as error:
            result["arms"][arm] = {"all_checks_pass": False, "failures": [str(error)]}
    result["candidate_sha"] = args.candidate_sha
    result["ui_product_verdict"] = execution["ui_verdict"]
    result["reg04_pass"] = execution["reg04_pass"]
    result["functional_candidate_pass"] = (result["arms"]["s2-candidate"]["all_checks_pass"]
                                          and execution["ui_verdict"] == "pass"
                                          and execution["reg04_pass"] is True)
    result["comparative_reports_complete"] = all("document_count" in arm for arm in result["arms"].values())
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print("| Profil v2 | Exports exacts | Précision | Rappel | Couverture | Verdict |")
    print("|---|---:|---:|---:|---:|---|")
    for arm, row in result["arms"].items():
        restored = row.get("counts_at_available_stages", {}).get("restored", "—")
        stats = [row.get(k, "—") for k in (
            "precision_exact_pct_on_measured", "recall_exact_pct_on_measured", "sensitive_full_pct_on_measured"
        )]
        print("|", arm, f"| {restored}/{len(words)} |", " | ".join(map(str, stats)),
              "|", "PASS" if row["all_checks_pass"] else "FAIL", "|")
    if not result["comparative_reports_complete"]:
        return 1
    return 0 if result["functional_candidate_pass"] else 42


if __name__ == "__main__":
    sys.exit(main())
