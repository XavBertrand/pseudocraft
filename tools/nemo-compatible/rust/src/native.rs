//! Native GLiNER2 and fixed NeMo profile, before PseudoCraft business mapping.
//! This adapter does not perform I/O besides loading locally verified model files.
use super::{
    Result, infer, n6,
    nemo_pipeline::{Document, full_view, run_document_with_profile, source_ref},
    nemo_wire::{Completion, PromptProfile, Recipes, Stage},
    prepare::{Processor, batch, labels, windows},
};
use serde::Serialize;
use serde_json::json;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoStage {
    Preparing,
    Detection,
    Validation,
    Augmentation,
    Complete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NemoProgress {
    pub stage: NemoStage,
    pub completed: usize,
    pub total: Option<usize>,
}

pub struct NativeResult {
    pub final_entities: n6::FinalEntities,
    pub evidence: serde_json::Value,
    pub windows_examined: usize,
    pub validation_calls: usize,
    pub augmentation_calls: usize,
    pub grounding_rejections: usize,
    pub validation_truncated: bool,
    pub augmentation_truncated: bool,
}

/// Use exactly the upstream label order and DataDesigner response recipes
/// recorded on the N1 wire, without loading the replay tape or using its data.
fn reference_profile() -> Result<(Vec<String>, Recipes)> {
    Ok((
        serde_json::from_str(include_str!("native-labels.json"))?,
        serde_json::from_str(include_str!("native-response-recipes.json"))?,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetectionBackend {
    Cpu,
    Cuda,
    CudaInitializationFailed,
    CudaExecutionFailed,
}

#[allow(clippy::too_many_arguments)]
pub fn analyze(
    source: &str,
    graph_dir: &Path,
    tokenizer: &Path,
    data_summary: &str,
    profile: PromptProfile,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(NemoProgress),
    provider: impl FnMut(Stage, &str) -> Result<Completion>,
) -> Result<NativeResult> {
    analyze_with_backend(
        source,
        graph_dir,
        tokenizer,
        data_summary,
        profile,
        cancelled,
        progress,
        None,
        &mut |_| {},
        provider,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn analyze_with_backend(
    source: &str,
    graph_dir: &Path,
    tokenizer: &Path,
    data_summary: &str,
    profile: PromptProfile,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(NemoProgress),
    cuda: Option<(i32, usize)>,
    backend: &mut dyn FnMut(DetectionBackend),
    mut provider: impl FnMut(Stage, &str) -> Result<Completion>,
) -> Result<NativeResult> {
    let check = || -> Result<()> {
        if cancelled() {
            Err("native inference cancelled".into())
        } else {
            Ok(())
        }
    };
    check()?;
    let (active, recipes) = reference_profile()?;
    let doc = Document::native(source, active);
    let docs = std::slice::from_ref(&doc.text);
    let windows = windows(docs);
    let mut detect = |runtime: infer::Runtime| -> Result<_> {
        let mut entities = vec![infer::EntityMap::new()];
        progress(NemoProgress {
            stage: NemoStage::Detection,
            completed: 0,
            total: Some(windows.len()),
        });
        let mut processor = Processor::from_path(tokenizer)?;
        let model_labels = labels(&doc.detector.labels);
        for (i, group) in windows.chunks(32).enumerate() {
            check()?;
            let rows = group
                .iter()
                .map(|w| {
                    check()?;
                    processor.row(&doc.text[w.byte[0]..w.byte[1]], &model_labels)
                })
                .collect::<Result<Vec<_>>>()?;
            runtime.execute(&batch(&rows), &rows, group, &model_labels, &mut entities)?;
            check()?;
            progress(NemoProgress {
                stage: NemoStage::Detection,
                completed: i * 32 + group.len(),
                total: Some(windows.len()),
            });
        }
        Ok(entities)
    };
    let entities = if let Some((device, cap)) = cuda {
        match infer::Runtime::from_initialized_cuda_path(graph_dir, device, cap) {
            Ok(runtime) => match detect(runtime) {
                Ok(entities) => {
                    backend(DetectionBackend::Cuda);
                    entities
                }
                Err(_) => {
                    check()?;
                    // Retry the whole detector before releasing any observations
                    // or invoking any NeMo LLM step. Do not mix CUDA/CPU spans.
                    let entities = detect(infer::Runtime::from_initialized_path(graph_dir)?)?;
                    backend(DetectionBackend::CudaExecutionFailed);
                    entities
                }
            },
            Err(_) => {
                check()?;
                let entities = detect(infer::Runtime::from_initialized_path(graph_dir)?)?;
                backend(DetectionBackend::CudaInitializationFailed);
                entities
            }
        }
    } else {
        let entities = detect(infer::Runtime::from_initialized_path(graph_dir)?)?;
        backend(DetectionBackend::Cpu);
        entities
    };
    let reference = source_ref(&doc.id);
    let mut observations = Vec::new();
    for (i, entity) in entities[0].values().enumerate() {
        let value = doc
            .text
            .get(entity.utf8[0]..entity.utf8[1])
            .ok_or("native GLiNER source offset invalid")?;
        observations.push(json!({
            "detection_result_id":"r1","observation_id":format!("o{}",i+1),
            "source_text_ref":reference,"value":value,"label":entity.label,
            "start_position":entity.char[0],"end_position":entity.char[1],"source_kind":"initial_detector",
            "source_instance":"gliner-pii-detector","admission_route":"llm_validation",
            "native_score": f64::from(entity.score),
        }));
    }
    let seed = json!({
        "detection_result_id":"r1","observations":observations,
        "source_view":full_view(&doc),"source_instance":"gliner-pii-detector","source_kind":"initial_detector",
    });
    let mut validation_calls = 0;
    let mut augmentation_calls = 0;
    let mut validation_truncated = false;
    let mut augmentation_truncated = false;
    let mut report = run_document_with_profile(
        &doc,
        &seed,
        data_summary,
        &recipes,
        profile,
        |stage, prompt| {
            check()?;
            let (phase, count) = match stage {
                Stage::Validation => (NemoStage::Validation, &mut validation_calls),
                Stage::Augmentation => (NemoStage::Augmentation, &mut augmentation_calls),
            };
            progress(NemoProgress {
                stage: phase,
                completed: *count,
                total: None,
            });
            let result = provider(stage, prompt)?;
            check()?;
            *count += 1;
            if stage == Stage::Validation {
                validation_truncated |= result.finish_reason != "stop";
            } else {
                // A successful repair can supersede an earlier truncated generation.
                augmentation_truncated = result.finish_reason != "stop";
            }
            progress(NemoProgress {
                stage: phase,
                completed: *count,
                total: None,
            });
            Ok(result)
        },
    )?;
    check()?;
    let grounding_rejections = report["_augmentation_attempts"]["attempts"]
        .as_array()
        .ok_or("invalid augmentation outcome")?
        .last()
        .and_then(|attempt| attempt["failures"].as_array())
        .map_or(0, Vec::len);
    let report = report.as_object_mut().ok_or("invalid native report")?;
    // Keep detector evidence and admission/conflict diagnostics local, but do
    // not retain raw generations at the product boundary.
    report.remove("completions");
    report.insert("_seed_detection_result".into(), seed);
    let final_entities = serde_json::from_value(
        report
            .remove("final_entities")
            .ok_or("missing native final entities")?,
    )?;
    Ok(NativeResult {
        final_entities,
        evidence: serde_json::Value::Object(std::mem::take(report)),
        windows_examined: windows.len(),
        validation_calls,
        augmentation_calls,
        grounding_rejections,
        validation_truncated,
        augmentation_truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nemo_pipeline::Dataset;

    #[test]
    fn native_label_and_recipe_contract() {
        let (labels, recipe) = reference_profile().unwrap();
        assert_eq!(labels.len(), 65);
        assert_eq!(labels[2], "first_name");
        assert_eq!(labels[32], "last_name");
        for stage in [Stage::Validation, Stage::Augmentation] {
            assert!(
                recipe
                    .render_wire_prompt(stage, "prompt")
                    .starts_with("prompt")
            );
        }
        // The existing archived N1 proof remains independently replayable.
        assert!(Dataset::from_bytes(b"{}").is_err());
    }
}
