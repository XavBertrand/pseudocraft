"""Validate observed scenario evidence separately from product thresholds."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

REFERENCE_SHA = "1aeb67545bd7e5f0f34f7b537db7d541a3f1343b"
FROZEN_CANDIDATE_SHA = "6f69bcc4d4b572995e11433fd6a0eb474b0d14f8"
SCENARIOS = {f"ACC-{index:02}" for index in range(1, 7)}
OUTCOMES = {"completed", "product_blocked", "infrastructure_error"}
PORTABLE_SCENARIOS = {
    1: ("ACC-01", "s2_offline_native_webview2", "legal-acceptance-webview.json"),
    2: ("ACC-02", "s2_offline_native_webview2_dense_v2", "legal-acceptance-v2-acc02-webview.json"),
}
PORTABLE_VERDICTS = {"pass", "product_failure"}
PORTABLE_FAILURES = {
    "application_refused_import", "replacement_preparation_refused",
    "approved_projection_has_no_replacements", "published_export_differs_from_preview",
    "source_modified", "critical_literal_remains", "restoration_refused",
    "restoration_not_exact", "mixed_unresolved_ranges",
}
HEX40 = re.compile(r"[0-9a-f]{40}")
HEX64 = re.compile(r"[0-9a-f]{64}")


def load(path):
    data = json.loads(path.read_text(encoding="utf-8-sig"))
    if not isinstance(data, dict):
        raise ValueError(f"{path.name}: expected an object")
    return data


def arms(candidate):
    if not HEX40.fullmatch(candidate):
        raise ValueError("An exact lowercase 40-hex candidate commit is required")
    return {
        "m8": (REFERENCE_SHA, "m8"),
        "s0": (REFERENCE_SHA, "s0"),
        "s2-develop": (REFERENCE_SHA, "s2"),
        "s2-candidate": (candidate, "s2"),
    }


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def bools(row, names):
    return tuple(row[name] if type(row[name]) is bool else None for name in names)


def validate_report(documents, report):
    require(report.get("execution_contract") == 1, "Wrong execution contract")
    require(isinstance(documents, list) and len(documents) == len(SCENARIOS),
            "Native report omitted or duplicated a scenario")
    require({d["id"] for d in documents} == SCENARIOS, "Unexpected native scenario inventory")
    for doc in documents:
        id_ = doc["id"]
        status = doc["execution_status"]
        require(status in OUTCOMES, f"{id_}: unknown execution status")
        require(status != "infrastructure_error", f"{id_}: native infrastructure failure")
        complete, exported, restored = bools(doc, ("completed", "exported", "restored_exact"))
        require(None not in (complete, exported, restored), f"{id_}: missing outcome evidence")
        require(complete == (status == "completed"), f"{id_}: contradictory outcome")
        require(not complete or (exported and restored), f"{id_}: incomplete successful export")
        require(not restored or exported, f"{id_}: restoration claimed without export")
        if complete:
            for field in ("detection", "output_coverage", "repeated_surface_alias_pairs", "review_gestures"):
                require(isinstance(doc.get(field), dict) and doc[field], f"{id_}: missing {field}")
            if report.get("version") == 2:
                require(isinstance(doc.get("identity_reference"), dict)
                        and isinstance(doc.get("owner_consistency"), dict),
                        f"{id_}: v2 owner evidence missing")
            for field in ("mandatory_decisions", "active_substitutions"):
                require(type(doc.get(field)) is int and doc[field] >= 0, f"{id_}: missing {field}")
        else:
            require(bool(doc.get("failed_stage")) and bool(doc.get("failure_kind")),
                    f"{id_}: product failure without an observed reason")
    require(report.get("execution_complete") is True, "Native execution not complete")
    require(report.get("all_documents_completed") is all(d["completed"] for d in documents),
            "Contradictory native summary")


def validate_ui(ui, version, candidate):
    id_, flow, _ = PORTABLE_SCENARIOS[version]
    require(ui.get("schema") == 1 and (ui.get("document"), ui.get("scenario")) == (id_, flow),
            "Missing expected real WebView2 scenario")
    require(ui.get("candidate_sha") == candidate, "UI evidence is not for the selected candidate")
    require(bool(HEX64.fullmatch(str(ui.get("application_sha256", "")))), "Portable binary hash missing")
    verdict = ui.get("verdict")
    require(verdict in PORTABLE_VERDICTS, "Unclassified or infrastructure-level Windows UI failure")
    if verdict == "pass":
        require(ui.get("passed") is True and ui.get("stage") == "complete"
                and ui.get("export_written") is True and ui.get("restoration_exact") is True,
                "UI claimed success without export and restoration")
    else:
        require(ui.get("passed") is False and ui.get("failure_reason") in PORTABLE_FAILURES,
                "UI product failure without a typed and known reason")
    return verdict


def validated_inputs(reports, corpus, candidate, version):
    digest = hashlib.sha256((corpus / "manifest.json").read_bytes()).hexdigest()
    permitted = {f"{arm}{suffix}" for arm in arms(candidate) for suffix in (".json", ".provenance.json")}
    permitted.add("reg04.json")
    require({p.name for p in reports.glob("*.json")} == permitted, "Missing or unexpected native reports")
    for arm, (sha, profile) in arms(candidate).items():
        proof = load(reports / f"{arm}.provenance.json")
        report = load(reports / f"{arm}.json")
        require((proof.get("engine_sha"), proof.get("name"), proof.get("profile"),
                 proof.get("corpus_manifest_sha256")) == (sha, arm, profile, digest),
                f"{arm}: wrong engine SHA, profile or corpus")
        require(proof.get("cpu_only") is True and proof.get("qwen") is False,
                f"{arm}: wrong execution policy")
        require((report.get("version"), report.get("git_sha"), report.get("profile")) ==
                (version, sha, profile), f"{arm}: wrong native report header")
        validate_report(report.get("documents"), report)
    reg = load(reports / "reg04.json")
    require(reg.get("execution_contract") == 1 and reg.get("git_sha") == candidate and reg.get("execution_status") in
            {"completed", "product_blocked"}, "REG-04 was skipped or not reliably evaluated")
    require(type(reg.get("passed")) is bool and
            reg["passed"] == (reg["execution_status"] == "completed"), "Inconsistent REG-04 result")
    require(reg["passed"] or bool(reg.get("failure_kind")), "REG-04 failure without reason")
    return reg["passed"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reports", type=Path, required=True)
    parser.add_argument("--ui", type=Path, required=True)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--candidate-sha", required=True)
    parser.add_argument("--version", type=int, choices=PORTABLE_SCENARIOS, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    verdict = {"candidate_sha": args.candidate_sha, "corpus_version": args.version,
               "infrastructure_complete": False, "ui_verdict": "not_evaluated", "reg04_pass": None}
    try:
        reg = validated_inputs(args.reports, args.corpus, args.candidate_sha, args.version)
        ui = validate_ui(load(args.ui), args.version, args.candidate_sha)
        verdict.update(infrastructure_complete=True, ui_verdict=ui, reg04_pass=reg)
    except (OSError, KeyError, TypeError, ValueError) as error:
        verdict["infrastructure_error"] = str(error)
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_text(json.dumps(verdict, sort_keys=True, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(verdict, ensure_ascii=False))
    return 0 if verdict["infrastructure_complete"] else 1


if __name__ == "__main__":
    sys.exit(main())
