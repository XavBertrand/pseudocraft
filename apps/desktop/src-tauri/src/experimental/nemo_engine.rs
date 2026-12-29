//! Runtime selection at the existing, revision-bound import boundary.
use super::{
    Error, ModelStatus, State, binary_assets, import_document::Job, model_preferences, runtime_path,
};
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProductFailure, NemoProfile,
};
use anonym_core::nemo_runtime::{
    self, NemoFailureContext, NemoLlmProfile, NemoModelPaths, NemoProgress, NemoRuntimeError,
    NemoStage,
};
use anonym_service::{ExportError, TxtDraft};
use serde::Serialize;
use std::{cell::Cell, sync::atomic::AtomicBool};

/// Which inspection entry point the selected detector needs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InspectRoute {
    Standard,
    Names,
}

pub(super) fn inspect(
    state: &State,
    window: &tauri::Window,
    job: Option<&Job<'_>>,
    revision: &str,
    inspect: impl FnOnce(&mut dyn InferenceEngine, InspectRoute) -> Result<TxtDraft, ExportError>,
) -> Result<TxtDraft, Error> {
    let selected_generation = state.model_generation();
    let preferences = state.model_preferences();
    if preferences.detection_engine == model_preferences::DetectionEngine::Nemo {
        let job = job.ok_or(Error::NemoAnalysisIncomplete)?;
        job.check()?;
        let (generation, graph_dir, qwen) = state.nemo_models().map_err(|error| {
            if matches!(error, Error::ModelMissing) {
                Error::NemoModelMissing
            } else {
                error
            }
        })?;
        if generation != selected_generation {
            return Err(Error::NemoAnalysisIncomplete);
        }
        let profile = match preferences.nemo_profile {
            model_preferences::NemoProfile::Reference => NemoProfile::Reference,
            model_preferences::NemoProfile::LegalFr => NemoProfile::LegalFr,
            #[cfg(feature = "s2-portable")]
            model_preferences::NemoProfile::ExperimentalS2 => NemoProfile::ExperimentalS2,
        };
        let llm = preferences
            .nemo_llm_enabled
            .then(|| match preferences.nemo_llm {
                model_preferences::NemoLlm::Qwen2515b => NemoLlmProfile {
                    prompt_profile: preferences.nemo_prompt_profile,
                    ..NemoLlmProfile::default()
                },
                model_preferences::NemoLlm::Qwen34bInstruct2507 => NemoLlmProfile::qwen3_compact(),
            });
        let models = NemoModelPaths {
            tokenizer: graph_dir.join("tokenizer.json"),
            graph_dir,
            ort_library: runtime_path(&binary_assets()?),
            qwen,
        };
        #[cfg(feature = "s2-portable")]
        let c11_review_evidence = Cell::new(None);
        let last_progress = Cell::new(None);
        let diagnostic = Cell::new(None);
        let engine = Engine {
            #[cfg(not(test))]
            state,
            models,
            profile,
            llm,
            detection_device: state.nemo_detection_device(),
            cancel: job.cancellation(),
            progress: |p| {
                last_progress.set(Some(p));
                job.nemo_progress(window, p);
            },
            last_progress: &last_progress,
            diagnostic: &diagnostic,
        };
        let route = if preferences.uses_names() {
            InspectRoute::Names
        } else {
            InspectRoute::Standard
        };
        #[cfg(feature = "s2-portable")]
        let draft = if preferences.uses_c11() {
            let mut engine = C11Engine {
                engine,
                review_evidence: &c11_review_evidence,
                functional_nominal: Default::default(),
            };
            inspect(&mut engine, route)
        } else {
            let mut engine = engine;
            inspect(&mut engine, route)
        };
        #[cfg(not(feature = "s2-portable"))]
        let draft = {
            let mut engine = engine;
            inspect(&mut engine, route)
        };
        let draft = draft.map_err(|error| {
            if matches!(
                error,
                ExportError::Txt(anonym_core::txt::TxtError::Inference(
                    InferenceError::MissingAsset
                ))
            ) {
                Error::NemoModelMissing
            } else if matches!(
                error,
                ExportError::Txt(anonym_core::txt::TxtError::Inference(
                    InferenceError::IncompleteAnalysis
                ))
            ) && state.model_generation() == generation
                && job.permits_diagnostic(revision)
                && let Some(details) = diagnostic.get()
            {
                Error::NemoFailure(details)
            } else {
                error.into()
            }
        })?;
        job.check()?;
        if state.model_generation() != generation {
            return Err(Error::NemoAnalysisIncomplete);
        }
        #[cfg(feature = "s2-portable")]
        let draft = {
            let mut draft = draft;
            if let Some(evidence) = c11_review_evidence.into_inner() {
                draft.set_c11_review_evidence(evidence);
            }
            draft
        };
        Ok(draft)
    } else {
        match state.status() {
            ModelStatus::Idle => state.prepare_model()?,
            ModelStatus::Failed { error } => return Err(error),
            ModelStatus::Loading | ModelStatus::Downloading { .. } => {
                return Err(Error::ModelLoading);
            }
            ModelStatus::Ready => {}
        }
        if let Some(job) = job {
            job.check()?;
        }
        let model = state.model.get().ok_or(Error::ModelLoading)?;
        let mut model = model.lock().map_err(|_| Error::InferenceFailed)?;
        let draft = inspect(&mut *model, InspectRoute::Standard)?;
        if state.model_preferences().detection_engine != model_preferences::DetectionEngine::M8 {
            return Err(Error::NemoAnalysisIncomplete);
        }
        Ok(draft)
    }
}

struct Engine<'a, F> {
    #[cfg(not(test))]
    state: &'a State,
    models: NemoModelPaths,
    profile: NemoProfile,
    llm: Option<NemoLlmProfile>,
    detection_device: anonym_core::inference::device::DevicePreference,
    cancel: &'a AtomicBool,
    progress: F,
    last_progress: &'a Cell<Option<NemoProgress>>,
    diagnostic: &'a Cell<Option<Diagnostic>>,
}

impl<F: FnMut(NemoProgress)> InferenceEngine for Engine<'_, F> {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        // The native NeMo output cannot become a GLiNER-v1 prediction or use
        // M8 thresholds, recovery, or name-learning.
        Err(InferenceError::InvalidInput)
    }

    fn final_nemo_entities(&mut self, source: &str) -> Result<Option<NemoOutput>, InferenceError> {
        let last_progress = self.last_progress;
        let diagnostic = self.diagnostic;
        let failure = |reason| {
            diagnostic.set(Some(Diagnostic::runtime(reason, last_progress.get())));
        };
        #[cfg(feature = "s2-portable")]
        if self.profile == NemoProfile::ExperimentalS2 {
            return finish_native_analysis(
                self.profile,
                nemo_runtime::analyze_s2_cpu(
                    source,
                    &self.models,
                    self.cancel,
                    &mut self.progress,
                    failure,
                ),
            );
        }
        let result = if let Some(llm) = &self.llm {
            #[cfg(not(test))]
            let configured = nemo_runtime::analyze_on_device(
                source,
                &self.models,
                llm,
                self.cancel,
                &mut self.progress,
                self.state.nemo_qwen_backend(),
                failure,
                |status| self.state.note_nemo_qwen_backend(status),
            );
            #[cfg(test)]
            let configured = nemo_runtime::analyze_with_failure_report(
                source,
                &self.models,
                llm,
                self.cancel,
                &mut self.progress,
                failure,
            );
            configured
        } else {
            nemo_runtime::analyze_without_llm_with_failure_report(
                source,
                &self.models,
                self.cancel,
                &mut self.progress,
                self.detection_device,
                failure,
            )
        };
        finish_native_analysis(self.profile, result)
    }

    fn report_nemo_product_failure(
        &mut self,
        reason: NemoProductFailure,
        completed: usize,
        total: usize,
    ) {
        self.diagnostic.set(Some(Diagnostic {
            phase: Phase::Mapping,
            reason: Reason::Product(reason),
            progress: Some(Progress {
                phase: Phase::Mapping,
                completed,
                total: Some(total),
                retries: 0,
            }),
            stage: None,
            cause: None,
            origin: None,
        }));
    }
}

/// The C11 detector. It wraps `Engine`, whose fields the legal acceptance
/// probes construct by name, and replaces only the S2 detection.
#[cfg(feature = "s2-portable")]
struct C11Engine<'a, F> {
    engine: Engine<'a, F>,
    review_evidence: &'a Cell<Option<anonym_core::c11_trace::C11NominalLedger>>,
    functional_nominal: anonym_core::inference::nominal_evidence::NominalEvidence,
}

#[cfg(feature = "s2-portable")]
impl<F: FnMut(NemoProgress)> InferenceEngine for C11Engine<'_, F> {
    fn infer(&mut self, request: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        self.engine.infer(request)
    }

    fn final_nemo_entities(&mut self, source: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.functional_nominal = Default::default();
        if self.engine.profile != NemoProfile::ExperimentalS2 {
            return self.engine.final_nemo_entities(source);
        }
        let last_progress = self.engine.last_progress;
        let diagnostic = self.engine.diagnostic;
        let result = nemo_runtime::analyze_c11_s2_cpu(
            source,
            &self.engine.models,
            self.engine.cancel,
            &mut self.engine.progress,
            |reason| {
                diagnostic.set(Some(Diagnostic::runtime(reason, last_progress.get())));
            },
        )
        .map(|mut analysis| {
            self.review_evidence
                .set(analysis.take_c11_nominal_hypotheses());
            self.functional_nominal = analysis.take_c11_functional_nominal();
            analysis
        });
        finish_native_analysis(self.engine.profile, result)
    }

    fn detector(&self) -> Option<anonym_core::inference::Detector> {
        if self.engine.profile != NemoProfile::ExperimentalS2 {
            return None;
        }
        let (repository, revision) = anonym_service::base_pack::identity();
        Some(anonym_core::inference::Detector {
            model: repository?.into(),
            // Each window is read with all labels, then with eight of them.
            variant: "fp32-two-label-sets".into(),
            revision: revision?.into(),
        })
    }

    fn take_c11_functional_nominal(
        &mut self,
    ) -> anonym_core::inference::nominal_evidence::NominalEvidence {
        std::mem::take(&mut self.functional_nominal)
    }

    fn report_nemo_product_failure(
        &mut self,
        reason: NemoProductFailure,
        completed: usize,
        total: usize,
    ) {
        self.engine
            .report_nemo_product_failure(reason, completed, total);
    }
}

fn finish_native_analysis(
    profile: NemoProfile,
    result: Result<nemo_runtime::NemoAnalysis, NemoRuntimeError>,
) -> Result<Option<NemoOutput>, InferenceError> {
    let analysis = result.map_err(|error| {
        #[cfg(test)]
        eprintln!("Windows NeMo synthetic qualification: runtime_error={error:?}");
        match error {
            NemoRuntimeError::Cancelled => InferenceError::Cancelled,
            NemoRuntimeError::ModelUnavailable => InferenceError::MissingAsset,
            _ => InferenceError::IncompleteAnalysis,
        }
    })?;
    Ok(Some(NemoOutput {
        profile,
        llm_enabled: analysis.llm_enabled,
        evidence: analysis.native_evidence,
        entities: analysis
            .entities
            .into_iter()
            .map(|entity| NemoEntity {
                start: entity.start,
                end: entity.end,
                label: entity.label,
                source: entity.source,
                score: entity.score,
            })
            .collect(),
    }))
}

// IPC error payload only: no arbitrary strings, instances, selection IDs,
// document identifiers, hashes, offsets, category labels or model text.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(super) struct Diagnostic {
    phase: Phase,
    reason: Reason,
    progress: Option<Progress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage: Option<ReviewStage>,
    /// Static variant name only, see `TxtError::code`.
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<&'static str>,
    /// Which check failed, from the closed list of `anonym_core::txt::Origin`.
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<&'static str>,
}

/// The review preparation step which failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub(super) enum ReviewStage {
    NamesReview,
    StandardReview,
    ReviewView,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Preparing,
    Detection,
    PostDetection,
    Validation,
    Augmentation,
    Reconciliation,
    Mapping,
    Review,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
enum Reason {
    Runtime(NemoFailureContext),
    Product(NemoProductFailure),
    Review(ReviewFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReviewFailure {
    ReviewPreparation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
struct Progress {
    phase: Phase,
    completed: usize,
    total: Option<usize>,
    retries: usize,
}

impl Diagnostic {
    fn runtime(reason: NemoFailureContext, last: Option<NemoProgress>) -> Self {
        use NemoFailureContext::*;
        let progress = last.map(|event| Progress {
            phase: match event.stage {
                NemoStage::Preparing => Phase::Preparing,
                NemoStage::Detection => Phase::Detection,
                NemoStage::Validation => Phase::Validation,
                NemoStage::Augmentation => Phase::Augmentation,
                NemoStage::Complete => Phase::PostDetection,
            },
            completed: event.completed,
            total: event.total,
            retries: event.retries,
        });
        let phase = match reason {
            AugmentationJson
            | AugmentationObject
            | AugmentationSchema
            | AugmentationEmptyField
            | AugmentationTruncated => Phase::Augmentation,
            ValidationResponse | ValidationTruncated => Phase::Validation,
            CandidateContract => Phase::Reconciliation,
            FinalEntityContract => Phase::Mapping,
            OrtInitialization => Phase::Preparing,
            OrtExecution | DetectorContract => Phase::Detection,
            RegexMatchLimit | RegexTimedOut => Phase::PostDetection,
            _ => match progress {
                Some(Progress {
                    phase: Phase::Detection,
                    completed,
                    total: Some(total),
                    ..
                }) if completed == total => Phase::PostDetection,
                Some(event) => event.phase,
                None => Phase::Preparing,
            },
        };
        Self {
            phase,
            reason: Reason::Runtime(reason),
            progress,
            stage: None,
            cause: None,
            origin: None,
        }
    }
}

pub(super) fn review_error(is_nemo: bool, error: Error) -> Error {
    if is_nemo && matches!(error, Error::ProcessingFailed | Error::Integrity) {
        Error::NemoFailure(Diagnostic {
            phase: Phase::Review,
            reason: Reason::Review(ReviewFailure::ReviewPreparation),
            progress: None,
            stage: None,
            cause: None,
            origin: None,
        })
    } else {
        error
    }
}

/// Label a review preparation failure with its first failing step. Errors which
/// `review_error` leaves unchanged stay unchanged.
pub(super) fn review_step_error(
    is_nemo: bool,
    stage: ReviewStage,
    cause: &'static str,
    origin: Option<&'static str>,
    error: Error,
) -> Error {
    // A check shared with the copy keeps its review form here.
    let error = match error {
        Error::CheckFailed(_) => Error::Integrity,
        other => other,
    };
    match review_error(is_nemo, error) {
        Error::NemoFailure(mut diagnostic)
            if diagnostic.stage.is_none() && matches!(diagnostic.reason, Reason::Review(_)) =>
        {
            diagnostic.stage = Some(stage);
            diagnostic.cause = Some(cause);
            diagnostic.origin = origin;
            Error::NemoFailure(diagnostic)
        }
        other => other,
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    #[test]
    fn completed_detector_does_not_make_post_detection_failure_a_detector_failure() {
        let last = Some(NemoProgress {
            stage: NemoStage::Detection,
            completed: 12,
            total: Some(12),
            backend: None,
            retries: 0,
            retry_reason: None,
        });
        let result = Diagnostic::runtime(NemoFailureContext::RegexTimedOut, last);
        assert_eq!(result.phase, Phase::PostDetection);
        assert_eq!(
            serde_json::to_value(Error::NemoFailure(result)).unwrap(),
            serde_json::json!({"nemo_failure":{
                "phase":"post_detection","reason":"regex_timed_out",
                "progress":{"phase":"detection","completed":12,"total":12,"retries":0}
            }})
        );
        assert_eq!(
            Diagnostic::runtime(NemoFailureContext::CandidateContract, last).phase,
            Phase::Reconciliation
        );
        assert_eq!(
            review_error(true, Error::StaleRevision),
            Error::StaleRevision
        );
        assert_eq!(review_error(false, Error::Integrity), Error::Integrity);
        let staged = review_step_error(
            true,
            ReviewStage::NamesReview,
            "stale_report",
            None,
            Error::Integrity,
        );
        // A later step never relabels the first failure.
        let relabeled = review_step_error(true, ReviewStage::ReviewView, "integrity", None, staged);
        assert_eq!(
            serde_json::to_value(relabeled).unwrap(),
            serde_json::json!({"nemo_failure":{
                "phase":"review","reason":"review_preparation","progress":null,
                "stage":"names_review","cause":"stale_report"
            }})
        );
    }

    #[test]
    fn a_refused_copy_keeps_the_code_of_its_check() {
        use anonym_core::txt::{Origin, TxtError};
        for &origin in Origin::ALL {
            let copy = origin.code().starts_with("preview.");
            assert_eq!(
                serde_json::to_value(Error::from(TxtError::IntegrityAt(origin))).unwrap(),
                if copy {
                    serde_json::json!({"check_failed": origin.code()})
                } else {
                    serde_json::json!("integrity")
                }
            );
        }
    }

    #[test]
    fn a_failed_check_says_where_with_fixed_codes_only() {
        use anonym_core::txt::{Origin, TxtError};
        for &origin in Origin::ALL {
            let error = TxtError::IntegrityAt(origin);
            let shown = review_step_error(
                true,
                ReviewStage::NamesReview,
                error.code(),
                error.origin(),
                error.into(),
            );
            // The whole of what reaches the screen: nothing of a document.
            assert_eq!(
                serde_json::to_value(shown).unwrap(),
                serde_json::json!({"nemo_failure":{
                    "phase":"review","reason":"review_preparation","progress":null,
                    "stage":"names_review","cause":"integrity","origin":origin.code()
                }})
            );
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use anonym_core::txt::{Category, ReviewDecision};
    use anonym_service::Store;
    use std::{fs, path::PathBuf};

    #[cfg(feature = "nemo-qualification")]
    include!("nemo_negative_test.rs");

    #[cfg(feature = "nemo-qualification")]
    include!("nemo_compact_test.rs");

    include!("nemo_positive_test.rs");
    #[cfg(feature = "s2-portable")]
    include!("nemo_s2_test.rs");
}
