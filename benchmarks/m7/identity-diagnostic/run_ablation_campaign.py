#!/usr/bin/env python3
"""Run the pinned published M7 corpus as a non-producer lexical diagnostic."""
import argparse
from collections import Counter
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile


CORPUS_SHA = "b39943b9630b5c0518bfbfa2076959809cd293c671bf6ddfa33f858617dd966f"
DOCUMENTS_SHA = "ba7421557381db0159723f6a350f50c2595e668a5f3b091dc8b81401b4ecb027"
CORPUS_COUNTS = {"fr-pii-bench": 300, "gretel-fr-finance": 443, "openpii-fr": 2400}
MODEL_SHA = "aaa003afb6e272691c58f8ca2e22d0d19de35d073bf903af9efebf1d340f9256"
MODEL_MANIFEST_SHA = "dd93c918fb63aa725566b181ddd04d7f68b5dc9ef5bab56c64cfe127a5e5df54"
ORT_SHA = "12e097b0705253189cd2cde73a091febefb7348edcfe606cd54aec010a4bab2b"
REPORT_NAME = "lexical-campaign.json"
BASELINE = {"historical", "exhaustive", "v0"}
OPTIONAL = {"v1", "v2", "v3"}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_corpus(path):
    require(digest(path) == CORPUS_SHA, "Corpus bytes differ from the combined M7 baseline.")
    corpus = json.loads(path.read_bytes())
    require(corpus["version"] == 1, "Unsupported M7 corpus schema.")
    counts = Counter(case["corpus"] for case in corpus["cases"])
    require(counts == CORPUS_COUNTS, "Public dataset counts differ from the frozen baseline.")
    ids = sorted(case["id"] for case in corpus["cases"])
    require(len(set(ids)) == len(ids), "Duplicate document IDs.")
    ids_digest = hashlib.sha256(("\n".join(ids) + "\n").encode("ascii")).hexdigest()
    require(ids_digest == DOCUMENTS_SHA, "Document set differs from the frozen baseline.")
    return len(ids)


def verify_models(directory):
    manifest = Path("tools/m2/local-model.sha256").read_bytes()
    require(hashlib.sha256(manifest).hexdigest() == MODEL_MANIFEST_SHA,
            "Unexpected pinned GLiNER asset manifest.")
    checked = {}
    for line in manifest.decode("ascii").splitlines():
        expected, file = line.split()
        require(digest(directory / file) == expected, "GLiNER asset checksum differs.")
        checked[file] = expected
    require(checked.get("model.onnx") == MODEL_SHA, "GLiNER model pin differs.")


def prepare_ort(directory):
    cfg = json.loads(Path("tools/m2/runtime-assets.json").read_bytes())["wsl"]
    require(cfg["sha256"] == ORT_SHA, "Unexpected pinned ONNX Runtime metadata.")
    (wheel,) = directory.glob("onnxruntime-1.24.3-*.whl")
    with zipfile.ZipFile(wheel) as archive:
        member = archive.getinfo("onnxruntime/capi/" + cfg["file"])
        require(member.file_size == cfg["bytes"], "ONNX Runtime size differs.")
        engine = archive.read(member)
    require(hashlib.sha256(engine).hexdigest() == ORT_SHA, "ONNX Runtime checksum differs.")
    with (directory / "libonnxruntime.so").open("xb") as target:
        target.write(engine)


def mode_arguments(full, mask, v5="0"):
    require(full in {"0", "1"} and v5 in {"0", "1"}, "Invalid ablation configuration.")
    chosen = mask.split(",") if mask else []
    require(len(chosen) == len(set(chosen)) and set(chosen) <= OPTIONAL, "Invalid V4 variant mask.")
    require(not chosen or full == "1", "V4 requires full ablation.")
    require(v5 == "0" or full == "1", "V5 requires full ablation.")
    modes = BASELINE | (OPTIONAL if full == "1" else set()) | ({"v4"} if chosen else set())
    switches = (["--ablation-full"] if full == "1" else []) + (["--v4-mask", mask] if chosen else [])
    if v5 == "1":
        modes.add("v5")
        switches.append("--v5")
    return modes, switches


# Accept only known metadata strings and numerical aggregate values. No source
# text, IDs, offsets, row arrays, or arbitrary keys are allowed in the archive.
CATEGORIES = frozenset("""
    person organization location address email phone_number date iban nir siren
    siret username case_id credit_card bank_account license_plate passport url
    employee_id student_id driving_licence identity_card
""".split())
TOP = frozenset("""
    schema_version corpus_sha256 case_count mode_executions roundtrip_exact
    corpus_totals modes shared v4_mask
""".split())
MODE_COUNTERS = frozenset("""
    executions actual_review_documents pending_person_fully_projected
    documents_with_critical_projection_residual memory_roundtrip_exact
    projection_cpu_us projection_wall_us other_category_overlaps protected_ranges_touched
""".split())
MODE_FIELDS = MODE_COUNTERS | {"execution_label", "by_corpus", "by_category"}


def count(value):
    return type(value) is int and value >= 0


def count_map(records, names):
    return (type(records) is dict and records.keys() == names and
            all(count(value) for value in records.values()))



CATEGORY_COUNTS = frozenset("""
    reference predicted exact false_positive_exact false_negative_exact
    full partial uncovered newly_full_vs_v0 newly_not_full_vs_v0
    newly_full_vs_historical newly_not_full_vs_historical
""".split())
CATEGORY_RATES = {"precision_exact", "recall_exact", "f1_exact"}
SHARED_COUNTERS = {"model_load_wall_ms", "peak_process_bytes", "total_cpu_us",
                   "legacy_exported", "legacy_review_blocked", "legacy_guard_blocked",
                   "legacy_exports_with_critical_residual", "technical_errors"}


def exact_ratio(value):
    return value is None or (type(value) in {int, float} and math.isfinite(value) and 0 <= value <= 1)


def verify_mode(mode, keys, denominator, roundtrip):
    require(type(mode) is dict and mode.keys() == keys, "Unexpected mode fields.")
    require(all(count(mode[key]) or (key == "projection_cpu_us" and mode[key] is None)
                for key in MODE_COUNTERS), "Invalid mode counters.")
    require(mode["executions"] == denominator and mode["memory_roundtrip_exact"] == roundtrip
            and all(mode[key] <= denominator for key in
                    ("actual_review_documents", "documents_with_critical_projection_residual")),
            "Invalid mode denominators.")
    by_category = mode["by_category"]
    require(type(by_category) is dict and by_category.keys() <= CATEGORIES, "Unknown entity category.")
    for detail in by_category.values():
        require(type(detail) is dict and detail.keys() == CATEGORY_COUNTS | CATEGORY_RATES
                and all(count(detail[key]) for key in CATEGORY_COUNTS)
                and all(exact_ratio(detail[key]) for key in CATEGORY_RATES),
                "Invalid category aggregates.")
        require(detail["reference"] == detail["full"] + detail["partial"] + detail["uncovered"]
                and detail["reference"] == detail["exact"] + detail["false_negative_exact"]
                and detail["predicted"] == detail["exact"] + detail["false_positive_exact"],
                "Inconsistent entity totals.")


def verify_aggregate_fields(report, modes):
    shared = report["shared"]
    require(type(shared) is dict and shared.keys() == SHARED_COUNTERS | {"document_set_sha256"}
            and shared["document_set_sha256"] == DOCUMENTS_SHA
            and all(count(shared[key]) or (key in {"total_cpu_us", "peak_process_bytes"} and shared[key] is None)
                    for key in SHARED_COUNTERS),
            "Unexpected shared campaign metadata.")
    require(shared["legacy_exported"] + shared["legacy_review_blocked"]
            + shared["legacy_guard_blocked"] + shared["technical_errors"] == report["case_count"]
            and shared["legacy_exports_with_critical_residual"] <= shared["legacy_exported"],
            "Incomplete document disposition.")
    for name in modes:
        mode = report["modes"][name]
        verify_mode(mode, MODE_FIELDS, report["case_count"], report["roundtrip_exact"][name])
        require(mode["execution_label"] == name, "Mismatched execution label.")
        by_corpus = mode["by_corpus"]
        require(type(by_corpus) is dict and by_corpus.keys() == CORPUS_COUNTS.keys(),
                "Missing per-corpus evidence.")
        for corpus, denominator in CORPUS_COUNTS.items():
            detail = by_corpus[corpus]
            restored = detail["memory_roundtrip_exact"] if name == "historical" else denominator
            require(count(restored) and restored <= denominator, "Invalid per-corpus restoration count.")
            verify_mode(detail, MODE_COUNTERS | {"by_category"}, denominator, restored)
        require(sum(detail["memory_roundtrip_exact"] for detail in by_corpus.values())
                == mode["memory_roundtrip_exact"], "Inconsistent per-corpus restoration counts.")




PIPELINE_MODES = {"historical", "v0", "v5"}
PIPELINE_OUTCOMES = {"written", "blocked_review", "blocked_guard", "technical_error"}
PIPELINE_COUNTERS = PIPELINE_OUTCOMES | {
    "attempted", "restored_exact", "critical_residual_documents", "protected_touched_documents",
}


def verify_pipeline(report, case_count):
    pipeline = report["pipeline"]
    require(type(pipeline) is dict and pipeline.keys() == PIPELINE_MODES,
            "Incomplete pipeline evidence.")
    for mode in PIPELINE_MODES:
        counts = pipeline[mode]
        require(count_map(counts, PIPELINE_COUNTERS), "Unexpected pipeline counters.")
        require(counts["attempted"] == case_count
                and sum(counts[outcome] for outcome in PIPELINE_OUTCOMES) == case_count
                and counts["restored_exact"] == counts["written"]
                and counts["critical_residual_documents"] <= counts["written"]
                and counts["protected_touched_documents"] <= counts["written"],
                "Inconsistent pipeline outcomes or non-exact restoration.")


PIPELINE_PAIRS = (("historical", "v0"), ("historical", "v5"), ("v0", "v5"))
PIPELINE_COMPARISON_FIELDS = {
    f"{first}_{second}_{field}"
    for first, second in PIPELINE_PAIRS
    for field in ("both_written", "identical")
} | {f"{mode}_{field}" for mode in ("v0", "v5")
     for field in ("newly_review_blocked", "new_critical_when_written")}


def verify_pipeline_comparison(report, case_count):
    comparison = report["pipeline_comparison"]
    pipeline = report["pipeline"]
    require(count_map(comparison, PIPELINE_COMPARISON_FIELDS)
            and all(value <= case_count for value in comparison.values()),
            "Unexpected pipeline comparison evidence.")
    for first, second in PIPELINE_PAIRS:
        label = f"{first}_{second}"
        require(comparison[f"{label}_identical"] <= comparison[f"{label}_both_written"]
                <= min(pipeline[first]["written"], pipeline[second]["written"]),
                "Invalid alias comparison denominators.")
    for mode in ("v0", "v5"):
        require(comparison[f"{mode}_newly_review_blocked"] <= pipeline[mode]["blocked_review"]
                and comparison[f"{mode}_new_critical_when_written"] <= pipeline[mode]["critical_residual_documents"],
                "Invalid pipeline regression counters.")


TRANSITION_OUTCOMES = {
    "full_person", "full_other", "partial", "uncovered",
    "blocked_review", "blocked_guard", "technical_error",
}
PROJECTION_FIELDS = {
    "projection_typed_full", "projection_all_full", "projection_partial", "projection_uncovered",
}
TRANSITION_TOTALS = {"historical_only": 191, "v0_only": 1}


def verify_transitions(report):
    transitions = report["transitions_v5"]
    require(type(transitions) is dict and transitions.keys() == TRANSITION_TOTALS.keys(),
            "Invalid V5 transition cohorts.")
    for name, total in TRANSITION_TOTALS.items():
        cohort = transitions[name]
        require(type(cohort) is dict and cohort.keys() == PROJECTION_FIELDS | PIPELINE_MODES | {"total"}
                and count(cohort["total"]) and cohort["total"] == total
                and all(count(cohort[field]) and cohort[field] <= total for field in PROJECTION_FIELDS)
                and cohort["projection_typed_full"] <= cohort["projection_all_full"]
                and sum(cohort[field] for field in PROJECTION_FIELDS - {"projection_typed_full"}) == total,
                "Invalid V5 transition projection evidence.")
        verify_transition_outcomes(cohort, PIPELINE_MODES, total)
    conflicts = report["v2_conflicts_in_pipeline"]
    require(type(conflicts) is dict and conflicts.keys() == {"total", "v0", "v5"}
            and count(conflicts["total"]) and conflicts["total"] == 47,
            "Invalid V2 conflict cohort.")
    verify_transition_outcomes(conflicts, {"v0", "v5"}, conflicts["total"])
    witnesses = report["username_witnesses"]
    require(type(witnesses) is dict and witnesses.keys() == PIPELINE_MODES | {"total"}
            and count(witnesses["total"]) and witnesses["total"] == 3,
            "Invalid username witness cohort.")
    verify_transition_outcomes(witnesses, PIPELINE_MODES, witnesses["total"])


def verify_transition_outcomes(cohort, modes, total):
    for mode in modes:
        outcomes = cohort[mode]
        require(count_map(outcomes, TRANSITION_OUTCOMES) and sum(outcomes.values()) == total,
                "Invalid transition outcome counts.")


def verify_report(report, case_count, modes, mask):
    expected = TOP
    if "v5" in modes:
        expected = expected | {"pipeline", "transitions_v5", "v2_conflicts_in_pipeline", "username_witnesses",
                               "pipeline_comparison"}
    require(type(report) is dict and report.keys() == expected, "Unexpected aggregate schema.")
    require(type(report["schema_version"]) is int and report["schema_version"] == 1
            and report["corpus_sha256"] == CORPUS_SHA and report["case_count"] == case_count,
            "Aggregate provenance differs from the frozen baseline.")
    require(report["corpus_totals"] == CORPUS_COUNTS, "Corpus totals differ from the frozen baseline.")
    require(report["mode_executions"] == dict.fromkeys(modes, case_count),
            "An expected mode did not run on the complete corpus.")
    selected = sorted(mask.split(",")) if mask else []
    require(report["v4_mask"] == selected,
            "Unexpected V4 variant mask in aggregate.")
    require(report["modes"].keys() == modes and count_map(report["roundtrip_exact"], modes),
            "Incomplete mode or restoration evidence.")
    shared = report["shared"]
    require(count(shared["legacy_exported"]) and shared["legacy_exported"] <= case_count,
            "Invalid restoration denominator for the historical mode.")
    require(report["roundtrip_exact"] == {
        mode: shared["legacy_exported"] if mode == "historical" else case_count for mode in modes
    }, "Non-exact restoration encountered.")
    verify_aggregate_fields(report, modes)
    if "v5" in modes:
        verify_pipeline(report, case_count)
        verify_pipeline_comparison(report, case_count)
        verify_transitions(report)


def run(args):
    case_count = verify_corpus(args.corpus)
    verify_models(args.models)
    require(digest(args.ort) == ORT_SHA, "ONNX Runtime checksum differs.")
    require(args.work.is_dir() and not any(args.work.iterdir()), "Diagnostic work directory is not empty.")
    require(args.artifact.name == REPORT_NAME and args.artifact.parent.resolve() != args.work.resolve(),
            "Choose a separate verified-artifact directory.")
    mask = os.getenv("ABLATION_V4_MASK", "")
    modes, switches = mode_arguments(os.getenv("ABLATION_FULL", "0"), mask, os.getenv("ABLATION_V5", "0"))
    command = [args.binary, "--ablation-corpus", args.corpus, "--models", args.models,
               "--ort", args.ort, "--out", args.work, *switches]
    proc = subprocess.run(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
    require(proc.returncode == 0, "Lexical diagnostic unsuccessful; no artifact was written.")
    (output,) = args.work.iterdir()
    require(output.name == REPORT_NAME and output.is_file() and not output.is_symlink(),
            "Lexical diagnostic produced unexpected output.")
    require(output.stat().st_size <= 1024 * 1024, "Aggregate exceeds the artifact size limit.")
    report = json.loads(output.read_bytes(), object_pairs_hook=unique_keys)
    verify_report(report, case_count, modes, mask)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    require(bool(re.fullmatch(r"[a-f0-9]{40}", revision)), "Cannot identify executed candidate commit.")
    report["verified_campaign_inputs"] = {
        "source_commit": revision,
        "public_document_set_sha256": DOCUMENTS_SHA,
        "model_onnx_sha256": MODEL_SHA,
        "model_manifest_sha256": MODEL_MANIFEST_SHA,
        "onnxruntime_so_sha256": ORT_SHA,
    }
    args.artifact.parent.mkdir(parents=True, exist_ok=True)
    with args.artifact.open("x", encoding="utf-8", newline="\n") as artifact:
        json.dump(report, artifact, ensure_ascii=True, indent=2, allow_nan=False)
        artifact.write("\n")
    print(f"Verified aggregate: {case_count} documents; executed modes: {', '.join(sorted(modes))}.")


def unique_keys(items):
    result = {}
    for key, value in items:
        require(key not in result, "Duplicate aggregate key.")
        result[key] = value
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    children = parser.add_subparsers(dest="action", required=True)
    prepare = children.add_parser("prepare-ort")
    prepare.add_argument("directory", type=Path)
    campaign = children.add_parser("run")
    for option in ("binary", "corpus", "models", "ort", "work", "artifact"):
        campaign.add_argument("--" + option, type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.action == "prepare-ort":
            prepare_ort(args.directory)
        else:
            run(args)
    except (OSError, KeyError, TypeError, ValueError, AttributeError, RecursionError, subprocess.SubprocessError):
        print("Ablation preparation or verification failed; no artifact was written.", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
