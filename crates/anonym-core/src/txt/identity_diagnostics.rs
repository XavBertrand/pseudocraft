//! Opt-in, bounded metadata tracing for synthetic recognition qualifications.
//! No logging, filesystem access, source strings, or reusable identity digests.
use super::{ByteSpan, Category, Detection, DetectionSource};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeMap};

mod shadow;
pub use shadow::{ShadowDecision, ShadowDisposition, ShadowPlan};

/// Developer-only access to the existing name parser. The slices borrow the
/// input and must remain local to the diagnostic (given, middle, surname).
pub fn diagnostic_person_parts(value: &str) -> Option<(&str, &str, &str)> {
    let name = super::identity::person_name(value)?;
    Some((name.given, name.middle, name.surname))
}

/// Accent-insensitive lexical key; not an identity claim or serializable report.
pub fn diagnostic_person_spelling(value: &str) -> String {
    super::identity::remove_accents(&super::identity::person_spelling(value))
}

/// Pre-review adapter for the developer-only lexical experiment. An edit
/// which is not already covered can only become a mandatory ownerless review;
/// this API cannot populate entities, approve decisions, or rewrite bytes.
#[derive(Default, Debug, Serialize)]
pub struct LexicalReviewAdmission {
    pub proposed: usize,
    pub duplicate: usize,
    pub added_mandatory: usize,
    pub already_person: usize,
    pub pending_person: usize,
    pub conflicting_person: usize,
    pub conflicting_nonperson: usize,
    pub conflicting_nonperson_pending: usize,
    pub protected: usize,
    pub invalid: usize,
    pub conflicting_proposals: usize,
}

pub fn diagnostic_stage_lexical_reviews(
    input: &[u8],
    report: &mut super::DetectionReport,
    spans: &[ByteSpan],
) -> Result<LexicalReviewAdmission, super::TxtError> {
    use super::{
        Confidence, TxtError, decode, protected::ProtectedRanges, surface::restoration_boundary,
    };
    if report.review_prepared
        || !report.review_choices.is_empty()
        || !report.export_guard.is_empty()
        || report.source_digest != <[u8; 32]>::from(Sha256::digest(input))
    {
        return Err(TxtError::StaleReport);
    }
    let (body, _) = decode(input)?;
    let protections = ProtectedRanges::find(body);
    let touches = |a: ByteSpan, b: ByteSpan| a.start < b.end && b.start < a.end;
    let contains = |a: ByteSpan, b: ByteSpan| a.start <= b.start && a.end >= b.end;
    let mut list = spans.to_vec();
    list.sort_unstable();
    list.dedup();
    let mut stats = LexicalReviewAdmission {
        proposed: spans.len(),
        duplicate: spans.len() - list.len(),
        ..LexicalReviewAdmission::default()
    };
    let mut additions: Vec<Detection> = vec![];
    for span in list {
        if span.slice(body).is_err()
            || !restoration_boundary(body, span.start, span.end)
            || span
                .slice(body)
                .is_ok_and(|s| s.trim() != s || !s.chars().any(char::is_alphabetic))
        {
            stats.invalid += 1;
            continue;
        }
        let existing = report.entities.iter().filter(|d| touches(d.span, span));
        let pending = report
            .identifier_reviews
            .iter()
            .filter(|d| touches(d.span, span));
        if pending.clone().any(|d| d.category != Category::Person) {
            stats.conflicting_nonperson_pending += 1;
        } else if existing.clone().any(|d| d.category != Category::Person) {
            stats.conflicting_nonperson += 1;
        } else if protections.overlaps(span) {
            stats.protected += 1;
        } else if existing.clone().any(|d| contains(d.span, span)) {
            stats.already_person += 1;
        } else if pending.clone().any(|d| contains(d.span, span)) {
            stats.pending_person += 1;
        } else if existing.count() + pending.count() != 0 {
            stats.conflicting_person += 1;
        } else if additions.last().is_some_and(|d| touches(d.span, span)) {
            stats.conflicting_proposals += 1;
        } else {
            additions.push(Detection {
                span,
                category: Category::Person,
                confidence: Confidence(0.0),
                source: DetectionSource::Manual,
                identity: None,
            });
        }
    }
    stats.added_mandatory = additions.len();
    report.identifier_reviews.extend(additions);
    report.identifier_reviews.sort_by_key(Detection::span);
    Ok(stats)
}

/// Byte offsets are UTF-8 in the decoded document, after any BOM.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Chunk,
    ModelWindow,
    ModelScore,
    ModelAdmission,
    Rules,
    RuleFiltering,
    IdentifierReview,
    SeedInput,
    SeedResolve,
    SeedContainment,
    SeedOutput,
    IdentityClaim,
    Propagation,
    Consolidation,
    Recovery,
    FinalEntity,
    FinalReview,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Proposed,
    Accepted,
    ReviewRequired,
    Refined,
    DuplicateWindow,
    WindowOpened,
    WindowScored,
    WindowSplitForTokenBudget,
    WindowFailed,
    AboveThreshold,
    BelowOrEqualThreshold,
    InvalidByteSpan,
    InvalidModelLabel,
    ProtectedRange,
    ReservedRange,
    PendingReviewOverlap,
    SeparatePhoneField,
    NotAlphanumeric,
    CoordinatedNames,
    NotAName,
    ModelValidationReject,
    Boundary,
    MissingCorroboration,
    CrossingSpan,
    OverlappingWinner,
    NoSingleContainedModelFragment,
    ReplacedContainedModelFragment,
    ScopedGivenName,
    HistoricalConflict,
    OwnerLinked,
    Standalone,
    AliasBoundary,
    OverlappingSeed,
    SharedGivenName,
    UnqualifiedReviewedAlias,
    RepeatContext,
    NoCompatibleEvidence,
    RepeatedExact,
    RepeatedUncertain,
    NoStrongOwner,
    MultipleOwners,
    ContradictoryPersonTitle,
    ConflictingCategory,
    IncompleteLegalForm,
    ExactDuplicateOfSeed,
    CoveredModelFragment,
    CoveredReview,
    RecoveryFormatting,
    RecoveryWindowTooLarge,
    RecoveryModelUnavailable,
    RecoveryModelConfirmed,
    RecoveryModelUnconfirmed,
}

#[derive(Debug, Serialize)]
pub struct Event {
    pub stage: Stage,
    pub reason: Reason,
    pub span: ByteSpan,
    pub category: Option<Category>,
    pub source: Option<DetectionSource>,
    pub confidence: Option<f32>,
    pub threshold: Option<f32>,
    pub related_span: Option<ByteSpan>,
    pub word_count: Option<usize>,
    pub subtokens: Option<usize>,
    pub candidate_count: Option<usize>,
    pub reread: bool,
    /// Within-capture ordinal; never a name, pseudonym, or stable hash.
    pub identity_group: Option<usize>,
    pub identity_form: Option<&'static str>,
    pub owner_count: Option<usize>,
}

impl Event {
    pub(super) fn span(stage: Stage, reason: Reason, span: ByteSpan) -> Self {
        Self {
            stage,
            reason,
            span,
            category: None,
            source: None,
            confidence: None,
            threshold: None,
            related_span: None,
            word_count: None,
            subtokens: None,
            candidate_count: None,
            reread: false,
            identity_group: None,
            identity_form: None,
            owner_count: None,
        }
    }

    pub(super) fn detection(item: &Detection, stage: Stage, reason: Reason) -> Self {
        Self {
            category: Some(item.category),
            source: Some(item.source),
            confidence: Some(item.confidence.get()),
            ..Self::span(stage, reason, item.span)
        }
    }
}

#[derive(Default, Debug, Serialize)]
pub struct StageCounts {
    pub observed: usize,
    pub retained: usize,
    /// Scores excluded by optional focus ranges, not by the storage ceiling.
    pub outside_focus: usize,
    pub dropped: usize,
}

/// Independent from the old propagation events and raw-model focus.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum LocalFilter {
    RepeatContextRejected,
    ApplicabilityRejected,
    CivilTitleRejected,
    Passed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TechnicalFit {
    NoStagedBase,
    ExplicitSeparation,
    AssignmentConflict,
    SeparationAndConflict,
    Compatible,
}

// An observed legacy proposal is not an authorization granted by this trace.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub(super) enum EvidenceState {
    Local {
        filter: LocalFilter,
        current: bool,
        historical: bool,
        reviewed: bool,
        strong_anchor: bool,
        civil_title_matches: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "crate::txt::identity_diagnostics::not_set"
        )]
        occurrence_context: bool,
    },
    LegacyProposed,
    LegacyRevoked,
    PlanRetained {
        group: usize,
        anchor: bool,
    },
    SpellingClaim,
    Review {
        technical_fit: TechnicalFit,
    },
}

fn not_set(flag: &bool) -> bool {
    !flag
}

#[derive(Debug, Serialize)]
struct EvidenceEvent {
    span: ByteSpan,
    category: Category,
    owner: usize,
    form: &'static str,
    #[serde(flatten)]
    state: EvidenceState,
}

#[derive(Default, Debug, Serialize)]
pub struct EvidenceTrace {
    events: Vec<EvidenceEvent>,
    truncated: bool,
}

#[derive(Serialize)]
pub struct ReviewReproposal {
    span: ByteSpan,
    category: Category,
    owner: usize,
    technically_compatible: bool,
}

#[derive(Serialize)]
pub struct EvidenceSummary {
    schema_version: u32,
    retained_events: usize,
    truncated: bool,
    /// Unique (span, category, owner) with a pattern claim and a visible plan option.
    spelling_candidates_offered: Option<usize>,
    /// All observed forms failed the local filter and no legacy link was proposed.
    locally_rejected_then_offered: Option<usize>,
    locally_rejected_then_offered_as_compatible: Option<usize>,
    spelling_offered_without_local_observation: Option<usize>,
    // Always excluded from the shareable aggregate serializer.
    #[serde(skip)]
    private_reproposals: Option<Vec<ReviewReproposal>>,
}

impl EvidenceSummary {
    pub fn private_reproposals(&self) -> Option<&[ReviewReproposal]> {
        self.private_reproposals.as_deref()
    }
}

impl EvidenceTrace {
    pub fn summary(&self) -> EvidenceSummary {
        let mut out = EvidenceSummary {
            schema_version: 1,
            retained_events: self.events.len(),
            truncated: self.truncated,
            spelling_candidates_offered: None,
            locally_rejected_then_offered: None,
            locally_rejected_then_offered_as_compatible: None,
            spelling_offered_without_local_observation: None,
            private_reproposals: None,
        };
        // Do not infer the exclusion of every form from a truncated capture.
        if self.truncated {
            return out;
        }
        #[derive(Default)]
        struct Flags {
            local: bool,
            passed: bool,
            proposed: bool,
            spelling: bool,
            offered: bool,
            compatible: bool,
        }
        let mut seen: BTreeMap<_, Flags> = BTreeMap::new();
        for row in &self.events {
            let item = seen.entry((row.span, row.category, row.owner)).or_default();
            match row.state {
                EvidenceState::Local { filter, .. } => {
                    item.local = true;
                    item.passed |= filter == LocalFilter::Passed;
                }
                EvidenceState::LegacyProposed => item.proposed = true,
                EvidenceState::LegacyRevoked | EvidenceState::PlanRetained { .. } => {}
                EvidenceState::SpellingClaim => item.spelling = true,
                EvidenceState::Review { technical_fit } => {
                    item.offered |= technical_fit != TechnicalFit::NoStagedBase;
                    item.compatible |= technical_fit == TechnicalFit::Compatible;
                }
            }
        }
        let (mut offered, mut compatible, mut unobserved) = (0, 0, 0);
        let mut reproposals = Vec::new();
        for ((span, category, owner), item) in seen {
            if !item.spelling || !item.offered {
                continue;
            }
            offered += 1;
            if !item.local {
                unobserved += 1;
            } else if !item.passed && !item.proposed {
                compatible += usize::from(item.compatible);
                reproposals.push(ReviewReproposal {
                    span,
                    category,
                    owner,
                    technically_compatible: item.compatible,
                });
            }
        }
        out.spelling_candidates_offered = Some(offered);
        out.locally_rejected_then_offered = Some(reproposals.len());
        out.locally_rejected_then_offered_as_compatible = Some(compatible);
        out.spelling_offered_without_local_observation = Some(unobserved);
        out.private_reproposals = Some(reproposals);
        out
    }
}

#[derive(Default, Debug, Serialize)]
pub struct Trace {
    pub events: Vec<Event>,
    pub counts: BTreeMap<Stage, StageCounts>,
    pub identity_evidence: EvidenceTrace,
}

const MAX_EVENTS_PER_STAGE: usize = 6_000;
const MAX_MODEL_SCORES: usize = 12_000;
const FOCUS_LIMIT: usize = 128;
const MAX_EVIDENCE: usize = 12_000;

#[derive(Default)]
struct Capture {
    trace: Trace,
    focus: Vec<ByteSpan>,
    groups: BTreeMap<(Category, [u8; 32]), usize>,
    evidence_owners: BTreeMap<(Category, [u8; 32]), usize>,
    model_base: usize,
    capture_shadow: bool,
    reread: bool,
}

thread_local! {
    static ACTIVE: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

/// Observe the actual call on the current thread. The closure result is
/// returned unchanged; no extra inference or rewrite pass is triggered.
pub fn capture<R>(run: impl FnOnce() -> R) -> (R, Trace) {
    capture_with_focus(&[], run)
}

/// Optional document byte spans restrict raw score detail (not counts).
/// They do not affect inference, candidate admission, or other trace stages.
pub fn capture_with_focus<R>(spans: &[ByteSpan], run: impl FnOnce() -> R) -> (R, Trace) {
    capture_inner(spans, false, run)
}

/// Like the regular diagnostic, plus the transient bridge to the actual plan.
pub fn capture_for_shadow<R>(spans: &[ByteSpan], run: impl FnOnce() -> R) -> (R, Trace) {
    capture_inner(spans, true, run)
}

fn capture_inner<R>(
    spans: &[ByteSpan],
    capture_shadow: bool,
    run: impl FnOnce() -> R,
) -> (R, Trace) {
    struct Restore(Option<Capture>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.with(|cell| cell.replace(self.0.take()));
        }
    }
    let current = Capture {
        capture_shadow,
        focus: spans.iter().copied().take(FOCUS_LIMIT).collect(),
        ..Capture::default()
    };
    let restore = Restore(ACTIVE.with(|cell| cell.replace(Some(current))));
    let result = run();
    let trace = ACTIVE.with(|cell| cell.take().expect("active trace").trace);
    drop(restore);
    (result, trace)
}

pub(super) fn emit(make: impl FnOnce() -> Event) {
    ACTIVE.with_borrow_mut(|current| {
        if let Some(current) = current {
            current.store(make());
        }
    });
}

pub(super) fn emit_identity(
    item: &Detection,
    stage: Stage,
    reason: Reason,
    owner_count: Option<usize>,
) {
    ACTIVE.with_borrow_mut(|current| {
        if let Some(current) = current {
            let mut event = Event {
                owner_count,
                ..Event::detection(item, stage, reason)
            };
            if let Some(identity) = &item.identity {
                // Both the unexposed digests and transient group map are dropped.
                let key = (
                    item.category,
                    Sha256::digest(identity.canonical.as_bytes()).into(),
                );
                let next = current.groups.len() + 1;
                event.identity_group = Some(*current.groups.entry(key).or_insert(next));
                event.identity_form = Some(form_code(identity.form));
            }
            current.store(event);
        }
    });
}

fn form_code(form: super::detection::Form) -> &'static str {
    use super::detection::Form;
    match form {
        Form::Full => "full",
        Form::Surname => "surname",
        Form::Initial => "initial",
        Form::Acronym => "acronym",
        Form::Given => "given",
        Form::Reversed => "reversed",
        Form::GivenSurnameInitial => "given_surname_initial",
        Form::PersonInitialism => "person_initialism",
        Form::OrganizationShort => "organization_short",
        Form::OrganizationLegal => "organization_legal",
        Form::PartialSurnameInitial => "partial_surname_initial",
    }
}

/// Skip the diagnostic-only full walk when no capture is installed or at its cap.
pub(super) fn evidence_room() -> bool {
    ACTIVE.with_borrow_mut(|current| {
        let Some(current) = current else {
            return false;
        };
        let trace = &mut current.trace.identity_evidence;
        if trace.events.len() >= MAX_EVIDENCE {
            trace.truncated = true;
            return false;
        }
        true
    })
}

pub(super) fn shadow_evidence_room() -> bool {
    if !ACTIVE.with_borrow(|current| current.as_ref().is_some_and(|c| c.capture_shadow)) {
        return false;
    }
    evidence_room()
}

pub(super) fn evidence(
    span: ByteSpan,
    category: Category,
    canonical: &str,
    form: super::detection::Form,
    state: EvidenceState,
) {
    if !matches!(category, Category::Person | Category::Organization) {
        return;
    }
    ACTIVE.with_borrow_mut(|current| {
        let Some(current) = current else {
            return;
        };
        let trace = &mut current.trace.identity_evidence;
        if trace.events.len() >= MAX_EVIDENCE {
            trace.truncated = true;
            return;
        }
        let key = (category, Sha256::digest(canonical.as_bytes()).into());
        let next = current.evidence_owners.len() + 1;
        let owner = *current.evidence_owners.entry(key).or_insert(next);
        trace.events.push(EvidenceEvent {
            span,
            category,
            owner,
            form: form_code(form),
            state,
        });
    });
}

impl Capture {
    fn store(&mut self, event: Event) {
        let counts = self.trace.counts.entry(event.stage).or_default();
        counts.observed += 1;
        if event.stage == Stage::ModelScore
            && !self.focus.is_empty()
            && !self
                .focus
                .iter()
                .any(|f| f.start < event.span.end && event.span.start < f.end)
        {
            counts.outside_focus += 1;
            return;
        }
        let cap = if event.stage == Stage::ModelScore {
            MAX_MODEL_SCORES
        } else {
            MAX_EVENTS_PER_STAGE
        };
        if counts.retained < cap {
            counts.retained += 1;
            self.trace.events.push(event);
        } else {
            counts.dropped += 1;
        }
    }
}

pub(super) fn model_reread<R>(base: usize, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<(usize, bool)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some((base, reread)) = self.0 {
                ACTIVE.with_borrow_mut(|current| {
                    if let Some(current) = current {
                        current.model_base = base;
                        current.reread = reread;
                    }
                });
            }
        }
    }
    let old = ACTIVE.with_borrow_mut(|current| {
        current.as_mut().map(|current| {
            let old = (current.model_base, current.reread);
            current.model_base = base;
            current.reread = true;
            old
        })
    });
    let _restore = Restore(old);
    run()
}

#[cfg(feature = "native")]
pub(crate) mod raw {
    use super::*;
    use std::ops::Range;

    #[derive(Clone, Copy)]
    pub(crate) struct ModelContext {
        base: usize,
        reread: bool,
    }

    pub(crate) fn context() -> Option<ModelContext> {
        ACTIVE.with_borrow(|current| {
            current.as_ref().map(|current| ModelContext {
                base: current.model_base,
                reread: current.reread,
            })
        })
    }

    impl ModelContext {
        fn span(self, range: Range<usize>) -> ByteSpan {
            ByteSpan {
                start: self.base + range.start,
                end: self.base + range.end,
            }
        }
    }

    pub(crate) fn window(
        stage: Stage,
        reason: Reason,
        range: Range<usize>,
        related: Option<Range<usize>>,
        threshold: f32,
        stats: Option<(usize, usize, usize)>,
    ) {
        if let Some(context) = context() {
            emit(|| Event {
                related_span: related.map(|range| context.span(range)),
                threshold: Some(threshold),
                word_count: stats.map(|x| x.0),
                subtokens: stats.map(|x| x.1),
                candidate_count: stats.map(|x| x.2),
                reread: context.reread,
                ..Event::span(stage, reason, context.span(range))
            });
        }
    }

    pub(crate) fn score(
        context: ModelContext,
        window: Range<usize>,
        range: Range<usize>,
        label: &str,
        value: f32,
        threshold: f32,
    ) {
        let category = match label {
            "person" => Category::Person,
            "organization" => Category::Organization,
            "location" => Category::Location,
            _ => return,
        };
        emit(|| Event {
            category: Some(category),
            source: Some(DetectionSource::Model),
            confidence: Some(value),
            threshold: Some(threshold),
            related_span: Some(context.span(window)),
            reread: context.reread,
            ..Event::span(
                Stage::ModelScore,
                if value > threshold {
                    Reason::AboveThreshold
                } else {
                    Reason::BelowOrEqualThreshold
                },
                context.span(range),
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
        txt,
    };
    use std::panic::catch_unwind;

    struct Mock;
    impl InferenceEngine for Mock {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            assert_eq!(input.threshold, 0.55);
            let name = "Élise Fictivon";
            let start = input.text.find(name).unwrap();
            Ok(vec![
                EntitySpan {
                    start,
                    end: start + name.len(),
                    label: "person".into(),
                    score: 0.93,
                },
                EntitySpan {
                    start,
                    end: start + "Élise".len(),
                    label: "person".into(),
                    score: 0.98,
                },
                EntitySpan {
                    start,
                    end: start + "Élise".len(),
                    label: "person".into(),
                    score: 0.55,
                },
            ])
        }
    }

    #[test]
    fn traced_detection_is_equal_and_reports_utf8_seed_path_without_text() {
        let bytes = "\u{feff}⚖ Mme Élise Fictivon. Dossier fictif.".as_bytes();
        let baseline = txt::detect(bytes, &mut Mock).unwrap();
        let (actual, trace) = capture(|| txt::detect(bytes, &mut Mock));
        let actual = actual.unwrap();
        assert!(actual.entities == baseline.entities);
        assert!(actual.identifier_reviews == baseline.identifier_reviews);
        assert!(actual.identity_claims == baseline.identity_claims);
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(baseline).unwrap()
        );
        assert!(
            trace
                .events
                .iter()
                .any(|e| e.stage == Stage::SeedInput && e.category == Some(Category::Person))
        );
        assert!(
            trace
                .events
                .iter()
                .any(|e| e.stage == Stage::FinalEntity && e.span.start == "⚖ Mme ".len())
        );
        assert!(
            trace
                .events
                .iter()
                .any(|e| matches!(e.reason, Reason::BelowOrEqualThreshold))
        );
        let json = serde_json::to_string(&trace).unwrap();
        assert!(!json.contains("Fictivon") && !json.contains("Élise"));
    }

    #[test]
    fn exact_surname_claims_reach_the_review_without_changing_decisions() {
        let text = concat!(
            "Mme Célia Fervenelle a signé. M. Oscar Fervenelle a écrit. ",
            "Mme Fervenelle présente le contrat. M. Fervenelle confirme sa réception."
        );
        let suffix = "Fervenelle";
        let spans = [
            ("Célia Fervenelle", 0),
            ("Oscar Fervenelle", 0),
            (suffix, 2),
            (suffix, 3),
        ]
        .map(|(surface, ordinal)| {
            let start = text.match_indices(surface).nth(ordinal).unwrap().0;
            txt::ExactIdentityMention {
                span: ByteSpan {
                    start,
                    end: start + surface.len(),
                },
                category: Category::Person,
            }
        });
        let session = txt::TxtSession::with_seed([7; 32]);
        let run = || {
            let mut r = session
                .diagnostic_exact_mentions(text.as_bytes(), &spans)
                .unwrap();
            let plan = session.prepare_review(text.as_bytes(), &mut r).unwrap();
            let claims = r.identity_claims.clone();
            (
                claims,
                serde_json::json!({"report": r, "retained": plan.proposed, "pending": plan.pending}),
            )
        };
        let baseline = run();
        let (actual, trace) = capture(run);
        assert!(actual.0 == baseline.0);
        assert_eq!(actual.1, baseline.1);
        let evidence = &trace.identity_evidence;
        assert!(
            evidence
                .events
                .iter()
                .any(|e| matches!(e.state, EvidenceState::SpellingClaim))
        );
        assert!(evidence.events.iter().any(|e| matches!(
            e.state,
            EvidenceState::Local {
                filter: LocalFilter::CivilTitleRejected,
                ..
            }
        )));
        assert!(evidence.summary().locally_rejected_then_offered.unwrap() > 0);
        let serialized = serde_json::to_string(evidence).unwrap();
        assert!(!serialized.contains("Fervenelle"));
        assert!(!serialized.contains("Célia"));
    }

    #[test]
    fn evidence_join_is_by_occurrence_category_and_owner_and_fails_closed_at_cap() {
        let first = ByteSpan { start: 0, end: 4 };
        let second = ByteSpan { start: 5, end: 9 };
        let rejected = EvidenceState::Local {
            filter: LocalFilter::CivilTitleRejected,
            current: true,
            historical: false,
            reviewed: false,
            strong_anchor: true,
            civil_title_matches: Some(false),
            occurrence_context: false,
        };
        let applied = EvidenceState::Local {
            filter: LocalFilter::Passed,
            current: true,
            historical: false,
            reviewed: false,
            strong_anchor: true,
            civil_title_matches: Some(true),
            occurrence_context: false,
        };
        let review = EvidenceState::Review {
            technical_fit: TechnicalFit::Compatible,
        };
        let (_, trace) = capture(|| {
            use super::super::detection::Form;
            let at =
                |span, owner, form, state| evidence(span, Category::Person, owner, form, state);
            at(first, "one", Form::Surname, rejected);
            at(first, "one", Form::Surname, EvidenceState::SpellingClaim);
            at(first, "one", Form::Surname, review);
            // Another form passes: this owner was not rejected across all forms.
            at(first, "two", Form::Surname, rejected);
            at(first, "two", Form::Given, applied);
            at(first, "two", Form::Surname, EvidenceState::SpellingClaim);
            at(first, "two", Form::Surname, review);
            // Never project evidence for this spelling from the first span.
            at(second, "one", Form::Surname, EvidenceState::SpellingClaim);
            at(second, "one", Form::Surname, review);
            // Losing the base means it was never offered to the reviewer.
            at(second, "three", Form::Surname, rejected);
            at(second, "three", Form::Surname, EvidenceState::SpellingClaim);
            at(
                second,
                "three",
                Form::Surname,
                EvidenceState::Review {
                    technical_fit: TechnicalFit::NoStagedBase,
                },
            );
        });
        let s = trace.identity_evidence.summary();
        assert_eq!(s.spelling_candidates_offered, Some(3));
        assert_eq!(s.locally_rejected_then_offered, Some(1));
        assert_eq!(s.locally_rejected_then_offered_as_compatible, Some(1));
        assert_eq!(s.spelling_offered_without_local_observation, Some(1));
        assert_eq!(s.private_reproposals().unwrap().len(), 1);
        assert!(
            serde_json::to_value(&s)
                .unwrap()
                .get("private_reproposals")
                .is_none()
        );

        let (_, trace) = capture(|| {
            for _ in 0..=MAX_EVIDENCE {
                evidence(
                    first,
                    Category::Person,
                    "one",
                    super::super::detection::Form::Surname,
                    rejected,
                );
            }
        });
        let summary = trace.identity_evidence.summary();
        assert_eq!(summary.retained_events, MAX_EVIDENCE);
        assert!(summary.truncated);
        assert_eq!(summary.locally_rejected_then_offered, None);
        assert!(summary.private_reproposals().is_none());
    }

    #[test]
    fn trace_keeps_independent_stage_bounds_and_restores_nested_scope() {
        let (_, t) = capture(|| {
            for _ in 0..MAX_EVENTS_PER_STAGE + 7 {
                emit(|| {
                    Event::span(
                        Stage::Rules,
                        Reason::Proposed,
                        ByteSpan { start: 0, end: 1 },
                    )
                });
            }
            let (_, inner) = capture(|| {
                emit(|| {
                    Event::span(
                        Stage::Chunk,
                        Reason::WindowOpened,
                        ByteSpan { start: 0, end: 2 },
                    )
                })
            });
            assert_eq!(inner.events.len(), 1);
            let _ = catch_unwind(|| capture(|| panic!("exercising restoration")));
            emit(|| {
                Event::span(
                    Stage::SeedOutput,
                    Reason::Accepted,
                    ByteSpan { start: 0, end: 3 },
                )
            });
        });
        assert_eq!(t.counts[&Stage::Rules].retained, MAX_EVENTS_PER_STAGE);
        assert_eq!(t.counts[&Stage::Rules].dropped, 7);
        assert_eq!(t.counts[&Stage::SeedOutput].retained, 1);
        assert!(!t.counts.contains_key(&Stage::Chunk));
    }
}
