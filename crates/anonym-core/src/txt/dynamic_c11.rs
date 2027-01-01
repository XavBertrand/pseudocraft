//! Headless review qualification from an immutable prepared report.
//! Uses the same candidacy, review choices, mapping and export guard as the desktop.
use super::{
    ByteSpan, DetectionReport, MappingEdit, MappingTarget, ProcessingResult, ReviewDecision,
    ReviewPlan, TxtError, TxtSession, decode,
    nemo_exact_group_research::{
        draft_identity_groups, exact_person_groups_in_prepared_review, existing_owner_groups,
        validate_draft_identity_links,
    },
    nemo_organization_group_research::organization_suggestions_in_prepared_review,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    Precedent,
    Prototype,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioChoice {
    MaskAmbiguousPerson,
    Mask,
    Separate,
    Substitute,
    ExcludeFalsePositive,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndividualDecision {
    pub span: ByteSpan,
    pub choice: ScenarioChoice,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScenarioAction {
    ConfirmExisting {
        spans: Vec<ByteSpan>,
    },
    ConfirmNew {
        spans: Vec<ByteSpan>,
    },
    Create {
        anchor: ByteSpan,
    },
    AttachDraft {
        anchor: ByteSpan,
        spans: Vec<ByteSpan>,
    },
    Decide {
        span: ByteSpan,
        choice: ScenarioChoice,
    },
    /// Evaluate an explicitly enumerated set of individual decisions in one
    /// preview transaction. The cost is one decision for every occurrence.
    DecideIndividually {
        decisions: Vec<IndividualDecision>,
    },
    Undo,
}

#[derive(Clone)]
struct State {
    decisions: Vec<ReviewDecision>,
    manual: Vec<MappingEdit>,
    derived: Vec<MappingEdit>,
    entered_individually: Vec<MappingEdit>,
    confirmed: Vec<Vec<ByteSpan>>,
    actions: usize,
}

#[derive(Serialize)]
pub struct ScenarioStep {
    pub step: usize,
    pub status: &'static str,
    pub path: &'static str,
    pub decisions_charged: usize,
    pub cumulative_decisions: usize,
    pub unresolved_mentions: usize,
    pub newly_resolved_mentions: usize,
    pub returned_to_review: usize,
    pub usable_groups: usize,
    pub new_collective_proposals: usize,
    pub group_covered_distinct: usize,
    pub remaining_conditional_actions: Option<usize>,
    pub rust_draft_identities_created: usize,
    pub active_preview_allocations: Option<usize>,
    pub new_preview_allocations: Option<usize>,
    #[serde(skip)]
    draft_proposals: Vec<super::nemo_exact_group_research::DraftIdentityGroup>,
}

impl ScenarioStep {
    /// Local inspection only. Never include these source ranges in shared metrics.
    pub fn local_draft_proposals(&self) -> &[super::nemo_exact_group_research::DraftIdentityGroup] {
        &self.draft_proposals
    }
}

#[derive(Serialize)]
pub struct ScenarioSummary {
    pub steps: Vec<ScenarioStep>,
    pub complete: bool,
    pub guarded_rewrite: &'static str,
    pub independent_protections_covered: Option<bool>,
    pub identical_sources_in_confirmed_group_emit_same: Option<bool>,
    pub restoration_exact_after_dictionary_reload: Option<bool>,
    pub restored_substitution_pairs: Option<usize>,
    pub incorrect_restored_pairs: Option<usize>,
    pub incorrect_owner_attributions: Option<usize>,
    pub ui_gestures: Option<usize>,
    #[serde(skip)]
    output_digest: Option<[u8; 32]>,
    #[serde(skip)]
    reviewed_projection_digest: Option<[u8; 32]>,
    #[serde(skip)]
    local_substitutions: Vec<LocalSubstitution>,
}

/// Kept exclusively in an explicitly requested private qualification file.
#[derive(Serialize)]
pub struct LocalSubstitution {
    source: ByteSpan,
    output: ByteSpan,
    emitted: String,
    owner_digest: Option<String>,
    restored_exactly: bool,
}

impl ScenarioSummary {
    pub fn local_substitutions(&self) -> &[LocalSubstitution] {
        &self.local_substitutions
    }
    /// Does not expose a content fingerprint even in JSON. Only compare
    /// successfully rendered, fully and explicitly resolved scenarios.
    pub fn same_output(&self, other: &Self) -> Option<bool> {
        Some(self.output_digest? == other.output_digest?)
    }

    /// Compare only the resolved subset and unresolved set of two accepted
    /// prefixes, not a document export or an owner-reference assessment.
    pub fn same_reviewed_projection(&self, other: &Self) -> Option<bool> {
        Some(self.reviewed_projection_digest? == other.reviewed_projection_digest?)
    }
}

fn automatic(choice: &ReviewDecision) -> bool {
    matches!(choice, ReviewDecision::Automatic)
}

fn unresolved(state: &State, report: &DetectionReport) -> BTreeSet<ByteSpan> {
    report
        .identifier_reviews()
        .iter()
        .zip(&state.decisions)
        .filter_map(|(row, decision)| automatic(decision).then_some(row.span()))
        .collect()
}

fn touched(state: &State) -> BTreeSet<ByteSpan> {
    state
        .manual
        .iter()
        .chain(&state.derived)
        .chain(&state.entered_individually)
        .map(|edit| edit.span)
        .collect()
}

fn draft_groups(
    text: &str,
    report: &DetectionReport,
    plan: &ReviewPlan,
    state: &State,
) -> Result<Vec<super::nemo_exact_group_research::DraftIdentityGroup>, TxtError> {
    let derived = state
        .derived
        .iter()
        .chain(&state.entered_individually)
        .map(|edit| edit.span)
        .collect();
    draft_identity_groups(
        text,
        report,
        plan,
        &state.decisions,
        &state.manual,
        &derived,
    )
}

fn suggestions(
    text: &str,
    report: &DetectionReport,
    plan: &ReviewPlan,
    state: &State,
    arm: Arm,
) -> Result<BTreeSet<(u8, Vec<ByteSpan>)>, TxtError> {
    let unresolved = unresolved(state, report);
    let additional = if arm == Arm::Prototype {
        draft_groups(text, report, plan, state)?
    } else {
        Vec::new()
    };
    let covered: BTreeSet<_> = additional
        .iter()
        .flat_map(|group| group.members.iter().copied())
        .collect();
    let mut groups = BTreeSet::new();
    for group in exact_person_groups_in_prepared_review(text, report, plan)? {
        let eligible: Vec<_> = group
            .members
            .iter()
            .filter(|row| {
                group.vetoes.is_empty() && row.vetoes.is_empty() && unresolved.contains(&row.span)
            })
            .map(|row| row.span)
            .collect();
        if eligible.len() >= 2 && !eligible.iter().any(|span| covered.contains(span)) {
            groups.insert((0, eligible));
        }
    }
    for group in organization_suggestions_in_prepared_review(text, report, plan)? {
        let eligible: Vec<_> = group
            .members
            .iter()
            .copied()
            .filter(|span| unresolved.contains(span))
            .collect();
        if group.vetoes.is_empty() && eligible.len() >= 2 {
            groups.insert((1, eligible));
        }
    }
    for group in existing_owner_groups(text, report, plan, &state.decisions, &touched(state))? {
        groups.insert((2, group.iter().map(|row| row.span).collect()));
    }
    for group in additional {
        if group.members.len() >= 2 {
            groups.insert((3, group.members));
        }
    }
    Ok(groups)
}

fn preview(
    input: &[u8],
    session: &TxtSession,
    report: &DetectionReport,
    plan: &ReviewPlan,
    state: &State,
) -> Result<(ProcessingResult, TxtSession), TxtError> {
    let source = decode(input)?.0;
    let derived: Vec<_> = state
        .derived
        .iter()
        .chain(&state.entered_individually)
        .cloned()
        .collect();
    validate_draft_identity_links(
        source,
        report,
        plan,
        &state.decisions,
        &state.manual,
        &derived,
        &BTreeSet::new(),
    )?;
    let mut candidate = report.clone();
    candidate.resolve_export_review(input, plan, &state.decisions, report)?;
    let mapping: Vec<_> = state
        .manual
        .iter()
        .chain(&state.derived)
        .chain(&state.entered_individually)
        .cloned()
        .collect();
    candidate.apply_mapping(plan, &mapping)?;
    candidate.apply_c11_declared_name_forms(source, report, &derived)?;
    // Neither a tentative decision nor an interim renderer updates the starting dictionary.
    let mut scratch = TxtSession::from_snapshot(session.snapshot())?;
    let output = scratch.rewrite(input, candidate)?;
    Ok((output, scratch))
}

fn row(report: &DetectionReport, state: &State, span: ByteSpan) -> Result<usize, TxtError> {
    let i = report
        .identifier_reviews()
        .binary_search_by_key(&span, |row| row.span())
        .map_err(|_| TxtError::InvalidSpan)?;
    if !automatic(&state.decisions[i]) {
        return Err(TxtError::StaleReport);
    }
    Ok(i)
}

fn select(
    report: &DetectionReport,
    state: &State,
    spans: &[ByteSpan],
) -> Result<Vec<usize>, TxtError> {
    if spans.is_empty()
        || spans.len() > 512
        || spans.iter().copied().collect::<BTreeSet<_>>().len() != spans.len()
    {
        return Err(TxtError::InvalidSpan);
    }
    spans
        .iter()
        .copied()
        .map(|span| row(report, state, span))
        .collect()
}

fn apply(
    text: &str,
    report: &DetectionReport,
    plan: &ReviewPlan,
    state: &mut State,
    arm: Arm,
    action: &ScenarioAction,
) -> Result<(&'static str, usize), TxtError> {
    match action {
        ScenarioAction::ConfirmExisting { spans } => {
            if spans.len() < 2 {
                return Err(TxtError::InvalidSpan);
            }
            let indices = select(report, state, spans)?;
            let proposals =
                existing_owner_groups(text, report, plan, &state.decisions, &touched(state))?;
            let group = proposals
                .iter()
                .find(|group| {
                    spans
                        .iter()
                        .all(|span| group.iter().any(|member| member.span == *span))
                })
                .ok_or(TxtError::StaleReport)?;
            for (&index, span) in indices.iter().zip(spans) {
                let member = group
                    .iter()
                    .find(|member| member.span == *span)
                    .ok_or(TxtError::StaleReport)?;
                state.decisions[index] = ReviewDecision::Link {
                    candidate: member.candidate,
                };
            }
            state.confirmed.push(spans.clone());
            Ok(("rust_existing_owner_confirmation", 1))
        }
        ScenarioAction::ConfirmNew { spans } => {
            if spans.len() < 2 {
                return Err(TxtError::InvalidSpan);
            }
            let indices = select(report, state, spans)?;
            let groups = exact_person_groups_in_prepared_review(text, report, plan)?;
            if !groups.iter().any(|group| {
                group.vetoes.is_empty()
                    && spans.iter().all(|span| {
                        group
                            .members
                            .iter()
                            .any(|member| member.span == *span && member.vetoes.is_empty())
                    })
            }) {
                return Err(TxtError::StaleReport);
            }
            let anchor = *spans.iter().min().ok_or(TxtError::InvalidSpan)?;
            for (&index, &span) in indices.iter().zip(spans) {
                state.decisions[index] = ReviewDecision::Separate;
                state.manual.push(MappingEdit {
                    span,
                    target: MappingTarget::New { anchor },
                });
            }
            state.confirmed.push(spans.clone());
            Ok(("rust_new_identity_group_confirmation", 1))
        }
        ScenarioAction::Create { anchor } => {
            let i = row(report, state, *anchor)?;
            state.decisions[i] = ReviewDecision::Separate;
            state.manual.push(MappingEdit {
                span: *anchor,
                target: MappingTarget::New { anchor: *anchor },
            });
            Ok(("create_draft_identity", 1))
        }
        ScenarioAction::AttachDraft { anchor, spans } => {
            let indices = select(report, state, spans)?;
            let target = MappingTarget::New { anchor: *anchor };
            // Same predetermined, locally authorized members and target in
            // both arms. Without the new UI action, the preceding arm enters
            // each of those same links manually; no scope is selected by gold.
            let groups = draft_groups(text, report, plan, state)?;
            if !groups.iter().any(|group| {
                group.target == target && spans.iter().all(|span| group.members.contains(span))
            }) {
                return Err(TxtError::StaleReport);
            }
            for (&i, &span) in indices.iter().zip(spans) {
                state.decisions[i] = ReviewDecision::Separate;
                let edit = MappingEdit {
                    span,
                    target: target.clone(),
                };
                if arm == Arm::Prototype {
                    state.derived.push(edit);
                } else {
                    state.entered_individually.push(edit);
                }
            }
            let mut linked = spans.clone();
            linked.push(*anchor);
            state.confirmed.push(linked);
            if arm == Arm::Prototype {
                Ok(("rust_draft_identity_confirmation", 1))
            } else {
                Ok(("individual_mapping_baseline", spans.len()))
            }
        }
        ScenarioAction::Decide { span, choice } => {
            let i = row(report, state, *span)?;
            state.decisions[i] = choice.review_decision();
            Ok(("explicit_review_decision", 1))
        }
        ScenarioAction::DecideIndividually { decisions } => {
            let spans: Vec<_> = decisions.iter().map(|decision| decision.span).collect();
            let indices = select(report, state, &spans)?;
            for (index, decision) in indices.into_iter().zip(decisions) {
                state.decisions[index] = decision.choice.review_decision();
            }
            Ok(("individual_decisions_one_preview", decisions.len()))
        }
        ScenarioAction::Undo => Err(TxtError::InvalidSpan),
    }
}

impl ScenarioChoice {
    fn review_decision(self) -> ReviewDecision {
        match self {
            Self::MaskAmbiguousPerson => ReviewDecision::MaskAmbiguousPerson,
            Self::Mask => ReviewDecision::Mask,
            Self::Separate => ReviewDecision::Separate,
            Self::Substitute => ReviewDecision::Substitute,
            Self::ExcludeFalsePositive => ReviewDecision::ExcludeFalsePositive,
        }
    }
}

fn visible_allocations(
    result: &ProcessingResult,
    pending: &BTreeSet<ByteSpan>,
) -> Result<BTreeMap<ByteSpan, Vec<u8>>, TxtError> {
    let text = decode(&result.bytes)?.0;
    result
        .replacement_spans()
        .iter()
        .filter(|row| {
            !pending
                .iter()
                .any(|span| span.start < row.source.end && row.source.start < span.end)
        })
        .map(|row| Ok((row.source, row.output.slice(text)?.as_bytes().to_vec())))
        .collect()
}

fn covers(span: ByteSpan, replacement: &[super::ReplacementSpan]) -> bool {
    let mut cursor = span.start;
    for row in replacement
        .iter()
        .filter(|row| row.source.end > span.start && row.source.start < span.end)
    {
        if row.source.start > cursor {
            return false;
        }
        cursor = cursor.max(row.source.end);
    }
    cursor >= span.end
}

/// Prescribed encounter/confirmation replay; no model, persistence, case
/// mutation, or text/geometry in the output summary. A declined transaction
/// keeps the old draft and stops the common scenario.
pub fn run(
    input: &[u8],
    session: &mut TxtSession,
    report: &DetectionReport,
    plan: &ReviewPlan,
    arm: Arm,
    actions: &[ScenarioAction],
) -> Result<ScenarioSummary, TxtError> {
    if report.identifier_reviews().len() != plan.pending.len() || actions.len() > 2_500 {
        return Err(TxtError::InvalidSpan);
    }
    let text = decode(input)?.0;
    let mut state = State {
        decisions: vec![ReviewDecision::Automatic; plan.pending.len()],
        manual: Vec::new(),
        derived: Vec::new(),
        entered_individually: Vec::new(),
        confirmed: Vec::new(),
        actions: 0,
    };
    let mut history = Vec::<(State, usize)>::new();
    let mut steps = Vec::new();
    let mut before_pending = unresolved(&state, report);
    let mut before_groups = BTreeSet::new();
    let mut before_allocations = None::<BTreeMap<ByteSpan, Vec<u8>>>;
    let mut accepted_all = true;
    let mut prepared_preview = preview(input, session, report, plan, &state).ok();
    for (number, action) in std::iter::once(None)
        .chain(actions.iter().map(Some))
        .enumerate()
    {
        let (status, path, cost) = if let Some(action) = action {
            let mut next = state.clone();
            let resolution =
                if matches!(action, ScenarioAction::Undo) {
                    history.last().cloned().ok_or(TxtError::StaleReport).map(
                        |(previous, undo_cost)| {
                            next = previous;
                            ("undo_review_transaction", undo_cost)
                        },
                    )
                } else {
                    apply(text, report, plan, &mut next, arm, action)
                };
            match resolution.and_then(|result| {
                preview(input, session, report, plan, &next).map(|rendered| (result, rendered))
            }) {
                Ok(((path, cost), rendered)) => {
                    prepared_preview = Some(rendered);
                    next.actions = state.actions + cost;
                    if matches!(action, ScenarioAction::Undo) {
                        history.pop();
                    } else {
                        history.push((state, cost));
                    }
                    state = next;
                    ("accepted", path, cost)
                }
                Err(_) => {
                    accepted_all = false;
                    ("blocked", "rust_rejected_transaction", 0)
                }
            }
        } else {
            ("initial", "no_action", 0)
        };
        let pending = unresolved(&state, report);
        let groups = suggestions(text, report, plan, &state, arm)?;
        let union: BTreeSet<_> = groups
            .iter()
            .flat_map(|(_, spans)| spans.iter())
            .copied()
            .collect();
        let membership: usize = groups.iter().map(|(_, spans)| spans.len()).sum();
        let conditional =
            (membership == union.len()).then(|| pending.len() - union.len() + groups.len());
        let allocations = prepared_preview
            .as_ref()
            .and_then(|(result, _)| visible_allocations(result, &pending).ok());
        let new_allocations =
            allocations
                .as_ref()
                .zip(before_allocations.as_ref())
                .map(|(new, old)| {
                    new.iter()
                        .filter(|(span, value)| old.get(span) != Some(value))
                        .count()
                });
        steps.push(ScenarioStep {
            step: number, status, path, decisions_charged: cost, cumulative_decisions: state.actions,
            unresolved_mentions: pending.len(), newly_resolved_mentions: before_pending.difference(&pending).count(),
            returned_to_review: pending.difference(&before_pending).count(), usable_groups: groups.len(),
            new_collective_proposals: if number == 0 { 0 } else { groups.difference(&before_groups).count() },
            group_covered_distinct: union.len(), remaining_conditional_actions: conditional,
            rust_draft_identities_created: state.manual.iter().filter(|edit|
                matches!(edit.target, MappingTarget::New { anchor } if anchor == edit.span)).count(),
            active_preview_allocations: allocations.as_ref().map(BTreeMap::len),
            new_preview_allocations: new_allocations,
            draft_proposals: if arm == Arm::Prototype { draft_groups(text, report, plan, &state)? } else { Vec::new() },
        });
        before_pending = pending;
        before_groups = groups;
        before_allocations = allocations;
        if !accepted_all {
            break;
        }
    }

    let complete = accepted_all && before_pending.is_empty();
    let reviewed_projection_digest = if accepted_all {
        before_allocations.as_ref().map(|allocations| {
            let mut digester = Sha256::new();
            for span in &before_pending {
                digester.update([0]);
                digester.update((span.start as u64).to_le_bytes());
                digester.update((span.end as u64).to_le_bytes());
            }
            for (span, value) in allocations {
                digester.update([1]);
                digester.update((span.start as u64).to_le_bytes());
                digester.update((span.end as u64).to_le_bytes());
                digester.update((value.len() as u64).to_le_bytes());
                digester.update(value);
            }
            digester.finalize().into()
        })
    } else {
        None
    };
    let mut result = ScenarioSummary {
        steps,
        complete,
        guarded_rewrite: "not_attempted_incomplete",
        independent_protections_covered: None,
        identical_sources_in_confirmed_group_emit_same: None,
        restoration_exact_after_dictionary_reload: None,
        restored_substitution_pairs: None,
        incorrect_restored_pairs: None,
        incorrect_owner_attributions: None,
        ui_gestures: None,
        output_digest: None,
        reviewed_projection_digest,
        local_substitutions: Vec::new(),
    };
    if complete {
        if let Some((output, scratch)) = prepared_preview {
            let source = std::str::from_utf8(&output.bytes).map_err(|_| TxtError::Integrity)?;
            let mut serialized =
                serde_json::to_vec(&scratch.snapshot()).map_err(|_| TxtError::Integrity)?;
            let recovered = serde_json::from_slice(&serialized).map_err(|_| TxtError::Integrity);
            serialized.fill(0);
            let reopened = TxtSession::from_snapshot(recovered?)?;
            let restored = reopened.restore(source);
            result.guarded_rewrite = "completed_in_memory";
            result.restoration_exact_after_dictionary_reload =
                Some(restored.plain_text.as_bytes() == input);
            let body = decode(&output.bytes)?.0;
            for replacement in output.replacement_spans() {
                let emitted = replacement.output.slice(body)?;
                let original = replacement.source.slice(text)?;
                let restored_exactly = reopened.restore(emitted).plain_text == original;
                let owner = output
                    .detections
                    .review_choices
                    .get(&replacement.source)
                    .map(|choice| choice.owner_and_form().0)
                    .or_else(|| {
                        output
                            .detections
                            .entities
                            .iter()
                            .find(|row| row.span == replacement.source)
                            .and_then(|row| {
                                row.identity
                                    .as_ref()
                                    .map(|identity| identity.canonical.as_str())
                            })
                    });
                result.local_substitutions.push(LocalSubstitution {
                    source: replacement.source,
                    output: replacement.output,
                    emitted: emitted.to_owned(),
                    owner_digest: owner
                        .map(|owner| format!("{:x}", Sha256::digest(owner.as_bytes()))),
                    restored_exactly,
                });
            }
            result.restored_substitution_pairs = Some(result.local_substitutions.len());
            result.incorrect_restored_pairs = Some(
                result
                    .local_substitutions
                    .iter()
                    .filter(|row| !row.restored_exactly)
                    .count(),
            );
            result.independent_protections_covered = Some(
                report
                    .entities
                    .iter()
                    .chain(report.identifier_reviews())
                    .filter(|item| item.category().requires_masking())
                    .all(|item| covers(item.span(), output.replacement_spans())),
            );
            let allocations = visible_allocations(&output, &BTreeSet::new())?;
            if !state.confirmed.is_empty() {
                result.identical_sources_in_confirmed_group_emit_same =
                    Some(state.confirmed.iter().all(|members| {
                        let mut spans = BTreeMap::<&str, &Vec<u8>>::new();
                        members.iter().all(|span| {
                            span.slice(text)
                                .ok()
                                .zip(allocations.get(span))
                                .is_some_and(|(source, output)| {
                                    spans
                                        .insert(source, output)
                                        .is_none_or(|previous| previous == output)
                                })
                        })
                    }));
            }
            result.output_digest = Some(Sha256::digest(&output.bytes).into());
        } else {
            result.guarded_rewrite = "blocked_by_rust";
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nemo_replay::{ProductPhase, c11_archive::replay_c11_before_s2};
    use serde_json::json;

    const TEXT: &str =
        "\u{feff}Éloane Morval comparaît.\r\nÉloane Morval témoigne.\r\nÉloane Morval répond.\r\n";

    fn case() -> (TxtSession, DetectionReport, ReviewPlan, Vec<ByteSpan>) {
        let session = TxtSession::with_seed([42; 32]);
        let text = decode(TEXT.as_bytes()).unwrap().0;
        let mut spans = Vec::new();
        let rows: Vec<_> = text.match_indices("Éloane Morval").map(|(start, value)| {
            let end = start + value.len();
            spans.push(ByteSpan {start,end});
            json!({"label":"person","utf8":[start,end],"chars":[text[..start].chars().count(),text[..end].chars().count()],"score":0.97})
        }).collect();
        let archive = serde_json::to_vec(&json!({
            "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
            "source_sha256":format!("{:x}",Sha256::digest(TEXT.as_bytes())),
            "window_count":1,"complete":true,"decoded_unique_rows":rows.len(),"rows":rows
        }))
        .unwrap();
        let ProductPhase::Ready { report, review } =
            replay_c11_before_s2(TEXT.as_bytes(), &archive, &session, &[]).unwrap()
        else {
            panic!("prepared replay expected");
        };
        assert_eq!(review.pending.len(), 3);
        (session, *report, *review, spans)
    }

    #[test]
    fn dynamic_same_confirmed_intent_rewrites_identically_without_counting_a_gesture() {
        let (mut session, report, plan, spans) = case();
        let actions = [
            ScenarioAction::Create { anchor: spans[0] },
            ScenarioAction::AttachDraft {
                anchor: spans[0],
                spans: spans[1..].to_vec(),
            },
        ];
        let before = run(
            TEXT.as_bytes(),
            &mut session,
            &report,
            &plan,
            Arm::Precedent,
            &actions,
        )
        .unwrap();
        let after = run(
            TEXT.as_bytes(),
            &mut session,
            &report,
            &plan,
            Arm::Prototype,
            &actions,
        )
        .unwrap();
        assert_eq!(after.steps[1].new_collective_proposals, 1);
        assert_eq!(after.steps[2].newly_resolved_mentions, 2);
        assert_eq!(before.steps[2].cumulative_decisions, 3);
        assert_eq!(after.steps[2].cumulative_decisions, 2);
        assert_eq!(after.same_output(&before), Some(true));
        assert_eq!(after.same_reviewed_projection(&before), Some(true));
        assert_eq!(after.restoration_exact_after_dictionary_reload, Some(true));
        assert_eq!(
            after.identical_sources_in_confirmed_group_emit_same,
            Some(true)
        );
        assert_eq!(after.ui_gestures, None);
        assert_eq!(after.incorrect_owner_attributions, None);
        assert!(
            session.mappings().next().is_none(),
            "simulation must not mutate the source dictionary"
        );
    }

    fn explicit_fixture(
        input: &str,
        annotations: &[(&str, &str)],
    ) -> (TxtSession, DetectionReport, ReviewPlan, Vec<ByteSpan>) {
        let session = TxtSession::with_seed([42; 32]);
        let mut cursor = 0;
        let mut spans = Vec::new();
        let rows: Vec<_> = annotations.iter().map(|(value, label)| {
            let start = cursor + input[cursor..].find(value).unwrap();
            let end = start + value.len();
            cursor = end;
            spans.push(ByteSpan { start, end });
            json!({"label":label,"utf8":[start,end],"chars":[input[..start].chars().count(),input[..end].chars().count()],"score":0.97})
        }).collect();
        let archive = serde_json::to_vec(&json!({
            "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
            "source_sha256":format!("{:x}",Sha256::digest(input.as_bytes())),
            "window_count":1,"complete":true,"decoded_unique_rows":rows.len(),"rows":rows
        }))
        .unwrap();
        let ProductPhase::Ready { report, review } =
            replay_c11_before_s2(input.as_bytes(), &archive, &session, &[]).unwrap()
        else {
            panic!("prepared replay expected");
        };
        (session, *report, *review, spans)
    }

    #[test]
    fn creating_full_anchor_can_confirm_typed_components_in_one_action_and_restore() {
        let input = "Éloane Morval déclare.\r\nPrénom : Éloane\r\nNom de famille : Morval\r\n";
        let (mut session, report, plan, spans) = explicit_fixture(
            input,
            &[
                ("Éloane Morval", "full_name"),
                ("Éloane", "first_name"),
                ("Morval", "last_name"),
            ],
        );
        assert_eq!(plan.pending.len(), 3);
        let actions = [
            ScenarioAction::Create { anchor: spans[0] },
            ScenarioAction::AttachDraft {
                anchor: spans[0],
                spans: spans[1..].to_vec(),
            },
        ];
        let before = run(
            input.as_bytes(),
            &mut session,
            &report,
            &plan,
            Arm::Precedent,
            &actions,
        )
        .unwrap();
        let after = run(
            input.as_bytes(),
            &mut session,
            &report,
            &plan,
            Arm::Prototype,
            &actions,
        )
        .unwrap();
        assert_eq!(after.steps[1].new_collective_proposals, 1);
        assert_eq!(after.steps[2].newly_resolved_mentions, 2);
        assert_eq!(after.steps[2].cumulative_decisions, 2);
        assert_eq!(before.steps[2].cumulative_decisions, 3);
        assert_eq!(after.same_output(&before), Some(true));
        assert_eq!(after.restoration_exact_after_dictionary_reload, Some(true));
        let applied = after.local_substitutions();
        let full = applied.iter().find(|row| row.source == spans[0]).unwrap();
        let given = applied.iter().find(|row| row.source == spans[1]).unwrap();
        let surname = applied.iter().find(|row| row.source == spans[2]).unwrap();
        assert_eq!(full.owner_digest, given.owner_digest);
        assert_eq!(full.owner_digest, surname.owner_digest);
        assert_eq!(
            full.emitted,
            format!("{} {}", given.emitted, surname.emitted)
        );
        let undo = [
            actions[0].clone(),
            actions[1].clone(),
            ScenarioAction::Undo,
            ScenarioAction::Undo,
            actions[1].clone(),
        ];
        let rewind = run(
            input.as_bytes(),
            &mut session,
            &report,
            &plan,
            Arm::Prototype,
            &undo,
        )
        .unwrap();
        assert_eq!(rewind.steps[3].returned_to_review, 2);
        assert_eq!(rewind.steps[5].status, "blocked");
        assert_eq!(rewind.steps[5].unresolved_mentions, 3);
    }

    #[test]
    fn competing_same_surname_is_withheld_without_withdrawing_independent_given_names() {
        let input = "Éloane Morval déclare.\nAlma Morval conteste.\nPrénom : Éloane\nNom de famille : Morval\nPrénom : Éloane\n";
        let (mut session, report, plan, spans) = explicit_fixture(
            input,
            &[
                ("Éloane Morval", "full_name"),
                ("Alma Morval", "full_name"),
                ("Éloane", "first_name"),
                ("Morval", "last_name"),
                ("Éloane", "first_name"),
            ],
        );
        let outcome = run(
            input.as_bytes(),
            &mut session,
            &report,
            &plan,
            Arm::Prototype,
            &[ScenarioAction::Create { anchor: spans[0] }],
        )
        .unwrap();
        let groups = outcome.steps[1].local_draft_proposals();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].members, vec![spans[2], spans[4]]);
        assert!(!outcome.complete);
    }

    #[test]
    fn dynamic_undo_and_stale_anchor_never_count_unfinished_export_as_restored() {
        let (mut session, report, plan, spans) = case();
        let actions = [
            ScenarioAction::Create { anchor: spans[0] },
            ScenarioAction::AttachDraft {
                anchor: spans[0],
                spans: spans[1..].to_vec(),
            },
            ScenarioAction::Undo,
            ScenarioAction::Undo,
            ScenarioAction::AttachDraft {
                anchor: spans[0],
                spans: spans[1..].to_vec(),
            },
        ];
        for (arm, spent) in [(Arm::Prototype, 4), (Arm::Precedent, 6)] {
            let observed =
                run(TEXT.as_bytes(), &mut session, &report, &plan, arm, &actions).unwrap();
            assert_eq!(observed.steps[3].returned_to_review, 2);
            assert_eq!(observed.steps[5].status, "blocked");
            assert_eq!(observed.steps[5].cumulative_decisions, spent);
            assert_eq!(observed.steps[5].unresolved_mentions, 3);
            assert!(!observed.complete);
            assert_eq!(observed.restoration_exact_after_dictionary_reload, None);
        }
    }
}
