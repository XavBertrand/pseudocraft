//! Native GLiNER2 and fixed NeMo profile, before PseudoCraft business mapping.
//! This adapter does not perform I/O besides loading locally verified model files.
use super::{
    Result, infer, n6,
    nemo_pipeline::{
        Document, full_view, run_document_with_progress, run_document_without_llm, source_ref,
    },
    nemo_wire::{Completion, PromptProfile, Recipes, Stage},
    prepare::{Processor, labels, windows},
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
    pub backend: Option<Backend>,
    pub retries: usize,
    pub retry_reason: Option<RetryReason>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Cpu,
    Cuda,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetryReason {
    CudaMemory,
    CudaFallback,
    InvalidValidationResponse,
    DuplicateValidationAliases,
    AugmentationGrounding,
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

/// The native policy (including built-in regexes and LLM taxonomy) always
/// uses the pinned reference schema, independently of experimental ONNX queries.
pub(crate) fn reference_document(source: &str) -> Result<(Document, Recipes)> {
    let (active, recipes) = reference_profile()?;
    Ok((Document::native(source, active), recipes))
}

struct NativeInputs {
    doc: Document,
    recipes: Recipes,
    model_labels: Vec<(String, Vec<String>)>,
}

fn native_inputs(source: &str, neural_query_labels: Option<&[String]>) -> Result<NativeInputs> {
    let (doc, recipes) = reference_document(source)?;
    let model_labels = labels(neural_query_labels.unwrap_or(&doc.detector.labels));
    Ok(NativeInputs {
        doc,
        recipes,
        model_labels,
    })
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
    provider: impl FnMut(Stage, &str) -> Result<Completion>,
) -> Result<NativeResult> {
    analyze_inner(
        source,
        graph_dir,
        tokenizer,
        data_summary,
        profile,
        cancelled,
        progress,
        cuda,
        backend,
        None,
        None,
        Some(provider),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn analyze_without_llm(
    source: &str,
    graph_dir: &Path,
    tokenizer: &Path,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(NemoProgress),
    cuda: Option<(i32, usize)>,
    backend: &mut dyn FnMut(DetectionBackend),
) -> Result<NativeResult> {
    analyze_inner(
        source,
        graph_dir,
        tokenizer,
        "",
        PromptProfile::Reference,
        cancelled,
        progress,
        cuda,
        backend,
        None,
        None,
        None::<fn(Stage, &str) -> Result<Completion>>,
    )
}

/// Qualification only: override the ordered neural queries without changing
/// the reference label policy, built-in regexes, or admission constraints.
#[cfg(feature = "qualification-diagnostics")]
pub fn analyze_without_llm_with_query_labels(
    source: &str,
    graph_dir: &Path,
    tokenizer: &Path,
    neural_query_labels: &[String],
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(NemoProgress),
) -> Result<NativeResult> {
    if neural_query_labels.is_empty() || neural_query_labels.iter().any(|label| label.is_empty()) {
        return Err("empty neural query labels".into());
    }
    analyze_inner(
        source,
        graph_dir,
        tokenizer,
        "",
        PromptProfile::Reference,
        cancelled,
        progress,
        None,
        &mut |_| {},
        Some(neural_query_labels),
        None,
        None::<fn(Stage, &str) -> Result<Completion>>,
    )
}

type ReviewEvidence<'a> = dyn Fn(&str, &infer::EntityMap) -> Result<infer::EntityMap> + 'a;

/// Local CPU experiment. Overrides emit evidence for the supplied policy;
/// admission, regexes and the native pipeline still use the reference policy.
pub struct NeuralPolicy<'a> {
    pub labels: &'a [String],
    pub evidence_thresholds: &'a std::collections::BTreeMap<String, f32>,
    pub review: &'a ReviewEvidence<'a>,
}

pub fn analyze_configured_cpu(
    source: &str,
    graph_dir: &Path,
    tokenizer: &Path,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(NemoProgress),
    backend: &mut dyn FnMut(DetectionBackend),
    policy: &NeuralPolicy<'_>,
) -> Result<NativeResult> {
    analyze_inner(
        source,
        graph_dir,
        tokenizer,
        "",
        PromptProfile::Reference,
        cancelled,
        progress,
        None,
        backend,
        Some(policy.labels),
        Some(policy),
        None::<fn(Stage, &str) -> Result<Completion>>,
    )
}

#[allow(clippy::too_many_arguments)]
fn analyze_inner(
    source: &str,
    graph_dir: &Path,
    tokenizer: &Path,
    data_summary: &str,
    profile: PromptProfile,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(NemoProgress),
    cuda: Option<(i32, usize)>,
    backend: &mut dyn FnMut(DetectionBackend),
    neural_query_labels: Option<&[String]>,
    neural_policy: Option<&NeuralPolicy<'_>>,
    provider: Option<impl FnMut(Stage, &str) -> Result<Completion>>,
) -> Result<NativeResult> {
    let check = || -> Result<()> {
        if cancelled() {
            Err("native inference cancelled".into())
        } else {
            Ok(())
        }
    };
    check()?;
    let NativeInputs {
        doc,
        recipes,
        model_labels,
    } = native_inputs(source, neural_query_labels)?;
    let docs = std::slice::from_ref(&doc.text);
    let windows = windows(docs);
    let mut processor = Processor::from_path(tokenizer)?;
    let mut detect = |runtime: infer::Runtime,
                      size: usize,
                      used,
                      retries: &mut usize,
                      retry_reason|
     -> Result<_> {
        #[cfg(feature = "cuda")]
        let (mut size, mut retry_reason) = (size, retry_reason);
        let mut entities = vec![infer::EntityMap::new()];
        let mut completed = 0;
        let mut rows = Vec::new();
        loop {
            check()?;
            progress(NemoProgress {
                stage: NemoStage::Detection,
                completed,
                total: Some(windows.len()),
                backend: Some(used),
                retries: *retries,
                retry_reason,
            });
            if completed == windows.len() {
                return Ok(entities);
            }
            let remaining = &windows[completed..];
            let group = &remaining[..size.min(remaining.len())];
            while rows.len() < group.len() {
                check()?;
                let w = &group[rows.len()];
                rows.push(processor.row(&doc.text[w.byte[0]..w.byte[1]], &model_labels)?);
            }
            // A head can fail after earlier rows have emitted spans. Commit
            // this batch only after every head has completed successfully.
            let mut batch_entities = [infer::EntityMap::new()];
            let batch = if let Some(policy) = neural_policy {
                runtime.detect_configured(
                    &rows[..group.len()],
                    group,
                    &model_labels,
                    &mut batch_entities,
                    Some(policy.evidence_thresholds),
                    |_, _, _, _, _| Ok(()),
                )
            } else {
                runtime.detect(
                    &rows[..group.len()],
                    group,
                    &model_labels,
                    &mut batch_entities,
                )
            };
            match batch {
                Ok(()) => {
                    for (key, entity) in std::mem::take(&mut batch_entities[0]) {
                        use std::collections::btree_map::Entry;
                        match entities[0].entry(key) {
                            Entry::Vacant(slot) => {
                                slot.insert(entity);
                            }
                            Entry::Occupied(mut slot) if entity.score > slot.get().score => {
                                slot.insert(entity);
                            }
                            Entry::Occupied(_) => {}
                        }
                    }
                    completed += group.len();
                    rows.drain(..group.len());
                }
                #[cfg(feature = "cuda")]
                Err(error)
                    if used == Backend::Cuda
                        && group.len() > 1
                        && infer::is_out_of_memory(error.as_ref()) =>
                {
                    size = group.len() / 2;
                    *retries += 1;
                    retry_reason = Some(RetryReason::CudaMemory);
                }
                Err(error) => return Err(error),
            }
        }
    };
    let mut retries = 0;
    #[cfg(feature = "cuda")]
    let entities = if let Some((device, cap)) = cuda {
        let fallback = match infer::Runtime::from_initialized_cuda_path(graph_dir, device, cap) {
            Ok(runtime) => match detect(runtime, 8, Backend::Cuda, &mut retries, None) {
                Ok(entities) => Ok(entities),
                Err(_) => Err(DetectionBackend::CudaExecutionFailed),
            },
            Err(_) => Err(DetectionBackend::CudaInitializationFailed),
        };
        match fallback {
            Ok(entities) => {
                backend(DetectionBackend::Cuda);
                entities
            }
            Err(reason) => {
                check()?;
                backend(reason);
                retries += 1;
                // Discard all CUDA spans and retry the whole detector on CPU.
                detect(
                    infer::Runtime::from_initialized_path(graph_dir)?,
                    32,
                    Backend::Cpu,
                    &mut retries,
                    Some(RetryReason::CudaFallback),
                )?
            }
        }
    } else {
        backend(DetectionBackend::Cpu);
        detect(
            infer::Runtime::from_initialized_path(graph_dir)?,
            32,
            Backend::Cpu,
            &mut retries,
            None,
        )?
    };
    #[cfg(not(feature = "cuda"))]
    let entities = {
        if cuda.is_some() {
            return Err("NeMo built without CUDA".into());
        }
        backend(DetectionBackend::Cpu);
        detect(
            infer::Runtime::from_initialized_path(graph_dir)?,
            32,
            Backend::Cpu,
            &mut retries,
            None,
        )?
    };
    check()?;
    let reviewed = neural_policy
        .map(|policy| (policy.review)(&doc.text, &entities[0]))
        .transpose()?;
    let seed = seed_from_entities(&doc, reviewed.as_ref().unwrap_or(&entities[0]))?;
    let mut validation_calls = 0;
    let mut augmentation_calls = 0;
    let mut validation_truncated = false;
    let mut augmentation_truncated = false;
    let llm_enabled = provider.is_some();
    let report = if let Some(mut provider) = provider {
        run_document_with_progress(
            &doc,
            &seed,
            data_summary,
            &recipes,
            profile,
            progress,
            |stage, prompt| {
                check()?;
                let count = match stage {
                    Stage::Validation => &mut validation_calls,
                    Stage::Augmentation => &mut augmentation_calls,
                };
                let result = provider(stage, prompt)?;
                check()?;
                *count += 1;
                if stage == Stage::Validation {
                    validation_truncated |= result.finish_reason != "stop";
                } else {
                    // A successful repair can supersede an earlier truncated generation.
                    augmentation_truncated = result.finish_reason != "stop";
                }
                Ok(result)
            },
        )?
    } else {
        run_document_without_llm(&doc, &seed)?
    };
    check()?;
    finish_report(
        report,
        seed,
        llm_enabled,
        windows.len(),
        validation_calls,
        augmentation_calls,
        validation_truncated,
        augmentation_truncated,
    )
}

fn seed_from_entities(doc: &Document, entities: &infer::EntityMap) -> Result<serde_json::Value> {
    let reference = source_ref(&doc.id);
    let mut observations = Vec::new();
    for (i, entity) in entities.values().enumerate() {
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
    Ok(json!({
        "detection_result_id":"r1","observations":observations,
        "source_view":full_view(doc),"source_instance":"gliner-pii-detector","source_kind":"initial_detector",
    }))
}

/// Reuse exactly the policy which follows the N0 S2 neural detector.
#[cfg(feature = "c11-boundary")]
pub fn finalize_configured_cpu(
    source: &str,
    raw: &infer::EntityMap,
    windows_examined: usize,
    review: &ReviewEvidence<'_>,
) -> Result<NativeResult> {
    let (doc, _) = reference_document(source)?;
    let reviewed = review(&doc.text, raw)?;
    let seed = seed_from_entities(&doc, &reviewed)?;
    let report = run_document_without_llm(&doc, &seed)?;
    finish_report(report, seed, false, windows_examined, 0, 0, false, false)
}

/// Deterministic reference-policy replay. No tokenizer, ORT, model paths or LLM.
pub fn replay_without_llm(source: &str, entities: &infer::EntityMap) -> Result<NativeResult> {
    let (doc, _) = reference_document(source)?;
    let seed = seed_from_entities(&doc, entities)?;
    let report = run_document_without_llm(&doc, &seed)?;
    finish_report(report, seed, false, 0, 0, 0, false, false)
}

#[allow(clippy::too_many_arguments)]
fn finish_report(
    mut report: serde_json::Value,
    seed: serde_json::Value,
    llm_enabled: bool,
    windows_examined: usize,
    validation_calls: usize,
    augmentation_calls: usize,
    validation_truncated: bool,
    augmentation_truncated: bool,
) -> Result<NativeResult> {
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
    report.insert("llm_enabled".into(), json!(llm_enabled));
    report.insert("_seed_detection_result".into(), seed);
    let final_entities = serde_json::from_value(
        report
            .remove("final_entities")
            .ok_or("missing native final entities")?,
    )?;
    Ok(NativeResult {
        final_entities,
        evidence: serde_json::Value::Object(std::mem::take(report)),
        windows_examined,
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

#[cfg(test)]
mod regex_scope_tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn neural_schema_changes_do_not_change_built_in_regex_results_or_admission() {
        let source = concat!(
            "Contact : alpha@example.invalid\n",
            "Carte de démonstration : 4111111111111111\n",
            "IPv4 : 192.0.2.23\nIPv6 : 2001:db8::23\n",
            "Adresse MAC fictive : 02:00:00:00:00:23\n",
            "URL : https://example.invalid/path\n",
        );
        let reference = native_inputs(source, None).unwrap();
        let alternate = ["first_name".to_owned(), "ip_address".to_owned()];
        let qualified = native_inputs(source, Some(&alternate)).unwrap();
        assert_eq!(
            qualified.model_labels,
            vec![
                ("first_name".to_owned(), vec!["first_name".to_owned()]),
                ("ip_address".to_owned(), vec!["ip_address".to_owned()]),
            ],
        );
        assert_ne!(reference.model_labels, qualified.model_labels);
        assert!(
            reference
                .model_labels
                .iter()
                .any(|(label, _)| label == "ipv4")
        );

        // Empty neural results isolate the deterministic path. Check both raw
        // rule results and actual final admission, not merely enabled labels.
        let empty_seed = |doc: &Document| {
            json!({
                "detection_result_id": "gliner:initial_detector:document",
                "source_view": full_view(doc),
                "source_instance": "gliner-pii-detector",
                "source_kind": "initial_detector",
                "observations": [],
            })
        };
        let result = run_document_without_llm(&reference.doc, &empty_seed(&reference.doc)).unwrap();
        let expected = BTreeSet::from([
            "credit_debit_card",
            "email",
            "ipv4",
            "ipv6",
            "mac_address",
            "url",
        ]);
        let rule_results = result["_regex_detection_results"].as_array().unwrap();
        let labels: BTreeSet<_> = rule_results
            .iter()
            .flat_map(|r| r["observations"].as_array().unwrap())
            .map(|r| r["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels, expected);

        let replay = run_document_without_llm(&qualified.doc, &empty_seed(&qualified.doc)).unwrap();
        assert_eq!(result, replay);
        let admitted: BTreeSet<_> = replay["final_entities"]["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["label"].as_str().unwrap())
            .collect();
        assert_eq!(admitted, expected);
    }
}
