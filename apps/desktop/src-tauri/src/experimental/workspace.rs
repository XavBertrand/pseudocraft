use super::Error;
use super::nemo_engine::{ReviewStage, review_step_error};
mod canonical_labels;
#[cfg(feature = "names-dictionary")]
pub(super) mod message;
#[cfg(feature = "names-dictionary")]
pub(super) mod names;
pub(super) mod review_diagnostic;
pub(super) mod word_restore;
use anonym_core::{
    DeanonymizeResult,
    txt::{
        ByteSpan, Category, Detection, DetectionReport, DetectionSource, MappingEdit,
        MappingTarget, PendingReview, ReviewBasis, ReviewDecision, ReviewKeys, ReviewPlan,
        ReviewProposal,
    },
};
use anonym_service::{
    Case, ExportError, ExportRecord, ExportState, Store, StoreError, TxtDraft, TxtInspection,
    files::MAX_INPUT,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub case_id: String,
    generation: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Startup {
    cases: Vec<Case>,
    issues: Vec<RecoveryIssue>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryIssue {
    operation_id: String,
    error: Error,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseView {
    selection: Selection,
    case: Case,
    mapping_count: usize,
    documents: Vec<DocumentView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentView {
    id: String,
    #[serde(flatten)]
    details: Option<DocumentViewDetails>,
    error: Option<Error>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocumentViewDetails {
    revision_id: String,
    state: ExportState,
    source_name: String,
    destination_path: PathBuf,
    processed_at: i64,
    format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_format: Option<String>,
    substitutions: Option<u64>,
    can_edit_mappings: bool,
    review_snapshot_too_large: bool,
    history_hidden: bool,
    /// A later export wrote over this copy's file.
    replaced: bool,
    /// The copy of this case which that file holds now.
    #[serde(skip_serializing_if = "Option::is_none")]
    replaced_by: Option<String>,
    /// A names review was saved: its correction goes back to that screen.
    names_review: bool,
    /// Words the case hid after this copy which it still shows.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    readable_since: Vec<String>,
}

impl From<ExportRecord> for DocumentView {
    fn from(record: ExportRecord) -> Self {
        Self {
            id: record.id,
            details: Some(DocumentViewDetails {
                revision_id: record.revision_id,
                state: record.state,
                source_name: record.document.source_name,
                destination_path: record.document.destination_path,
                processed_at: record.document.processed_at,
                format: record.document.format,
                output_format: record.document.output_format,
                substitutions: record.document.statistics.get("substitutions").copied(),
                can_edit_mappings: false,
                review_snapshot_too_large: false,
                history_hidden: false,
                replaced: false,
                replaced_by: None,
                names_review: record.document.statistics.contains_key("names_review"),
                readable_since: Vec::new(),
            }),
            error: None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub token: String,
    selection: Selection,
    revision_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detection_engine: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nemo_profile: Option<anonym_core::inference::NemoProfile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nemo_llm_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nemo_mapping: Option<NemoMappingSummary>,
    /// Which pipeline produced this review.
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis_route: Option<&'static str>,
    #[cfg(feature = "names-dictionary")]
    #[serde(skip_serializing_if = "Option::is_none")]
    names: Option<anonym_service::NameMap>,
    /// The name decisions this review was computed with, in order.
    #[cfg(feature = "names-dictionary")]
    #[serde(rename = "nameDecisions", skip_serializing_if = "Vec::is_empty")]
    name_decisions: Vec<anonym_service::NameAction>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    grouped_review: Vec<GroupedReview>,
    filename: String,
    format: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    word_warnings: Vec<anonym_service::WordWarning>,
    /// A correction made without the recording: "missing" or "changed".
    #[cfg(feature = "audio")]
    #[serde(skip_serializing_if = "Option::is_none")]
    recording_lost: Option<&'static str>,
    /// After the transcript was corrected: the words whose choice did not
    /// follow, to be looked at again.
    #[cfg(feature = "audio")]
    #[serde(rename = "checkAgain", skip_serializing_if = "Vec::is_empty")]
    check_again: Vec<String>,
    ocr_reviewed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_starts: Option<Vec<usize>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    wrapped_table_pages: Vec<usize>,
    text: String,
    entities: Vec<ReviewEntity>,
    identifier_reviews: Vec<ReviewItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    historical_edits: Option<HistoricalEdits>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) augmentation: Option<anonym_core::txt::augmentation::AugmentationAdvice>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupedReview {
    explicit_selection: bool,
    titled_surname: bool,
    id: usize,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_target: Option<MappingTarget>,
    vetoes: Vec<String>,
    members: Vec<GroupedReviewMember>,
}

#[derive(Serialize)]
struct GroupedReviewMember {
    span: ByteSpan,
    vetoes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidate: Option<usize>,
    #[serde(skip)]
    family_compatibility: Option<anonym_core::txt::nemo_exact_group_research::FamilyCompatibility>,
}

fn grouped_review(draft: &TxtDraft, plan: &ReviewPlan) -> Result<Vec<GroupedReview>, Error> {
    grouped_review_with_edits(draft, plan, None)
}

fn grouped_review_with_edits(
    draft: &TxtDraft,
    plan: &ReviewPlan,
    edits: Option<&ReviewEdits>,
) -> Result<Vec<GroupedReview>, Error> {
    let mut groups: Vec<_> =
        anonym_core::txt::nemo_exact_group_research::exact_person_groups_in_prepared_review(
            draft.text(),
            draft.report(),
            plan,
        )?
        .into_iter()
        .enumerate()
        .map(|(id, group)| GroupedReview {
            id,
            kind: "person",
            draft_target: None,
            explicit_selection: group.explicit_selection,
            titled_surname: group.titled_surname,
            vetoes: group
                .vetoes
                .iter()
                .map(|item| format!("{item:?}"))
                .collect(),
            members: group
                .members
                .into_iter()
                .map(|item| GroupedReviewMember {
                    span: item.span,
                    vetoes: item.vetoes.iter().map(|item| format!("{item:?}")).collect(),
                    candidate: None,
                    family_compatibility: item.family_compatibility,
                })
                .collect(),
        })
        .collect();
    {
        use anonym_core::txt::nemo_organization_group_research;
        let first = groups.len();
        groups.extend(
            nemo_organization_group_research::organization_suggestions_in_prepared_review(
                draft.text(),
                draft.report(),
                plan,
            )?
            .into_iter()
            .enumerate()
            .map(|(index, candidate)| GroupedReview {
                id: first + index,
                kind: "organization",
                draft_target: None,
                explicit_selection: false,
                titled_surname: false,
                vetoes: candidate
                    .vetoes
                    .iter()
                    .map(|item| format!("{item:?}"))
                    .collect(),
                members: candidate
                    .members
                    .into_iter()
                    .map(|span| GroupedReviewMember {
                        span,
                        vetoes: Vec::new(),
                        candidate: None,
                        family_compatibility: None,
                    })
                    .collect(),
            }),
        );
    }
    // Structural or anchor edits can invalidate facts from the immutable
    // starting plan. Until their evidence is rebuilt, don't use those facts
    // for the new existing-owner shortcuts (legacy proposals stay separate).
    if edits.is_some_and(|edits| {
        !edits.excluded.is_empty()
            || !edits.separated.is_empty()
            || !edits.reclassified.is_empty()
            || !edits.merged.is_empty()
            || !edits.added.is_empty()
            || edits.mapping.iter().any(|edit| {
                draft
                    .report()
                    .entities
                    .binary_search_by_key(&edit.span, Detection::span)
                    .is_ok()
            })
    }) {
        return Ok(groups);
    }
    let defaults;
    let (decisions, touched) = match edits {
        Some(edits) => (
            edits.decisions.as_slice(),
            edits
                .mapping
                .iter()
                .chain(&edits.iteration_proofs)
                .map(|edit| edit.span)
                .chain(edits.reclassified.iter().map(ManualSpan::span))
                .chain(edits.unassigned.iter().copied())
                .collect(),
        ),
        None => {
            defaults = vec![ReviewDecision::Automatic; plan.pending.len()];
            (defaults.as_slice(), BTreeSet::new())
        }
    };
    for members in anonym_core::txt::nemo_exact_group_research::existing_owner_groups(
        draft.text(),
        draft.report(),
        plan,
        decisions,
        &touched,
    )? {
        groups.push(GroupedReview {
            id: groups.len(),
            kind: "person",
            draft_target: None,
            explicit_selection: true,
            titled_surname: false,
            vetoes: Vec::new(),
            members: members
                .into_iter()
                .map(|member| GroupedReviewMember {
                    span: member.span,
                    candidate: Some(member.candidate),
                    vetoes: Vec::new(),
                    family_compatibility: None,
                })
                .collect(),
        });
    }
    if let Some(edits) = edits {
        let mut unavailable = iteration_unavailable(edits);
        unavailable.extend(edits.iteration_proofs.iter().map(|edit| edit.span));
        if !iteration_has_structural_edits(edits) {
            for group in anonym_core::txt::nemo_exact_group_research::draft_identity_groups(
                draft.text(),
                draft.report(),
                plan,
                &edits.decisions,
                &edits.mapping,
                &unavailable,
            )? {
                for legacy in &mut groups {
                    if legacy.draft_target.is_none()
                        && legacy
                            .members
                            .iter()
                            .any(|member| group.members.contains(&member.span))
                    {
                        legacy.vetoes.push("RetainedExplicitDraftAnchor".into());
                    }
                }
                groups.push(GroupedReview {
                    id: groups.len(),
                    kind: "person",
                    draft_target: Some(group.target),
                    explicit_selection: true,
                    titled_surname: false,
                    vetoes: Vec::new(),
                    members: group
                        .members
                        .into_iter()
                        .map(|span| GroupedReviewMember {
                            span,
                            vetoes: Vec::new(),
                            candidate: None,
                            family_compatibility: None,
                        })
                        .collect(),
                });
            }
        }
    }
    Ok(groups)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NemoMappingSummary {
    native_entities: usize,
    preserved_by_profile: usize,
    covered_by_independent_rule: usize,
    partial_independent_conflicts: usize,
    neutral_fragments_to_review: usize,
}

#[derive(Serialize)]
struct ReviewEntity {
    index: usize,
    start: usize,
    end: usize,
    category: Category,
    source: DetectionSource,
    #[serde(rename = "mayExclude")]
    may_exclude: bool,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    proposal: Option<ReviewProposal>,
}

#[derive(Serialize)]
struct ReviewItem {
    #[serde(flatten)]
    entity: ReviewEntity,
    #[serde(flatten)]
    pending: PendingReview,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(Default))]
pub struct ReviewEdits {
    excluded: Vec<usize>,
    #[serde(default)]
    separated: Vec<usize>,
    added: Vec<ManualSpan>,
    #[serde(default)]
    decisions: Vec<ReviewDecision>,
    #[serde(default)]
    mapping: Vec<MappingEdit>,
    #[serde(
        default,
        rename = "iterationProofs",
        skip_serializing_if = "Vec::is_empty"
    )]
    iteration_proofs: Vec<MappingEdit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reclassified: Vec<ManualSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    merged: Vec<MergedMention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    canonical_labels: Vec<CanonicalLabel>,
    // Draft-only detached occurrences. A revision cannot be published with
    // any of these flags, so no successful historical export needs them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unassigned: Vec<ByteSpan>,
    #[cfg(feature = "names-dictionary")]
    #[serde(
        default,
        rename = "nameDecisions",
        skip_serializing_if = "Vec::is_empty"
    )]
    name_decisions: Vec<anonym_service::NameAction>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ManualSpan {
    start: usize,
    end: usize,
    category: Category,
    #[serde(default)]
    separate: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MergedMention {
    start: usize,
    end: usize,
    category: Category,
    fragments: Vec<ByteSpan>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CanonicalLabel {
    target: MappingTarget,
    label: String,
}

#[derive(Clone, Serialize)]
struct HistoricalEdits {
    excluded: Vec<usize>,
    added: Vec<ManualSpan>,
    separated: Vec<usize>,
    mapping: Vec<MappingEdit>,
    #[serde(rename = "iterationProofs", skip_serializing_if = "Vec::is_empty")]
    iteration_proofs: Vec<MappingEdit>,
    decisions: Vec<Option<ReviewDecision>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reclassified: Vec<ManualSpan>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    merged: Vec<MergedMention>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    canonical_labels: Vec<CanonicalLabel>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredReview {
    edits: ReviewEdits,
    keys: ReviewKeys,
    automatic: Vec<(ByteSpan, Category)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approved {
    token: String,
    filename: String,
    substitutions: usize,
    automatic_masks: usize,
    text: String,
}

#[derive(Serialize)]
pub struct PreparedReplacement {
    #[serde(flatten)]
    span: ByteSpan,
    category: Category,
    replacement: String,
}

#[derive(Serialize)]
pub struct PreparedReview {
    stamp: String,
    replacements: Vec<PreparedReplacement>,
    #[serde(rename = "groupedReview", skip_serializing_if = "Option::is_none")]
    grouped_review: Option<Vec<GroupedReview>>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Approval {
    Approved(Approved),
    Prepared {
        prepared: PreparedReview,
    },
    Conflict {
        conflict: ByteSpan,
        issue: ReviewIssue,
    },
}

/// The last refused preparation of an operation, for the aggregate diagnostic:
/// a native code and a stage, never anything from the document.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefusedPreparation {
    code: String,
    stage: &'static str,
    /// Which check of the copy failed, from the closed list of codes.
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<&'static str>,
    succeeded_since: bool,
}

/// The wire name of an error or issue, without its payload.
fn wire_code(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(code)) => Some(code),
        Ok(serde_json::Value::Object(fields)) => fields.into_iter().next().map(|field| field.0),
        _ => None,
    }
    .unwrap_or_else(|| "unknown".to_owned())
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewIssue {
    Identity,
    Reversal,
    Replacement,
}

#[cfg(feature = "local-llm")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AssistanceStamp {
    revision_id: String,
    epoch: u64,
}

#[cfg(all(test, feature = "local-llm"))]
impl AssistanceStamp {
    pub(super) fn synthetic(epoch: u64) -> Self {
        Self {
            revision_id: "revision-fictive".into(),
            epoch,
        }
    }
}

#[cfg(feature = "local-llm")]
pub(super) struct AssistanceRequest {
    pub(super) stamp: AssistanceStamp,
    pub(super) source: zeroize::Zeroizing<String>,
    pub(super) report: anonym_core::txt::DetectionReport,
    pub(super) plan: ReviewPlan,
}

struct ReviewOperation {
    revision_id: String,
    draft: TxtDraft,
    plan: ReviewPlan,
    approved: Option<TxtDraft>,
    // Geometry-free choices for the currently approved preview only.
    approved_diagnostic: Option<review_diagnostic::ApprovedDiagnostic>,
    last_refused_preparation: Option<RefusedPreparation>,
    /// Duration of the name plan computed when the review opened.
    names_plan_ms: Option<u64>,
    #[cfg(feature = "local-llm")]
    assistance_epoch: u64,
    legacy_basis: Option<ReviewBasis>,
    /// The non-lexical projection a sealed names review shows.
    hybrid_display_report: Option<DetectionReport>,
    /// The name decisions that projection was computed with.
    #[cfg(feature = "names-dictionary")]
    name_decisions: Vec<anonym_service::NameAction>,
    /// The revision of the name map last shown: a choice made on another one
    /// is refused without computing that one again.
    #[cfg(feature = "names-dictionary")]
    names_revision: Option<String>,
    historical_edits: Option<HistoricalEdits>,
    suggested_spellings: BTreeMap<(ByteSpan, String), String>,
    grouped_alias_scopes: BTreeSet<(usize, Vec<ByteSpan>, bool, String)>,
}

#[derive(Default)]
pub struct Workspace {
    store: Option<Store>,
    recovered: bool,
    issues: Vec<RecoveryIssue>,
    generation: u32,
    active: Option<Selection>,
    operation: Option<ReviewOperation>,
    word: Option<word_restore::Session>,
    word_token: u32,
    word_drop: bool,
    #[cfg(feature = "names-dictionary")]
    message: Option<message::Session>,
}

impl Workspace {
    pub fn initialize(&mut self, recover: bool) -> Result<Startup, Error> {
        if self.store.is_none() {
            let store = Store::open_local()?;
            self.store = Some(store);
        }
        let should_recover = recover || !self.recovered;
        self.recovered = false;
        let store = self.store.as_mut().expect("opened store");
        if should_recover {
            self.issues = store
                .recover_exports()?
                .into_iter()
                .filter_map(|result| {
                    let error = match result.outcome {
                        Ok(ExportState::Attention | ExportState::Pending | ExportState::Ready) => {
                            Error::InterventionRequired
                        }
                        Err(error) => error.into(),
                        Ok(_) => return None,
                    };
                    Some(RecoveryIssue {
                        operation_id: result.operation_id,
                        error,
                    })
                })
                .collect();
        }
        let cases = store.list_cases()?;
        self.recovered = true;
        Ok(Startup {
            cases,
            issues: self.issues.clone(),
        })
    }

    fn store(&self) -> Result<&Store, Error> {
        self.store
            .as_ref()
            .filter(|_| self.recovered)
            .ok_or(Error::StorageUnavailable)
    }

    fn write_store(&mut self) -> Result<&mut Store, Error> {
        self.store
            .as_mut()
            .filter(|_| self.recovered)
            .ok_or(Error::StorageUnavailable)
    }

    pub fn create(&mut self, name: &str) -> Result<CaseView, Error> {
        let generation = self.next_selection()?;
        let case = self.write_store()?.create_case(name)?;
        let selection = Selection {
            case_id: case.id.clone(),
            generation,
        };
        self.activate(generation, Some(selection.clone()));
        Ok(CaseView {
            selection,
            case,
            mapping_count: 0,
            documents: Vec::new(),
        })
    }

    pub fn open(&mut self, id: Option<String>) -> Result<Option<CaseView>, Error> {
        self.store()?;
        let generation = self.next_selection()?;
        let view = id
            .map(|case_id| {
                let loaded = self.write_store()?.open_case(&case_id)?;
                self.make_view(
                    Selection {
                        case_id,
                        generation,
                    },
                    loaded.case,
                    loaded.revision.dictionary.mappings().count(),
                )
            })
            .transpose()?;
        self.activate(generation, view.as_ref().map(|view| view.selection.clone()));
        Ok(view)
    }

    fn next_selection(&self) -> Result<u32, Error> {
        self.generation
            .checked_add(1)
            .ok_or(Error::ProcessingFailed)
    }

    fn activate(&mut self, generation: u32, selection: Option<Selection>) {
        self.generation = generation;
        self.active = selection;
        self.operation = None;
        self.word = None;
        self.word_drop = false;
        #[cfg(feature = "names-dictionary")]
        {
            self.message = None;
        }
    }

    pub fn rename(&mut self, selection: &Selection, name: &str) -> Result<Case, Error> {
        self.require_selection(selection)?;
        self.write_store()?.rename_case(&selection.case_id, name)?;
        Ok(self.store()?.case(&selection.case_id)?)
    }

    pub fn delete(&mut self, id: &str) -> Result<(), Error> {
        if self.operation.is_some()
            && self
                .active
                .as_ref()
                .is_some_and(|active| active.case_id == id)
        {
            return Err(Error::ReviewPending);
        }
        self.write_store()?.delete_case(id)?;
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.case_id == id)
        {
            self.active = None;
            self.operation = None;
            self.word = None;
        }
        Ok(())
    }

    pub fn snapshot(&self, selection: &Selection) -> Result<CaseView, Error> {
        self.require_selection(selection)?;
        let store = self.store()?;
        let case = store.case(&selection.case_id)?;
        let count = store
            .revision(&case.id, &case.active_revision)?
            .dictionary
            .mappings()
            .count();
        self.make_view(selection.clone(), case, count)
    }

    fn make_view(
        &self,
        selection: Selection,
        case: Case,
        mapping_count: usize,
    ) -> Result<CaseView, Error> {
        let store = self.store()?;
        let replaced = store.replaced_exports(&case.id)?;
        let mut documents: Vec<_> = store
            .list_exports(&case.id)?
            .into_iter()
            .map(|id| match store.export_record_with_history(&id) {
                Ok((record, hidden)) => {
                    let has_snapshot = record.state == ExportState::Published
                        && store.has_review_snapshot(&id).unwrap_or_default();
                    let mut view = DocumentView::from(record);
                    if let Some(details) = &mut view.details {
                        details.can_edit_mappings = has_snapshot;
                        details.history_hidden = hidden;
                        details.replaced = replaced.contains_key(&view.id);
                        details.replaced_by = replaced.get(&view.id).cloned().flatten();
                        // A notice only: a copy which cannot be read has
                        // already said so through its correction.
                        #[cfg(feature = "names-dictionary")]
                        if has_snapshot && details.names_review && !details.replaced {
                            details.readable_since =
                                store.readable_since(&case.id, &id).unwrap_or_default();
                        }
                        details.review_snapshot_too_large = details.state == ExportState::Published
                            && store.review_snapshot_too_large(&id).unwrap_or_default();
                    }
                    view
                }
                Err(error) => DocumentView {
                    id,
                    details: None,
                    error: Some(error.into()),
                },
            })
            .collect();
        documents.sort_by_key(|document| {
            std::cmp::Reverse(
                document
                    .details
                    .as_ref()
                    .map(|details| details.processed_at),
            )
        });
        Ok(CaseView {
            selection,
            case,
            mapping_count,
            documents,
        })
    }

    pub fn active(&self) -> Result<Selection, Error> {
        self.active.clone().ok_or(Error::CaseNotFound)
    }

    /// The dossier which is open, with its name.
    #[cfg(feature = "audio")]
    pub(super) fn open_dossier(&self) -> Option<(String, String)> {
        let id = &self.active.as_ref()?.case_id;
        let case = self.store().ok()?.case(id).ok()?;
        Some((case.id, case.details.name))
    }

    /// The dossier and revision which are open.
    #[cfg(feature = "audio")]
    pub(super) fn open_selection(&self) -> Option<Selection> {
        self.active.clone()
    }

    #[cfg(feature = "audio")]
    pub(super) fn is_reviewing(&self) -> bool {
        self.operation.is_some()
    }

    #[cfg(feature = "audio")]
    pub(super) fn is_reviewing_audio(&self) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|operation| operation.draft.is_audio())
    }

    /// The names the open dossier already replaces; none when they cannot be read.
    #[cfg(feature = "audio")]
    pub(super) fn known_names(&self) -> Vec<String> {
        let inspection = self
            .active
            .as_ref()
            .and_then(|active| self.import_revision(active).ok());
        inspection.map_or_else(Vec::new, |inspection| inspection.known_names())
    }

    fn require_selection(&self, selection: &Selection) -> Result<(), Error> {
        if self.active.as_ref() != Some(selection) {
            return Err(Error::StaleSelection);
        }
        Ok(())
    }

    pub(super) fn import_revision_is_current(&self, selection: &Selection, revision: &str) -> bool {
        self.require_selection(selection).is_ok()
            && self
                .store()
                .ok()
                .and_then(|store| store.case(&selection.case_id).ok())
                .is_some_and(|case| case.active_revision == revision)
    }

    pub fn import_revision(&self, selection: &Selection) -> Result<TxtInspection, Error> {
        self.require_selection(selection)?;
        if self.operation.is_some() {
            return Err(Error::ReviewPending);
        }
        let store = self.store()?;
        let revision = store.case(&selection.case_id)?.active_revision;
        Ok(store.txt_inspection(&selection.case_id, &revision)?)
    }

    pub fn begin(
        &mut self,
        selection: &Selection,
        revision_id: String,
        mut draft: TxtDraft,
    ) -> Result<Review, Error> {
        self.require_selection(selection)?;
        if self.operation.is_some() {
            return Err(Error::ReviewPending);
        }
        if self.store()?.case(&selection.case_id)?.active_revision != revision_id {
            return Err(Error::StaleRevision);
        }
        draft.check_scope(&selection.case_id, &revision_id)?;
        let is_nemo = draft.report().nemo_profile().is_some();
        let failed = |stage, error: ExportError| {
            let cause = export_cause(&error);
            let origin = export_origin(&error);
            review_step_error(is_nemo, stage, cause, origin, error.into())
        };
        // A names draft carries its own sealed report. The legacy snapshot
        // rejects it and is only needed for historical reopen.
        let legacy_basis = if draft.is_names() {
            None
        } else {
            Some(
                ReviewBasis::capture(draft.report())
                    .map_err(|error| failed(ReviewStage::StandardReview, error.into()))?,
            )
        };
        #[cfg_attr(not(feature = "names-dictionary"), allow(unused_mut))]
        let mut names_plan_ms = None;
        #[cfg(feature = "names-dictionary")]
        let (hybrid_review, name_map) = if draft.is_names() {
            let started = std::time::Instant::now();
            let review = self
                .store()?
                .names_review(&draft, &[])
                .map_err(|error| failed(ReviewStage::NamesReview, error))?;
            names_plan_ms = u64::try_from(started.elapsed().as_millis()).ok();
            (Some((review.standard, review.plan)), Some(review.map))
        } else {
            (None, None)
        };
        #[cfg(not(feature = "names-dictionary"))]
        let hybrid_review: Option<(DetectionReport, ReviewPlan)> = None;
        let (plan, display_report) = match hybrid_review {
            Some((report, plan)) => (plan, Some(report)),
            None => (
                self.store()?
                    .prepare_txt_review(&selection.case_id, &revision_id, &mut draft)
                    .map_err(|error| failed(ReviewStage::StandardReview, error))?,
                None,
            ),
        };
        #[cfg_attr(not(feature = "names-dictionary"), allow(unused_mut))]
        let mut review = review_view_with_report(
            selection,
            &revision_id,
            &draft,
            &plan,
            display_report.as_ref().unwrap_or(draft.report()),
        )
        .map_err(|error| {
            let cause = if error == Error::Integrity {
                "integrity"
            } else {
                "processing_failed"
            };
            review_step_error(is_nemo, ReviewStage::ReviewView, cause, None, error)
        })?;
        #[cfg(feature = "names-dictionary")]
        let names_revision = name_map.as_ref().map(|map| map.revision.clone());
        #[cfg(feature = "names-dictionary")]
        {
            review.names = name_map;
        }
        self.operation = Some(ReviewOperation {
            revision_id,
            draft,
            plan,
            approved: None,
            approved_diagnostic: None,
            last_refused_preparation: None,
            names_plan_ms,
            #[cfg(feature = "local-llm")]
            assistance_epoch: 0,
            legacy_basis,
            hybrid_display_report: display_report,
            #[cfg(feature = "names-dictionary")]
            name_decisions: Vec::new(),
            #[cfg(feature = "names-dictionary")]
            names_revision,
            historical_edits: None,
            suggested_spellings: BTreeMap::new(),
            grouped_alias_scopes: BTreeSet::new(),
        });
        Ok(review)
    }

    pub fn reopen_mappings(&mut self, selection: &Selection, id: &str) -> Result<Review, Error> {
        self.require_selection(selection)?;
        if self.operation.is_some() {
            return Err(Error::ReviewPending);
        }
        let store = self.store()?;
        let revision_id = store.case(&selection.case_id)?.active_revision;
        let (mut draft, historical_basis, serialized) =
            match store.reopen_review(&selection.case_id, &revision_id, id) {
                Err(ExportError::OperationNotFound) => {
                    return Err(Error::HistoricalReviewUnavailable);
                }
                outcome => outcome?,
            };
        if draft.is_names() {
            #[cfg(feature = "names-dictionary")]
            {
                return self.reopen_names(selection, revision_id, draft, &serialized);
            }
            #[cfg(not(feature = "names-dictionary"))]
            {
                return Err(Error::HistoricalReviewUnavailable);
            }
        }
        let basis =
            ReviewBasis::recapture_reopened(draft.report(), &historical_basis, draft.text())?;
        let plan = store.prepare_reopened_review(&selection.case_id, &revision_id, &mut draft)?;
        let stored: StoredReview =
            serde_json::from_str(&serialized).map_err(|_| Error::Integrity)?;
        if !stored.edits.unassigned.is_empty() {
            return Err(Error::HistoricalReviewConflict);
        }
        let automatic = automatic_keys(&draft);
        let mut reconcile = false;
        let reindex = |old: usize| {
            let key = stored.automatic.get(old)?;
            automatic.iter().position(|current| current == key)
        };
        let excluded: Vec<_> = stored
            .edits
            .excluded
            .iter()
            .filter_map(|&id| reindex(id))
            .collect();
        let separated: Vec<_> = stored
            .edits
            .separated
            .iter()
            .filter_map(|&id| reindex(id))
            .collect();
        reconcile |= excluded.len() != stored.edits.excluded.len()
            || separated.len() != stored.edits.separated.len();
        let decisions = plan.restore_decisions(&stored.keys, &stored.edits.decisions);
        // Replay mappings only for pending decisions that retain the exact
        // source span as a mappable entity. Reclassification is authorized by
        // restore_decisions against the current plan and rechecked with the
        // mapping when preparing any new export; it is not permission to Keep.
        let resolved_pending: BTreeSet<_> = draft
            .report()
            .identifier_reviews()
            .iter()
            .zip(&decisions)
            .filter(|(item, decision)| match decision {
                Some(ReviewDecision::Link { .. } | ReviewDecision::Separate) => true,
                Some(ReviewDecision::ReclassifyIdentity { category }) => {
                    matches!(
                        *category,
                        Category::Person | Category::Organization | Category::Location
                    ) && *category != item.category()
                }
                _ => false,
            })
            .map(|(item, _)| item.span())
            .collect();
        let direct = resolve_direct_edits(
            &draft,
            &stored.edits,
            &excluded.iter().copied().collect(),
            &separated.iter().copied().collect(),
        )
        .map_err(|_| Error::HistoricalReviewConflict)?;
        let mut mapping = stored.edits.mapping;
        mapping.retain_mut(|edit| {
            let known = direct
                .replacements
                .iter()
                .any(|item| item.span() == edit.span)
                || (!direct.consumed.contains(&edit.span)
                    && (automatic.iter().any(|(span, _)| span == &edit.span)
                        || resolved_pending.contains(&edit.span)
                        || stored
                            .edits
                            .added
                            .iter()
                            .any(|item| item.span() == edit.span)));
            let restored = known && plan.restore_mapping(&stored.keys, edit);
            reconcile |= !restored;
            restored
        });
        let mut iteration_proofs = stored.edits.iteration_proofs;
        for edit in &mut iteration_proofs {
            reconcile |=
                !resolved_pending.contains(&edit.span) || !plan.restore_mapping(&stored.keys, edit);
        }
        if !iteration_proofs.is_empty() {
            let hydrated: Vec<_> = decisions
                .iter()
                .map(|decision| decision.unwrap_or(ReviewDecision::Automatic))
                .collect();
            anonym_core::txt::nemo_exact_group_research::validate_draft_identity_links(
                draft.text(),
                draft.report(),
                &plan,
                &hydrated,
                &mapping,
                &iteration_proofs,
                &BTreeSet::new(),
            )
            .map_err(|_| Error::HistoricalReviewConflict)?;
        }
        let mut canonical_labels = stored.edits.canonical_labels;
        for label in &mut canonical_labels {
            let mut reference = MappingEdit {
                span: ByteSpan { start: 0, end: 0 },
                target: label.target.clone(),
            };
            reconcile |= !plan.restore_mapping(&stored.keys, &mut reference);
            label.target = reference.target;
        }
        // Do not partially rebase a relationship graph. Reconciliation needs
        // clear user action, not silently dropping or reassigning saved edits.
        if reconcile {
            return Err(Error::HistoricalReviewConflict);
        }
        let historical_edits = HistoricalEdits {
            separated,
            excluded,
            decisions,
            mapping,
            iteration_proofs,
            added: stored.edits.added,
            reclassified: stored.edits.reclassified,
            merged: stored.edits.merged,
            canonical_labels,
        };
        let mut view = review_view(selection, &revision_id, &draft, &plan)?;
        view.historical_edits = Some(historical_edits.clone());
        self.operation = Some(ReviewOperation {
            revision_id,
            draft,
            plan,
            legacy_basis: Some(basis),
            hybrid_display_report: None,
            #[cfg(feature = "names-dictionary")]
            name_decisions: Vec::new(),
            #[cfg(feature = "names-dictionary")]
            names_revision: None,
            approved: None,
            approved_diagnostic: None,
            last_refused_preparation: None,
            names_plan_ms: None,
            #[cfg(feature = "local-llm")]
            assistance_epoch: 0,
            historical_edits: Some(historical_edits),
            suggested_spellings: BTreeMap::new(),
            grouped_alias_scopes: BTreeSet::new(),
        });
        Ok(view)
    }

    pub fn review(
        &self,
        selection: &Selection,
        token: Option<&str>,
    ) -> Result<Option<Review>, Error> {
        self.require_selection(selection)?;
        let pending = self
            .operation
            .as_ref()
            .filter(|operation| operation.approved.is_none())
            // A message is never offered as a document to review again.
            .filter(|operation| token.is_some() || !operation.draft.is_message());
        match (pending, token) {
            (Some(operation), token)
                if token.is_none_or(|token| operation.draft.operation_id() == token) =>
            {
                let mut view = review_view_with_report(
                    selection,
                    &operation.revision_id,
                    &operation.draft,
                    &operation.plan,
                    operation
                        .hybrid_display_report
                        .as_ref()
                        .unwrap_or(operation.draft.report()),
                )?;
                view.historical_edits = operation.historical_edits.clone();
                #[cfg(feature = "names-dictionary")]
                if operation.draft.is_names() {
                    view.name_decisions = operation.name_decisions.clone();
                    view.names = Some(
                        self.store()?
                            .names_review(&operation.draft, &operation.name_decisions)?
                            .map,
                    );
                }
                Ok(Some(view))
            }
            (_, Some(_)) => Err(Error::ReviewExpired),
            _ => Ok(None),
        }
    }

    #[cfg(feature = "local-llm")]
    pub(super) fn assistance_stamp(
        &self,
        selection: &Selection,
        token: &str,
    ) -> Result<AssistanceStamp, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some() {
            return Err(Error::ReviewExpired);
        }
        Ok(AssistanceStamp {
            revision_id: operation.revision_id.clone(),
            epoch: operation.assistance_epoch,
        })
    }

    #[cfg(feature = "local-llm")]
    pub(super) fn assistance_request(
        &self,
        selection: &Selection,
        token: &str,
    ) -> Result<AssistanceRequest, Error> {
        let stamp = self.assistance_stamp(selection, token)?;
        let operation = self.operation(selection, token)?;
        if operation.draft.report().nemo_profile().is_some() {
            return Err(Error::OperationUnavailable);
        }
        Ok(AssistanceRequest {
            stamp,
            source: zeroize::Zeroizing::new(operation.draft.text().to_owned()),
            report: operation.draft.report().clone(),
            plan: operation.plan.clone(),
        })
    }

    pub fn cancel(&mut self, selection: &Selection, token: &str) -> Result<(), Error> {
        self.operation(selection, token)?;
        self.operation = None;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn suggest_group_alias(
        &mut self,
        selection: &Selection,
        token: &str,
        group_id: usize,
        spans: &[ByteSpan],
        detached: bool,
        current_aliases: &[String],
        expected_alias: Option<&str>,
    ) -> Result<anonym_core::txt::SuggestedReviewAlias, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some()
            || self.store()?.case(&selection.case_id)?.active_revision != operation.revision_id
        {
            return Err(Error::ReviewExpired);
        }
        let groups = grouped_review(&operation.draft, &operation.plan)?;
        let group = groups
            .get(group_id)
            .filter(|group| group.id == group_id)
            .ok_or(Error::InvalidReview)?;
        if group
            .members
            .iter()
            .any(|member| member.candidate.is_some())
            || !group.vetoes.is_empty()
            || (detached && group.explicit_selection)
            || spans.len() < if detached { 1 } else { 2 }
            || spans.len() > group.members.len()
            || (detached && spans.len() == group.members.len())
            || spans.iter().copied().collect::<BTreeSet<_>>().len() != spans.len()
            || spans.iter().any(|span| {
                !group
                    .members
                    .iter()
                    .any(|m| m.span == *span && m.vetoes.is_empty())
            })
        {
            return Err(Error::InvalidReview);
        }
        let category = match group.kind {
            "person" => Category::Person,
            "organization" => Category::Organization,
            _ => return Err(Error::InvalidReview),
        };
        // This only validates the current proposal and prepares the display
        // alias. No dictionary, protection, review or export state is committed.
        // The usual atomic approval validates the entire resulting review.
        if let Some(alias) = expected_alias {
            let scope = (group_id, spans.to_vec(), detached, alias.to_owned());
            if !operation.grouped_alias_scopes.contains(&scope) {
                return Err(Error::ReviewExpired);
            }
            let rendered = operation
                .suggested_spellings
                .get(&(spans[0], alias.to_owned()))
                .ok_or(Error::ReviewExpired)?
                .clone();
            if current_aliases.iter().any(|existing| {
                existing.as_str() == alias || existing.as_str() == rendered.as_str()
            }) {
                return Err(Error::InvalidReview);
            }
            self.operation
                .as_mut()
                .expect("checked operation")
                .grouped_alias_scopes
                .remove(&scope);
            return Ok(anonym_core::txt::SuggestedReviewAlias {
                alias: alias.to_owned(),
                rendered,
            });
        }
        if operation.grouped_alias_scopes.len() >= 4096 {
            return Err(Error::ReviewExpired);
        }
        let suggestion =
            self.suggest_mapping_alias(selection, token, spans[0], category, current_aliases)?;
        self.operation
            .as_mut()
            .expect("checked operation")
            .grouped_alias_scopes
            .insert((group_id, spans.to_vec(), detached, suggestion.alias.clone()));
        Ok(suggestion)
    }

    pub fn confirm_candidate_group(
        &self,
        selection: &Selection,
        token: &str,
        group_id: usize,
        spans: &[ByteSpan],
        edits: ReviewEdits,
    ) -> Result<Vec<anonym_core::txt::nemo_exact_group_research::CandidateGroupMember>, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some()
            || self.store()?.case(&selection.case_id)?.active_revision != operation.revision_id
        {
            return Err(Error::ReviewExpired);
        }
        let groups = grouped_review_with_edits(&operation.draft, &operation.plan, Some(&edits))?;
        let group = groups
            .get(group_id)
            .filter(|group| group.id == group_id && group.vetoes.is_empty())
            .ok_or(Error::InvalidReview)?;
        if spans.len() < 2
            || spans.len() > group.members.len()
            || spans.iter().copied().collect::<BTreeSet<_>>().len() != spans.len()
        {
            return Err(Error::InvalidReview);
        }
        let mut proposed = edits;
        let result = spans
            .iter()
            .map(|span| {
                let member = group
                    .members
                    .iter()
                    .find(|row| row.span == *span && row.vetoes.is_empty())
                    .ok_or(Error::InvalidReview)?;
                let candidate = member.candidate.ok_or(Error::InvalidReview)?;
                let index = operation
                    .draft
                    .report()
                    .identifier_reviews()
                    .binary_search_by_key(span, Detection::span)
                    .map_err(|_| Error::InvalidReview)?;
                let current = proposed
                    .decisions
                    .get_mut(index)
                    .ok_or(Error::InvalidReview)?;
                if !matches!(current, ReviewDecision::Automatic) {
                    return Err(Error::InvalidReview);
                }
                *current = ReviewDecision::Link { candidate };
                Ok(
                    anonym_core::txt::nemo_exact_group_research::CandidateGroupMember {
                        span: *span,
                        candidate,
                    },
                )
            })
            .collect::<Result<Vec<_>, Error>>()?;
        // Validate the entire prospective draft, including protection and
        // replacement collisions, before returning any confirmed decisions.
        let (report, _) = apply_edits(&operation.draft, &operation.plan, proposed)?;
        let mut scratch = operation.draft.clone();
        *scratch.report_mut() = report;
        self.store()?.preview_txt_with_conflict(
            &selection.case_id,
            &operation.revision_id,
            &mut scratch,
            &mut None,
        )?;
        Ok(result)
    }

    pub fn confirm_draft_identity_group(
        &self,
        selection: &Selection,
        token: &str,
        group_id: usize,
        spans: &[ByteSpan],
        edits: ReviewEdits,
    ) -> Result<Vec<MappingEdit>, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some()
            || self.store()?.case(&selection.case_id)?.active_revision != operation.revision_id
        {
            return Err(Error::ReviewExpired);
        }
        let groups = grouped_review_with_edits(&operation.draft, &operation.plan, Some(&edits))?;
        let group = groups
            .get(group_id)
            .filter(|group| group.id == group_id && group.vetoes.is_empty())
            .ok_or(Error::InvalidReview)?;
        let target = group.draft_target.as_ref().ok_or(Error::InvalidReview)?;
        if spans.is_empty()
            || spans.len() > group.members.len()
            || spans.iter().copied().collect::<BTreeSet<_>>().len() != spans.len()
        {
            return Err(Error::InvalidReview);
        }
        let mut proposed = edits;
        let result = spans
            .iter()
            .map(|span| {
                if !group
                    .members
                    .iter()
                    .any(|row| row.span == *span && row.vetoes.is_empty())
                {
                    return Err(Error::InvalidReview);
                }
                let index = operation
                    .draft
                    .report()
                    .identifier_reviews()
                    .binary_search_by_key(span, Detection::span)
                    .map_err(|_| Error::InvalidReview)?;
                let current = proposed
                    .decisions
                    .get_mut(index)
                    .ok_or(Error::InvalidReview)?;
                if !matches!(current, ReviewDecision::Automatic) {
                    return Err(Error::InvalidReview);
                }
                *current = ReviewDecision::Separate;
                Ok(MappingEdit {
                    span: *span,
                    target: target.clone(),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        proposed.iteration_proofs.extend(result.iter().cloned());
        let (report, _) = apply_edits(&operation.draft, &operation.plan, proposed)?;
        let mut scratch = operation.draft.clone();
        *scratch.report_mut() = report;
        self.store()?.preview_txt_with_conflict(
            &selection.case_id,
            &operation.revision_id,
            &mut scratch,
            &mut None,
        )?;
        Ok(result)
    }

    pub fn suggest_mapping_alias(
        &mut self,
        selection: &Selection,
        token: &str,
        span: ByteSpan,
        category: Category,
        current_aliases: &[String],
    ) -> Result<anonym_core::txt::SuggestedReviewAlias, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some() || operation.suggested_spellings.len() >= 4096 {
            return Err(Error::ReviewExpired);
        }
        let source = operation.draft.report();
        if source
            .entities
            .iter()
            .chain(source.identifier_reviews())
            .any(|item| {
                let other = item.span();
                other.start < span.end
                    && span.start < other.end
                    && !(other == span && item.category() == category)
            })
        {
            return Err(Error::InvalidReview);
        }
        let suggestion = self.store()?.suggest_review_alias(
            &operation.draft,
            span,
            category,
            current_aliases,
        )?;
        self.operation
            .as_mut()
            .expect("checked operation")
            .suggested_spellings
            .insert(
                (span, suggestion.alias.clone()),
                suggestion.rendered.clone(),
            );
        Ok(suggestion)
    }

    pub fn resume_review(&mut self, selection: &Selection, token: &str) -> Result<(), Error> {
        self.operation(selection, token)?;
        let operation = self.operation.as_mut().expect("checked operation");
        #[cfg(feature = "local-llm")]
        {
            operation.assistance_epoch = operation
                .assistance_epoch
                .checked_add(1)
                .ok_or(Error::ReviewExpired)?;
        }
        operation.approved = None;
        operation.approved_diagnostic = None;
        Ok(())
    }

    #[cfg(test)]
    fn approve(
        &mut self,
        selection: &Selection,
        token: &str,
        edits: ReviewEdits,
    ) -> Result<Approved, Error> {
        match self.approve_review(selection, token, edits, false, None)? {
            Approval::Approved(approved) => Ok(approved),
            Approval::Conflict { .. } => Err(Error::IdentityConflict),
            Approval::Prepared { .. } => Err(Error::Integrity),
        }
    }

    pub fn approve_review(
        &mut self,
        selection: &Selection,
        token: &str,
        edits: ReviewEdits,
        prepare_only: bool,
        expected_stamp: Option<&str>,
    ) -> Result<Approval, Error> {
        let mut stage = "preparation";
        let result = self.checked_review(
            selection,
            token,
            edits,
            prepare_only,
            expected_stamp,
            &mut stage,
        );
        let refused = match &result {
            Err(Error::CheckFailed(origin)) => Some((wire_code(&Error::Integrity), Some(*origin))),
            Err(error) => Some((wire_code(error), None)),
            Ok(Approval::Conflict { issue, .. }) => Some((wire_code(issue), None)),
            Ok(_) => None,
        };
        if self.operation(selection, token).is_ok()
            && let Some(operation) = self.operation.as_mut()
        {
            match refused {
                Some((code, origin)) => {
                    operation.last_refused_preparation = Some(RefusedPreparation {
                        code,
                        stage,
                        origin,
                        succeeded_since: false,
                    });
                }
                None => {
                    if let Some(last) = &mut operation.last_refused_preparation {
                        last.succeeded_since = true;
                    }
                }
            }
        }
        result
    }

    /// `approve_review` itself; `stage` follows how far it went.
    fn checked_review(
        &mut self,
        selection: &Selection,
        token: &str,
        edits: ReviewEdits,
        prepare_only: bool,
        expected_stamp: Option<&str>,
        stage: &mut &'static str,
    ) -> Result<Approval, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some() {
            return Err(Error::ReviewExpired);
        }
        let mut draft = operation.draft.clone();
        let saved = StoredReview {
            edits: edits.clone(),
            keys: operation.plan.historical_keys(),
            automatic: automatic_keys(&draft),
        };
        let (edited, automatic_masks) = if draft.is_names() {
            #[cfg(feature = "names-dictionary")]
            {
                (
                    names::prepare(self.store()?, &draft, &operation.name_decisions, edits)?,
                    0,
                )
            }
            #[cfg(not(feature = "names-dictionary"))]
            {
                return Err(Error::InvalidReview);
            }
        } else {
            apply_edits(&draft, &operation.plan, edits)?
        };
        let unassigned: BTreeSet<_> = saved.edits.unassigned.iter().copied().collect();
        if !prepare_only {
            if !unassigned.is_empty() {
                return Err(Error::ReviewPending);
            }
            let basis = if draft.is_names() {
                #[cfg(feature = "names-dictionary")]
                {
                    names::basis(operation.draft.report())?
                }
                #[cfg(not(feature = "names-dictionary"))]
                {
                    return Err(Error::InvalidReview);
                }
            } else {
                operation.legacy_basis.clone().ok_or(Error::Integrity)?
            };
            draft.record_review(
                basis,
                zeroize::Zeroizing::new(
                    serde_json::to_string(&saved).map_err(|_| Error::Integrity)?,
                ),
            )?;
        }
        *draft.report_mut() = edited;
        let filename = export_name(&draft)?;
        let mut conflict = None;
        *stage = "preview";
        let preview = self.store()?.preview_txt_with_conflict(
            &selection.case_id,
            &operation.revision_id,
            &mut draft,
            &mut conflict,
        );
        if let Some(span) = conflict {
            let issue = match &preview {
                Err(ExportError::Txt(anonym_core::txt::TxtError::IdentityConflict)) => {
                    Some(ReviewIssue::Identity)
                }
                Err(ExportError::Txt(
                    anonym_core::txt::TxtError::Integrity
                    | anonym_core::txt::TxtError::IntegrityAt(_),
                )) => Some(ReviewIssue::Reversal),
                Err(ExportError::Txt(
                    anonym_core::txt::TxtError::InvalidPseudonymSurface
                    | anonym_core::txt::TxtError::PseudonymExhausted
                    | anonym_core::txt::TxtError::PseudonymCollision,
                )) => Some(ReviewIssue::Replacement),
                _ => None,
            };
            if let Some(issue) = issue {
                return Ok(Approval::Conflict {
                    conflict: span,
                    issue,
                });
            }
        }
        if matches!(
            preview,
            Err(
                ExportError::Store(StoreError::Conflict | StoreError::CaseNotFound)
                    | ExportError::SourceChanged
            )
        ) {
            self.operation = None;
        }
        // Every refusal of the copy says which check failed.
        let preview = preview.map_err(|error| match error {
            ExportError::Txt(anonym_core::txt::TxtError::StaleReport) => {
                Error::CheckFailed(anonym_core::txt::Origin::CopyStale.code())
            }
            ExportError::Txt(anonym_core::txt::TxtError::Integrity) => {
                Error::CheckFailed(anonym_core::txt::Origin::CopyStep.code())
            }
            ExportError::Txt(anonym_core::txt::TxtError::InvalidSpan) => {
                Error::CheckFailed(anonym_core::txt::Origin::CopyRange.code())
            }
            #[cfg(feature = "names-dictionary")]
            ExportError::Txt(anonym_core::txt::TxtError::NameResidual) => {
                Error::CheckFailed(anonym_core::txt::Origin::CopyNameLeft.code())
            }
            #[cfg(feature = "names-dictionary")]
            ExportError::Txt(anonym_core::txt::TxtError::ValueResidual) => {
                Error::CheckFailed(anonym_core::txt::Origin::CopyValueLeft.code())
            }
            other => other.into(),
        })?;
        let operation = self.operation.as_mut().expect("preview succeeded");
        for edit in &saved.edits.mapping {
            if let MappingTarget::Replacement {
                anchor,
                alias: Some(alias),
                ..
            } = &edit.target
                && *anchor == edit.span
                && let Some(spelling) = operation.suggested_spellings.get(&(*anchor, alias.clone()))
                && preview.rendered_replacement(*anchor) != Some(spelling.as_str())
            {
                return Ok(Approval::Conflict {
                    conflict: *anchor,
                    issue: ReviewIssue::Identity,
                });
            }
        }
        if prepare_only || expected_stamp.is_some() {
            *stage = "replacement_check";
            let undecided: Vec<_> = operation
                .draft
                .report()
                .identifier_reviews()
                .iter()
                .zip(&saved.edits.decisions)
                .filter(|(_, decision)| matches!(decision, ReviewDecision::Automatic))
                .map(|(item, _)| item.span())
                .collect();
            let replacements = draft
                .report()
                .entities
                .iter()
                .map(|item| {
                    let span = item.span();
                    let replacement =
                        preview
                            .rendered_replacement(span)
                            .ok_or(Error::CheckFailed(
                                anonym_core::txt::Origin::CopyReplacement.code(),
                            ))?;
                    Ok(PreparedReplacement {
                        span,
                        category: item.category(),
                        replacement: replacement.to_owned(),
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?;
            if replacements.len() != preview.substitutions {
                return Err(Error::Integrity);
            }
            // Bind the checked projection, ranges and exact emitted spellings.
            // A dry run neither grants consent nor installs an approved draft.
            let mut digest = Sha256::new();
            digest.update(preview.text.as_bytes());
            digest.update(serde_json::to_vec(&replacements).map_err(|_| Error::Integrity)?);
            digest.update(serde_json::to_vec(&unassigned).map_err(|_| Error::Integrity)?);
            let stamp = format!("{:x}", digest.finalize());
            if prepare_only || expected_stamp != Some(stamp.as_str()) {
                return Ok(Approval::Prepared {
                    prepared: PreparedReview {
                        stamp,
                        grouped_review: (!operation.draft.is_names()
                            && operation
                                .draft
                                .report()
                                .c11_functional_nominal()
                                .is_available())
                        .then(|| {
                            grouped_review_with_edits(
                                &operation.draft,
                                &operation.plan,
                                Some(&saved.edits),
                            )
                        })
                        .transpose()?,
                        replacements: replacements
                            .into_iter()
                            .filter(|item| {
                                let i =
                                    undecided.partition_point(|span| span.end <= item.span.start);
                                !unassigned.contains(&item.span)
                                    && undecided
                                        .get(i)
                                        .is_none_or(|span| item.span.end <= span.start)
                            })
                            .collect(),
                    },
                });
            }
        }
        operation.approved_diagnostic = Some(review_diagnostic::ApprovedDiagnostic::new(
            &operation.plan,
            &saved.edits.decisions,
            &saved
                .edits
                .mapping
                .iter()
                .chain(&saved.edits.iteration_proofs)
                .cloned()
                .collect::<Vec<_>>(),
            preview.substitutions,
            automatic_masks,
        ));
        operation.approved = Some(draft);
        Ok(Approval::Approved(Approved {
            token: token.to_owned(),
            filename,
            substitutions: preview.substitutions,
            automatic_masks,
            text: preview.text,
        }))
    }

    pub fn export_directory(&self, selection: &Selection, token: &str) -> Result<PathBuf, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_none() {
            return Err(Error::ReviewPending);
        }
        operation
            .draft
            .path()
            .parent()
            .map(Path::to_owned)
            .ok_or(Error::InvalidSelection)
    }

    pub fn export_dialog_options(
        &self,
        selection: &Selection,
        token: &str,
        suggestion: &str,
    ) -> Result<(PathBuf, &'static str), Error> {
        let directory = self.export_directory(selection, token)?;
        let operation = self.operation(selection, token)?;
        let draft = operation.approved.as_ref().ok_or(Error::ReviewPending)?;
        Ok((directory, export_extension(draft, suggestion)?))
    }

    /// Where the copy being corrected was saved, under the chosen format.
    pub fn corrected_destination(
        &self,
        selection: &Selection,
        token: &str,
        extension: &str,
    ) -> Option<(PathBuf, String)> {
        let draft = self.operation(selection, token).ok()?.approved.as_ref()?;
        let path = draft.corrects()?.with_extension(extension);
        let directory = path.parent().filter(|directory| directory.is_dir())?;
        Some((directory.to_owned(), path.file_name()?.to_str()?.to_owned()))
    }

    pub fn export(
        &mut self,
        selection: &Selection,
        token: &str,
        directory: &Path,
        filename: &str,
    ) -> Result<DocumentView, Error> {
        self.export_to(selection, token, directory, filename, false)
    }

    /// `export`, once the user has agreed to replace the file of that name.
    pub fn export_replacing(
        &mut self,
        selection: &Selection,
        token: &str,
        directory: &Path,
        filename: &str,
    ) -> Result<DocumentView, Error> {
        self.export_to(selection, token, directory, filename, true)
    }

    fn export_to(
        &mut self,
        selection: &Selection,
        token: &str,
        directory: &Path,
        filename: &str,
        replace: bool,
    ) -> Result<DocumentView, Error> {
        let (_, format) = self.export_dialog_options(selection, token, filename)?;
        let operation = self.operation(selection, token)?;
        let mut draft = operation.approved.clone().ok_or(Error::ReviewPending)?;
        if replace {
            draft.confirm_replacement(&directory.join(filename))?;
        }
        let revision = operation.revision_id.clone();
        let store = self.write_store()?;
        let destination = directory.join(filename);
        let export = match format {
            "pdf" => store.export_ocr_pdf(&selection.case_id, &revision, draft, &destination),
            "md" => store.export_ocr_markdown(&selection.case_id, &revision, draft, &destination),
            _ => store.export_txt(&selection.case_id, &revision, draft, &destination),
        };
        match export {
            Ok(record) if record.state == ExportState::Published => {
                let has_snapshot = store.has_review_snapshot(&record.id).unwrap_or_default();
                let too_large = store
                    .review_snapshot_too_large(&record.id)
                    .unwrap_or_default();
                self.operation = None;
                let mut view = DocumentView::from(record);
                if let Some(details) = &mut view.details {
                    details.can_edit_mappings = has_snapshot;
                    details.review_snapshot_too_large = too_large;
                }
                Ok(view)
            }
            Ok(_) => {
                self.operation = None;
                Err(Error::RecoveryRequired)
            }
            Err(error) => {
                // A failed return can follow a durable commit. Only a proven absent intent
                // permits retrying the same approved operation.
                if !matches!(
                    store.export_record(token),
                    Err(ExportError::OperationNotFound)
                ) {
                    self.operation = None;
                    return Err(Error::RecoveryRequired);
                }
                if matches!(
                    error,
                    ExportError::Store(
                        StoreError::Conflict | StoreError::CaseNotFound | StoreError::ExportPending
                    ) | ExportError::SourceChanged
                ) {
                    self.operation = None;
                }
                Err(error.into())
            }
        }
    }

    fn operation(&self, selection: &Selection, token: &str) -> Result<&ReviewOperation, Error> {
        self.require_selection(selection)?;
        self.operation
            .as_ref()
            .filter(|operation| operation.draft.operation_id() == token)
            .ok_or(Error::ReviewExpired)
    }

    /// The dictionary is chosen natively: that of the saved copy which was
    /// pasted back, otherwise the current one of the dossier.
    pub fn restore(&self, selection: &Selection, text: &str) -> Result<DeanonymizeResult, Error> {
        self.require_selection(selection)?;
        if text.len() > MAX_INPUT {
            return Err(Error::TextTooLarge);
        }
        Ok(self.store()?.restore_pasted(&selection.case_id, text)?)
    }

    fn export_store(&self, selection: &Selection, operation_id: &str) -> Result<&Store, Error> {
        self.require_selection(selection)?;
        let store = self.store()?;
        let record = store.export_record(operation_id)?;
        if record.case_id != selection.case_id || record.state != ExportState::Published {
            return Err(Error::NotExported);
        }
        Ok(store)
    }

    pub fn set_export_history_hidden(
        &mut self,
        selection: &Selection,
        operation_id: &str,
        hidden: bool,
    ) -> Result<CaseView, Error> {
        self.require_selection(selection)?;
        self.write_store()?
            .set_export_history_hidden(&selection.case_id, operation_id, hidden)?;
        self.snapshot(selection)
    }

    pub fn verify(&self, selection: &Selection, operation_id: &str) -> Result<(), Error> {
        Ok(self
            .export_store(selection, operation_id)?
            .verify_export(operation_id)?)
    }

    pub fn use_export(
        &self,
        selection: &Selection,
        operation_id: &str,
        action: impl FnOnce(&Path) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut result = Ok(());
        self.export_store(selection, operation_id)?
            .use_verified_export(operation_id, |path| {
                result = action(path);
                Ok(())
            })?;
        result
    }

    pub fn needs_close_confirmation(&self) -> bool {
        // A message says so itself, and only while it is not copied.
        self.operation
            .as_ref()
            .is_some_and(|operation| !operation.draft.is_message())
    }
}

fn review_view(
    selection: &Selection,
    revision_id: &str,
    draft: &TxtDraft,
    plan: &ReviewPlan,
) -> Result<Review, Error> {
    review_view_with_report(selection, revision_id, draft, plan, draft.report())
}

fn review_view_with_report(
    selection: &Selection,
    revision_id: &str,
    draft: &TxtDraft,
    plan: &ReviewPlan,
    display_report: &DetectionReport,
) -> Result<Review, Error> {
    // A silent zip would drop rows and hide an obligation from the reviewer.
    if display_report.entities.len() != plan.proposed.len()
        || display_report.identifier_reviews().len() != plan.pending.len()
    {
        return Err(Error::Integrity);
    }
    let filename = draft
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(Error::InvalidSelection)?
        .to_owned();
    let page_starts = draft.pdf_evidence().map(|pdf| {
        std::iter::once(0)
            .chain(pdf.spans.iter().filter_map(|span| {
                matches!(span.origin, anonym_service::pdf::Origin::PageBreak).then_some(span.end)
            }))
            .collect()
    });
    let wrapped_table_pages = draft
        .pdf_evidence()
        .into_iter()
        .flat_map(|pdf| &pdf.warnings)
        .filter_map(|warning| match warning {
            anonym_service::pdf::Warning::InferredCellWrap { page } => Some(page + 1),
            _ => None,
        })
        .collect();
    let view = |index, entity: &Detection, proposal| {
        let ByteSpan { start, end } = entity.span();
        ReviewEntity {
            index,
            start,
            end,
            category: entity.category(),
            source: entity.source(),
            may_exclude: !entity.category().requires_masking(),
            proposal,
        }
    };
    let native = draft.report().nemo_product_observations();
    let nemo_mapping = (!native.is_empty()).then(|| {
        use anonym_core::txt::NemoDisposition;
        let (partial_independent_conflicts, neutral_fragments_to_review) = native
            .iter()
            .filter_map(|item| match item.disposition {
                NemoDisposition::PartialIndependentCoverage { neutral_fragments } => {
                    Some(neutral_fragments)
                }
                NemoDisposition::OptionalRuleConflict { neutral_fragments }
                    if neutral_fragments > 0 =>
                {
                    Some(neutral_fragments)
                }
                _ => None,
            })
            .fold((0, 0), |(conflicts, fragments), count| {
                (conflicts + 1, fragments + count)
            });
        NemoMappingSummary {
            native_entities: native.len(),
            preserved_by_profile: native
                .iter()
                .filter(|item| {
                    let preserved = matches!(
                        item.disposition,
                        NemoDisposition::PreservedByProfile
                            | NemoDisposition::PreservedGenericNominalRole
                            | NemoDisposition::PreservedDocumentaryField
                            | NemoDisposition::PreservedHybridTemporal
                    );
                    preserved
                })
                .count(),
            covered_by_independent_rule: native
                .iter()
                .filter(|item| item.disposition == NemoDisposition::CoveredByIndependentRule)
                .count(),
            partial_independent_conflicts,
            neutral_fragments_to_review,
        }
    });
    Ok(Review {
        token: draft.operation_id().to_owned(),
        selection: selection.clone(),
        revision_id: revision_id.to_owned(),
        detection_engine: draft.report().nemo_profile().map(|_| "nemo"),
        nemo_profile: draft.report().nemo_profile(),
        nemo_llm_enabled: draft.report().nemo_llm_enabled(),
        nemo_mapping,
        analysis_route: analysis_route(draft),
        #[cfg(feature = "names-dictionary")]
        names: None,
        #[cfg(feature = "names-dictionary")]
        name_decisions: Vec::new(),
        grouped_review: if draft.is_names() {
            Vec::new()
        } else {
            grouped_review(draft, plan)?
        },
        filename,
        format: if draft.is_audio() {
            "audio"
        } else if draft.is_word() {
            "docx"
        } else if page_starts.is_some() {
            "pdf"
        } else {
            "txt"
        },
        word_warnings: draft.word_warnings().to_vec(),
        #[cfg(feature = "audio")]
        recording_lost: draft.recording_lost().map(|found| match found {
            anonym_service::audio::Recording::Changed => "changed",
            _ => "missing",
        }),
        #[cfg(feature = "audio")]
        check_again: Vec::new(),
        ocr_reviewed: draft.is_ocr(),
        page_starts,
        wrapped_table_pages,
        text: draft.text().to_owned(),
        entities: display_report
            .entities
            .iter()
            .enumerate()
            .zip(&plan.proposed)
            .map(|((index, entity), proposal)| view(index, entity, Some(proposal.clone())))
            .collect(),
        historical_edits: None,
        augmentation: None,
        identifier_reviews: display_report
            .identifier_reviews()
            .iter()
            .enumerate()
            .zip(&plan.pending)
            .map(|((index, entity), pending)| ReviewItem {
                entity: view(index, entity, None),
                pending: pending.clone(),
            })
            .collect(),
    })
}

fn analysis_route(draft: &TxtDraft) -> Option<&'static str> {
    draft.report().nemo_profile()?;
    Some(if draft.is_names() {
        "c11_names"
    } else if draft.report().c11_functional_nominal().is_available() {
        "c11_standard"
    } else {
        "n0_standard"
    })
}

/// Content-free cause of a service failure.
fn export_cause(error: &ExportError) -> &'static str {
    match error {
        ExportError::Txt(error) => error.code(),
        ExportError::Store(_) => "store",
        ExportError::File(_) => "file",
        ExportError::SourceChanged => "source_changed",
        _ => "service",
    }
}

fn export_origin(error: &ExportError) -> Option<&'static str> {
    match error {
        ExportError::Txt(error) => error.origin(),
        _ => None,
    }
}

fn export_extension(draft: &TxtDraft, filename: &str) -> Result<&'static str, Error> {
    let path = Path::new(filename);
    let mut components = path.components();
    if filename.len() > 1024
        || filename.contains(['/', '\\', ':', '\0'])
        || !matches!(components.next(), Some(Component::Normal(name)) if name == filename)
        || components.next().is_some()
    {
        return Err(Error::InvalidSelection);
    }
    let chosen = path.extension().ok_or(Error::ExportFormatMismatch)?;
    draft_formats(draft)
        .iter()
        .find(|format| chosen.eq_ignore_ascii_case(format))
        .copied()
        .ok_or(Error::ExportFormatMismatch)
}

/// A Word review has Markdown only.
fn draft_formats(draft: &TxtDraft) -> &'static [&'static str] {
    if draft.is_audio() {
        &["md", "txt"]
    } else if draft.is_word() {
        &["md"]
    } else {
        output_formats(draft.is_pdf(), draft.is_ocr(), draft.is_names())
    }
}

/// What a review may be saved as, the proposed format first. A PDF reviewed
/// by name has Markdown only for now.
fn output_formats(pdf: bool, ocr: bool, names: bool) -> &'static [&'static str] {
    match (pdf, ocr, names) {
        (true, _, true) => &["md"],
        (_, true, _) => &["pdf", "md", "txt"],
        _ => &["txt"],
    }
}

fn export_name(draft: &TxtDraft) -> Result<String, Error> {
    let stem = draft
        .path()
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or(Error::InvalidSelection)?;
    let extension = draft_formats(draft)[0];
    Ok(format!("{stem}.anon.{extension}"))
}

fn automatic_keys(draft: &TxtDraft) -> Vec<(ByteSpan, Category)> {
    draft
        .report()
        .entities
        .iter()
        .map(|item| (item.span(), item.category()))
        .collect()
}

impl ManualSpan {
    fn span(&self) -> ByteSpan {
        ByteSpan {
            start: self.start,
            end: self.end,
        }
    }
}

#[derive(Default)]
struct DirectEdits {
    consumed: BTreeSet<ByteSpan>,
    replacements: Vec<ManualSpan>,
}

fn direct_category(category: Category) -> bool {
    matches!(
        category,
        Category::Person | Category::Organization | Category::Location | Category::Address
    )
}

fn resolve_direct_edits(
    draft: &TxtDraft,
    edits: &ReviewEdits,
    excluded: &BTreeSet<usize>,
    separated: &BTreeSet<usize>,
) -> Result<DirectEdits, Error> {
    let count = edits.reclassified.len().saturating_add(edits.merged.len());
    let mut result = DirectEdits::default();
    if count == 0 {
        return Ok(result);
    }
    if count > 4096 || edits.added.len() > MAX_INPUT {
        return Err(Error::InvalidReview);
    }
    let text = draft.text();
    let report = draft.report();
    let mut sources: Vec<_> = report
        .entities
        .iter()
        .enumerate()
        .map(|(index, item)| (item.span(), item.category(), Some(index)))
        .chain(
            edits
                .added
                .iter()
                .map(|item| (item.span(), item.category, None)),
        )
        .collect();
    sources.sort_unstable_by_key(|(span, _, _)| *span);
    if sources.iter().any(|(span, _, _)| {
        span.start >= span.end
            || text
                .get(span.start..span.end)
                .is_none_or(|value| value.trim() != value)
    }) || sources
        .windows(2)
        .any(|pair| pair[0].0.end > pair[1].0.start)
    {
        return Err(Error::InvalidReview);
    }
    let eligible = |category: Category, index: Option<usize>| {
        direct_category(category)
            && !category.requires_masking()
            && index.is_none_or(|i| !excluded.contains(&i) && !separated.contains(&i))
    };
    for label in &edits.reclassified {
        let span = label.span();
        let index = sources
            .binary_search_by_key(&span, |(span, _, _)| *span)
            .map_err(|_| Error::InvalidReview)?;
        let (_, original, automatic_index) = sources[index];
        if !eligible(original, automatic_index)
            || !direct_category(label.category)
            || label.category == original
            || report.overlaps_pending_review(span)
            || !result.consumed.insert(span)
        {
            return Err(Error::InvalidReview);
        }
        result.replacements.push(label.clone());
    }
    for merge in &edits.merged {
        const MAX_FRAGMENTS: usize = 64;
        let span = ByteSpan {
            start: merge.start,
            end: merge.end,
        };
        if !(2..=MAX_FRAGMENTS).contains(&merge.fragments.len()) {
            return Err(Error::InvalidReview);
        }
        let mut fragments = merge.fragments.clone();
        fragments.sort_unstable();
        if fragments
            .first()
            .is_none_or(|item| item.start != span.start)
            || fragments.last().is_none_or(|item| item.end != span.end)
            || !direct_category(merge.category)
            || !matches!(text.get(span.start..span.end), Some(value) if !value.is_empty() && value.len() <= 4096 && value.trim() == value)
            || report.overlaps_pending_review(span)
        {
            return Err(Error::InvalidReview);
        }
        let start = sources.partition_point(|(item, _, _)| item.end <= span.start);
        let end = sources.partition_point(|(item, _, _)| item.start < span.end);
        if end - start != fragments.len()
            || sources[start..end].iter().zip(&fragments).any(
                |((item, category, index), fragment)| {
                    item != fragment
                        || !eligible(*category, *index)
                        || !result.consumed.insert(*item)
                },
            )
            || fragments.windows(2).any(|pair| {
                text.get(pair[0].end..pair[1].start).is_none_or(|gap| {
                    gap.len() > 32
                        || !gap.chars().all(|c| {
                            (c.is_whitespace()
                                && !c.is_control()
                                && !matches!(c, '\u{2028}' | '\u{2029}'))
                                || matches!(c, '-' | '‐' | '‑' | '–' | '\'' | '’')
                        })
                })
            })
        {
            return Err(Error::InvalidReview);
        }
        result.replacements.push(ManualSpan {
            start: span.start,
            end: span.end,
            category: merge.category,
            separate: false,
        });
    }
    Ok(result)
}

fn iteration_has_structural_edits(edits: &ReviewEdits) -> bool {
    !edits.excluded.is_empty()
        || !edits.separated.is_empty()
        || !edits.reclassified.is_empty()
        || !edits.merged.is_empty()
        || !edits.added.is_empty()
}

fn iteration_unavailable(edits: &ReviewEdits) -> BTreeSet<ByteSpan> {
    edits.unassigned.iter().copied().collect()
}

fn apply_edits(
    draft: &TxtDraft,
    plan: &ReviewPlan,
    mut edits: ReviewEdits,
) -> Result<(DetectionReport, usize), Error> {
    if draft.is_names() {
        return Err(Error::InvalidReview);
    }
    let c11_links = edits.iteration_proofs.clone();
    if !edits.iteration_proofs.is_empty() {
        if iteration_has_structural_edits(&edits) {
            return Err(Error::InvalidReview);
        }
        anonym_core::txt::nemo_exact_group_research::validate_draft_identity_links(
            draft.text(),
            draft.report(),
            plan,
            &edits.decisions,
            &edits.mapping,
            &edits.iteration_proofs,
            &iteration_unavailable(&edits),
        )?;
        edits.mapping.append(&mut edits.iteration_proofs);
    }
    let count = draft.report().entities.len();
    let excluded: BTreeSet<_> = edits.excluded.iter().copied().collect();
    let separated: BTreeSet<_> = edits.separated.iter().copied().collect();
    if excluded.len() != edits.excluded.len()
        || excluded.last().is_some_and(|&index| index >= count)
        || separated.len() != edits.separated.len()
        || separated.last().is_some_and(|&index| index >= count)
        || !separated.is_disjoint(&excluded)
        || edits.added.len() > MAX_INPUT
    {
        return Err(Error::InvalidReview);
    }
    let direct = resolve_direct_edits(draft, &edits, &excluded, &separated)?;
    let mut report = draft.report().clone();
    for index in separated {
        let entity = &draft.report().entities[index];
        report.separate_occurrence(entity.span(), entity.category())?;
    }
    let mut index = 0;
    report.entities.retain(|item| {
        let keep = !excluded.contains(&index) && !direct.consumed.contains(&item.span());
        index += 1;
        keep
    });
    for added in edits
        .added
        .iter()
        .filter(|item| !direct.consumed.contains(&item.span()))
        .chain(&direct.replacements)
    {
        let span = added.span();
        if report.overlaps_pending_review(span) {
            return Err(Error::InvalidReview);
        }
        report
            .entities
            .push(Detection::manual(span, added.category));
        if added.separate {
            report.separate_occurrence(span, added.category)?;
        }
    }
    report.entities.sort_by_key(Detection::span);
    let automatic_masks = draft.resolve_safe_export_review(&mut report, plan, &edits.decisions)?;
    let mut end = 0;
    for entity in &report.entities {
        let span = entity.span();
        if span.start < end
            || span.start >= span.end
            || draft
                .text()
                .get(span.start..span.end)
                .is_none_or(|text| text.trim() != text)
        {
            return Err(Error::InvalidReview);
        }
        end = span.end;
    }
    if report.entities.is_empty() {
        return Err(Error::NoSubstitutions);
    }
    validate_unassigned(&report, &edits)?;
    canonical_labels::validate_canonical_labels(plan, &report, &edits)?;
    report.apply_mapping(plan, &edits.mapping)?;
    report.apply_c11_declared_name_forms(draft.text(), draft.report(), &c11_links)?;
    Ok((report, automatic_masks))
}

// Deleting an alias is not consent to leave its source visible. The
// underlying detections stay intact (including their implicit safe preview);
// only exact eligible span references can be marked as not ready to export.
fn validate_unassigned(report: &DetectionReport, edits: &ReviewEdits) -> Result<(), Error> {
    if edits.unassigned.is_empty() {
        return Ok(());
    }
    let count = edits.unassigned.len();
    if count > 4096 {
        return Err(Error::InvalidReview);
    }
    let spans: BTreeSet<_> = edits.unassigned.iter().copied().collect();
    if count != spans.len()
        || edits.mapping.iter().any(|edit| {
            spans.contains(&edit.span)
                || match edit.target {
                    MappingTarget::New { anchor } | MappingTarget::Replacement { anchor, .. } => {
                        spans.contains(&anchor)
                    }
                    MappingTarget::Existing { .. } => false,
                }
        })
    {
        return Err(Error::InvalidReview);
    }
    for span in spans {
        let entity = report
            .entities
            .binary_search_by_key(&span, Detection::span)
            .ok()
            .and_then(|index| report.entities.get(index))
            .ok_or(Error::InvalidReview)?;
        if !matches!(
            entity.category(),
            Category::Person | Category::Organization | Category::Location
        ) {
            return Err(Error::InvalidReview);
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests;
