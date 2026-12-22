//! Private worksheet and aggregate-only scenario report. No model APIs.
use super::*;
use anonym_core::txt::{
    DetectionReport, MappingTarget, ReviewDecision, ReviewPlan,
    dynamic_c11::{Arm, IndividualDecision, ScenarioAction, ScenarioChoice, ScenarioSummary, run},
    nemo_exact_group_research::{exact_group_entry_census, existing_owner_groups},
};

#[path = "census.rs"]
mod census;

const MAX_SCRIPT_BYTES: u64 = 512 * 1024;
const MAX_ACTIONS: usize = 4096;
const MAX_WORKSHEET_ROWS: usize = 16_384;
const CONTEXT_CHARACTERS: usize = 70;
const SURFACE_CHARACTERS: usize = 160;

struct Study {
    input: Vec<u8>,
    seal: Seal,
    fixed_seed: [u8; 32],
    report: Box<DetectionReport>,
    review: Box<ReviewPlan>,
    anchor_ids: BTreeMap<String, ByteSpan>,
    row_uniqueness: BTreeMap<ByteSpan, usize>,
    worksheet_token: String,
}

struct Destination {
    dir: PathBuf,
    name: String,
}

impl Destination {
    fn new(path: &Path, prefix: &str) -> Outcome<Self> {
        let dir = private_dir(path.parent().ok_or("invalid output directory")?)?;
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or("invalid output filename")?;
        ensure(
            name.starts_with(prefix)
                && name.ends_with(".json")
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')),
            "invalid output basename",
        )?;
        check_absent(&dir.join(name))?;
        Ok(Self {
            dir,
            name: name.to_owned(),
        })
    }

    fn emit(&self, value: &Value) -> Outcome<()> {
        publish(&self.dir, &self.name, &json_bytes(value)?)
    }
}

fn occurrence_id(token: &str, span: ByteSpan) -> String {
    let identity = sha(format!(
        "c11-pilot-occurrence-v1:{token}:{}:{}",
        span.start, span.end
    )
    .as_bytes());
    format!("o_{}", &identity[..24])
}

fn automatic_anchor_id(token: &str, span: ByteSpan) -> String {
    let identity =
        sha(format!("c11-pilot-anchor-v1:{token}:{}:{}", span.start, span.end).as_bytes());
    format!("o_{}", &identity[..24])
}

fn group_id(token: &str, kind: &str, members: &[String]) -> String {
    let identity =
        sha(format!("c11-pilot-group-v1:{token}:{kind}:{}", members.join(":")).as_bytes());
    format!("g_{}", &identity[..24])
}

fn worksheet_token(seal: &Seal, fixed_seed: &[u8; 32], build: &str) -> String {
    sha(format!(
        "c11-pilot-worksheet-v1:{}:{}:{}:{build}",
        seal.source_sha256,
        seal.capture_sha256,
        sha(fixed_seed)
    )
    .as_bytes())
}

fn load(source: &Path, capture: &Path, fixed_seed: &str, build: &str) -> Outcome<Study> {
    ensure(
        capture.file_name() == Some(OsStr::new(CAPTURE_FILE)),
        "capture input must be named capture.json",
    )?;
    let archive_dir = private_dir(capture.parent().ok_or("invalid capture directory")?)?;
    let input = read(source, MAX_SOURCE_BYTES, false)?;
    let archive = read(&archive_dir.join(CAPTURE_FILE), MAX_CAPTURE_BYTES, true)?;
    let seal = check_seal(&archive_dir, &input, &archive)?;
    let fixed_seed = seed(fixed_seed)?;
    let ProductPhase::Ready { report, review } =
        replay_c11_before_s2(&input, &archive, &TxtSession::with_seed(fixed_seed), &[])
            .map_err(|_| "invalid decoded archive")?
    else {
        return Err("the replay did not prepare a complete initial review");
    };
    ensure(
        report.identifier_reviews().len() == review.pending.len(),
        "review row accounting is inconsistent",
    )?;
    let token = worksheet_token(&seal, &fixed_seed, build);
    let mut row_uniqueness = BTreeMap::new();
    for row in report.identifier_reviews() {
        *row_uniqueness.entry(row.span()).or_insert(0) += 1;
    }
    let mut anchor_ids = BTreeMap::new();
    for (span, count) in &row_uniqueness {
        if *count == 1 {
            ensure(
                anchor_ids
                    .insert(occurrence_id(&token, *span), *span)
                    .is_none(),
                "worksheet ID collision",
            )?;
        }
    }
    Ok(Study {
        input,
        seal,
        fixed_seed,
        report,
        review,
        anchor_ids,
        row_uniqueness,
        worksheet_token: token,
    })
}

fn report_binding(
    study: &Study,
    build: &str,
    report: &Value,
    extra: Option<(&str, String)>,
) -> Outcome<Value> {
    let exe = env::current_exe().map_err(|_| "cannot resolve research executable")?;
    let mut binding = json!({
        "schema": 1,
        "profile": "c11_experimental_s2_cpu_fp32",
        "scope": "fresh_seeded_txt_session_no_ocr_no_existing_dictionary",
        "capture_build_sha": study.seal.capture_build_sha,
        "source_sha256": study.seal.source_sha256,
        "model_manifest_sha256": study.seal.model_manifest_sha256,
        "ort_sha256": study.seal.ort_sha256,
        "labels_sha256": study.seal.labels_sha256,
        "capture_sha256": study.seal.capture_sha256,
        "session_seed_sha256": sha(&study.fixed_seed),
        "replay_build_sha": build,
        "replay_executable_sha256": file_sha(&exe, None)?,
        "report_sha256": sha(&json_bytes(report)?),
    });
    if let Some((key, digest)) = extra {
        binding[key] = json!(digest);
    }
    Ok(binding)
}

fn publish_bound(
    dest: &Destination,
    study: &Study,
    build: &str,
    report: &Value,
    extra: Option<(&str, String)>,
) -> Outcome<()> {
    let binding_name = format!("{}.binding.json", dest.name);
    check_absent(&dest.dir.join(&binding_name))?;
    let binding = report_binding(study, build, report, extra)?;
    dest.emit(report)?;
    publish(&dest.dir, &binding_name, &json_bytes(&binding)?)
}

struct Group {
    kind: &'static str,
    members: Vec<ByteSpan>,
    eligible: Vec<ByteSpan>,
    automatic_anchors: Vec<ByteSpan>,
}

struct GroupSet {
    groups: Vec<Group>,
    seen: BTreeSet<ByteSpan>,
    usable: BTreeSet<ByteSpan>,
}

fn read_groups(source: &str, study: &Study) -> Outcome<GroupSet> {
    let mut groups = Vec::new();
    for group in exact_person_groups_in_prepared_review(source, &study.report, &study.review)
        .map_err(|_| "person proposal validation failed")?
    {
        let members = group.members.iter().map(|m| m.span).collect();
        let eligible = if group.vetoes.is_empty() {
            group
                .members
                .iter()
                .filter(|m| m.vetoes.is_empty())
                .map(|m| m.span)
                .collect()
        } else {
            Vec::new()
        };
        groups.push(Group {
            kind: "person",
            members,
            eligible,
            automatic_anchors: Vec::new(),
        });
    }
    for group in organization_suggestions_in_prepared_review(source, &study.report, &study.review)
        .map_err(|_| "organization proposal validation failed")?
    {
        let eligible = if group.vetoes.is_empty() {
            group.members.clone()
        } else {
            Vec::new()
        };
        groups.push(Group {
            kind: "organization",
            members: group.members,
            eligible,
            automatic_anchors: Vec::new(),
        });
    }
    for group in existing_owner_groups(
        source,
        &study.report,
        &study.review,
        &vec![ReviewDecision::Automatic; study.review.pending.len()],
        &BTreeSet::new(),
    )
    .map_err(|_| "existing-owner proposal validation failed")?
    {
        let members: Vec<_> = group.iter().map(|m| m.span).collect();
        let pending_indices: BTreeMap<_, _> = study
            .report
            .identifier_reviews()
            .iter()
            .enumerate()
            .filter(|(_, row)| study.row_uniqueness.get(&row.span()) == Some(&1))
            .map(|(index, row)| (row.span(), index))
            .collect();
        let mut owners = group.iter().map(|member| {
            let index = *pending_indices.get(&member.span)?;
            let candidate = study
                .review
                .pending
                .get(index)?
                .candidates
                .get(member.candidate)?;
            candidate.compatible.then_some(candidate.id)
        });
        let owner = owners
            .next()
            .flatten()
            .filter(|owner| owners.all(|o| o == Some(*owner)));
        let automatic_anchors = if let Some(owner) = owner {
            if study.report.entities.len() == study.review.proposed.len() {
                study
                    .report
                    .entities
                    .iter()
                    .zip(&study.review.proposed)
                    .filter(|(row, assignment)| {
                        row.category() == anonym_core::txt::Category::Person
                            && assignment.group == owner
                            && assignment.pseudonym.is_some()
                            && !study.row_uniqueness.keys().any(|span| {
                                row.span().start < span.end && span.start < row.span().end
                            })
                    })
                    .map(|(row, _)| row.span())
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        groups.push(Group {
            kind: "existing_owner",
            eligible: members.clone(),
            members,
            automatic_anchors,
        });
    }
    let seen = groups
        .iter()
        .flat_map(|group| group.members.iter().copied())
        .collect();
    let usable = groups
        .iter()
        .filter(|group| group.eligible.len() >= 2)
        .flat_map(|group| group.eligible.iter().copied())
        .collect();
    Ok(GroupSet {
        groups,
        seen,
        usable,
    })
}

fn audit_report(
    study: &Study,
    groups: &GroupSet,
    build: &str,
    source: &str,
    diagnostic: &census::Census,
) -> Outcome<Value> {
    let nominal = study.report.nominal_summary(source);
    let no_group_reasons =
        exact_group_entry_census(source, &study.report, &study.review, &groups.seen)
            .map_err(|_| "initial proposal census failed")?;
    Ok(json!({
        "schema": 1, "stage": "model_free_c11_initial_review_audit", "build_sha": build,
        "capture_build_sha": study.seal.capture_build_sha,
        "scope": "fresh_seeded_txt_session_no_ocr_no_existing_dictionary",
        "inference_runs_in_replay": 0,
        "pending_lines": study.review.pending.len(),
        "pending_people": nominal.pending_person_rows,
        "established_person_owners": nominal.established_full_name_owners,
        "planned_automatic_rows": study.report.entities.len(),
        "initial_no_group_reasons": no_group_reasons,
        "pending_evidence_census": diagnostic.aggregate,
        "rust_usable_groups": groups.groups.iter().filter(|group| group.eligible.len() >= 2).count(),
        "rust_distinct_grouped_pending": groups.usable.len(),
        "rust_distinct_unavailable_pending": groups.seen.difference(&groups.usable).count(),
        "ui_gestures": Value::Null,
        "attribution_errors": Value::Null,
        "new_critical_losses": Value::Null,
        "restoration_exact": Value::Null,
    }))
}

fn contexts(source: &str, span: ByteSpan) -> Outcome<(&str, &str, &str)> {
    let text = source
        .get(span.start..span.end)
        .ok_or("invalid worksheet geometry")?;
    let prefix = source
        .get(..span.start)
        .ok_or("invalid worksheet geometry")?;
    let suffix = source.get(span.end..).ok_or("invalid worksheet geometry")?;
    let begin = prefix
        .char_indices()
        .rev()
        .nth(CONTEXT_CHARACTERS - 1)
        .map_or(0, |p| p.0);
    let end = suffix
        .char_indices()
        .nth(CONTEXT_CHARACTERS)
        .map_or(suffix.len(), |p| p.0);
    Ok((&prefix[begin..], text, &suffix[..end]))
}

fn worksheet(
    study: &Study,
    groups: &GroupSet,
    source: &str,
    diagnostic: &census::Census,
) -> Outcome<Value> {
    ensure(
        study.review.pending.len() <= MAX_WORKSHEET_ROWS,
        "too many worksheet rows",
    )?;
    let token = study.worksheet_token.as_str();
    let mut rows = Vec::new();
    for (detection, pending) in study
        .report
        .identifier_reviews()
        .iter()
        .zip(&study.review.pending)
    {
        let span = detection.span();
        let (before, text, after) = contexts(source, span)?;

        let end = text
            .char_indices()
            .nth(SURFACE_CHARACTERS)
            .map_or(text.len(), |p| p.0);
        let selectable = study.row_uniqueness[&span] == 1;
        rows.push(json!({
            "occurrence": if selectable { Some(occurrence_id(token, span)) } else { None },
            "text": &text[..end], "context_before": before, "context_after": after,
            "surface_truncated": end < text.len(),
            "category": detection.category(), "review_reason": pending.reason,
            "identity_option_count": pending.candidates.len(),
            "selectable": selectable, "adjudicable": selectable, "row_kind": "pending",
            "known_owner": Value::Null,
            "label": Value::Null,
            "diagnostic_hint": diagnostic.by_span.get(&span),
        }));
    }
    let anchor_spans: BTreeSet<_> = groups
        .groups
        .iter()
        .flat_map(|group| group.automatic_anchors.iter().copied())
        .collect();
    ensure(
        rows.len() + anchor_spans.len() <= MAX_WORKSHEET_ROWS,
        "too many worksheet rows including target anchors",
    )?;
    for anchor in anchor_spans {
        let (before, text, after) = contexts(source, anchor)?;
        let end = text
            .char_indices()
            .nth(SURFACE_CHARACTERS)
            .map_or(text.len(), |p| p.0);
        rows.push(json!({
            "occurrence": automatic_anchor_id(token, anchor),
            "text": &text[..end], "context_before": before, "context_after": after,
            "surface_truncated": end < text.len(),
            "category": "person", "review_reason": Value::Null,
            "identity_option_count": 0, "row_kind": "automatic_target_reference",
            "selectable": false, "adjudicable": true,
            "known_owner": Value::Null, "label": Value::Null, "diagnostic_hint": Value::Null,
        }));
    }
    let mut initial_groups = Vec::new();
    for group in &groups.groups {
        let members: BTreeSet<_> = group
            .members
            .iter()
            .filter(|m| study.row_uniqueness.get(m) == Some(&1))
            .map(|&m| occurrence_id(token, m))
            .collect();
        let members: Vec<_> = members.into_iter().collect();
        let eligible: BTreeSet<_> = group
            .eligible
            .iter()
            .filter(|m| study.row_uniqueness.get(m) == Some(&1))
            .map(|&m| occurrence_id(token, m))
            .collect();
        initial_groups.push(json!({
            "group": group_id(token, group.kind, &members),
            "kind": group.kind, "occurrences": members,
            "eligible_occurrences": eligible, "usable": eligible.len() >= 2,
            "anchor_occurrences": group.automatic_anchors.iter().map(|&span| automatic_anchor_id(token, span)).collect::<Vec<_>>(),
            "owner_attested": false,
        }));
    }
    Ok(json!({
        "schema": 1, "worksheet_token": token,
        "scope": "c11_local_reference_review",
        "rows": rows, "initial_groups": initial_groups,
        "dynamic_groups_in_this_initial_worksheet": false,
    }))
}

pub(super) fn audit(
    source_path: &Path,
    capture: &Path,
    output: &Path,
    private_sheet: Option<&Path>,
    fixed_seed: &str,
    build: &str,
) -> Outcome<()> {
    let destination = Destination::new(output, "report-")?;
    let private_sheet = private_sheet
        .map(|path| Destination::new(path, "worksheet-"))
        .transpose()?;
    let study = load(source_path, capture, fixed_seed, build)?;
    let source = canonical_source(&study.input).map_err(|_| "invalid UTF-8 TXT source")?;
    let groups = read_groups(source, &study)?;
    let diagnostic = census::build(
        source,
        &study.report,
        &study.review,
        &groups.usable,
        &groups.seen,
    )?;
    let aggregate = audit_report(&study, &groups, build, source, &diagnostic)?;
    let sheet_sha = if let Some(path) = private_sheet {
        let value = worksheet(&study, &groups, source, &diagnostic)?;
        let hash = sha(&json_bytes(&value)?);
        path.emit(&value)?;
        Some(("worksheet_sha256", hash))
    } else {
        None
    };
    publish_bound(&destination, &study, build, &aggregate, sheet_sha)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    schema: u8,
    worksheet_token: String,
    actions: Vec<LocalAction>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "action", deny_unknown_fields)]
enum LocalAction {
    ConfirmExisting {
        occurrences: Vec<String>,
    },
    ConfirmNew {
        occurrences: Vec<String>,
    },
    Create {
        anchor: String,
    },
    AttachDraft {
        anchor: String,
        occurrences: Vec<String>,
    },
    Decide {
        occurrence: String,
        choice: ScenarioChoice,
    },
    DecideIndividually {
        decisions: Vec<LocalDecision>,
    },
    Undo,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalDecision {
    occurrence: String,
    choice: ScenarioChoice,
}

fn translate(study: &Study, draft: Scenario) -> Outcome<Vec<ScenarioAction>> {
    translate_against(study, draft, None)
}

fn translate_against(
    study: &Study,
    draft: Scenario,
    exact_prior_build: Option<&str>,
) -> Outcome<Vec<ScenarioAction>> {
    let prior = exact_prior_build
        .map(|sha| {
            ensure(is_lower_hex(sha, 40), "invalid reference build SHA")?;
            Ok::<_, &'static str>(worksheet_token(&study.seal, &study.fixed_seed, sha))
        })
        .transpose()?;
    ensure(
        draft.schema == 1
            && draft.worksheet_token == prior.as_deref().unwrap_or(&study.worksheet_token),
        "worksheet token mismatch",
    )?;
    // Rebuild opaque ids only for exact, unique geometry still admitted by
    // this build. Never trim, replace, skip, or infer a missing decision.
    let mut matched = BTreeMap::new();
    if let Some(token) = prior {
        for &span in study.anchor_ids.values() {
            ensure(
                study.row_uniqueness.get(&span) == Some(&1),
                "non-unique reference geometry",
            )?;
            ensure(
                matched.insert(occurrence_id(&token, span), span).is_none(),
                "worksheet ID collision",
            )?;
        }
    }
    let ids = if exact_prior_build.is_some() {
        &matched
    } else {
        &study.anchor_ids
    };
    ensure(
        !draft.actions.is_empty() && draft.actions.len() <= MAX_ACTIONS,
        "scenario action count outside limit",
    )?;
    let get = |key: &str| {
        ids.get(key)
            .copied()
            .ok_or("unknown or non-selectable worksheet occurrence")
    };
    let many = |ids: &[String], min: usize| {
        ensure(
            ids.len() >= min && ids.len() <= MAX_WORKSHEET_ROWS,
            "invalid scenario member count",
        )?;
        let spans = ids.iter().map(|id| get(id)).collect::<Outcome<Vec<_>>>()?;
        ensure(
            spans.iter().copied().collect::<BTreeSet<_>>().len() == spans.len(),
            "duplicate occurrence in an action",
        )?;
        Ok::<Vec<ByteSpan>, &'static str>(spans)
    };
    draft
        .actions
        .into_iter()
        .map(|action| {
            Ok(match action {
                LocalAction::ConfirmExisting { occurrences } => ScenarioAction::ConfirmExisting {
                    spans: many(&occurrences, 2)?,
                },
                LocalAction::ConfirmNew { occurrences } => ScenarioAction::ConfirmNew {
                    spans: many(&occurrences, 2)?,
                },
                LocalAction::Create { anchor } => ScenarioAction::Create {
                    anchor: get(&anchor)?,
                },
                LocalAction::AttachDraft {
                    anchor,
                    occurrences,
                } => {
                    let anchor = get(&anchor)?;
                    let spans = many(&occurrences, 1)?;
                    ensure(
                        !spans.contains(&anchor),
                        "draft anchor also listed as an attached occurrence",
                    )?;
                    ScenarioAction::AttachDraft { anchor, spans }
                }
                LocalAction::Decide { occurrence, choice } => ScenarioAction::Decide {
                    span: get(&occurrence)?,
                    choice,
                },
                LocalAction::DecideIndividually { decisions } => {
                    ensure(
                        !decisions.is_empty() && decisions.len() <= 512,
                        "invalid individual decision count",
                    )?;
                    ScenarioAction::DecideIndividually {
                        decisions: decisions
                            .into_iter()
                            .map(|decision| {
                                Ok(IndividualDecision {
                                    span: get(&decision.occurrence)?,
                                    choice: decision.choice,
                                })
                            })
                            .collect::<Outcome<Vec<_>>>()?,
                    }
                }
                LocalAction::Undo => ScenarioAction::Undo,
            })
        })
        .collect()
}

fn local_proposals(study: &Study, summary: &ScenarioSummary) -> Outcome<Value> {
    let token = &study.worksheet_token;
    let lookup = |span| {
        if study.row_uniqueness.get(&span) == Some(&1) {
            Ok(occurrence_id(token, span))
        } else {
            Err("proposal refers to a non-selectable worksheet occurrence")
        }
    };
    let mut steps = Vec::new();
    for step in &summary.steps {
        let mut proposals = Vec::new();
        for group in step.local_draft_proposals() {
            let anchor = match &group.target {
                MappingTarget::New { anchor } | MappingTarget::Replacement { anchor, .. } => {
                    lookup(*anchor)?
                }
                MappingTarget::Existing { .. } => {
                    return Err("draft proposal missing a local anchor");
                }
            };
            let mut ids = group
                .members
                .iter()
                .copied()
                .map(lookup)
                .collect::<Outcome<Vec<_>>>()?;
            ids.sort_unstable();
            ids.dedup();
            proposals.push(json!({
                "group": group_id(token, &format!("draft:{anchor}"), &ids),
                "kind": "draft", "anchor": anchor, "occurrences": ids,
                "owner_attested": false,
            }));
        }
        steps.push(json!({
            "step": step.step, "status": step.status,
            "draft_proposals": proposals,
        }));
    }
    Ok(json!(steps))
}

fn run_pair(
    study: &Study,
    actions: &[ScenarioAction],
    build: &str,
    with_trace: bool,
) -> Outcome<(Value, Option<Value>, Option<Value>)> {
    let evaluate = |arm: Arm| {
        let mut session = TxtSession::with_seed(study.fixed_seed);
        run(
            &study.input,
            &mut session,
            &study.report,
            &study.review,
            arm,
            actions,
        )
        .ok()
    };
    let previous = evaluate(Arm::Precedent);
    let prototype = evaluate(Arm::Prototype);
    let matched = previous
        .as_ref()
        .zip(prototype.as_ref())
        .and_then(|(previous, prototype)| previous.same_output(prototype));
    let matched_reviewed_projection = previous
        .as_ref()
        .zip(prototype.as_ref())
        .and_then(|(previous, prototype)| previous.same_reviewed_projection(prototype));
    let passes_technical_checks = |summary: &ScenarioSummary| {
        summary.complete
            && summary.restoration_exact_after_dictionary_reload == Some(true)
            && summary.incorrect_restored_pairs == Some(0)
            && summary.independent_protections_covered == Some(true)
            && summary.identical_sources_in_confirmed_group_emit_same != Some(false)
    };
    let savings = if matched == Some(true)
        && previous.as_ref().is_some_and(passes_technical_checks)
        && prototype.as_ref().is_some_and(passes_technical_checks)
    {
        previous
            .as_ref()
            .zip(prototype.as_ref())
            .and_then(|(baseline, candidate)| {
                let from = i64::try_from(baseline.steps.last()?.cumulative_decisions).ok()?;
                let to = i64::try_from(candidate.steps.last()?.cumulative_decisions).ok()?;
                from.checked_sub(to)
            })
    } else {
        None
    };
    let local = if with_trace {
        Some(json!({
            "schema": 1, "scope": "c11_local_proposal_trace_not_an_adjudication",
            "worksheet_token": study.worksheet_token,
            "precedent": previous.as_ref().map(|summary| local_proposals(study, summary)).transpose()?,
            "prototype": prototype.as_ref().map(|summary| local_proposals(study, summary)).transpose()?,
        }))
    } else {
        None
    };
    let substitutions = with_trace.then(|| json!({
        "schema": 1,
        "scope": "c11_private_final_substitution_evidence",
        "worksheet_token": study.worksheet_token,
        "precedent": previous.as_ref().filter(|summary| summary.complete).map(ScenarioSummary::local_substitutions),
        "prototype": prototype.as_ref().filter(|summary| summary.complete).map(ScenarioSummary::local_substitutions),
    }));
    let view = |summary: Option<ScenarioSummary>| -> Outcome<Value> {
        match summary {
            Some(summary) => {
                let aggregate = serde_json::to_value(summary)
                    .map_err(|_| "dynamic scenario summary encoding failed")?;
                Ok(json!({"status": "executed", "summary": aggregate}))
            }
            None => Ok(json!({"status": "blocked_by_rust", "summary": Value::Null})),
        }
    };
    let report = json!({
        "schema": 1, "stage": "paired_model_free_c11_dynamic_rust_scenario",
        "build_sha": build, "capture_build_sha": study.seal.capture_build_sha,
        "scope": "same_prepared_txt_plan_and_actions_fresh_session_per_arm",
        "inference_runs_in_replay": 0,
        "prescribed_actions": actions.len(),
        "same_guarded_output_bytes": matched,
        "same_reviewed_projection_at_completed_prefix": matched_reviewed_projection,
        "headless_technical_decision_delta_when_same_output": savings,
        "verified_user_effort_reduction": Value::Null,
        "ui_gestures": Value::Null,
        "independent_attribution_validation": Value::Null,
        "precedent": view(previous)?,
        "prototype": view(prototype)?,
    });
    Ok((report, local, substitutions))
}

pub(super) fn scenario(
    source: &Path,
    capture: &Path,
    script: &Path,
    output: &Path,
    private_trace: Option<&Path>,
    fixed_seed: &str,
    build: &str,
) -> Outcome<()> {
    let destination = Destination::new(output, "report-")?;
    let private_trace = private_trace
        .map(|path| Destination::new(path, "trace-"))
        .transpose()?;
    let private_substitutions = private_trace
        .as_ref()
        .map(|trace| {
            Destination::new(
                &trace
                    .dir
                    .join(trace.name.replacen("trace-", "evidence-", 1)),
                "evidence-",
            )
        })
        .transpose()?;
    let dir = private_dir(script.parent().ok_or("invalid scenario directory")?)?;
    let name = script.file_name().ok_or("invalid scenario filename")?;
    let bytes = read(&dir.join(name), MAX_SCRIPT_BYTES, true)?;
    let parsed = serde_json::from_slice(&bytes).map_err(|_| "invalid scenario schema or action")?;
    let study = load(source, capture, fixed_seed, build)?;
    let actions = translate(&study, parsed)?;
    let (aggregate, trace, substitutions) =
        run_pair(&study, &actions, build, private_trace.is_some())?;
    if let Some((path, value)) = private_trace.zip(trace) {
        path.emit(&value)?;
    }
    if let Some((path, value)) = private_substitutions.zip(substitutions) {
        path.emit(&value)?;
    }
    publish_bound(
        &destination,
        &study,
        build,
        &aggregate,
        Some(("scenario_sha256", sha(&bytes))),
    )
}

/// Strict replay of a scenario already sealed on another build. Intended
/// for local comparisons only: the original scenario remains untouched.
pub(super) fn scenario_from(
    source: &Path,
    capture: &Path,
    script: &Path,
    output: &Path,
    fixed_seed: &str,
    build: &str,
    exact_prior_build: &str,
) -> Outcome<()> {
    let destination = Destination::new(output, "report-")?;
    let dir = private_dir(script.parent().ok_or("invalid scenario directory")?)?;
    let name = script.file_name().ok_or("invalid scenario filename")?;
    let bytes = read(&dir.join(name), MAX_SCRIPT_BYTES, true)?;
    let parsed = serde_json::from_slice(&bytes).map_err(|_| "invalid scenario schema or action")?;
    let study = load(source, capture, fixed_seed, build)?;
    let actions = translate_against(&study, parsed, Some(exact_prior_build))?;
    let (mut aggregate, _, _) = run_pair(&study, &actions, build, false)?;
    aggregate["reference_scenario_build_sha"] = json!(exact_prior_build);
    aggregate["reference_scenario_geometry"] = json!("all_actions_exact_no_remapping");
    publish_bound(
        &destination,
        &study,
        build,
        &aggregate,
        Some(("scenario_sha256", sha(&bytes))),
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Temp, frozen_archive};
    use super::*;

    #[test]
    fn audit_writes_explicit_local_worksheet_and_geometry_free_report() {
        let temp = Temp::new();
        let (source, capture) = frozen_archive(&temp.0);
        let report = temp.0.join("report-audit.json");
        let sheet = temp.0.join("worksheet-audit.json");
        let fixed_seed = "2a".repeat(32);
        let build = "e".repeat(40);
        audit(
            &source,
            &capture,
            &report,
            Some(&sheet),
            &fixed_seed,
            &build,
        )
        .unwrap();
        let worksheet = read(&sheet, 1024 * 1024, true).unwrap();
        let worksheet: Value = serde_json::from_slice(&worksheet).unwrap();
        assert_eq!(worksheet["scope"], "c11_local_reference_review");
        assert!(
            worksheet["worksheet_token"]
                .as_str()
                .is_some_and(|s| is_lower_hex(s, 64))
        );
        let public = fs::read_to_string(&report).unwrap();
        for secret in [
            "Varnel",
            "Élodie",
            "original.txt",
            "context_before",
            "worksheet_token",
            "source_sha256",
            "capture_sha256",
        ] {
            assert!(!public.contains(secret), "unexpected literal in report");
        }
        let public: Value = serde_json::from_str(&public).unwrap();
        assert_eq!(public["inference_runs_in_replay"], 0);
        assert!(public["ui_gestures"].is_null());
        assert_eq!(
            public["pending_evidence_census"]["false_positives_confirmed"],
            Value::Null
        );
    }

    #[test]
    fn scenario_requires_local_binding_and_fails_closed_for_raw_or_unknown_spans() {
        let temp = Temp::new();
        let (source, capture) = frozen_archive(&temp.0);
        let report = temp.0.join("report-scenario.json");
        let script = temp.0.join("test-scenario.json");
        let fixed_seed = "2a".repeat(32);
        let build = "e".repeat(40);
        let study = load(&source, &capture, &fixed_seed, &build).unwrap();
        let stale =
            json!({"schema":1,"worksheet_token":"0".repeat(64),"actions":[{"action":"undo"}]});
        write_once(&script, &json_bytes(&stale).unwrap()).unwrap();
        assert!(
            scenario(
                &source,
                &capture,
                &script,
                &report,
                None,
                &fixed_seed,
                &build
            )
            .is_err()
        );
        assert!(!report.exists());
        let raw_span = json!({"schema":1,"worksheet_token":study.worksheet_token,
            "actions":[{"action":"create","span":{"start":0,"end":6}}]});
        assert!(serde_json::from_value::<Scenario>(raw_span).is_err());
        let unknown = json!({"schema":1,"worksheet_token":study.worksheet_token,
            "actions":[{"action":"create","anchor":"o_not_a_worksheet_occurrence"}]});
        assert!(translate(&study, serde_json::from_value(unknown).unwrap()).is_err());
    }

    #[test]
    fn scenario_from_dispatch_keeps_exact_geometry_and_never_skips_an_action() {
        let temp = Temp::new();
        let (source, capture) =
            super::super::tests::frozen_archive_with_text(&temp.0, "Élodie Varnel confirme.\r\n");
        let seed = "2a".repeat(32);
        let prior = "a".repeat(40);
        let current = "b".repeat(40);
        let old = load(&source, &capture, &seed, &prior).unwrap();
        let first = old.anchor_ids.keys().next().unwrap();
        let invoke = |script: &Path, report: &Path, original: &str| {
            dispatch(
                &[
                    "scenario-from".into(),
                    source.clone().into_os_string(),
                    capture.clone().into_os_string(),
                    script.as_os_str().into(),
                    report.as_os_str().into(),
                    seed.clone().into(),
                    original.into(),
                    current.clone().into(),
                ],
                &current,
            )
        };
        let script = temp.0.join("scenario-old.json");
        let output = temp.0.join("report-comparison.json");
        let data = json!({"schema":1,"worksheet_token":old.worksheet_token,
            "actions":[{"action":"create","anchor":first}]});
        write_once(&script, &json_bytes(&data).unwrap()).unwrap();
        assert_eq!(
            invoke(&script, &output, &"c".repeat(40)),
            Err("worksheet token mismatch")
        );
        assert!(!output.exists());
        invoke(&script, &output, &prior).unwrap();
        let report: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(report["reference_scenario_build_sha"], prior);
        assert_eq!(report["inference_runs_in_replay"], 0);
        assert_eq!(report["prescribed_actions"], 1);
        assert!(!fs::read_to_string(&output).unwrap().contains(first));
        let unknown = temp.0.join("scenario-unknown.json");
        let rejected = temp.0.join("report-rejected.json");
        let missing = json!({"schema":1,"worksheet_token":old.worksheet_token,"actions":[
            {"action":"create","anchor":first},{"action":"decide","occurrence":"o_unknown","choice":"mask"}
        ]});
        write_once(&unknown, &json_bytes(&missing).unwrap()).unwrap();
        assert!(invoke(&unknown, &rejected, &prior).is_err());
        assert!(!rejected.exists());
    }

    #[test]
    fn paired_local_scenario_has_no_ui_or_independent_quality_claim() {
        let temp = Temp::new();
        let (source, capture) = frozen_archive(&temp.0);
        let report = temp.0.join("report-scenario.json");
        let script = temp.0.join("test-scenario.json");
        let trace = temp.0.join("trace-scenario.json");
        let fixed_seed = "2a".repeat(32);
        let build = "e".repeat(40);
        let study = load(&source, &capture, &fixed_seed, &build).unwrap();
        let test = json!({"schema":1,"worksheet_token":study.worksheet_token,
            "actions":[{"action":"undo"}]});
        write_once(&script, &json_bytes(&test).unwrap()).unwrap();
        scenario(
            &source,
            &capture,
            &script,
            &report,
            Some(&trace),
            &fixed_seed,
            &build,
        )
        .unwrap();
        let private: Value =
            serde_json::from_slice(&read(&trace, 256 * 1024, true).unwrap()).unwrap();
        assert_eq!(private["worksheet_token"], study.worksheet_token);
        assert!(private["prototype"].is_array() || private["prototype"].is_null());
        let output = fs::read_to_string(&report).unwrap();
        let output: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(output["prescribed_actions"], 1);
        assert_eq!(output["inference_runs_in_replay"], 0);
        assert!(output["ui_gestures"].is_null());
        assert!(output["independent_attribution_validation"].is_null());
        assert!(output["verified_user_effort_reduction"].is_null());
        assert!(output["precedent"].is_object() && output["prototype"].is_object());
        let private_binding = temp.0.join("report-scenario.json.binding.json");
        assert!(read(&private_binding, 256 * 1024, true).is_ok());
    }
}
