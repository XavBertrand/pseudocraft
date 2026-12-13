"""Compare four frozen engine arms; the product acceptance verdict fails closed."""
import argparse
import hashlib
import json
from pathlib import Path
import sys

from validate_execution import FROZEN_CANDIDATE_SHA, arms, load, require

# Proposed MVP contract for this frozen legal corpus, not model parameters.
# Determined before reading an engine result; changing it requires review.
LIMITS = {
    "precision_exact_pct": 85,
    "recall_exact_pct": 80,
    "sensitive_full_pct": 98,
    "max_decisions_per_1000_words": 12,
    "short_document_decision_allowance": 6,
}


def count(obj, key):
    value = obj[key]
    if type(value) is not int or value < 0:
        raise ValueError(f"Invalid counter: {key}")
    return value


def ratio(a, b):
    return round(a * 100 / b, 2) if b else None


def analyze(report, words):
    docs = report["documents"]
    if {r["id"] for r in docs} != set(words) or len(docs) != len(words):
        raise ValueError("Missing or repeated acceptance documents")
    totals = dict.fromkeys((
        "reported", "gold", "tp_predictions", "tp_reference", "sensitive",
        "fully_protected", "critical", "critical_protected", "ready", "exported",
        "restored", "decisions", "active", "gestures_historical_upper_bound",
        "gestures_additional_upper_bound", "common_name_false_positives", "preserve_touched",
        "identity_false_merges", "identity_false_splits",
    ), 0)
    errors, blocked, durations = [], [], []
    for doc in docs:
        id_ = doc["id"]
        ready = doc["completed"] is True
        exported = doc["exported"] is True
        restored = doc["restored_exact"] is True
        totals["ready"] += ready
        totals["exported"] += exported
        totals["restored"] += restored
        if not (ready and exported and restored):
            blocked.append({"id": id_, "stage": doc.get("failed_stage", "not_completed")})
        for dest, key, src in (
            ("reported", "reported", "detection"), ("gold", "gold_sensitive", "detection"),
            ("tp_predictions", "predictions_exact_correct", "detection"),
            ("tp_reference", "gold_exact_correct", "detection"),
            ("sensitive", "sensitive_total", "output_coverage"),
            ("fully_protected", "sensitive_complete", "output_coverage"),
            ("critical", "critical_total", "output_coverage"),
            ("critical_protected", "critical_complete", "output_coverage"),
            ("preserve_touched", "explicit_non_sensitive_touched", "output_coverage"),
            ("identity_false_merges", "false_merge", "repeated_surface_alias_pairs"),
            ("identity_false_splits", "false_split", "repeated_surface_alias_pairs"),
            ("gestures_historical_upper_bound", "historical_grouping_savings_upper_bound", "review_gestures"),
            ("gestures_additional_upper_bound", "new_oracle_supported_savings_upper_bound", "review_gestures"),
            ("common_name_false_positives", "person_false_positive_common_roles", "detection"),
        ):
            if key in doc.get(src, {}):
                totals[dest] += count(doc[src], key)
        for dest, key in (("decisions", "mandatory_decisions"), ("active", "active_substitutions")):
            if key in doc:
                totals[dest] += count(doc, key)
        durations.append({k: doc.get(k) for k in ("inspect_ms", "prepare_review_ms", "prepare_substitutions_ms")})
        budget = max(LIMITS["short_document_decision_allowance"], LIMITS["max_decisions_per_1000_words"] * words[id_] // 1000)
        if "mandatory_decisions" in doc and count(doc, "mandatory_decisions") > budget:
            errors.append(f"{id_}: review budget exceeded")
        if not (ready and exported and restored):
            continue
        count(doc, "mandatory_decisions")
        d, o, a = (doc[k] for k in ("detection", "output_coverage", "repeated_surface_alias_pairs"))
        if not count(d, "reported") or not count(d, "gold_sensitive"):
            errors.append(f"{id_}: detection evidence missing")
        if count(doc, "active_substitutions") == 0:
            errors.append(f"{id_}: no active substitutions")
        if not count(o, "critical_total") or count(o, "critical_complete") != count(o, "critical_total"):
            errors.append(f"{id_}: critical sensitive data not fully protected")
        if not count(o, "sensitive_total") or count(o, "sensitive_complete") * 100 < LIMITS["sensitive_full_pct"] * count(o, "sensitive_total"):
            errors.append(f"{id_}: full sensitive coverage below acceptance floor")
        if count(o, "explicit_non_sensitive_touched"):
            errors.append(f"{id_}: explicit preservation violated")
        if count(a, "false_merge"):
            errors.append(f"{id_}: false identity merge found")
    if blocked:
        errors.append("At least one document did not complete preparation, export and exact restoration")
    for numerator, denominator in (
        ("tp_predictions", "reported"), ("tp_reference", "gold"),
        ("fully_protected", "sensitive"), ("critical_protected", "critical")
    ):
        if totals[numerator] > totals[denominator]:
            raise ValueError("Invalid metric denominator")
    precision = ratio(totals["tp_predictions"], totals["reported"])
    recall = ratio(totals["tp_reference"], totals["gold"])
    complete = ratio(totals["fully_protected"], totals["sensitive"])
    for key, n, d in (
        ("precision_exact_pct", "tp_predictions", "reported"),
        ("recall_exact_pct", "tp_reference", "gold"),
        ("sensitive_full_pct", "fully_protected", "sensitive"),
    ):
        if not totals[d] or totals[n] * 100 < totals[d] * LIMITS[key]:
            errors.append(f"{key}: acceptance floor not met")
    return {
        "document_count": len(words), "counts_at_available_stages": totals,
        "blocked_documents": blocked, "failures": errors, "all_checks_pass": not errors,
        "precision_exact_pct_on_measured": precision, "recall_exact_pct_on_measured": recall,
        "sensitive_full_pct_on_measured": complete, "timing_by_document_ms": durations,
        "identity_metric_scope": "repeated same surface; unlike forms not scored",
        "native_review_gestures_scope": "oracle model, not human or UI measurement",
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
            execution.get("corpus_version") == 1, "Infrastructure verdict absent or not for this run")
    words = {p.stem: len(p.read_text(encoding="utf-8").split()) for p in args.corpus.glob("ACC-*.txt")}
    if len(words) not in (5, 6):
        raise SystemExit("Unexpected corpus size")
    digest = hashlib.sha256((args.corpus / "manifest.json").read_bytes()).hexdigest()
    result = {"corpus_manifest_sha256": digest, "limits": LIMITS, "arms": {}}
    for arm, (sha, profile) in arms(args.candidate_sha).items():
        try:
            provenance = json.loads((args.reports / f"{arm}.provenance.json").read_text(encoding="utf-8-sig"))
            report = json.loads((args.reports / f"{arm}.json").read_text(encoding="utf-8-sig"))
            if (provenance["engine_sha"], provenance["name"], provenance["profile"], provenance["corpus_manifest_sha256"]) != (sha, arm, profile, digest):
                raise ValueError("unexpected revision, profile or corpus")
            if report["profile"] != profile or report["version"] != 1 or report["git_sha"] != sha:
                raise ValueError("unexpected native report schema")
            result["arms"][arm] = analyze(report, words)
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
    print("| Profil | Exports exacts | Précision | Rappel | Couverture | Verdict |")
    print("|---|---:|---:|---:|---:|---|")
    for arm, row in result["arms"].items():
        c = row.get("counts_at_available_stages", {})
        print("|", arm, f"| {c.get('restored', '—')}/{len(words)} |",
              f"{row.get('precision_exact_pct_on_measured', '—')} |",
              f"{row.get('recall_exact_pct_on_measured', '—')} |",
              f"{row.get('sensitive_full_pct_on_measured', '—')} |",
              f"{'PASS' if row['all_checks_pass'] else 'FAIL'} |")
    if not result["comparative_reports_complete"]:
        return 1  # Cannot evaluate the comparator or trust its evidence.
    return 0 if result["functional_candidate_pass"] else 42  # Observed product failure.


if __name__ == "__main__":
    sys.exit(main())
