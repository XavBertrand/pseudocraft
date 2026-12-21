//! Allowlisted stage trace. In particular, never serialize an entire native observation,
//! group/member, review proposal, or processing result.
use super::{HybridLexicalCounts, disposition_key, label_key};
use crate::experimental::workspace::{GroupedReview, ReviewOperation};
use anonym_core::txt::{
    ByteSpan, DetectionReport, DetectionSource, MappingEdit, MappingTarget, ReviewDecision,
    ReviewPlan,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ROWS_PER_STAGE: usize = 8_192;
const MAX_GROUP_MEMBERS: usize = 16_384;
const MAX_LINKS: usize = 16_384;
const MAX_IDENTITY_CANDIDATES: usize = 16_384;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum DecisionCode {
    Automatic,
    Substitute,
    Keep,
    NeutralMask,
    AmbiguousPersonMask,
    ExcludeFalsePositive,
    ReclassifyIdentity,
    Separate,
    Link,
}

#[derive(Clone, Copy, Serialize)]
struct Decision {
    action: DecisionCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    reclassified_category: Option<anonym_core::txt::Category>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen_candidate_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen_candidate_id: Option<usize>,
}

impl Decision {
    fn from_choice(
        choice: &ReviewDecision,
        candidate_id_at: impl FnOnce(usize) -> Option<usize>,
    ) -> Self {
        use ReviewDecision::*;
        let action = match choice {
            Automatic => DecisionCode::Automatic,
            Substitute => DecisionCode::Substitute,
            Keep => DecisionCode::Keep,
            Mask => DecisionCode::NeutralMask,
            MaskAmbiguousPerson => DecisionCode::AmbiguousPersonMask,
            ExcludeFalsePositive => DecisionCode::ExcludeFalsePositive,
            ReclassifyIdentity { .. } => DecisionCode::ReclassifyIdentity,
            Separate => DecisionCode::Separate,
            Link { .. } => DecisionCode::Link,
        };
        let chosen_candidate_index = match choice {
            Link { candidate } => Some(*candidate),
            _ => None,
        };
        Self {
            action,
            reclassified_category: match choice {
                ReclassifyIdentity { category } => Some(*category),
                _ => None,
            },
            chosen_candidate_index,
            chosen_candidate_id: chosen_candidate_index.and_then(candidate_id_at),
        }
    }
}

pub(in crate::experimental::workspace) struct ApprovedDiagnostic {
    decisions: Vec<Decision>,
    mappings: Vec<(ByteSpan, Mapping)>,
    mappings_total: usize,
    pub(super) substitutions: usize,
    pub(super) guard_resolved_masks: usize,
}

enum Mapping {
    Existing { group: usize },
    New { anchor: ByteSpan },
    Replacement { anchor: ByteSpan },
}

impl ApprovedDiagnostic {
    pub(in crate::experimental::workspace) fn new(
        plan: &ReviewPlan,
        choices: &[ReviewDecision],
        edits: &[MappingEdit],
        substitutions: usize,
        guard_resolved_masks: usize,
    ) -> Self {
        let decisions = choices
            .iter()
            .zip(&plan.pending)
            .take(ROWS_PER_STAGE)
            .map(|(choice, row)| {
                // ReviewDecision::Link carries a row-local position, not IdentityCandidate.id.
                Decision::from_choice(choice, |index| row.candidates.get(index).map(|c| c.id))
            })
            .collect();
        let mappings = edits
            .iter()
            .take(ROWS_PER_STAGE)
            .map(|edit| {
                let target = match edit.target {
                    MappingTarget::Existing { group } => Mapping::Existing { group },
                    MappingTarget::New { anchor } => Mapping::New { anchor },
                    MappingTarget::Replacement { anchor, .. } => Mapping::Replacement { anchor },
                };
                (edit.span, target)
            })
            .collect();
        Self {
            decisions,
            mappings,
            mappings_total: edits.len(),
            substitutions,
            guard_resolved_masks,
        }
    }
}

fn source_key(source: DetectionSource) -> &'static str {
    match source {
        DetectionSource::Model => "model",
        DetectionSource::Propagation => "propagation",
        DetectionSource::Rule => "rule",
        DetectionSource::Manual => "manual",
        DetectionSource::Nemo => "nemo",
        DetectionSource::LocalAugmentation => "local_augmentation",
    }
}

fn native_source(source: &str) -> &'static str {
    match source {
        "fallback" => "fallback",
        "model" => "model",
        "validated" => "validated",
        "regex" => "regex",
        _ => "other",
    }
}

pub(super) fn veto_key(value: &str) -> &'static str {
    match value {
        "NonExactNativeRange" => "non_exact_native_range",
        "BoundaryOrProtection" => "boundary_or_protection",
        "OverlappingReview" => "overlapping_review",
        "CompetingDecision" => "competing_decision",
        "UnresolvedFamilyRole" => "unresolved_family_role",
        "ConflictingFamilyRole" => "conflicting_family_role",
        "CompetingSurnameOwners" => "competing_surname_owners",
        "ConflictingCivilTitles" => "conflicting_civil_titles",
        "ExplicitCoordination" => "explicit_coordination",
        "DocumentaryDistinctness" => "documentary_distinctness",
        "ActivePeerSameGraphy" => "active_peer_same_graphy",
        "TooFewEligible" => "too_few_eligible",
        "MixedOrIneligibleMember" => "mixed_or_ineligible_member",
        "ConflictingLegalForms" => "conflicting_legal_forms",
        "DistinctDirectlyBoundVerifiedSiren" => "distinct_directly_bound_verified_siren",
        "ExistingExactActivePeer" => "existing_exact_active_peer",
        _ => "other",
    }
}

fn group_kind(value: &str) -> &'static str {
    match value {
        "person" => "person",
        "organization" => "organization",
        _ => "other",
    }
}

fn family_compatibility(
    proof: anonym_core::txt::nemo_exact_group_research::FamilyCompatibility,
) -> Value {
    // Enumerate the approved fields; don't serialize a whole proof structure.
    json!({
        "compatible_candidates": proof.compatible,
        "incompatible_candidates": proof.incompatible,
        "indeterminate_candidates": proof.indeterminate,
        "compatible_established_candidates": proof.established_compatible,
        "explicit_civil_title": proof.explicit_civil_title,
        "explicit_family_role": proof.explicit_family_role,
        "role_corroborated": proof.role_corroborated,
        "family_role_indeterminate": proof.family_role_indeterminate,
        "family_role_conflict": proof.family_role_conflict,
        "nominal_component_conflict": proof.nominal_component_conflict,
        "role_conflict": proof.nominal_component_conflict,
        "anchor_conflict": proof.anchor_conflict,
    })
}

fn masked_kind(report: &DetectionReport, span: ByteSpan) -> &'static str {
    if report.is_prepared_neutral_mask(span) {
        "neutral_mask"
    } else {
        "substitution"
    }
}

/// Assign only snapshot-local identifiers. Equal byte ranges join exactly
/// across stages; non-equal ranges can be geometrically related without
/// asserting that one caused the other.
#[derive(Default)]
struct Spans {
    ids: BTreeMap<ByteSpan, usize>,
    geometry: Vec<ByteSpan>,
}

impl Spans {
    fn id(&mut self, span: ByteSpan) -> usize {
        if let Some(id) = self.ids.get(&span) {
            return *id;
        }
        let id = self.geometry.len();
        self.ids.insert(span, id);
        self.geometry.push(span);
        id
    }

    fn overlaps(&self) -> (Vec<[usize; 2]>, bool) {
        let ordered: Vec<_> = self.ids.iter().collect();
        let mut edges = Vec::new();
        for (index, (&a, &a_id)) in ordered.iter().copied().enumerate() {
            for (&b, &b_id) in ordered[index + 1..].iter().copied() {
                if b.start >= a.end {
                    break;
                }
                if edges.len() == MAX_LINKS {
                    return (edges, true);
                }
                edges.push([a_id, b_id]);
            }
        }
        (edges, false)
    }
}

#[cfg(feature = "s2-portable")]
fn c11_rows(operation: &ReviewOperation, spans: &mut Spans) -> Option<Value> {
    operation.draft.c11_review_evidence().map(|ledger| {
        let rows: Vec<_> = ledger
            .hypotheses
            .iter()
            .take(ROWS_PER_STAGE)
            .map(|row| {
                json!({
                    "hypothesis_id": row.id,
                    "span_id": spans.id(ByteSpan { start: row.start, end: row.end }),
                    "label": row.label,
                    "score": row.score,
                    "first_window": row.first_window,
                    "best_window": row.best_window,
                    "occurrences": row.observations,
                    "same_span_s2_projection": row.projection,
                    "provenance": "c11_before_s2"
                })
            })
            .collect();
        let (events, truncated) = ledger.reconstruction_events();
        let event_rows: Vec<_> = events
            .iter()
            .map(|event| {
                let ids = |ranges: &[[usize; 2]], spans: &mut Spans| {
                    ranges
                        .iter()
                        .map(|&[start, end]| spans.id(ByteSpan { start, end }))
                        .collect::<Vec<_>>()
                };
                json!({"reason": event.reason, "input_span_ids": ids(&event.source_utf8, spans),
                "output_span_ids": ids(&event.result_utf8, spans)})
            })
            .collect();
        json!({
            "reconstruction_events": event_rows,
            "reconstruction_event_limit_reached": truncated,
            "uncapped_projection_census": ledger.projection_census,
            "uncapped_vendor_final_census": ledger.final_projection_census,
            "windows": ledger.window_count,
            "native_observations": ledger.observations,
            "invalid_observations": ledger.invalid_observations,
            "truncated": ledger.row_limit_reached || ledger.hypotheses.len() > ROWS_PER_STAGE,
            "hypotheses": rows,
        })
    })
}

pub(super) fn detail(
    operation: &ReviewOperation,
    report: &DetectionReport,
    queries: &[String],
    groups: &[GroupedReview],
    hybrid_lexical: Option<&HybridLexicalCounts>,
) -> Value {
    let mut spans = Spans::default();
    // Initial geometry goes first so IDs are stable when later approval data is added.
    let product = report.nemo_product_observations();
    let product_rows: Vec<_> = product
        .iter()
        .take(ROWS_PER_STAGE)
        .map(|r| {
            json!({
                "span_id": spans.id(ByteSpan { start: r.raw.start, end: r.raw.end }),
                "projected_label": label_key(&r.raw.label, queries),
                "native_source": native_source(&r.raw.source),
                "score": r.raw.score,
                "category": r.mapped_category,
                "disposition": disposition_key(r.disposition),
                "semantic_meaning": r.semantic_meaning(operation.draft.text())
            })
        })
        .collect();

    // Native evidence after C11's S2 projection includes admission/veto and
    // arbitration. Never export its vendor reference or source-instance text.
    let native_evidence =
        report.nemo_native_evidence().observations().map(|rows| {
            let detail: Vec<_> = rows.iter().take(ROWS_PER_STAGE).enumerate().map(|(id, r)| json!({
            "observation_id": id,
            "span_id": spans.id(ByteSpan { start: r.start, end: r.end }),
            "proposed_label": label_key(&r.proposed_label, queries),
            "effective_label": r.effective_label.as_deref().map(|l| label_key(l, queries)),
            "score": r.native_score,
            "source": r.source,
            "route": r.route,
            "admission": r.admission,
            "reason": r.reason,
            "arbitration": r.arbitration,
        })).collect();
            json!({ "rows_total": rows.len(), "rows": detail })
        });

    let mut remaining_candidates = MAX_IDENTITY_CANDIDATES;
    let pending = report.identifier_reviews();
    let pending_rows: Vec<_> = pending
        .iter()
        .zip(&operation.plan.pending)
        .take(ROWS_PER_STAGE)
        .enumerate()
        .map(|(index, (det, item))| {
            let candidates: Vec<_> = item
                .candidates
                .iter()
                .take(remaining_candidates)
                .enumerate()
                .map(|(index, c)| {
                    json!({
                        "candidate_index": index,
                        "candidate_id": c.id,
                        "saved": c.saved,
                        "compatible": c.compatible,
                        "individual_only": c.individual_only
                    })
                })
                .collect();
            remaining_candidates -= candidates.len();
            json!({
                "review_row_id": index,
                "span_id": spans.id(det.span()),
                "category": det.category(),
                "source": source_key(det.source()),
                "review_reason": item.reason,
                "identity_candidates_total": item.candidates.len(),
                "identity_candidates": candidates,
            })
        })
        .collect();
    let family_proofs: BTreeMap<_, _> = report
        .family_attribution_proofs()
        .iter()
        .take(ROWS_PER_STAGE)
        .map(|p| (p.span, p))
        .collect();
    let automatic_rows: Vec<_> = report
        .entities
        .iter()
        .zip(&operation.plan.proposed)
        .take(ROWS_PER_STAGE)
        .map(|(det, item)| {
            let documentary_proof = family_proofs.get(&det.span()).map(|proof| {
                json!({
                    "origin": "documentary_unique_surname_owner",
                    "nominal_form": "surname",
                    "anchor_span_id": spans.id(proof.anchor),
                    "candidate_compatibility": family_compatibility(proof.compatibility)
                })
            });
            json!({
                "span_id": spans.id(det.span()),
                "documentary_automatic_proof": documentary_proof,
                "category": det.category(),
                "source": source_key(det.source()),
                "identity_group_id": item.group,
            })
        })
        .collect();

    let mut remaining_members = MAX_GROUP_MEMBERS;
    let group_rows: Vec<_> = groups
        .iter()
        .take(ROWS_PER_STAGE)
        .map(|g| {
            let members: Vec<_> = g
                .members
                .iter()
                .take(remaining_members)
                .map(|m| {
                    json!({
                        "span_id": spans.id(m.span),
                        "documentary_candidate_compatibility_not_assignment": m.family_compatibility.map(family_compatibility),
                        "vetoes": m.vetoes.iter().map(|v| veto_key(v)).collect::<Vec<_>>(),
                    })
                })
                .collect();
            remaining_members -= members.len();
            json!({
                "proposal_group_id": g.id,
                "kind": group_kind(g.kind),
                "titled_surname": g.titled_surname,
                "explicit_selection": g.explicit_selection,
                "vetoes": g.vetoes.iter().map(|v| veto_key(v)).collect::<Vec<_>>(),
                "members_total": g.members.len(),
                "members": members
            })
        })
        .collect();
    #[cfg(feature = "s2-portable")]
    let c11 = c11_rows(operation, &mut spans);
    #[cfg(not(feature = "s2-portable"))]
    let c11: Option<Value> = None;

    let approved =
        operation
            .approved
            .as_ref()
            .zip(operation.approved_diagnostic.as_ref())
            .map(|(draft, diagnostic)| {
                let final_report = draft.report();
                let guard = final_report.guard_additions();
                let rows: Vec<_> = final_report
                    .entities
                    .iter()
                    .take(ROWS_PER_STAGE)
                    .map(|det| {
                        json!({
                            "span_id": spans.id(det.span()), "category": det.category(),
                            "source": source_key(det.source()),
                            "replacement_kind": masked_kind(final_report, det.span())
                        })
                    })
                    .collect();
                let guard_rows: Vec<_> = guard.0.iter().take(ROWS_PER_STAGE).map(|addition| json!({
                "span_id": spans.id(addition.span),
                "representative_anchor_span_id": spans.id(addition.representative_anchor),
                "contextual_conflict": addition.contextual_conflict,
                "reason": "residual_name_key"
            })).collect();
                let decision_rows: Vec<_> = diagnostic
                    .decisions
                    .iter()
                    .zip(pending)
                    .enumerate()
                    .map(|(i, (d, det))| {
                        json!({
                            "review_row_id": i,
                            "span_id": spans.id(det.span()),
                            "decision": d,
                        })
                    })
                    .collect();
                let mapping_rows: Vec<_> = diagnostic.mappings.iter().map(|(span, target)| {
                    let target = match target {
                        Mapping::Existing { group } => json!({ "kind": "existing", "identity_group_id": group }),
                        Mapping::New { anchor } => json!({ "kind": "new", "anchor_span_id": spans.id(*anchor) }),
                        Mapping::Replacement { anchor } => json!({ "kind": "replacement", "anchor_span_id": spans.id(*anchor) }),
                    };
                    json!({ "span_id": spans.id(*span), "target": target })
                }).collect();
                json!({
                    "stage": "rust_approved_preview_not_published",
                    "verified_preview_replacements_total": diagnostic.substitutions,
                    "automatic_review_masks_plus_guard_additions_total": diagnostic.guard_resolved_masks,
                    "mapping_edits_total": diagnostic.mappings_total,
                    "mapping_edits": mapping_rows,
                    "decisions_total": pending.len(),
                    "decisions": decision_rows,
                    "final_plan_rows_total": final_report.entities.len(),
                    "final_plan_rows": rows,
                    "guard_additions_total": guard.1,
                    "guard_additions": guard_rows
                })
            });
    let (overlaps, overlaps_truncated) = spans.overlaps();
    let evidence_status = super::evidence_status(operation);
    let known_product = evidence_status.product_and_automatic_family_proofs
        == anonym_core::txt::ReviewEvidenceAvailability::Complete;
    let mut trace = json!({
        "schema": 3,
        "evidence_status": evidence_status,
        "kind": "advanced_local_review_trace",
        "scope": "one_current_review_not_published",
        "confidential": true,
        "geometry_unit": "half_open_utf8_bytes",
        "geometry": spans.geometry,
        "overlapping_span_pairs_not_causal": overlaps,
        "overlap_overflow": overlaps_truncated,
        "c11_before_s2": c11,
        "native_admission_after_s2_projection": native_evidence,
        "product_rows_total": known_product.then_some(product.len()),
        "product_rows": known_product.then_some(product_rows),
        "initial_pending_total": pending.len(),
        "initial_pending": pending_rows,
        "initial_automatic_total": report.entities.len(),
        "initial_automatic": automatic_rows,
        "proposal_groups_total": groups.len(),
        "proposal_groups": group_rows,
        "approved_preview": approved,
        "trace_limits": {
            "rows_per_stage": ROWS_PER_STAGE,
            "group_member_rows": MAX_GROUP_MEMBERS,
            "identity_candidate_rows": MAX_IDENTITY_CANDIDATES,
            "geometric_overlap_pairs": MAX_LINKS
        },
        "not_recorded": ["untraced_reconstruction_branches", "all_automatic_resolver_proofs",
            "publication_or_restoration_success", "user_gestures"]
    });
    if let Some(counts) = hybrid_lexical {
        trace["hybrid_lexical"] = json!(counts);
    }
    trace
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_geometry_gets_one_id_and_partial_overlap_is_distinct() {
        let mut spans = Spans::default();
        let a = spans.id(ByteSpan { start: 5, end: 9 });
        assert_eq!(spans.id(ByteSpan { start: 5, end: 9 }), a);
        let b = spans.id(ByteSpan { start: 3, end: 9 });
        spans.id(ByteSpan { start: 9, end: 13 });
        assert_eq!(spans.overlaps(), (vec![[b, a]], false));
    }
    #[test]
    fn selected_candidate_index_is_not_the_identity_candidate_id() {
        let candidate_ids = [12, 37, 54];
        let choice = ReviewDecision::Link { candidate: 1 };
        let selected = serde_json::to_value(Decision::from_choice(&choice, |index| {
            candidate_ids.get(index).copied()
        }))
        .unwrap();
        assert_eq!(selected["action"], "link");
        assert_eq!(selected["chosen_candidate_index"], 1);
        assert_eq!(selected["chosen_candidate_id"], 37);
        let index = selected["chosen_candidate_index"].as_u64().unwrap() as usize;
        assert_eq!(selected["chosen_candidate_id"], candidate_ids[index]);

        // A missing link is not reported as a successful cross-reference.
        let missing = serde_json::to_value(Decision::from_choice(
            &ReviewDecision::Link { candidate: 4 },
            |index| candidate_ids.get(index).copied(),
        ))
        .unwrap();
        assert_eq!(missing["chosen_candidate_index"], 4);
        assert!(missing.get("chosen_candidate_id").is_none());

        let separate =
            serde_json::to_value(Decision::from_choice(&ReviewDecision::Separate, |_| {
                panic!("no lookup for a non-link decision")
            }))
            .unwrap();
        assert!(separate.get("chosen_candidate_index").is_none());
        assert!(separate.get("chosen_candidate_id").is_none());
    }
    #[test]
    fn documentary_compatibility_exports_only_fixed_counts_and_flags() {
        assert_eq!(veto_key("UnresolvedFamilyRole"), "unresolved_family_role");
        assert_eq!(veto_key("ConflictingFamilyRole"), "conflicting_family_role");
        let proof = family_compatibility(
            anonym_core::txt::nemo_exact_group_research::FamilyCompatibility {
                compatible: 2,
                indeterminate: 1,
                nominal_component_conflict: true,
                family_role_indeterminate: true,
                family_role_conflict: false,
                ..Default::default()
            },
        );
        assert_eq!(proof["compatible_candidates"], 2);
        assert_eq!(proof["indeterminate_candidates"], 1);
        assert_eq!(proof["role_conflict"], true);
        assert_eq!(proof["family_role_indeterminate"], true);
        assert_eq!(proof["family_role_conflict"], false);
        assert_eq!(proof["nominal_component_conflict"], true);
        let fields = proof.as_object().unwrap();
        assert_eq!(fields.len(), 12);
        assert!(
            fields
                .values()
                .all(|value| value.is_u64() || value.is_boolean()),
            "no text, owner ID, anchor fingerprint or nested content"
        );
    }

    #[test]
    fn privacy_codes_fail_closed_to_other_and_never_serialize_input_string() {
        let arbitrary = "PRIVATE-path_or_value";
        assert_eq!(veto_key(arbitrary), "other");
        assert_eq!(native_source(arbitrary), "other");
        assert_eq!(group_kind(arbitrary), "other");
    }
}
