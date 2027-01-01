//! Local NeMo detector with an optional, authenticated CUDA worker. Raw NeMo admission and reconciliation end
//! here; nothing in this layer maps business labels, assigns aliases, or edits
//! a document. The application must supply locally verified model paths.
#[cfg(feature = "cuda")]
use crate::txt::contextual::CudaWorker;
use crate::{
    inference::{
        device::{CpuFallback, DevicePreference, DeviceStatus, InferenceBackend},
        direct::initialize_pinned_runtime,
        ort_session,
    },
    nemo_projection::{project, source_offsets},
    txt::contextual::nemo_qwen::NemoQwen,
};
use nemo_gliner2_qualification::{
    n6, native,
    nemo_wire::{Completion, Stage},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

pub use nemo_gliner2_qualification::{
    native::{Backend as NemoBackend, NemoProgress, NemoStage, RetryReason as NemoRetryReason},
    nemo_wire::PromptProfile as NemoPromptProfile,
};

#[derive(Clone, Debug)]
pub struct NemoModelPaths {
    /// Contains the verified encoder.onnx and head.onnx from the same FP32 pack.
    pub graph_dir: PathBuf,
    pub tokenizer: PathBuf,
    /// Reuse PseudoCraft's version- and digest-checked ONNX runtime.
    pub ort_library: PathBuf,
    pub qwen: Option<PathBuf>,
}

/// Verified, absolute CUDA worker path and the shared native VRAM budget.
pub struct NemoCudaWorker {
    pub path: PathBuf,
    pub memory_budget_bytes: u64,
    pub cuda_ordinal: Option<u32>,
}

pub struct NemoQwenBackend {
    pub requested: DevicePreference,
    pub cuda: Option<NemoCudaWorker>,
    pub fallback: Option<CpuFallback>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoLlmModel {
    #[default]
    Qwen25_15b,
    Qwen3Instruct4b2507,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoChatTemplate {
    #[default]
    Qwen25ChatMl,
    Qwen3Instruct2507,
}

/// A local profile only; it cannot select a server, accept arbitrary prompts,
/// or change the GLiNER2 model, score threshold, or algorithm.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct NemoLlmProfile {
    pub model: NemoLlmModel,
    pub template: NemoChatTemplate,
    pub prompt_profile: NemoPromptProfile,
    pub context_tokens: u32,
    pub max_output_tokens: u32,
    pub timeout_seconds: u16,
    pub seed: u32,
    pub top_k: i32,
    pub top_p: f32,
    pub min_p: f32,
    pub temperature: f32,
}

impl Default for NemoLlmProfile {
    fn default() -> Self {
        Self {
            model: NemoLlmModel::Qwen25_15b,
            template: NemoChatTemplate::Qwen25ChatMl,
            prompt_profile: NemoPromptProfile::Reference,
            context_tokens: 16384,
            max_output_tokens: 2048,
            timeout_seconds: 300,
            seed: 42,
            top_k: 40,
            top_p: 0.95,
            min_p: 0.05,
            temperature: 0.3,
        }
    }
}

/// The 4B model is local-import only. One immutable pin is shared by the
/// runtime, application cache and the synthetic Windows qualification.
#[derive(Deserialize)]
pub struct NemoQwen3Pin {
    pub version: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub template_sha256: String,
}

pub fn qwen3_pin() -> &'static NemoQwen3Pin {
    static PIN: std::sync::OnceLock<NemoQwen3Pin> = std::sync::OnceLock::new();
    PIN.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../tools/nemo-compatible/qwen3-4b-2507.json"
        ))
        .expect("embedded 4B model pin")
    })
}

impl NemoLlmProfile {
    pub fn qwen3_compact() -> Self {
        Self {
            model: NemoLlmModel::Qwen3Instruct4b2507,
            template: NemoChatTemplate::Qwen3Instruct2507,
            prompt_profile: NemoPromptProfile::QwenCompact,
            ..Self::default()
        }
    }

    pub fn validate(self) -> Result<(), NemoRuntimeError> {
        match (self.model, self.template) {
            (NemoLlmModel::Qwen25_15b, NemoChatTemplate::Qwen25ChatMl) => {}
            (NemoLlmModel::Qwen3Instruct4b2507, NemoChatTemplate::Qwen3Instruct2507)
                if self.prompt_profile == NemoPromptProfile::QwenCompact => {}
            _ => return Err(NemoRuntimeError::InvalidInput),
        }
        if !matches!(self.context_tokens, 4096 | 8192 | 16384)
            || !(1..=self.context_tokens - 33).contains(&self.max_output_tokens)
            || !(1..=600).contains(&self.timeout_seconds)
            || !(1..=128).contains(&self.top_k)
            || !(f32::MIN_POSITIVE..=1.0).contains(&self.top_p)
            || !(0.0..=1.0).contains(&self.min_p)
            || !(0.0..=2.0).contains(&self.temperature)
        {
            Err(NemoRuntimeError::InvalidInput)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoRuntimeError {
    Cancelled,
    InvalidInput,
    ModelUnavailable,
    ContextLimit,
    TimedOut,
    InvalidOutput,
    Inference,
}

impl std::fmt::Display for NemoRuntimeError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Cancelled => "NeMo analysis cancelled",
            Self::InvalidInput => "NeMo input or local profile is invalid",
            Self::ModelUnavailable => "NeMo local assets are unavailable or invalid",
            Self::ContextLimit => "NeMo request exceeds the configured model context",
            Self::TimedOut => "NeMo local inference timed out",
            Self::InvalidOutput => "NeMo returned an incomplete or invalid result",
            Self::Inference => "NeMo local inference failed",
        })
    }
}
impl std::error::Error for NemoRuntimeError {}

#[derive(Clone, PartialEq)]
pub struct NemoEntity {
    /// Half-open UTF-8 byte positions in the canonical source.
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub score: Option<f64>,
    pub source: String,
}

pub type NemoFinalEntities = n6::FinalEntities;

pub struct NemoAnalysis {
    /// Untouched exact vendor output, including Python-character offsets.
    /// Contains private values; never include this in logs or network requests.
    pub raw_final_entities: NemoFinalEntities,
    /// Original observations, admission/rationale and conflicts for local
    /// diagnostics. May include private data; do not persist or send.
    pub evidence: serde_json::Value,
    pub native_evidence: crate::inference::nemo_evidence::NemoEvidence,
    #[cfg(feature = "nemo-c11")]
    c11_nominal_hypotheses: Option<crate::c11_trace::C11NominalLedger>,
    #[cfg(feature = "nemo-c11")]
    c11_functional_nominal: crate::inference::nominal_evidence::NominalEvidence,
    /// Independently checked UTF-8 view. No classification or remapping here.
    pub entities: Vec<NemoEntity>,
    pub windows_examined: usize,
    pub llm_enabled: bool,
    pub validation_calls: usize,
    pub augmentation_calls: usize,
    /// Unanchored items rejected by the last NeMo repair attempt are not
    /// valid spans and are never silently turned into masks.
    pub grounding_rejections: usize,
}

#[cfg(feature = "nemo-c11")]
impl NemoAnalysis {
    /// Original nominal C11 alternatives, not exportable substitutions.
    pub fn c11_nominal_hypotheses(&self) -> Option<&crate::c11_trace::C11NominalLedger> {
        self.c11_nominal_hypotheses.as_ref()
    }

    /// Transfer the ephemeral ledger without cloning or persisting it.
    pub fn take_c11_nominal_hypotheses(&mut self) -> Option<crate::c11_trace::C11NominalLedger> {
        self.c11_nominal_hypotheses.take()
    }

    /// Transfer the independent functional run's source-checked evidence.
    pub fn take_c11_functional_nominal(
        &mut self,
    ) -> crate::inference::nominal_evidence::NominalEvidence {
        std::mem::take(&mut self.c11_functional_nominal)
    }

    /// Explicit local-only JSON encoding; never logs or persists automatically.
    /// Contains geometry and scores and should be treated as confidential.
    pub fn encode_local_c11_nominal_diagnostic(&self) -> serde_json::Result<Option<Vec<u8>>> {
        self.c11_nominal_hypotheses()
            .map(serde_json::to_vec)
            .transpose()
    }
}

/// Run on a blocking worker, with the exact source revision retained by the
/// caller. Only a complete, validated result can cross the product boundary.
pub fn analyze(
    source: &str,
    models: &NemoModelPaths,
    profile: &NemoLlmProfile,
    cancel: &AtomicBool,
    progress: impl FnMut(NemoProgress),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    analyze_with_failure_report(source, models, profile, cancel, progress, |_| {})
}

/// Sanitized local failure evidence. No values, prompts, model output or
/// offsets may cross this interface.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoFailureContext {
    NativePipeline,
    AugmentationJson,
    AugmentationObject,
    AugmentationSchema,
    AugmentationEmptyField,
    CandidateContract,
    NativeReportSchema,
    ValidationTruncated,
    AugmentationTruncated,
    FinalEntityContract,
    InvalidProfileOrInput,
    OrtInitialization,
    OrtExecution,
    DetectorContract,
    LocalModelUnavailable,
    ContextLimit,
    TimedOut,
    LocalInference,
    LocalResponse,
    ValidationResponse,
    RegexMatchLimit,
    RegexTimedOut,
}

fn native_pipeline_failure(error: &str) -> NemoFailureContext {
    match error {
        "invalid augmentation response object" => NemoFailureContext::AugmentationObject,
        "invalid augmentation response schema" => NemoFailureContext::AugmentationSchema,
        "augmentation item has empty value or label" => NemoFailureContext::AugmentationEmptyField,
        message
            if message.starts_with("no structured message: ")
                || message.starts_with("unsupported fenced JSON repair: ") =>
        {
            NemoFailureContext::AugmentationJson
        }
        "invalid encoder rank"
        | "invalid encoder dimensions"
        | "encoder gather outside batch width"
        | "invalid count logits"
        | "invalid span logits"
        | "native GLiNER source offset invalid"
        | "span extends beyond source other than synthetic terminal period" => {
            NemoFailureContext::DetectorContract
        }
        message if message.starts_with("validator request failed: ") => {
            NemoFailureContext::ValidationResponse
        }
        message
            if message.starts_with("regex rule ")
                && message.ends_with(" exceeded the match cap") =>
        {
            NemoFailureContext::RegexMatchLimit
        }
        message if message.starts_with("regex rule ") && message.ends_with(" timed out") => {
            NemoFailureContext::RegexTimedOut
        }
        _ => NemoFailureContext::NativePipeline,
    }
}

fn local_failure(error: NemoRuntimeError) -> Option<NemoFailureContext> {
    Some(match error {
        NemoRuntimeError::Cancelled => return None,
        NemoRuntimeError::InvalidInput => NemoFailureContext::InvalidProfileOrInput,
        NemoRuntimeError::ModelUnavailable => NemoFailureContext::LocalModelUnavailable,
        NemoRuntimeError::ContextLimit => NemoFailureContext::ContextLimit,
        NemoRuntimeError::TimedOut => NemoFailureContext::TimedOut,
        NemoRuntimeError::InvalidOutput => NemoFailureContext::LocalResponse,
        NemoRuntimeError::Inference => NemoFailureContext::LocalInference,
    })
}

#[doc(hidden)]
pub fn analyze_with_failure_report(
    source: &str,
    models: &NemoModelPaths,
    profile: &NemoLlmProfile,
    cancel: &AtomicBool,
    progress: impl FnMut(NemoProgress),
    failure_report: impl FnMut(NemoFailureContext),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    analyze_optional_device(
        source,
        models,
        profile,
        cancel,
        progress,
        failure_report,
        None,
        |_| {},
    )
}

/// Existing NeMo generation/admission with CUDA selected by an authenticated
/// application bootstrap. Model-quality failures are not retried on CPU;
/// only worker startup or execution failure can change the backend.
#[allow(clippy::too_many_arguments)]
pub fn analyze_on_device(
    source: &str,
    models: &NemoModelPaths,
    profile: &NemoLlmProfile,
    cancel: &AtomicBool,
    progress: impl FnMut(NemoProgress),
    backend: NemoQwenBackend,
    failure_report: impl FnMut(NemoFailureContext),
    report_device: impl FnMut(DeviceStatus),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    analyze_optional_device(
        source,
        models,
        profile,
        cancel,
        progress,
        failure_report,
        Some(backend),
        report_device,
    )
}

/// Deliberately disable both LLM stages; this is never an error fallback.
pub fn analyze_without_llm(
    source: &str,
    models: &NemoModelPaths,
    cancel: &AtomicBool,
    progress: impl FnMut(NemoProgress),
    requested: DevicePreference,
) -> Result<NemoAnalysis, NemoRuntimeError> {
    analyze_without_llm_with_failure_report(source, models, cancel, progress, requested, |_| {})
}

pub fn analyze_without_llm_with_failure_report(
    source: &str,
    models: &NemoModelPaths,
    cancel: &AtomicBool,
    progress: impl FnMut(NemoProgress),
    requested: DevicePreference,
    failure_report: impl FnMut(NemoFailureContext),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    analyze_with_completion(
        source,
        models,
        None,
        cancel,
        progress,
        failure_report,
        Some(requested),
        None,
        |_, _| Err(NemoRuntimeError::InvalidInput),
    )
}

#[cfg(feature = "nemo-live-s2")]
pub fn analyze_s2_cpu(
    source: &str,
    models: &NemoModelPaths,
    cancel: &AtomicBool,
    progress: impl FnMut(NemoProgress),
    failure: impl FnMut(NemoFailureContext),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    let labels: Vec<String> = serde_json::from_str(include_str!("nemo_s2_labels.json"))
        .map_err(|_| NemoRuntimeError::InvalidInput)?;
    let policy = native::NeuralPolicy {
        labels: &labels,
        evidence_thresholds: &crate::txt::experimental_s2::review_evidence_thresholds(),
        review: &|source, evidence| {
            crate::txt::experimental_s2::project_native_evidence(source, evidence)
                .map_err(|_| "S2 source geometry".into())
        },
    };
    analyze_with_completion(
        source,
        models,
        None,
        cancel,
        progress,
        failure,
        Some(DevicePreference::Cpu),
        Some(&policy),
        |_, _| Err(NemoRuntimeError::InvalidInput),
    )
}

#[allow(clippy::too_many_arguments)]
fn analyze_optional_device(
    source: &str,
    models: &NemoModelPaths,
    profile: &NemoLlmProfile,
    cancel: &AtomicBool,
    progress: impl FnMut(NemoProgress),
    mut failure_report: impl FnMut(NemoFailureContext),
    device: Option<NemoQwenBackend>,
    mut report_device: impl FnMut(DeviceStatus),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    let qwen = models.qwen.as_deref().ok_or_else(|| {
        failure_report(NemoFailureContext::LocalModelUnavailable);
        NemoRuntimeError::ModelUnavailable
    })?;
    let ort_policy = device.as_ref().map(|backend| backend.requested);
    #[cfg(feature = "cuda")]
    let mut device = device;
    #[cfg(feature = "cuda")]
    let mut worker = None;
    let mut model = None;
    let last_progress = std::cell::Cell::new(None::<NemoProgress>);
    let qwen_backend = std::cell::Cell::new(None);
    let progress = std::cell::RefCell::new(progress);
    let mut report_device = |status: DeviceStatus| {
        report_device(status);
        qwen_backend.set(match status.used {
            Some(InferenceBackend::Cpu) => Some(NemoBackend::Cpu),
            Some(InferenceBackend::Cuda) => Some(NemoBackend::Cuda),
            _ => None,
        });
        if let Some(mut event) = last_progress.get() {
            event.backend = qwen_backend.get();
            if status.fallback == Some(CpuFallback::ExecutionFailed) {
                event.retries += 1;
                event.retry_reason = Some(NemoRetryReason::CudaFallback);
            }
            last_progress.set(Some(event));
            (progress.borrow_mut())(event);
        }
    };
    let cancelled = || cancel.load(Ordering::Acquire);
    #[cfg(feature = "nemo-qualification")]
    let mut calls = [0usize; 2];
    analyze_with_completion(
        source,
        models,
        Some(profile),
        cancel,
        |mut event| {
            if matches!(event.stage, NemoStage::Validation | NemoStage::Augmentation) {
                event.backend = qwen_backend.get();
            }
            last_progress.set(Some(event));
            (progress.borrow_mut())(event);
        },
        failure_report,
        ort_policy,
        None,
        |_stage, prompt| {
            #[cfg(feature = "nemo-qualification")]
            let attempt = {
                let index = usize::from(_stage == Stage::Augmentation);
                calls[index] += 1;
                calls[index]
            };
            #[cfg(feature = "nemo-qualification")]
            let call_start = std::time::Instant::now();
            let response = (|| {
                #[cfg(feature = "cuda")]
                if let Some(device) = device.as_mut() {
                    if worker.is_none()
                        && device.requested != DevicePreference::Cpu
                        && let Some(candidate) = device.cuda.take()
                    {
                        match CudaWorker::spawn_nemo(
                            qwen,
                            &candidate.path,
                            candidate.memory_budget_bytes,
                            candidate.cuda_ordinal,
                            profile.model,
                            &cancelled,
                        ) {
                            Ok(w) => worker = Some(w),
                            Err(_) if cancelled() => return Err(NemoRuntimeError::Cancelled),
                            Err(reason) => device.fallback = Some(reason),
                        }
                    }
                    if let Some(active) = worker.as_mut() {
                        if qwen_backend.get() != Some(NemoBackend::Cuda) {
                            report_device(DeviceStatus {
                                requested: device.requested,
                                used: Some(InferenceBackend::Cuda),
                                fallback: None,
                            });
                        }
                        match active.generate_nemo(_stage, prompt, profile, &cancelled) {
                            Ok(Err(
                                NemoRuntimeError::Inference | NemoRuntimeError::ModelUnavailable,
                            ))
                            | Err(_) => {
                                // Reap the failed worker before loading CPU weights.
                                worker.take();
                                if cancelled() {
                                    return Err(NemoRuntimeError::Cancelled);
                                }
                                device.fallback = Some(CpuFallback::ExecutionFailed);
                            }
                            Ok(completion) => return completion,
                        }
                    }
                }
                if model.is_none() {
                    #[cfg(feature = "nemo-qualification")]
                    let load_start = std::time::Instant::now();
                    let loaded = NemoQwen::load(qwen, profile.model);
                    #[cfg(feature = "nemo-qualification")]
                    eprintln!(
                        "Windows NeMo synthetic qualification: phase={_stage:?} attempt={attempt} model_load_ms={} loaded={}",
                        load_start.elapsed().as_millis(),
                        loaded.is_ok()
                    );
                    model = Some(loaded?);
                }
                if qwen_backend.get() != Some(NemoBackend::Cpu) {
                    let status = device.as_ref().map_or_else(
                        || DeviceStatus::cpu(DevicePreference::Cpu, None),
                        |device| DeviceStatus::cpu(device.requested, device.fallback),
                    );
                    report_device(status);
                }
                model
                    .as_ref()
                    .ok_or(NemoRuntimeError::Inference)?
                    .complete(_stage, prompt, profile, &cancelled)
            })();
            #[cfg(feature = "nemo-qualification")]
            report_completion(
                source,
                _stage,
                attempt,
                profile.max_output_tokens,
                &response,
                call_start.elapsed(),
                last_progress.get(),
            );
            response
        },
    )
}

#[cfg(feature = "nemo-qualification")]
fn report_completion(
    source: &str,
    stage: Stage,
    attempt: usize,
    budget: u32,
    response: &Result<Completion, NemoRuntimeError>,
    elapsed: std::time::Duration,
    progress: Option<NemoProgress>,
) {
    use nemo_gliner2_qualification::{augmentation, validation};
    use serde_json::{Value, json};
    let row = match response {
        Ok(call) => {
            let strict_json = serde_json::from_str::<Value>(&call.reply).is_ok();
            let decoded_json = augmentation::decode_structured_message(&call.reply).is_ok();
            let (items, anchored, anchored_spans) = match stage {
                Stage::Validation => (
                    validation::qualification_decision_count(&call.reply),
                    None,
                    None,
                ),
                Stage::Augmentation => {
                    match augmentation::qualification_counts(source, &call.reply) {
                        Some((items, anchors, spans)) => (Some(items), Some(anchors), Some(spans)),
                        None => (None, None, None),
                    }
                }
            };
            let usage = call.usage.as_ref();
            json!({
                "finish": match call.finish_reason.as_str() {
                    "stop" => "stop", "length" => "length", _ => "unknown",
                },
                "real_inference":usage.is_some(),
                "prompt_tokens":call.prompt_tokens,
                "generated_tokens":usage.and_then(|m| m["completion_tokens"].as_u64()),
                "metrics":usage.and_then(|m| m.get("qualification")),
                "timing_us":usage.and_then(|m| m.get("timing_us")),
                "strict_json":strict_json, "decoded_json":decoded_json, "schema_ok":items.is_some(),
                "items":items, "anchored_items":anchored, "anchored_spans":anchored_spans,
                "grounding_rejections":items.zip(anchored).map(|(n, anchored)| n - anchored),
            })
        }
        Err(error) => json!({"runtime_error":error}),
    };
    eprintln!(
        "Windows NeMo synthetic qualification: qwen_call={} ",
        json!({"phase":stage,"attempt":attempt,"budget":budget,"elapsed_ms":elapsed.as_millis(),
            "progress":progress,"result":row})
    );
}

// Qualification cannot inject arbitrary responses into document analysis. This
// entry point supplies exactly one intentionally incomplete augmentation, even
// though its JSON object can be parsed (the item lacks the required label).
#[cfg(feature = "nemo-qualification")]
#[doc(hidden)]
pub fn analyze_truncated_augmentation_witness(
    source: &str,
    models: &NemoModelPaths,
    failure_report: impl FnMut(NemoFailureContext),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    use nemo_gliner2_qualification::nemo_wire::digest;

    analyze_with_completion(
        source,
        models,
        Some(&NemoLlmProfile::default()),
        &AtomicBool::new(false),
        |_| {},
        failure_report,
        None,
        None,
        |stage, prompt| {
            let (finish_reason, reply) = match stage {
                Stage::Validation => ("stop", r#"{"decisions":[]}"#),
                Stage::Augmentation => ("length", r#"{"entities":[{"value":"Aïcha Lemarrec"}]}"#),
            };
            let response = Ok(Completion {
                wire_prompt_sha256: digest(prompt),
                rendered_prompt_sha256: String::new(),
                finish_reason: finish_reason.to_owned(),
                prompt_tokens: None,
                reply: reply.to_owned(),
                usage: None,
            });
            report_completion(
                source,
                stage,
                1,
                NemoLlmProfile::default().max_output_tokens,
                &response,
                std::time::Duration::ZERO,
                None,
            );
            response
        },
    )
}

/// Experimental alternate detector, with the same S2 post-detector policy.
/// Only call after a locally qualified C11 pack has passed integrity checks.
#[cfg(feature = "nemo-live-s2")]
pub fn analyze_c11_s2_cpu(
    source: &str,
    models: &NemoModelPaths,
    cancel: &AtomicBool,
    mut progress: impl FnMut(NemoProgress),
    mut failure: impl FnMut(NemoFailureContext),
) -> Result<NemoAnalysis, NemoRuntimeError> {
    use crate::nemo_c11::{self, C11Failure};
    let (result, c11_functional_nominal, mut c11_nominal_hypotheses) = nemo_c11::analyze(
        source,
        &models.graph_dir,
        &models.ort_library,
        cancel,
        &mut progress,
    )
    .map_err(|error| {
        let (reason, public) = match error {
            C11Failure::Cancelled => return NemoRuntimeError::Cancelled,
            C11Failure::InvalidInput => (
                NemoFailureContext::InvalidProfileOrInput,
                NemoRuntimeError::InvalidInput,
            ),
            C11Failure::OrtInitialization => (
                NemoFailureContext::OrtInitialization,
                NemoRuntimeError::ModelUnavailable,
            ),
            C11Failure::ModelUnavailable => (
                NemoFailureContext::OrtExecution,
                NemoRuntimeError::ModelUnavailable,
            ),
            C11Failure::CandidateContract => (
                NemoFailureContext::CandidateContract,
                NemoRuntimeError::InvalidOutput,
            ),
            C11Failure::OrtExecution => (
                NemoFailureContext::OrtExecution,
                NemoRuntimeError::InvalidOutput,
            ),
        };
        failure(reason);
        public
    })?;
    if cancel.load(Ordering::Acquire) {
        return Err(NemoRuntimeError::Cancelled);
    }
    let offsets = source_offsets(source);
    let entities = map_offsets(source, &offsets, &result.final_entities).inspect_err(|_| {
        failure(NemoFailureContext::FinalEntityContract);
    })?;
    if let Some(ledger) = &mut c11_nominal_hypotheses {
        let mut final_census = crate::c11_trace::NominalProjectionCensus::from_vendor_final(
            &c11_functional_nominal,
            entities
                .iter()
                .map(|row| ([row.start, row.end], row.label.as_str())),
        );
        final_census.native_window_cardinality = ledger
            .projection_census
            .as_ref()
            .and_then(|census| census.native_window_cardinality.clone());
        ledger.final_projection_census = Some(final_census);
    }
    let native_evidence = project(source, &offsets, &result.evidence, &result.final_entities);
    ort_session::report_nemo_detection(Some(InferenceBackend::Cpu), None);
    progress(NemoProgress {
        stage: NemoStage::Complete,
        completed: 1,
        total: Some(1),
        backend: None,
        retries: 0,
        retry_reason: None,
    });
    Ok(NemoAnalysis {
        native_evidence,
        c11_nominal_hypotheses,
        c11_functional_nominal,
        raw_final_entities: result.final_entities,
        evidence: result.evidence,
        entities,
        windows_examined: result.windows_examined,
        llm_enabled: false,
        validation_calls: 0,
        augmentation_calls: 0,
        grounding_rejections: result.grounding_rejections,
    })
}

#[allow(clippy::too_many_arguments)]
fn analyze_with_completion(
    source: &str,
    models: &NemoModelPaths,
    profile: Option<&NemoLlmProfile>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(NemoProgress),
    mut failure_report: impl FnMut(NemoFailureContext),
    ort_policy: Option<DevicePreference>,
    neural_policy: Option<&native::NeuralPolicy<'_>>,
    mut complete: impl FnMut(Stage, &str) -> Result<Completion, NemoRuntimeError>,
) -> Result<NemoAnalysis, NemoRuntimeError> {
    let cancelled = || cancel.load(Ordering::Acquire);
    if cancelled() {
        return Err(NemoRuntimeError::Cancelled);
    }
    if let Some(profile) = profile {
        profile.validate().inspect_err(|_| {
            failure_report(NemoFailureContext::InvalidProfileOrInput);
        })?;
    }
    if source.is_empty() || source.contains('\0') {
        failure_report(NemoFailureContext::InvalidProfileOrInput);
        return Err(NemoRuntimeError::InvalidInput);
    }
    progress(NemoProgress {
        stage: NemoStage::Preparing,
        completed: 0,
        total: None,
        backend: None,
        retries: 0,
        retry_reason: None,
    });
    initialize_pinned_runtime(&models.ort_library).map_err(|_| {
        failure_report(NemoFailureContext::OrtInitialization);
        NemoRuntimeError::ModelUnavailable
    })?;
    let mut failure = None;
    let mut validation_unfinished = false;
    let mut augmentation_unfinished = false;
    #[cfg(feature = "cuda")]
    let (cuda, no_cuda) = if ort_policy.is_some_and(|device| device != DevicePreference::Cpu) {
        match ort_session::nemo_cuda_session_options() {
            Ok(lease) => (Some(lease), None),
            Err(reason) => (None, reason),
        }
    } else {
        (None, None)
    };
    #[cfg(not(feature = "cuda"))]
    let (cuda, no_cuda) = (None::<(i32, usize)>, None);
    let mut report_backend = |used| {
        use native::DetectionBackend;
        if ort_policy.is_none() {
            return;
        }
        let (backend, fallback) = match used {
            DetectionBackend::Cuda => (InferenceBackend::Cuda, None),
            DetectionBackend::CudaInitializationFailed => (
                InferenceBackend::Cpu,
                Some(CpuFallback::InitializationFailed),
            ),
            DetectionBackend::CudaExecutionFailed => {
                (InferenceBackend::Cpu, Some(CpuFallback::ExecutionFailed))
            }
            DetectionBackend::Cpu => (InferenceBackend::Cpu, no_cuda),
        };
        ort_session::report_nemo_detection(Some(backend), fallback);
    };
    #[cfg(feature = "cuda")]
    let cuda = cuda.as_ref().map(|(device, cap, _)| (*device, *cap));
    let result = if let Some(profile) = profile {
        native::analyze_with_backend(
            source,
            &models.graph_dir,
            &models.tokenizer,
            "French legal documents",
            profile.prompt_profile,
            &cancelled,
            &mut progress,
            cuda,
            &mut report_backend,
            |stage, prompt| {
                let completion = complete(stage, prompt);
                match completion.as_ref() {
                    Ok(response) => match stage {
                        Stage::Validation => {
                            validation_unfinished |= response.finish_reason != "stop"
                        }
                        Stage::Augmentation => {
                            augmentation_unfinished = response.finish_reason != "stop"
                        }
                    },
                    Err(error) => failure = Some(*error),
                }
                completion.map_err(Into::into)
            },
        )
    } else if let Some(policy) = neural_policy {
        native::analyze_configured_cpu(
            source,
            &models.graph_dir,
            &models.tokenizer,
            &cancelled,
            &mut progress,
            &mut report_backend,
            policy,
        )
    } else {
        native::analyze_without_llm(
            source,
            &models.graph_dir,
            &models.tokenizer,
            &cancelled,
            &mut progress,
            cuda,
            &mut report_backend,
        )
    }
    .map_err(|error| {
        if cancelled() {
            NemoRuntimeError::Cancelled
        } else {
            // Classify locally. Never forward the inner error text, which
            // may include model output or source data.
            if let Some(local) = failure {
                if let Some(context) = local_failure(local) {
                    failure_report(context);
                }
                return local;
            }
            {
                if validation_unfinished {
                    failure_report(NemoFailureContext::ValidationTruncated);
                }
                if augmentation_unfinished {
                    failure_report(NemoFailureContext::AugmentationTruncated);
                }
                let diagnosis = if error.is::<n6::N6Error>() {
                    NemoFailureContext::CandidateContract
                } else if error.is::<ort::Error>() {
                    NemoFailureContext::OrtExecution
                } else if error.is::<serde_json::Error>() {
                    NemoFailureContext::NativeReportSchema
                } else {
                    native_pipeline_failure(&error.to_string())
                };
                failure_report(diagnosis);
                NemoRuntimeError::InvalidOutput
            }
        }
    })?;
    if cancelled() {
        return Err(NemoRuntimeError::Cancelled);
    }
    if result.validation_truncated {
        failure_report(NemoFailureContext::ValidationTruncated);
    }
    if result.augmentation_truncated {
        failure_report(NemoFailureContext::AugmentationTruncated);
    }
    if result.validation_truncated || result.augmentation_truncated {
        return Err(NemoRuntimeError::InvalidOutput);
    }
    let offsets = source_offsets(source);
    let entities = map_offsets(source, &offsets, &result.final_entities).inspect_err(|_| {
        failure_report(NemoFailureContext::FinalEntityContract);
    })?;
    progress(NemoProgress {
        stage: NemoStage::Complete,
        completed: 1,
        total: Some(1),
        backend: None,
        retries: 0,
        retry_reason: None,
    });
    let native_evidence = project(source, &offsets, &result.evidence, &result.final_entities);
    Ok(NemoAnalysis {
        native_evidence,
        #[cfg(feature = "nemo-c11")]
        c11_nominal_hypotheses: None,
        #[cfg(feature = "nemo-c11")]
        c11_functional_nominal: Default::default(),
        raw_final_entities: result.final_entities,
        evidence: result.evidence,
        entities,
        windows_examined: result.windows_examined,
        llm_enabled: profile.is_some(),
        validation_calls: result.validation_calls,
        augmentation_calls: result.augmentation_calls,
        grounding_rejections: result.grounding_rejections,
    })
}

fn map_offsets(
    source: &str,
    offsets: &[usize],
    final_entities: &NemoFinalEntities,
) -> Result<Vec<NemoEntity>, NemoRuntimeError> {
    Ok(
        crate::nemo_projection::map_offsets(source, offsets, final_entities)
            .ok_or(NemoRuntimeError::InvalidOutput)?
            .into_iter()
            .map(|item| NemoEntity {
                start: item.start,
                end: item.end,
                label: item.label,
                source: item.source,
                score: item.score,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires pinned GLiNER2 graphs and ONNX Runtime; no Qwen asset"]
    fn native_detector_runs_with_both_llm_stages_disabled_and_no_weights() {
        let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
        let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");
        let models = NemoModelPaths {
            tokenizer: graph_dir.join("tokenizer.json"),
            graph_dir,
            ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
            qwen: None,
        };
        let mut stages = Vec::new();
        let text = "Maître Zoé Brune écrit à temoin@example.invalid.";
        let report = analyze_without_llm(
            text,
            &models,
            &AtomicBool::new(false),
            |event| stages.push(event.stage),
            DevicePreference::Cpu,
        )
        .unwrap();
        use sha2::{Digest, Sha256};
        println!(
            "synthetic CPU entity digest: {:x}",
            Sha256::digest(serde_json::to_vec(&report.raw_final_entities).unwrap())
        );
        assert!(!report.llm_enabled);
        assert!(report.windows_examined > 0);
        assert_eq!((report.validation_calls, report.augmentation_calls), (0, 0));
        let observations = report
            .native_evidence
            .observations()
            .expect("real native trace captured");
        assert!(observations.iter().any(|row| row.source
            == crate::inference::nemo_evidence::NemoObservationSource::InitialDetector));

        assert!(stages.contains(&NemoStage::Detection));
        assert!(!stages.contains(&NemoStage::Validation));
        assert!(!stages.contains(&NemoStage::Augmentation));
        assert_eq!(stages.last(), Some(&NemoStage::Complete));
        assert!(
            report
                .entities
                .iter()
                .any(|e| e.label == "email" && &text[e.start..e.end] == "temoin@example.invalid")
        );
        assert!(matches!(
            analyze(
                text,
                &models,
                &NemoLlmProfile::default(),
                &AtomicBool::new(false),
                |_| {}
            ),
            Err(NemoRuntimeError::ModelUnavailable)
        ));
    }

    #[test]
    fn local_diagnosis_keeps_only_allowlisted_failure_codes() {
        assert_eq!(
            native_pipeline_failure("regex rule synthetic-rule timed out"),
            NemoFailureContext::RegexTimedOut
        );
        assert_eq!(
            native_pipeline_failure("regex rule synthetic-rule exceeded the match cap"),
            NemoFailureContext::RegexMatchLimit
        );
        assert_eq!(
            local_failure(NemoRuntimeError::ContextLimit),
            Some(NemoFailureContext::ContextLimit)
        );
        assert_eq!(
            local_failure(NemoRuntimeError::TimedOut),
            Some(NemoFailureContext::TimedOut)
        );
        assert_eq!(local_failure(NemoRuntimeError::Cancelled), None);
        let arbitrary_provider_error = "private/model-name/key.txt [test@example.invalid]";
        assert_eq!(
            serde_json::to_string(&native_pipeline_failure(arbitrary_provider_error)).unwrap(),
            "\"native_pipeline\""
        );
    }

    #[test]
    fn qualification_classifies_only_known_pipeline_errors() {
        assert_eq!(
            native_pipeline_failure("invalid augmentation response schema"),
            NemoFailureContext::AugmentationSchema
        );
        assert_eq!(
            native_pipeline_failure("no structured message: example"),
            NemoFailureContext::AugmentationJson
        );
        assert_eq!(
            native_pipeline_failure("unrecognized error with source data"),
            NemoFailureContext::NativePipeline
        );
    }

    #[test]
    fn refuses_bad_budgets_and_nonfinite_sampling() {
        let expected = NemoLlmProfile::default();
        assert_eq!(expected.validate(), Ok(()));
        assert_eq!(
            NemoLlmProfile {
                max_output_tokens: 16384,
                ..expected
            }
            .validate(),
            Err(NemoRuntimeError::InvalidInput)
        );
        assert_eq!(
            NemoLlmProfile {
                temperature: f32::NAN,
                ..expected
            }
            .validate(),
            Err(NemoRuntimeError::InvalidInput)
        );
    }

    #[test]
    fn maps_unicode_offsets_only_if_the_exact_text_matches() {
        let text = "🙂 Éme\u{301}line.";
        let mut final_entities: NemoFinalEntities = serde_json::from_value(serde_json::json!({
            "entities": [{ "id":"ref", "value":"Éme\u{301}line", "label":"first_name",
                "start_position":2, "end_position":10, "score":0.8, "source":"detector" }]
        }))
        .unwrap();
        let entities = map_offsets(text, &source_offsets(text), &final_entities).unwrap();
        assert_eq!(&text[entities[0].start..entities[0].end], "Éme\u{301}line");
        final_entities.entities[0].value = "Éméline".into();
        assert!(matches!(
            map_offsets(text, &source_offsets(text), &final_entities),
            Err(NemoRuntimeError::InvalidOutput)
        ));
    }

    #[test]
    fn cancellation_does_not_attempt_to_open_models() {
        let missing = PathBuf::from("nonexistent");
        let models = NemoModelPaths {
            graph_dir: missing.clone(),
            tokenizer: missing.clone(),
            ort_library: missing.clone(),
            qwen: Some(missing),
        };
        let result = analyze(
            "synthetic",
            &models,
            &NemoLlmProfile::default(),
            &AtomicBool::new(true),
            |_| panic!("cancelled job issued progress"),
        );
        assert!(matches!(result, Err(NemoRuntimeError::Cancelled)));
    }
}
