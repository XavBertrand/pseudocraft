//! Safe counters for review, excluding source text, aliases, and geometry.
use super::{super::GroupedReview, label_key};
use anonym_core::txt::{ByteSpan, DetectionReport, NemoDisposition, ReviewPlan, ReviewReason};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub(super) struct ReviewCounts<'a> {
    pending_rows_by_projected_label: Option<BTreeMap<&'a str, usize>>,
    pending_rows_by_review_reason: BTreeMap<&'static str, usize>,
    pending_rows_by_candidate_count: BTreeMap<usize, usize>,
    distinct_candidate_owner_options_in_plan: usize,
    pending_rows_with_an_individual_only_candidate: usize,
    groups_after_rust_vetoes: usize,
    distinct_members_after_rust_vetoes: usize,
    distinct_excluded_members_of_rust_proposals: usize,
    proposal_memberships_by_exclusive_status: BTreeMap<&'static str, usize>,
    proposal_vetoes_cumulative_by_membership: BTreeMap<&'static str, usize>,
}

pub(super) fn counts<'a>(
    report: &DetectionReport,
    plan: &ReviewPlan,
    queries: &'a [String],
    groups: &[GroupedReview],
) -> ReviewCounts<'a> {
    let product = report.nemo_product_observations();
    let mut exact = BTreeMap::new();
    let mut adjusted_end = BTreeMap::new();
    for row in product {
        let span = ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        };
        let label = label_key(&row.raw.label, queries);
        exact.insert(span, label);
        if matches!(row.disposition, NemoDisposition::CivilTitleReview) {
            adjusted_end.insert(row.raw.end, (row.raw.start, label));
        }
    }
    let mut labels = BTreeMap::new();
    for item in report.identifier_reviews() {
        let span = item.span();
        let label = exact
            .get(&span)
            .copied()
            .or_else(|| {
                adjusted_end
                    .get(&span.end)
                    .filter(|(start, _)| *start < span.start)
                    .map(|(_, label)| *label)
            })
            .unwrap_or("no_exact_product_row");
        *labels.entry(label).or_default() += 1;
    }
    let mut reasons = BTreeMap::new();
    let mut candidates = BTreeMap::new();
    let mut owners = BTreeSet::new();
    let mut individual_candidate_rows = 0;
    for item in &plan.pending {
        let reason = match item.reason {
            ReviewReason::Identifier => "identifier",
            ReviewReason::AmbiguousIdentity => "ambiguous_identity",
            ReviewReason::IdentityConflict => "identity_conflict",
        };
        *reasons.entry(reason).or_default() += 1;
        *candidates.entry(item.candidates.len()).or_default() += 1;
        owners.extend(item.candidates.iter().map(|candidate| candidate.id));
        individual_candidate_rows += usize::from(item.candidates.iter().any(|c| c.individual_only));
    }
    let mut status = BTreeMap::new();
    let mut vetoes = BTreeMap::new();
    let mut proposed = BTreeSet::new();
    let mut eligible = BTreeSet::new();
    let mut groups_after = 0;
    for group in groups {
        let usable = group.vetoes.is_empty()
            && group.members.iter().filter(|m| m.vetoes.is_empty()).count() >= 2;
        groups_after += usize::from(usable);
        for member in &group.members {
            proposed.insert(member.span);
            let config = match (group.vetoes.is_empty(), member.vetoes.is_empty(), usable) {
                (false, _, _) => "group_veto",
                (_, false, _) => "member_veto",
                (_, _, false) => "too_few_members_left",
                _ => {
                    eligible.insert(member.span);
                    "eligible_by_rust_vetoes"
                }
            };
            *status.entry(config).or_default() += 1;
            // Each reason counts at most once per group-member pair. Other
            // reasons can coexist; this is not a partition of occurrences.
            let reasons: BTreeSet<_> = group
                .vetoes
                .iter()
                .chain(&member.vetoes)
                .map(|r| super::detail::veto_key(r))
                .collect();
            for reason in reasons {
                *vetoes.entry(reason).or_default() += 1;
            }
        }
    }
    ReviewCounts {
        pending_rows_by_projected_label: (!product.is_empty()).then_some(labels),
        pending_rows_by_review_reason: reasons,
        pending_rows_by_candidate_count: candidates,
        distinct_candidate_owner_options_in_plan: owners.len(),
        pending_rows_with_an_individual_only_candidate: individual_candidate_rows,
        groups_after_rust_vetoes: groups_after,
        distinct_members_after_rust_vetoes: eligible.len(),
        distinct_excluded_members_of_rust_proposals: proposed.len() - eligible.len(),
        proposal_memberships_by_exclusive_status: status,
        proposal_vetoes_cumulative_by_membership: vetoes,
    }
}
