#!/usr/bin/env python3
"""Offline scorer, intentionally separate from blind generation and application."""
import argparse
from collections import Counter
import itertools
import json
from pathlib import Path
import hashlib

ARMS = ("B1", "A", "B", "A+B")
CATEGORIES = {"person", "organization", "location", "address", "email",
              "phone_number", "date", "iban", "nir", "siren", "siret", "username",
              "case_id", "credit_card", "bank_account", "license_plate", "passport", "url",
              "employee_id", "student_id", "driving_licence", "identity_card", "sensitive_data"}
REFERENCE_CAT = {"phone": "phone_number"}
DOC_IDS = {f"ACC-{index:02}" for index in range(1, 7)}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def span(row, raw):
    a, b = row["start"], row["end"]
    require(type(a) is int and type(b) is int and 0 <= a < b <= len(raw), "invalid half-open range")
    require((raw[a] & 0xC0) != 0x80 and (b == len(raw) or (raw[b] & 0xC0) != 0x80),
            "range cuts a UTF-8 code point")
    return a, b


def item(row, raw):
    cat = row["category"]
    require(cat in CATEGORIES, "invalid engine category")
    return (*span(row, raw), cat)


def overlaps(a, b):
    return a[0] < b[1] and b[0] < a[1]


def contains(a, b):
    return a[0] <= b[0] and b[1] <= a[1]


def covered(bounds, entries):
    a, b = bounds[:2]
    for x, y in sorted(entries):
        if y <= a:
            continue
        if x > a:
            return False
        a = y
        if a >= b:
            return True
    return False


def assess_group(members, refs):
    owners = []
    for a, b, category in members:
        matches = [r for r in refs if r["range"] == (a, b) and r["category"] == category
                   and r["status"] == "sensitive"]
        owner = None
        if len(matches) == 1 and not matches[0].get("possible_identities"):
            owner = matches[0].get("identity")
        owners.append(owner)
    known = {o for o in owners if o}
    state = ("contaminated" if len(known) > 1 else
             "pure" if len(known) == 1 and all(owners) else "unscored")
    correct = incorrect = unknown = 0
    for a, b in itertools.combinations(owners, 2):
        if not a or not b:
            unknown += 1
        elif a == b:
            correct += 1
        else:
            incorrect += 1
    return state, correct, incorrect, unknown


def assess_preserve(detection, refs):
    if any(r["status"] == "sensitive" and overlaps(r["range"], detection) for r in refs):
        return "sensitive_intersection"
    if any(r["status"] == "preserve" and contains(r["range"], detection) for r in refs):
        return "explicit_preserve"
    return "unscored"


def output_view(output, raw, refs):
    verdict = output["verdict"]
    require(verdict in {"not_exercised", "blocked", "exported"}, "invalid export verdict")
    if verdict != "exported":
        require(not output.get("protected_ranges") and output.get("restored_exact") is None,
                "unpublished output cannot be scored for restoration")
        return {"verdict": verdict, "restored_exact": None}, None, None
    require(type(output["restored_exact"]) is bool, "missing restoration exercise")
    protected = [span(r, raw) for r in output["protected_ranges"]]
    critical_covered = {j for j, r in enumerate(refs) if r["status"] == "sensitive" and r["critical"]
                        and covered(r["range"], protected)}
    invariants_touched = {j for j, r in enumerate(refs) if r["status"] == "preserve"
                          and any(overlaps(r["range"], p) for p in protected)}
    critical_total = sum(r["status"] == "sensitive" and r["critical"] for r in refs)
    return {"verdict": verdict, "restored_exact": output["restored_exact"],
            "critical_full": len(critical_covered), "critical_unprotected": critical_total-len(critical_covered),
            "invariants_touched": len(invariants_touched)}, critical_covered, invariants_touched


def score_document(raw, gold, arms, oracle_gain):
    refs = [dict(g, range=span(g, raw), category=REFERENCE_CAT.get(g["category"], g["category"])) for g in gold]
    require(set(arms) == set(ARMS), "four matched arms required")
    base = arms["B1"]
    base_pending = {item(r, raw) for r in base["pending"]}
    require(len(base_pending) == len(base["pending"]), "duplicate baseline row")
    require(not base.get("groups") and not base.get("preserve"), "B1 must not emit prototypes")
    base_export, crit0, inv0 = output_view(base["export"], raw, refs)
    output = {}
    for name in ARMS:
        arm = arms[name]
        pending = {item(r, raw) for r in arm["pending"]}
        require(len(pending) == len(arm["pending"]), "duplicate pending row")
        groups, preserve = arm.get("groups", []), arm.get("preserve", [])
        require("A" in name or not groups, "A disabled")
        require(name in {"B", "A+B"} or not preserve, "B disabled")
        require(all(p in base_pending for p in pending) or bool(arm.get("has_new_rust_rows")),
                "new pending rows must be explicit")
        seen, group_count, pair_count = set(), Counter(), Counter()
        pure_saved, pure_rows = 0, 0
        known_owner_sets = {}
        def note_owner_units(members, unit):
            for member in members:
                exact = [r for r in refs if r["range"] == member[:2] and r["category"] == member[2]
                         and r["status"] == "sensitive"]
                if len(exact) != 1 or exact[0].get("possible_identities") or not exact[0].get("identity"):
                    continue
                known_owner_sets.setdefault((member[2], exact[0]["identity"]), set()).add(unit)
        for group_no, group in enumerate(groups):
            members = [item(r, raw) for r in group["members"]]
            require(len(members) >= 2 and len(members) == len(set(members)), "invalid proposal membership")
            require(set(members) <= pending and not seen.intersection(members), "unbound or repeated proposal member")
            require(len({m[2] for m in members}) == 1 and members[0][2] in {"person", "organization"},
                    "nominal/category inconsistency")
            seen.update(members)
            note_owner_units(members, ("group", group_no))
            result, correct, incorrect, unknown = assess_group(members, refs)
            group_count[result] += 1
            pair_count.update({"correct": correct, "incorrect": incorrect, "unscored": unknown})
            if result == "pure":
                pure_saved += len(members) - 1
                pure_rows += len(members)
        for row in pending-seen:
            note_owner_units([row], ("unproposed", row))
        preserve_rows = [item(r, raw) for r in preserve]
        require(len(set(preserve_rows)) == len(preserve_rows), "duplicate preservation proposal")
        require(set(preserve_rows) <= base_pending, "unbound preservation proposal")
        shared_rows = len(seen & set(preserve_rows))
        preserve_score = Counter(assess_preserve(r, refs) for r in preserve_rows)
        removed_rows = base_pending - pending
        removed_score = Counter(assess_preserve(r, refs) for r in removed_rows)
        export, crit, inv = output_view(arm["export"], raw, refs)
        losses = None if crit0 is None or crit is None else len(crit0 - crit)
        gains = None if crit0 is None or crit is None else len(crit - crit0)
        new_inv = None if inv0 is None or inv is None else len(inv - inv0)
        lost_export = base_export["verdict"] == "exported" and export["verdict"] == "blocked"
        unavailable_export_comparison = base_export["verdict"] == "exported" and export["verdict"] == "not_exercised"
        unproven_new_export = base_export["verdict"] in {"not_exercised", "blocked"} and export["verdict"] == "exported"
        # This is a conservative post-hoc score, not a way to accept groups or
        # change protection. Preservation proposals require an action, so
        # merely suggesting "preserve" saves zero decisions here.
        output[name] = {
            "rust_mandatory_rows": len(pending), "rust_row_delta": len(pending) - len(base_pending),
            "proposal_wall_ns":arm.get("proposal_wall_ns"),
            "candidate_context_tiers":Counter(g.get("context_tier","unknown") for g in groups),
            "rust_rows_removed": len(removed_rows), "rust_rows_removed_gold_relation": removed_score,
            "rust_rows_added": len(pending - base_pending),
            "group_proposals": len(groups), "group_quality": group_count,
            "candidate_pair_quality": pair_count, "pending_group_members": len(seen),
            "known_owners_among_exact_pending":len(known_owner_sets),
            "fragment_excess_in_nominal_proposal_partition":sum(len(units)-1 for units in known_owner_sets.values()),
            "pending_outside_all_proposals": len(pending - seen), "pure_group_members": pure_rows,
            "pure_group_confirmations_hypothetical": group_count["pure"],
            "pure_group_action_savings_counterfactual": pure_saved,
            "actions_remaining_counterfactual": len(pending) - pure_saved,
            "fraction_of_O5_counterfactual_group_savings": pure_saved / oracle_gain if oracle_gain else None,
            "preserve_proposals": len(preserve_rows), "preserve_proposal_quality": preserve_score,
            "rows_in_both_channels": shared_rows, "ui_actions_measured": None,
            "export": export, "paired_export_critical_losses": losses, "paired_export_critical_gains": gains,
            "new_export_invariant_contacts": new_inv, "lost_export": lost_export,
            "export_comparison_unavailable": unavailable_export_comparison,
            "new_export_requires_independent_review": unproven_new_export,
            "hard_failure_observed": any((losses, new_inv, lost_export,
                export["restored_exact"] is False, bool(removed_score["sensitive_intersection"]),
                unproven_new_export and bool(export.get("critical_unprotected")),
                unproven_new_export and bool(export.get("invariants_touched")))),
        }
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for a in ("blind", "oracle", "corpus", "output"):
        parser.add_argument("--" + a, type=Path, required=True)
    args = parser.parse_args()
    blind, oracle = (json.loads(p.read_bytes()) for p in (args.blind, args.oracle))
    require(blind.get("schema") == 1 and set(blind["documents"]) == DOC_IDS, "unexpected blind scope")
    require(blind["capture_sha256"] == oracle["capture_sha256"], "oracle capture mismatch")
    require(blind["baseline_revision"] == oracle["reference_revision"], "baseline mismatch")
    report = {}
    for doc in sorted(DOC_IDS):
        source = (args.corpus / (doc + ".txt")).read_bytes()
        b = blind["documents"][doc]
        require(hashlib.sha256(source).hexdigest() == b["source_sha256"], "source differs from blind stage")
        gold = json.loads((args.corpus / (doc + ".json")).read_bytes())["spans"]
        gain = oracle["documents"][doc]["levels"]["O5"]["actions_avoided_theoretical"]
        report[doc] = score_document(source, gold, b["arms"], gain)
    with args.output.open("x", encoding="utf-8") as handle:
        json.dump({"schema": 1, "scope":"public_ACC_V2_context_and_B2", "baseline_revision": blind["baseline_revision"],
                   "capture_sha256": blind["capture_sha256"], "documents": report},
                  handle, indent=2, sort_keys=True)
        handle.write("\n")


if __name__ == "__main__":
    main()
