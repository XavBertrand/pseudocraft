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
        let llm = match preferences.nemo_llm {
            model_preferences::NemoLlm::Qwen2515b => NemoLlmProfile::default(),
        };
        let models = NemoModelPaths {
            tokenizer: graph_dir.join("tokenizer.json"),
            graph_dir,
            ort_library: runtime_path(&binary_assets()?),
            qwen,
        };
        let draft = inspect(&mut Engine {
            models,
            profile,
            llm,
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
    models: NemoModelPaths,
    profile: NemoProfile,
    llm: NemoLlmProfile,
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
        #[cfg(not(test))]
        let result = nemo_runtime::analyze(
            source,
            &self.models,
            &self.llm,
            self.cancel,
            &mut self.progress,
        );
        #[cfg(test)]
        let result = nemo_runtime::analyze_with_failure_report(
            source,
            &self.models,
            &self.llm,
            self.cancel,
            &mut self.progress,
            |context| {
                eprintln!("Windows NeMo synthetic qualification: failure_context={context:?}")
            },
        );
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

    #[test]
    #[ignore = "requires verified GLiNER2 graphs, ONNX Runtime and real Qwen"]
    fn native_nemo_export_restores_exactly() {
        let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
        let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");
        let models = NemoModelPaths {
            tokenizer: graph_dir.join("tokenizer.json"),
            graph_dir,
            ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
            qwen: path("PSEUDOCRAFT_NEMO_TEST_QWEN"),
        };
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("cases.db");
        let mut store = Store::open_test_native(&db).unwrap();
        let case = store.create_case("Synthetic NeMo qualification").unwrap();
        let input = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../scripts/windows-nemo-e2e/short-source.txt"
        ));
        let source = root.path().join("synthetic.txt");
        fs::write(&source, input).unwrap();
        let cancel = AtomicBool::new(false);
        let mut stages = Vec::new();
        let mut draft = store
            .txt_inspection(&case.id, &case.active_revision)
            .unwrap()
            .inspect_txt(
                &source,
                &mut Engine {
                    models,
                    profile: NemoProfile::LegalFr,
                    llm: NemoLlmProfile::default(),
                    cancel: &cancel,
                    progress: |p: NemoProgress| {
                        eprintln!(
                            "Windows NeMo synthetic qualification: stage={:?} completed={} total={:?}",
                            p.stage, p.completed, p.total
                        );
                        stages.push(p.stage);
                    },
                },
            )
            .unwrap();
        assert_eq!(draft.report().nemo_profile(), Some(NemoProfile::LegalFr));
        assert!(!draft.report().nemo_product_observations().is_empty());
        use anonym_core::nemo_runtime::NemoStage;
        assert!(stages.contains(&NemoStage::Detection));
        assert!(stages.contains(&NemoStage::Validation));
        assert!(stages.contains(&NemoStage::Augmentation));
        assert_eq!(stages.last(), Some(&NemoStage::Complete));
        let known = draft.report().clone();
        let plan = store
            .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
            .unwrap();
        let decisions: Vec<_> = draft
            .report()
            .identifier_reviews()
            .iter()
            .map(|item| {
                if matches!(item.category(), Category::Person | Category::Organization) {
                    ReviewDecision::Mask
                } else {
                    ReviewDecision::Substitute
                }
            })
            .collect();
        draft
            .report_mut()
            .resolve_export_review(input.as_bytes(), &plan, &decisions, &known)
            .unwrap();
        let preview = store
            .preview_txt(&case.id, &case.active_revision, &mut draft)
            .unwrap();
        assert!(!preview.text.contains("temoin@example.invalid"));
        assert!(preview.text.contains("36,40 euros"));
        let destination = root.path().join("export.txt");
        let record = store
            .export_txt(&case.id, &case.active_revision, draft, &destination)
            .unwrap();
        let written = fs::read(destination).unwrap();
        assert_eq!(written, preview.text.as_bytes());
        drop(store);
        let reopened = Store::open_test_native(&db).unwrap();
        let revision = reopened.revision(&case.id, &record.revision_id).unwrap();
        let restored = revision
            .dictionary
            .restore(std::str::from_utf8(&written).unwrap())
            .plain_text;
        assert_eq!(restored.as_bytes(), input.as_bytes());
        println!("native_nemo_export_restores_exactly: preview, write, reopen and restore checked");
    }
}
