//! Advisory aggregate-only frontend counters. Never used for review or export authorization.
use serde::Deserialize;
use std::collections::BTreeMap;

const EXCLUSIVE: [&str; 5] = [
    "actionable",
    "global_veto",
    "member_veto",
    "ui_ineligible",
    "fewer_than_two_eligible",
];
const CUMULATIVE: [&str; 48] = [
    "global:DocumentaryVariantOnly",
    "global:MixedOrIneligibleMember",
    "global:ConflictingLegalForms",
    "global:DistinctDirectlyBoundVerifiedSiren",
    "global:DocumentaryDistinctness",
    "global:ExistingExactActivePeer",
    "global:NonExactNativeRange",
    "global:BoundaryOrProtection",
    "global:OverlappingReview",
    "global:CompetingDecision",
    "global:UnresolvedFamilyRole",
    "global:ConflictingFamilyRole",
    "global:ConflictingCivilTitles",
    "global:ExplicitCoordination",
    "global:CompetingSurnameOwners",
    "global:ActivePeerSameGraphy",
    "global:TooFewEligible",
    "global:OtherRustVeto",
    "member:DocumentaryVariantOnly",
    "member:MixedOrIneligibleMember",
    "member:ConflictingLegalForms",
    "member:DistinctDirectlyBoundVerifiedSiren",
    "member:DocumentaryDistinctness",
    "member:ExistingExactActivePeer",
    "member:NonExactNativeRange",
    "member:BoundaryOrProtection",
    "member:OverlappingReview",
    "member:CompetingDecision",
    "member:UnresolvedFamilyRole",
    "member:ConflictingFamilyRole",
    "member:ConflictingCivilTitles",
    "member:ExplicitCoordination",
    "member:CompetingSurnameOwners",
    "member:ActivePeerSameGraphy",
    "member:TooFewEligible",
    "member:OtherRustVeto",
    "ui:missing_row",
    "ui:not_pending",
    "ui:no_decision",
    "ui:cannot_link",
    "ui:detached",
    "ui:already_linked",
    "ui:structural_replacement",
    "ui:structural_category",
    "ui:category_mismatch",
    "ui:not_in_workload",
    "ui:group_action_unavailable",
    "ui:fewer_than_two_eligible",
];

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct FrontendGroupWorkload {
    #[serde(rename(deserialize = "pendingDistinct"))]
    pending_distinct: u32,
    #[serde(rename(deserialize = "pendingInUsableGroup"))]
    pending_in_usable_group: u32,
    #[serde(rename(deserialize = "pendingProposedButUnavailable"))]
    pending_proposed_but_unavailable: u32,
    #[serde(rename(deserialize = "pendingNeverProposed"))]
    pending_never_proposed: u32,
    #[serde(rename(deserialize = "collectiveGroups"))]
    collective_groups: u32,
    #[serde(rename(deserialize = "selectionGroups"))]
    selection_groups: u32,
    #[serde(rename(deserialize = "overlappingGroups"))]
    overlapping_groups: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FrontendGroupProjection {
    review_editing_view: bool,
    workload: Option<FrontendGroupWorkload>,
    proposed_groups: u32,
    proposed_distinct: u32,
    actionable_groups: u32,
    covered_distinct: u32,
    not_covered_distinct: u32,
    exclusive: [u32; EXCLUSIVE.len()],
    global_reasons: [u32; 18],
    member_reasons: [u32; 18],
    ui_reasons: [u32; 12],
}

impl FrontendGroupProjection {
    fn validated(&self) -> Option<serde_json::Value> {
        const MAX_COUNT: u32 = 1_000_000;
        let reasons = self
            .global_reasons
            .into_iter()
            .chain(self.member_reasons)
            .chain(self.ui_reasons);
        if self.proposed_groups > MAX_COUNT
            || self.proposed_distinct > MAX_COUNT
            || !self.review_editing_view && self.actionable_groups != 0
            || self.actionable_groups > self.proposed_groups
            || (self.proposed_groups == 0) != (self.proposed_distinct == 0)
            || (self.actionable_groups == 0) != (self.covered_distinct == 0)
            || self.actionable_groups > 0 && self.covered_distinct < 2
            || self.covered_distinct.checked_add(self.not_covered_distinct)
                != Some(self.proposed_distinct)
            || self.exclusive[0] != self.covered_distinct
            || self.exclusive.iter().map(|&n| u64::from(n)).sum::<u64>()
                != u64::from(self.proposed_distinct)
            || reasons.clone().any(|count| count > self.proposed_distinct)
        {
            return None;
        }
        if let Some(workload) = &self.workload {
            if !self.review_editing_view
                || workload.pending_distinct > MAX_COUNT
                || workload.pending_in_usable_group > self.covered_distinct
                || workload.pending_proposed_but_unavailable > self.not_covered_distinct
                || u64::from(workload.pending_in_usable_group)
                    + u64::from(workload.pending_proposed_but_unavailable)
                    + u64::from(workload.pending_never_proposed)
                    != u64::from(workload.pending_distinct)
                || u64::from(workload.collective_groups) + u64::from(workload.selection_groups)
                    > u64::from(self.actionable_groups)
                || workload.overlapping_groups > self.actionable_groups
            {
                return None;
            }
        }
        let exclusive: BTreeMap<_, _> = EXCLUSIVE.into_iter().zip(self.exclusive).collect();
        let cumulative: BTreeMap<_, _> = CUMULATIVE
            .into_iter()
            .zip(reasons)
            .filter(|(_, count)| *count != 0)
            .collect();
        Some(serde_json::json!({
            "schema": 2,
            "current_pending_workload": self.workload,
            "review_editing_view": self.review_editing_view,
            "source": "frontend_snapshot_not_a_rust_authorization",
            "rust_proposal_groups_visible_to_frontend": self.proposed_groups,
            "rust_proposed_distinct_spans_visible_to_frontend": self.proposed_distinct,
            "ui_actionable_groups": self.actionable_groups,
            "ui_covered_distinct_spans": self.covered_distinct,
            "ui_not_covered_distinct_spans": self.not_covered_distinct,
            "exclusive_by_span": exclusive,
            "cumulative_by_span": cumulative,
        }))
    }
}

pub(super) fn append_aggregate(
    bytes: Vec<u8>,
    projection: Option<FrontendGroupProjection>,
) -> Result<Vec<u8>, super::Error> {
    let Some(projection) = projection else {
        return Ok(bytes);
    };
    let value = projection.validated().ok_or(super::Error::InvalidReview)?;
    let mut trusted: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| super::Error::Integrity)?;
    let metadata = trusted.as_object_mut().ok_or(super::Error::Integrity)?;
    if metadata
        .insert("frontend_group_projection".into(), value)
        .is_some()
    {
        return Err(super::Error::Integrity);
    }
    serde_json::to_vec_pretty(&trusted).map_err(|_| super::Error::Integrity)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn witness() -> serde_json::Value {
        serde_json::json!({
            "reviewEditingView": true, "proposedGroups": 5, "proposedDistinct": 73, "actionableGroups": 3,
            "coveredDistinct": 28, "notCoveredDistinct": 45,
            "exclusive": [28, 19, 13, 7, 6],
            "workload": { "pendingDistinct": 100, "pendingInUsableGroup": 28,
                "pendingProposedButUnavailable": 40, "pendingNeverProposed": 32,
                "collectiveGroups": 2, "selectionGroups": 1, "overlappingGroups": 0 },

            "globalReasons": vec![0; 18], "memberReasons": vec![0; 18], "uiReasons": vec![0; 12],
        })
    }

    #[test]
    fn numeric_projection_reconciles_and_cannot_override_rust_evidence() {
        let trusted = br#"{"schema":1,"rust_proposed_distinct":73}"#.to_vec();
        let value: FrontendGroupProjection = serde_json::from_value(witness()).unwrap();
        let output = append_aggregate(trusted, Some(value)).unwrap();
        let output: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(output["rust_proposed_distinct"], 73);
        assert_eq!(
            output["frontend_group_projection"]["ui_not_covered_distinct_spans"],
            45
        );
    }

    #[test]
    fn rejects_unreconciled_pending_partitions() {
        let mut bad = witness();
        bad["workload"]["pendingNeverProposed"] = 273.into();
        let parsed: FrontendGroupProjection = serde_json::from_value(bad).unwrap();
        assert!(parsed.validated().is_none());
    }

    #[test]
    fn rejects_free_data_and_inconsistent_totals() {
        let mut bad = witness();
        bad["rawText"] = "synthetic marker".into();
        assert!(serde_json::from_value::<FrontendGroupProjection>(bad).is_err());
        let mut bad = witness();
        bad["globalReasons"] = serde_json::json!(vec![0; 19]);
        assert!(serde_json::from_value::<FrontendGroupProjection>(bad).is_err());
        let mut bad = witness();
        bad["exclusive"][0] = 37.into();
        let parsed: FrontendGroupProjection = serde_json::from_value(bad).unwrap();
        assert!(parsed.validated().is_none());
    }
}
