//! Runtime selection at the existing, revision-bound import boundary.
use super::{
    Error, ModelStatus, State, binary_assets, import_document::Job, model_preferences, runtime_path,
};
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProfile,
};
use anonym_core::nemo_runtime::{
    self, NemoLlmProfile, NemoModelPaths, NemoProgress, NemoRuntimeError,
};
use anonym_service::{ExportError, TxtDraft};
use std::sync::atomic::AtomicBool;

pub(super) fn inspect(
    state: &State,
    window: &tauri::Window,
    job: Option<&Job<'_>>,
    inspect: impl FnOnce(&mut dyn InferenceEngine) -> Result<TxtDraft, ExportError>,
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
        let draft = inspect(&mut Engine {
            #[cfg(not(test))]
            state,
            models,
            profile,
            llm,
            detection_device: state.nemo_detection_device(),
            cancel: job.cancellation(),
            progress: |p| job.nemo_progress(window, p),
        })
        .map_err(|error| {
            if matches!(
                error,
                ExportError::Txt(anonym_core::txt::TxtError::Inference(
                    InferenceError::MissingAsset
                ))
            ) {
                Error::NemoModelMissing
            } else {
                error.into()
            }
        })?;
        job.check()?;
        if state.model_generation() != generation {
            return Err(Error::NemoAnalysisIncomplete);
        }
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
        let draft = inspect(&mut *model)?;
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
}

impl<F: FnMut(NemoProgress)> InferenceEngine for Engine<'_, F> {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        // The native NeMo output cannot become a GLiNER-v1 prediction or use
        // M8 thresholds, recovery, or name-learning.
        Err(InferenceError::InvalidInput)
    }

    fn final_nemo_entities(&mut self, source: &str) -> Result<Option<NemoOutput>, InferenceError> {
        let result = if let Some(llm) = &self.llm {
            #[cfg(not(test))]
            let configured = nemo_runtime::analyze_on_device(
                source,
                &self.models,
                llm,
                self.cancel,
                &mut self.progress,
                self.state.nemo_qwen_backend(),
                |status| self.state.note_nemo_qwen_backend(status),
            );
            #[cfg(test)]
            let configured = nemo_runtime::analyze_with_failure_report(
                source,
                &self.models,
                llm,
                self.cancel,
                &mut self.progress,
                |context| {
                    eprintln!("Windows NeMo synthetic qualification: failure_context={context:?}")
                },
            );
            configured
        } else {
            nemo_runtime::analyze_without_llm(
                source,
                &self.models,
                self.cancel,
                &mut self.progress,
                self.detection_device,
            )
        };
        finish_native_analysis(self.profile, result)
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
}
