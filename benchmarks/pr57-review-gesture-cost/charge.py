#!/usr/bin/env python3
"""Scenario arithmetic, not measured gestures or a resolver."""
from collections import Counter
import json
import sys
from pathlib import Path


def measure(row):
    rows = row["rust_mandatory_rows"]
    proposals = row["group_proposals"]
    group = row["group_quality"]
    assert proposals == sum(group.values())
    cancelled = group.get("contaminated", 0) + group.get("unscored", 0)
    contexts = row["pending_group_members"]
    confirmation = group.get("pure", 0)
    pure_members = row["pure_group_members"]
    assert pure_members - confirmation == row["pure_group_action_savings_counterfactual"]
    assert contexts >= pure_members
    after = rows - pure_members + confirmation
    return {
        "baseline_individual_decisions": rows,
        "oracle_without_inspection": after,
        "decisions_after_dismissing_uncertain_groups": after + cancelled,
        "if_one_open_per_group": after + cancelled + proposals,
        "if_one_open_per_group_plus_one_click_per_context": after + cancelled + proposals + contexts,
        "contexts_requiring_review": contexts,
        "group_open_events_assumed": proposals,
        "uncertain_group_dismissals_assumed": cancelled,
        "safe_confirmations_after_hypothetical_human_verification": confirmation,
        "no_proofs_or_suggestions_skipped": rows,
        "open_and_reject_every_proposal_when_not_verifiable": rows + 2 * proposals,
        "unchecked_all_groups_actions_UNSAFE": rows - contexts + proposals,
        "unchecked_known_contaminated_groups": group.get("contaminated", 0),
        "unchecked_known_incorrect_pairs": row["candidate_pair_quality"].get("incorrect", 0),
    }


def main():
    report = json.loads(Path(sys.argv[1]).read_bytes())
    summary = {}
    totals = Counter()
    for doc, arms in sorted(report["documents"].items()):
        result = measure(arms["A+B"])
        summary[doc] = result
        totals.update(result)
    print(json.dumps({"schema":1,"scope":"counterfactual_gestures_not_UI",
                      "ideal_review_accuracy_assumed_after_inspection": True,
                      "documents":summary,"totals":totals},
                     indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
