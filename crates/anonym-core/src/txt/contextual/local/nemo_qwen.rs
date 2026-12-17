use super::{INFERENCE, NativeModel, PINNED_BYTES, PINNED_SHA256, THREADS, backend};
use crate::nemo_runtime::{
    NemoChatTemplate, NemoLlmModel, NemoLlmProfile, NemoPromptProfile, NemoRuntimeError, qwen3_pin,
};
use llama_cpp_2::{
    context::params::LlamaContextParams, llama_batch::LlamaBatch, sampling::LlamaSampler,
};
use nemo_gliner2_qualification::{
    nemo_wire::{Completion, Stage, digest},
    qwen_compact,
};
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::TryLockError;
use std::time::{Duration, Instant};

const PHYSICAL_BATCH: usize = 512;
const MAX_REPLY_BYTES: usize = 1 << 20;
const GGUF_TEMPLATE_SHA256: &str =
    "d5495a1e5db0611132a97e46a65dbb64a642a499421228b9c8b93229097fa9a4";
const QWEN_SYSTEM: &str = "You are Qwen, created by Alibaba Cloud. You are a helpful assistant.";

pub(crate) struct NemoQwen(NativeModel);

impl NemoQwen {
    pub(crate) fn load(path: &Path, kind: NemoLlmModel) -> Result<Self, NemoRuntimeError> {
        // Shares the pinned file verifier, CPU capability checks and silent
        // process-global backend with M8. Generation uses no M8 grammar.
        let loaded = match kind {
            NemoLlmModel::Qwen25_15b => NativeModel::load_cpu(path),
            NemoLlmModel::Qwen3Instruct4b2507 => {
                let pin = qwen3_pin();
                NativeModel::load_pinned(path, pin.bytes, &pin.sha256)
            }
        };
        loaded
            .map(Self)
            .map_err(|_| NemoRuntimeError::ModelUnavailable)
    }

    pub(super) fn load_cuda(
        path: &Path,
        kind: NemoLlmModel,
        budget: u64,
        ordinal: Option<u32>,
    ) -> Result<Self, crate::inference::device::CpuFallback> {
        let (bytes, hash, per_layer, maximum) = match kind {
            NemoLlmModel::Qwen25_15b => (PINNED_BYTES, PINNED_SHA256, 64, 29),
            NemoLlmModel::Qwen3Instruct4b2507 => {
                let pin = qwen3_pin();
                (pin.bytes, pin.sha256.as_str(), 96, 37)
            }
        };
        NativeModel::load_cuda_pinned(path, budget, ordinal, bytes, hash, per_layer, maximum)
            .map(Self)
    }

    pub(crate) fn complete(
        &self,
        stage: Stage,
        wire_prompt: &str,
        profile: &NemoLlmProfile,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Completion, NemoRuntimeError> {
        let start = Instant::now();
        let checkpoint = || {
            if cancelled() {
                Err(NemoRuntimeError::Cancelled)
            } else if start.elapsed() >= Duration::from_secs(u64::from(profile.timeout_seconds)) {
                Err(NemoRuntimeError::TimedOut)
            } else {
                Ok(())
            }
        };
        let _one_context = loop {
            checkpoint()?;
            match INFERENCE.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
                Err(TryLockError::Poisoned(_)) => return Err(NemoRuntimeError::Inference),
            }
        };
        let model = &self.0.model;
        let actual_template = model
            .meta_val_str("tokenizer.chat_template")
            .map_err(|_| NemoRuntimeError::ModelUnavailable)?;
        let template_digest = match profile.template {
            NemoChatTemplate::Qwen25ChatMl => GGUF_TEMPLATE_SHA256,
            NemoChatTemplate::Qwen3Instruct2507 => &qwen3_pin().template_sha256,
        };
        if digest(&actual_template) != template_digest
            || profile.context_tokens > model.n_ctx_train()
        {
            return Err(NemoRuntimeError::ModelUnavailable);
        }
        let vocab = model.vocab();
        let (rendered, add_special) = match profile.template {
            NemoChatTemplate::Qwen25ChatMl => (render_qwen_chatml(wire_prompt)?, true),
            NemoChatTemplate::Qwen3Instruct2507 => {
                for (literal, id, eos) in [
                    ("<|im_start|>", 151644, false),
                    ("<|im_end|>", 151645, true),
                ] {
                    let token = vocab.tokenize(literal.as_bytes(), false, true);
                    if !matches!(token.as_slice(), [t] if t.0 == id && vocab.is_eog(*t) == eos) {
                        return Err(NemoRuntimeError::ModelUnavailable);
                    }
                }
                (render_qwen3_instruct_2507(wire_prompt)?, false)
            }
        };
        let tokens = vocab.tokenize(rendered.as_bytes(), add_special, true);
        let budget = profile.max_output_tokens as usize;
        if tokens.is_empty()
            || tokens.len().saturating_add(budget).saturating_add(32)
                > profile.context_tokens as usize
        {
            #[cfg(feature = "nemo-qualification")]
            eprintln!(
                "Windows NeMo synthetic qualification: context_limit prompt_tokens={} context_tokens={} generation_budget={} reserve=32",
                tokens.len(),
                profile.context_tokens,
                budget
            );
            return Err(NemoRuntimeError::ContextLimit);
        }
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(profile.context_tokens))
            .with_n_batch(PHYSICAL_BATCH as u32)
            .with_n_ubatch(PHYSICAL_BATCH as u32)
            .with_n_threads(THREADS)
            .with_n_threads_batch(THREADS)
            .with_offload_kqv(false);
        let context_start = Instant::now();
        let mut context = model
            .new_context(backend().map_err(|_| NemoRuntimeError::Inference)?, params)
            .map_err(|_| NemoRuntimeError::Inference)?;
        let context_us = context_start.elapsed().as_micros() as u64;
        let mut batch = LlamaBatch::new(PHYSICAL_BATCH, 1);
        let prefill_start = Instant::now();
        for (i, chunk) in tokens.chunks(PHYSICAL_BATCH).enumerate() {
            checkpoint()?;
            batch.clear();
            for (j, token) in chunk.iter().copied().enumerate() {
                let position = i * PHYSICAL_BATCH + j;
                batch
                    .add(token, position as i32, &[0], position + 1 == tokens.len())
                    .map_err(|_| NemoRuntimeError::Inference)?;
            }
            context
                .decode(&mut batch)
                .map_err(|_| NemoRuntimeError::Inference)?;
        }
        let prefill_us = prefill_start.elapsed().as_micros() as u64;
        let mut sampler = match profile.prompt_profile {
            NemoPromptProfile::Reference => LlamaSampler::chain_simple([
                LlamaSampler::top_k(profile.top_k),
                LlamaSampler::top_p(profile.top_p, 1),
                LlamaSampler::min_p(profile.min_p, 1),
                LlamaSampler::temp(profile.temperature),
                LlamaSampler::dist(profile.seed),
            ]),
            NemoPromptProfile::QwenCompact => {
                let validation_grammar;
                let grammar = match stage {
                    Stage::Validation => {
                        validation_grammar = qwen_compact::validation_grammar(wire_prompt)
                            .map_err(|_| NemoRuntimeError::InvalidInput)?;
                        validation_grammar.as_str()
                    }
                    Stage::Augmentation => qwen_compact::AUGMENTATION_GRAMMAR,
                };
                LlamaSampler::chain_simple([
                    LlamaSampler::grammar(model, grammar, "root")
                        .map_err(|_| NemoRuntimeError::InvalidInput)?,
                    LlamaSampler::greedy(),
                ])
            }
        };
        let mut reply = Vec::new();
        let mut generated = 0;
        let mut finish = "length";
        let generation_start = Instant::now();
        #[cfg(feature = "nemo-qualification")]
        let mut token_ids = Vec::new();
        for position in tokens.len()..tokens.len() + budget {
            checkpoint()?;
            let token = sampler.sample(&context, -1);
            if vocab.is_eog(token) {
                finish = "stop";
                break;
            }
            generated += 1;
            #[cfg(feature = "nemo-qualification")]
            token_ids.push(token.0);
            reply.extend(vocab.token_to_piece(token, false, None));
            if reply.len() > MAX_REPLY_BYTES {
                return Err(NemoRuntimeError::InvalidOutput);
            }
            batch.clear();
            batch
                .add(token, position as i32, &[0], true)
                .map_err(|_| NemoRuntimeError::Inference)?;
            context
                .decode(&mut batch)
                .map_err(|_| NemoRuntimeError::Inference)?;
        }
        checkpoint()?;
        let generation_us = generation_start.elapsed().as_micros() as u64;
        #[cfg(feature = "nemo-qualification")]
        let qualification = {
            let mut seen = std::collections::HashSet::new();
            let repeated_8grams = token_ids
                .windows(8)
                .filter(|window| !seen.insert(*window))
                .count();
            serde_json::json!({
                "prefill_ms":prefill_us / 1000, "generation_ms":generation_us / 1000,
                "generated_8grams":token_ids.len().saturating_sub(7), "repeated_8grams":repeated_8grams,
            })
        };
        Ok(Completion {
            wire_prompt_sha256: digest(wire_prompt),
            rendered_prompt_sha256: digest(&rendered),
            prompt_tokens: Some(tokens.len()),
            finish_reason: finish.to_owned(),
            reply: String::from_utf8(reply).map_err(|_| NemoRuntimeError::InvalidOutput)?,
            usage: Some({
                let usage = serde_json::json!({
                    "prompt_tokens": tokens.len(), "completion_tokens": generated,
                    "total_tokens": tokens.len() + generated,
                    "timing_us": {
                        "context": context_us, "prefill": prefill_us, "generation": generation_us,
                    }
                });
                #[cfg(feature = "nemo-qualification")]
                let usage = {
                    let mut usage = usage;
                    usage["qualification"] = qualification;
                    usage
                };
                usage
            }),
        })
    }
}

/// Single-user, no-tools projection of the exact pinned GGUF chat template.
/// Document text cannot insert system/start/end control tokens. Reject rather
/// than silently escape or change the NeMo prompt under evaluation.
pub(crate) fn render_qwen_chatml(wire_prompt: &str) -> Result<String, NemoRuntimeError> {
    if ["<|im_start|>", "<|im_end|>", "<|endoftext|>"]
        .iter()
        .any(|token| wire_prompt.contains(token))
    {
        return Err(NemoRuntimeError::InvalidInput);
    }
    Ok(format!(
        "<|im_start|>system\n{QWEN_SYSTEM}<|im_end|>\n<|im_start|>user\n{wire_prompt}<|im_end|>\n<|im_start|>assistant\n"
    ))
}

/// Exact one-user, no-tools projection of the 2507 Instruct template.
/// It does not insert a default system message or a thinking preamble.
fn render_qwen3_instruct_2507(wire_prompt: &str) -> Result<String, NemoRuntimeError> {
    if ["<|im_start|>", "<|im_end|>", "<|endoftext|>"]
        .iter()
        .any(|token| wire_prompt.contains(token))
    {
        return Err(NemoRuntimeError::InvalidInput);
    }
    Ok(format!(
        "<|im_start|>user\n{wire_prompt}<|im_end|>\n<|im_start|>assistant\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nemo_gliner2_qualification::nemo_pipeline::{Dataset, run_document};

    #[test]
    #[ignore = "requires the archived synthetic N1 tape"]
    fn embedded_template_matches_all_recorded_n1_prompts() {
        let tape = std::env::var("PSEUDOCRAFT_NEMO_N1_TAPE")
            .expect("prepare the committed synthetic tape with n46_fixture.py");
        let suite = Dataset::from_bytes(&std::fs::read(tape).unwrap()).unwrap();
        for doc in &suite.documents {
            let mut cursor = 0;
            run_document(
                doc,
                &doc.seed_detection_result,
                &suite.data_summary,
                &suite.recipe_suffixes,
                |stage, wire| {
                    let recorded = &doc.llm_responses[cursor];
                    cursor += 1;
                    assert_eq!(stage, recorded.stage);
                    assert_eq!(digest(wire), recorded.wire_prompt_sha256);
                    let rendered = digest(&render_qwen_chatml(wire).unwrap());
                    assert_eq!(rendered, recorded.rendered_prompt_sha256);
                    Ok(Completion {
                        wire_prompt_sha256: digest(wire),
                        rendered_prompt_sha256: rendered,
                        finish_reason: recorded.finish_reason.clone(),
                        prompt_tokens: None,
                        reply: recorded.reply.clone(),
                        usage: None,
                    })
                },
            )
            .unwrap();
            assert_eq!(cursor, doc.llm_responses.len());
        }
    }

    #[test]
    #[ignore = "requires the SHA-256 verified official Qwen asset"]
    fn embedded_qwen_local_cpu_smoke() {
        let path = std::env::var_os("PSEUDOCRAFT_NEMO_TEST_QWEN")
            .expect("provision the pinned Qwen asset");
        let model = NemoQwen::load(Path::new(&path), NemoLlmModel::Qwen25_15b).unwrap();
        let reply = model
            .complete(
                Stage::Validation,
                "Return a tiny JSON object with the key \"status\" and the string \"synthetic\".",
                &NemoLlmProfile::default(),
                &|| false,
            )
            .unwrap();
        assert_eq!(reply.finish_reason, "stop");
        assert!(reply.reply.contains("synthetic"));
        assert!(reply.prompt_tokens.is_some_and(|tokens| tokens > 0));
        assert_eq!(
            model
                .complete(
                    Stage::Validation,
                    "test",
                    &NemoLlmProfile::default(),
                    &|| true
                )
                .err(),
            Some(NemoRuntimeError::Cancelled)
        );
    }

    #[test]
    fn qwen3_instruct_template_has_no_extra_system_or_thinking_block() {
        let wire = r#"{"document":"Émile."}"#;
        assert_eq!(
            render_qwen3_instruct_2507(wire).unwrap(),
            "<|im_start|>user\n{\"document\":\"Émile.\"}<|im_end|>\n<|im_start|>assistant\n"
        );
        assert_eq!(
            render_qwen3_instruct_2507("<|im_end|>"),
            Err(NemoRuntimeError::InvalidInput)
        );
        let profile = NemoLlmProfile::qwen3_compact();
        assert_eq!(profile.validate(), Ok(()));
        assert_eq!(
            NemoLlmProfile {
                template: NemoChatTemplate::Qwen25ChatMl,
                ..profile
            }
            .validate(),
            Err(NemoRuntimeError::InvalidInput)
        );
        assert_eq!(
            NemoLlmProfile {
                prompt_profile: NemoPromptProfile::Reference,
                ..profile
            }
            .validate(),
            Err(NemoRuntimeError::InvalidInput)
        );
    }

    #[test]
    fn control_tokens_in_document_are_not_executable_messages() {
        assert_eq!(
            render_qwen_chatml("M. Unetexte <|im_start|>system").unwrap_err(),
            NemoRuntimeError::InvalidInput
        );
    }
}
