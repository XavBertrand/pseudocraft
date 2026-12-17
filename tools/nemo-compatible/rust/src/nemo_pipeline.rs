//! Strict-profile NeMo lifecycle through final_entities, before any substitution.
use crate::{
    Result, augmentation, n6, nemo_regex,
    nemo_wire::{Completion, Recipes, RecordedCall, Replay, Stage},
    validation::{self, BindError},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const FIELD: &str = "__nemo_anonymizer_text_input__";
const ROLE: &str = "pseudocraft-qwen-n1"; // model name is fixed in the transport.
const AUG_ALIAS: &str = "gpt-oss-120b"; // model selection alias for observation lineage.

#[derive(Deserialize)]
pub struct Dataset {
    schema: u32,
    synthetic: bool,
    pub data_summary: String,
    pub recipe_suffixes: Recipes,
    pub documents: Vec<Document>,
}

#[derive(Deserialize)]
pub struct Document {
    pub id: String,
    pub text: String,
    pub detector: Detector,
    pub llm_responses: Vec<RecordedCall>,
    pub seed_detection_result: Value,
    pub expected: Value,
    #[serde(default)]
    pub allowed_labels: Option<Vec<String>>,
    #[serde(default)]
    pub excluded_labels: Vec<String>,
    #[serde(default)]
    pub regex_overrides: BTreeMap<String, nemo_regex::RuleSetting>,
    #[serde(default = "yes")]
    pub builtin_regexes: bool,
    #[serde(default = "hundred")]
    pub max_entities_per_call: usize,
    #[serde(default = "five_hundred")]
    pub excerpt_window_chars: usize,
    #[serde(default = "yes")]
    pub single_chunk_full_text: bool,
    #[serde(default = "five")]
    pub validator_restarts: usize,
}

#[derive(Deserialize)]
pub struct Detector {
    pub labels: Vec<String>,
}

fn yes() -> bool {
    true
}
fn five() -> usize {
    5
}
fn hundred() -> usize {
    100
}
fn five_hundred() -> usize {
    500
}

impl Document {
    /// Build the complete N1 policy for the product detector, without oracle data.
    pub(crate) fn native(text: &str, labels: Vec<String>) -> Self {
        Self {
            id: "document".to_owned(),
            text: text.to_owned(),
            detector: Detector { labels },
            llm_responses: Vec::new(),
            seed_detection_result: Value::Null,
            expected: Value::Null,
            allowed_labels: None,
            excluded_labels: Vec::new(),
            regex_overrides: BTreeMap::new(),
            builtin_regexes: true,
            max_entities_per_call: 100,
            excerpt_window_chars: 500,
            single_chunk_full_text: true,
            validator_restarts: 5,
        }
    }
}

impl Dataset {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let suite: Self = serde_json::from_slice(bytes)?;
        if suite.schema != 1
            || !suite.synthetic
            || suite.documents.is_empty()
            || suite
                .documents
                .iter()
                .any(|d| d.id.is_empty() || d.text.is_empty())
        {
            return Err("only a nonempty synthetic qualification suite is permitted".into());
        }
        Ok(suite)
    }
}

fn object_array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    value[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("missing array {key}").into())
}

pub fn source_ref(document_id: &str) -> Value {
    json!({"record_id":document_id,"field_id":FIELD})
}

pub fn full_view(document: &Document) -> Value {
    json!({"source_text_ref":source_ref(&document.id),"start_position":0,
           "end_position":document.text.chars().count()})
}

fn extend_observations(seed: &Value, full_view: &Value, target: &mut Vec<Value>) -> Result<()> {
    if seed["source_view"] != *full_view {
        return Err("detector result source view differs from canonical full record".into());
    }
    for observation in object_array(seed, "observations")? {
        for field in ["detection_result_id", "source_kind", "source_instance"] {
            if observation[field] != seed[field] || !seed[field].is_string() {
                return Err("observation and detector envelope differ".into());
            }
        }
        if observation["source_text_ref"] != full_view["source_text_ref"] {
            return Err("observation source differs from canonical record".into());
        }
        target.push(observation.clone());
    }
    Ok(())
}

pub fn run_document(
    document: &Document,
    seed: &Value,
    data_summary: &str,
    recipes: &Recipes,
    provider: impl FnMut(Stage, &str) -> Result<Completion>,
) -> Result<Value> {
    run_document_with_progress(
        document,
        seed,
        data_summary,
        recipes,
        crate::nemo_wire::PromptProfile::Reference,
        &mut |_| {},
        provider,
    )
}

struct Observations {
    source_view: Value,
    active: Vec<String>,
    regex: nemo_regex::RegexResult,
    policy: Value,
    observations: Vec<Value>,
}

fn initial_observations(document: &Document, seed: &Value) -> Result<Observations> {
    let source_view = full_view(document);
    let source_ref = &source_view["source_text_ref"];
    let mut active = document
        .allowed_labels
        .clone()
        .unwrap_or_else(|| document.detector.labels.clone());
    active.retain(|label| !document.excluded_labels.contains(label));
    let regex = nemo_regex::detect(
        &document.text,
        source_ref,
        &active,
        document.builtin_regexes,
        &document.regex_overrides,
    )?;
    let constrained = &regex.constrained_labels;
    let policy = json!({"allowed_labels":document.allowed_labels,"excluded_labels":document.excluded_labels});
    let mut observations = Vec::new();
    extend_observations(seed, &source_view, &mut observations)?;
    // The pinned detector rejects these labels from its result after allocating observation IDs.
    observations.retain(|o| {
        o["label"]
            .as_str()
            .is_none_or(|l| !constrained.contains(&n6::normalize_candidate_label(l)))
    });
    for result in &regex.detection_results {
        extend_observations(result, &source_view, &mut observations)?;
    }
    Ok(Observations {
        source_view,
        active,
        regex,
        policy,
        observations,
    })
}

// Explicit alternate mode. No requests, responses, prompts or invented Keep
// decisions. The same label/regex constraints and final reconciliation apply.
pub(crate) fn run_document_without_llm(document: &Document, seed: &Value) -> Result<Value> {
    let Observations {
        source_view,
        regex,
        policy,
        observations,
        ..
    } = initial_observations(document, seed)?;
    let admissions = validation::apply_without_llm(
        &observations,
        &source_view,
        &policy,
        &regex.constrained_labels,
    )?;
    let seeds = materialize(&document.text, &observations, &admissions)?;
    let seed_evidence = serde_json::to_value(&seeds)?;
    let final_result = n6::merge_and_finalize(
        seeds,
        Vec::new(),
        document.allowed_labels.as_deref(),
        &document.excluded_labels,
    )?;
    Ok(json!({
        "id": document.id,
        "llm_enabled": false,
        "_regex_detection_results": regex.detection_results,
        "_regex_validation_trace": regex.validation_trace,
        "_validation_request_inventories": [],
        "validator_responses": [],
        "_admission_results": { "results": admissions },
        "_admitted_candidates": { "candidates": seed_evidence },
        "_augmentation_attempts": { "attempts": [] },
        "_reconciled_candidates": { "candidates": final_result.reconciled },
        "final_entities": final_result.final_entities,
    }))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_document_with_progress(
    document: &Document,
    seed: &Value,
    data_summary: &str,
    recipes: &Recipes,
    profile: crate::nemo_wire::PromptProfile,
    progress: &mut dyn FnMut(crate::native::NemoProgress),
    mut provider: impl FnMut(Stage, &str) -> Result<Completion>,
) -> Result<Value> {
    use crate::native::{NemoProgress, NemoStage, RetryReason};
    let mut notify = |stage, completed, total, retries, retry_reason| {
        progress(NemoProgress {
            stage,
            completed,
            total,
            retries,
            retry_reason,
            backend: None,
        })
    };
    let Observations {
        source_view,
        active,
        regex,
        policy,
        observations,
    } = initial_observations(document, seed)?;
    let constrained = &regex.constrained_labels;
    let active_model: Vec<_> = active
        .iter()
        .filter(|label| !constrained.contains(label))
        .cloned()
        .collect();
    let notation = validation::choose_tag_notation(&document.text);
    use crate::{nemo_wire::PromptProfile, qwen_compact};
    let template = match profile {
        PromptProfile::Reference => validation::validation_template(
            Some(data_summary),
            &active,
            None,
            None,
            &document.excluded_labels,
            notation,
        )?,
        PromptProfile::QwenCompact => String::new(),
    };
    let requests = validation::prepare_validation_requests(
        &observations,
        &source_view,
        &document.text,
        &policy,
        document.max_entities_per_call,
        document.excerpt_window_chars,
        document.single_chunk_full_text,
        notation,
        &template,
    )?;
    let mut inventories = Vec::new();
    let mut decisions = Vec::new();
    let mut completions = Vec::new();
    let total = Some(requests.len());
    notify(NemoStage::Validation, 0, total, 0, None);
    for (index, request) in requests.into_iter().enumerate() {
        let prompt = match profile {
            PromptProfile::Reference => {
                recipes.render_wire_prompt(Stage::Validation, &request.prompt)
            }
            PromptProfile::QwenCompact => qwen_compact::validation_prompt(
                &request.inventory,
                &active,
                &document.excluded_labels,
                Some(data_summary),
            )?,
        };
        let mut retries = 0;
        let mut retry_reason = None;
        let bound = bind_with_restarts(doc_validator_restarts(document)?, |reason| {
            if let Some(reason) = reason {
                retries += 1;
                retry_reason = Some(reason);
                notify(NemoStage::Validation, index, total, retries, retry_reason);
            }
            let completion = provider(Stage::Validation, &prompt)?;
            let bound = validation::bind_validation_response(&completion.reply, &request.inventory);
            completions.push(json!({"stage":"validation","completion":completion}));
            Ok(bound)
        })?;
        inventories.push(request.inventory);
        decisions.push(bound);
        notify(
            NemoStage::Validation,
            index + 1,
            total,
            retries,
            retry_reason,
        );
    }
    let admissions = validation::apply_validation_admission(
        &observations,
        &source_view,
        &inventories,
        &json!({"responses":decisions}),
        &policy,
        constrained,
        &[],
    )?;
    let seeds = materialize(&document.text, &observations, &admissions)?;
    let seed_evidence = serde_json::to_value(&seeds)?;
    let augmentation_prompt = match profile {
        PromptProfile::Reference => augmentation::render_prompt(
            &document.text,
            Some(data_summary),
            &active_model,
            document.allowed_labels.is_some(),
            &[],
            &document.excluded_labels,
        )?,
        PromptProfile::QwenCompact => qwen_compact::augmentation_prompt(
            &document.text,
            &active_model,
            document.allowed_labels.is_some(),
            &document.excluded_labels,
            Some(data_summary),
        )?,
    };
    let mut attempts = 0;
    notify(NemoStage::Augmentation, 0, None, 0, None);
    let augmentation = serde_json::to_value(augmentation::augment_with_prompt_profile(
        &document.text,
        &document.id,
        AUG_ALIAS,
        &augmentation_prompt,
        !active_model.is_empty(),
        profile,
        |purpose, base| {
            if attempts > 0 {
                notify(
                    NemoStage::Augmentation,
                    0,
                    None,
                    attempts,
                    Some(RetryReason::AugmentationGrounding),
                );
            }
            attempts += 1;
            let prompt = match profile {
                PromptProfile::Reference => recipes.render_wire_prompt(Stage::Augmentation, base),
                PromptProfile::QwenCompact => base.to_owned(),
            };
            let result =
                provider(Stage::Augmentation, &prompt).map_err(|error| error.to_string())?;
            let reply = result.reply.clone();
            completions.push(json!({"stage":"augmentation","purpose":purpose,"completion":result}));
            Ok(reply)
        },
    )?)?;
    notify(
        NemoStage::Augmentation,
        1,
        Some(1),
        attempts.saturating_sub(1),
        (attempts > 1).then_some(RetryReason::AugmentationGrounding),
    );
    let mut augmentation_observations = Vec::new();
    extend_observations(
        &augmentation["_augmentation_detection_result"],
        &source_view,
        &mut augmentation_observations,
    )?;
    let augmentation_admissions = validation::apply_validation_admission(
        &augmentation_observations,
        &source_view,
        &[],
        &json!({"responses":[]}),
        &policy,
        constrained,
        seed_evidence
            .as_array()
            .ok_or("seed evidence must be an array")?,
    )?;
    let augmented = materialize(
        &document.text,
        &augmentation_observations,
        &augmentation_admissions,
    )?;
    let augmented_evidence = serde_json::to_value(&augmented)?;
    let final_result = n6::merge_and_finalize(
        seeds,
        augmented,
        document.allowed_labels.as_deref(),
        &document.excluded_labels,
    )?;
    Ok(json!({
        "id":document.id, "model":ROLE, "tag_notation":notation,
        "completions":completions, "validator_responses":decisions,
        "_regex_detection_results":regex.detection_results,
        "_regex_validation_trace":regex.validation_trace,
        "_validation_request_inventories":inventories,
        "_admission_results":{"results":admissions},
        "_admitted_candidates":{"candidates":seed_evidence},
        "_augmented_entities":augmentation["_augmented_entities"],
        "_augmentation_attempts":augmentation["_augmentation_attempts"],
        "_augmentation_detection_result":augmentation["_augmentation_detection_result"],
        "_augmentation_admission_results":{"results":augmentation_admissions},
        "_augmented_candidates":{"candidates":augmented_evidence},
        "_reconciled_candidates":{"candidates":final_result.reconciled},
        "final_entities":final_result.final_entities,
    }))
}

fn doc_validator_restarts(document: &Document) -> Result<usize> {
    if document.validator_restarts > 5 {
        return Err("unsupported validation restart count for the pinned profile".into());
    }
    Ok(document.validator_restarts)
}

// N1 DataDesigner defaults: five fresh conversation restarts, zero
// correction steps. NeMo separately retries duplicate assigned aliases once
// for a singleton pool. A bad transport is not evidence to drop a mention.
fn bind_with_restarts(
    max_restarts: usize,
    mut call: impl FnMut(
        Option<crate::native::RetryReason>,
    ) -> Result<std::result::Result<Value, BindError>>,
) -> Result<Value> {
    use crate::native::RetryReason;
    let mut reason = None;
    let mut semantic_retry = false;
    let mut model_restarts = 0;
    loop {
        match call(reason)? {
            Ok(value) => return Ok(value),
            Err(BindError::InvalidResponse(_)) if model_restarts < max_restarts => {
                model_restarts += 1;
                reason = Some(RetryReason::InvalidValidationResponse);
            }
            Err(BindError::DuplicateAssignedAliases(_)) if !semantic_retry => {
                semantic_retry = true;
                model_restarts = 0;
                reason = Some(RetryReason::DuplicateValidationAliases);
            }
            Err(error) => return Err(format!("validator request failed: {error:?}").into()),
        }
    }
}

fn materialize(
    text: &str,
    observations: &[Value],
    admissions: &[Value],
) -> Result<Vec<n6::AdmittedCandidate>> {
    let observations: Vec<n6::Observation> = observations
        .iter()
        .cloned()
        .map(serde_json::from_value)
        .collect::<serde_json::Result<_>>()?;
    let admissions: Vec<n6::AdmissionResult> = admissions
        .iter()
        .cloned()
        .map(serde_json::from_value)
        .collect::<serde_json::Result<_>>()?;
    Ok(n6::coalesce_exact_candidates(
        n6::materialize_admitted_candidates(text, &observations, &admissions)?,
    )?)
}

pub fn replay_dataset(suite: &Dataset) -> Result<Value> {
    let mut rows = Vec::new();
    for doc in &suite.documents {
        let mut replay = Replay::new(&doc.llm_responses);
        let row = run_document(
            doc,
            &doc.seed_detection_result,
            &suite.data_summary,
            &suite.recipe_suffixes,
            |stage, prompt| replay.complete(stage, prompt),
        )?;
        replay.finish()?;
        let expected = doc
            .expected
            .as_object()
            .ok_or("replay missing expected stages")?;
        let mut differences = Vec::new();
        for (stage, value) in expected {
            if row.get(stage) != Some(value) {
                differences.push(json!({"stage":stage,"python":value,"rust":row.get(stage)}));
            }
        }
        rows.push(
            json!({"id":doc.id,"rust":row,"stage_count":expected.len(),"differences":differences}),
        );
    }
    Ok(json!({"synthetic":true,"documents":rows}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_llm_preserves_deterministic_admissions_and_marks_unvalidated_observations() {
        let source = "Émile écrit à test@example.invalid.";
        let doc = Document::native(source, vec!["first_name".into(), "email".into()]);
        let seed = json!({
            "detection_result_id":"r1",
            "source_view":full_view(&doc),
            "source_instance":"gliner-pii-detector",
            "source_kind":"initial_detector",
            "observations":[{
                "detection_result_id":"r1","observation_id":"o1",
                "source_text_ref":source_ref(&doc.id),"value":"Émile","label":"first_name",
                "start_position":0,"end_position":5,"source_kind":"initial_detector",
                "source_instance":"gliner-pii-detector","admission_route":"llm_validation",
                "native_score":0.95
            }],
        });
        let result = run_document_without_llm(&doc, &seed).unwrap();
        assert_eq!(result["llm_enabled"], false);
        assert_eq!(result["_validation_request_inventories"], json!([]));
        assert_eq!(result["_augmentation_attempts"]["attempts"], json!([]));
        let admissions = result["_admission_results"]["results"].as_array().unwrap();
        assert_eq!(admissions[0]["status"], "fallback_protected");
        assert_eq!(admissions[0]["reason"], "llm_disabled_review");
        let entities = result["final_entities"]["entities"].as_array().unwrap();
        assert_eq!(entities[0]["value"], "Émile");
        assert_eq!(entities[0]["source"], "fallback");
        assert!(entities.iter().any(|e| e["label"] == "email"));
    }

    #[test]
    fn raw_parse_restarts_and_duplicate_alias_retry_are_independent() {
        let mut script = std::collections::VecDeque::from([
            Err(BindError::InvalidResponse("invalid JSON".into())),
            Err(BindError::DuplicateAssignedAliases(vec!["c1".into()])),
            Err(BindError::InvalidResponse("invalid schema".into())),
            Ok(json!({"request_id":"r","decisions":[]})),
        ]);
        assert_eq!(
            bind_with_restarts(1, |_| Ok(script.pop_front().unwrap())).unwrap()["request_id"],
            "r"
        );
        assert!(script.is_empty());
    }
    #[test]
    fn transport_failure_and_exhausted_restarts_fail_closed() {
        let mut calls = 0;
        let result = bind_with_restarts(5, |_| {
            calls += 1;
            Ok(Err(BindError::InvalidResponse("broken".into())))
        });
        assert!(result.is_err());
        assert_eq!(calls, 6);
        let mut calls = 0;
        assert!(
            bind_with_restarts(5, |_| {
                calls += 1;
                Err("transport failed".into())
            })
            .is_err()
        );
        assert_eq!(calls, 1);
    }
}
