#!/usr/bin/env python3
"""Compare local C11 pilot counts without exporting inputs or their fingerprints."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

HEX40 = re.compile(r"[0-9a-f]{40}")
HEX64 = re.compile(r"[0-9a-f]{64}")
STAGES = ("baseline", "audit", "subgroups", "iterative", "false_positives")
METRICS = (
    "pending_lines", "established_person_owners", "active_rows",
    "usable_groups", "grouped_pending", "ungrouped_pending",
    "suggested_but_unavailable", "individual_only_options",
    "theoretical_initial_actions", "completed_group_confirmations",
    "completed_individual_decisions", "ui_gestures",
    "incorrect_attributions", "attributions_on_must_abstain",
    "unknown_attributions", "new_critical_losses", "restoration_exact",
)
PROTECTED_KEYS = (
    "source_sha256", "decoded_capture_sha256", "capture_contract_sha256",
    "dictionary_sha256", "scenario_sha256", "model_sha256",
)
COMPLETE = (
    "c11_functional_nominal", "post_projection_native",
    "product_and_automatic_family_proofs",
)


class EvidenceError(ValueError):
    """Fixed diagnostic message. Never format data or paths from local inputs."""


def need(test, message):
    if not test:
        raise EvidenceError(message)


def number(value):
    need(type(value) is int and value >= 0, "missing or invalid count")
    return value


def optional_number(obj, key):
    value = obj.get(key)
    return None if value is None else number(value)


def digest_file(path, limit=None):
    digest = hashlib.sha256()
    size = 0
    with path.open("rb") as stream:
        while piece := stream.read(1024 * 1024):
            size += len(piece)
            need(limit is None or size <= limit, "evidence exceeds local size limit")
            digest.update(piece)
    return digest.hexdigest()


def json_file(path):
    need(path.stat().st_size <= 16 * 1024 * 1024, "evidence exceeds local size limit")
    with path.open(encoding="utf-8-sig") as stream:
        return json.load(stream)


def initial(diag, *, replay=False):
    evidence = diag.get("evidence_status", {})
    need(diag.get("schema") == 2, "unexpected diagnostic schema")
    need(diag.get("scope") == "rust_initial_review_before_user_edits",
         "diagnostic is not an initial plan")
    need(evidence.get("review_origin") == "initial" and
         evidence.get("scope_of_proposals") == "initial_plan",
         "reopened, edited or non-initial reviews are not comparable")
    need(all(evidence.get(k) == "complete" for k in COMPLETE),
         "incomplete initial functional evidence")
    # The exact decoded replay intentionally does not rebuild the per-window
    # diagnostic ledger. The manifest binds the raw archive independently.
    allowed_ledger = ("complete", "unavailable") if replay else ("complete",)
    need(evidence.get("c11_before_s2") in allowed_ledger,
         "unexpected pre-S2 diagnostic availability")
    nominal = diag["nominal_workload"]
    projection = diag["frontend_group_projection"]
    workload = projection["current_pending_workload"]
    counts = diag["review_counts"]
    pending = number(diag["rust_initial_review_rows"])
    grouped = number(projection["ui_covered_distinct_spans"])
    never = number(workload["pending_never_proposed"])
    blocked = number(workload["pending_proposed_but_unavailable"])
    groups = number(projection["ui_actionable_groups"])
    collective = number(workload["collective_groups"])
    explicit = number(workload["selection_groups"])
    overlapping = number(workload["overlapping_groups"])
    need(pending == number(workload["pending_distinct"]) == grouped + never + blocked
         and grouped == number(workload["pending_in_usable_group"])
         and groups == collective + explicit and groups <= grouped,
         "frontend/Rust accounting does not reconcile")
    return {
        "pending_lines": pending,
        "established_person_owners": number(nominal["established_full_name_owners"]),
        "active_rows": number(diag["rust_initial_automatic_rows"]),
        "usable_groups": groups,
        "grouped_pending": grouped,
        "ungrouped_pending": never,
        "suggested_but_unavailable": blocked,
        "individual_only_options": number(counts["pending_rows_with_an_individual_only_candidate"]),
        # A lower bound attainable only if every non-overlapping group can be
        # accepted without any member corrections or extra gestures.
        "theoretical_initial_actions": None if overlapping else pending - grouped + groups,
    }


def finish(outcome):
    empty = dict.fromkeys(METRICS[9:])
    if outcome is None:
        return empty, False, None
    status = outcome.get("result")
    need(status in ("finished", "blocked", "unmeasured"), "invalid review outcome")
    restoration = outcome.get("restoration_exact")
    need(restoration is None or type(restoration) is bool, "invalid restoration result")
    equivalent = outcome.get("quality_equivalent")
    need(equivalent is None or type(equivalent) is bool, "invalid quality equivalence")
    values = {
        key: optional_number(outcome, key)
        for key in METRICS[9:]
        if key != "restoration_exact"
    }
    values["restoration_exact"] = restoration
    method = outcome.get("gesture_evidence")
    need(method in (None, "observed_windows", "observed_other", "scripted_browser"),
         "unknown gesture evidence")
    need((values["ui_gestures"] is None) == (method is None),
         "missing observed gesture provenance")
    if status != "finished":
        need(restoration is None and equivalent is not True,
             "blocked or unfinished cannot establish restoration or equivalence")
    if equivalent is True:
        need(restoration is True and values["new_critical_losses"] == 0
             and values["incorrect_attributions"] == 0
             and values["attributions_on_must_abstain"] == 0
             and values["unknown_attributions"] == 0,
             "quality equivalence requires scored protections, identities and restoration")
    return values, equivalent is True and status == "finished", method


def compare(runs, observed_diagnostic):
    cells, private, seen, equal, methods = [], None, set(), [], []
    observed = initial(observed_diagnostic)
    for pos, (man, diag, outcome) in enumerate(runs):
        stage = STAGES[pos]
        need(man.get("schema") == 1 and man.get("stage") == stage, "unexpected stage or manifest schema")
        sha = man.get("build_sha")
        need(isinstance(sha, str) and HEX40.fullmatch(sha), "missing exact build SHA")
        need(man.get("clean_tree") is True
             and man.get("entry_point") == "c11_raw_before_s2"
             and man.get("capture_complete") is True
             and man.get("profile") == "c11_experimental_s2"
             and man.get("qwen") is False
             and man.get("new_inference") is False, "noncomparable run provenance")
        stamps = tuple(man.get(k) for k in PROTECTED_KEYS)
        need(all(isinstance(s, str) and HEX64.fullmatch(s) for s in stamps),
             "incomplete frozen-input hashes")
        if private is None:
            private = stamps
        need(stamps == private, "stage inputs are not identical")
        need(sha not in seen, "stage build SHA has already been used")
        seen.add(sha)
        vals = initial(diag, replay=True)
        need(pos != 0 or vals == observed, "baseline failed to reproduce")
        end, matched, method = finish(outcome)
        vals.update(end)
        eq_for_pair = bool(equal and equal[-1] and matched)
        previous = cells[-1]["values"] if cells else {}
        changes = {}
        for k, v in vals.items():
            p = previous.get(k)
            comparable_gestures = eq_for_pair and method == methods[-1] if methods else False
            changes[k] = (v - p if type(v) is int and type(p) is int
                          and (k != "ui_gestures" or comparable_gestures) else None)
        equal.append(matched)
        methods.append(method)
        cells.append({
            "stage": stage, "build_sha": sha, "values": vals,
            "change_from_previous": changes, "quality_equivalence_observed": matched,
            "gesture_evidence": method,
        })
    return {"schema": 1, "same_input_verified_from_manifests": True,
            "scope": "local_pilot_comparison", "cells": cells}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline-observed", type=Path, required=True)
    parser.add_argument("--source-txt", type=Path, required=True)
    parser.add_argument("--decoded-capture", type=Path, required=True)
    parser.add_argument("--stage-dir", action="append", type=Path, required=True,
                        help="Directories in order: baseline, audit, subgroups, iterative, false_positives.")
    args = parser.parse_args()
    try:
        need(1 <= len(args.stage_dir) <= len(STAGES), "invalid number of stages")
        source = digest_file(args.source_txt, 128 * 1024 * 1024)
        capture = digest_file(args.decoded_capture, 128 * 1024 * 1024)
        runs = []
        for directory in args.stage_dir:
            manifest = json_file(directory / "run.json")
            diagnostic = directory / "diagnostic.json"
            outcome = directory / "outcome.json"
            need(manifest.get("source_sha256") == source
                 and manifest.get("decoded_capture_sha256") == capture,
                 "local input does not match the recorded run")
            need(manifest.get("diagnostic_sha256") == digest_file(diagnostic, 16 * 1024 * 1024),
                 "unbound diagnostic")
            expected_outcome = manifest.get("outcome_sha256")
            need((outcome.is_file() and expected_outcome == digest_file(outcome, 16 * 1024 * 1024))
                 or (not outcome.is_file() and expected_outcome is None), "unbound review outcome")
            runs.append((manifest, json_file(diagnostic), json_file(outcome) if outcome.is_file() else None))
        result = compare(runs, json_file(args.baseline_observed))
    except EvidenceError as exc:
        print("Comparison blocked: " + str(exc), file=sys.stderr)
        return 2
    except (OSError, KeyError, ValueError, TypeError, AttributeError, IndexError):
        print("Comparison blocked: invalid or unavailable local evidence", file=sys.stderr)
        return 2
    json.dump(result, sys.stdout, ensure_ascii=True, indent=2)
    print()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
