//! Opt-in, bounded metadata tracing for synthetic recognition qualifications.
//! No logging, filesystem access, source strings, or reusable identity digests.
use super::{ByteSpan, Category, Detection, DetectionSource};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeMap};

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

#[derive(Default, Debug, Serialize)]
pub struct Trace {
    pub events: Vec<Event>,
    pub counts: BTreeMap<Stage, StageCounts>,
}

const MAX_EVENTS_PER_STAGE: usize = 6_000;
const MAX_MODEL_SCORES: usize = 12_000;
const FOCUS_LIMIT: usize = 128;

#[derive(Default)]
struct Capture {
    trace: Trace,
    focus: Vec<ByteSpan>,
    groups: BTreeMap<(Category, [u8; 32]), usize>,
    model_base: usize,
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
    struct Restore(Option<Capture>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.with(|cell| cell.replace(self.0.take()));
        }
    }
    let current = Capture {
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
                event.identity_form = Some(match identity.form {
                    super::detection::Form::Full => "full",
                    super::detection::Form::Surname => "surname",
                    super::detection::Form::Initial => "initial",
                    super::detection::Form::Acronym => "acronym",
                    super::detection::Form::Given => "given",
                    super::detection::Form::Reversed => "reversed",
                    super::detection::Form::GivenSurnameInitial => "given_surname_initial",
                    super::detection::Form::PersonInitialism => "person_initialism",
                    super::detection::Form::OrganizationShort => "organization_short",
                    super::detection::Form::OrganizationLegal => "organization_legal",
                    super::detection::Form::PartialSurnameInitial => "partial_surname_initial",
                });
            }
            current.store(event);
        }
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
