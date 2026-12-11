#[cfg(feature = "nemo-runtime")]
pub(crate) mod nemo_qwen;

use super::{ContextualValidator, MAX_ANSWER_BYTES, Response, Unavailable};
use llama_cpp_2::{
    context::params::LlamaContextParams,
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
    sampling::LlamaSampler,
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, Read},
    num::NonZeroU32,
    path::Path,
    sync::{Mutex, OnceLock, TryLockError},
    time::Duration,
};

const PINNED_BYTES: u64 = 1_117_320_736;
const PINNED_SHA256: &str = "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e";
const CONTEXT_TOKENS: u32 = 1536;
const MAX_TOKENS: usize = 240;
const THREADS: i32 = 4;
const GRAMMAR: &str = r#"
root ::= "{" ws "\"suggestions\"" ws ":" ws "[" ws item (ws "," ws item){0,2} ws "]" ws "}"
item ::= "{" ws "\"id\"" ws ":" ws [1-9] [0-9]? ws "," ws "\"sensitivity\"" ws ":" ws verdict ws "}"
verdict ::= sensitive | not-sensitive | uncertain
sensitive ::= "\"sensitive\"" ws cat ( "\"person\"" | "\"organization\"" | "\"location\"" ) ws decision "\"protect\""
not-sensitive ::= "\"not_sensitive\"" ws cat "null" ws decision "\"keep\""
uncertain ::= "\"uncertain\"" ws cat "null" ws decision ( "\"review\"" | "\"abstain\"" )
cat ::= "," ws "\"category\"" ws ":" ws
decision ::= "," ws "\"decision\"" ws ":" ws
ws ::= " "?
"#;

const AUGMENT_GRAMMAR: &str = r#"
root ::= "{" ws "\"candidates\"" ws ":" ws "[" ws ( item (ws "," ws item){0,3} )? ws "]" ws "}"
item ::= "{" ws "\"text\"" ws ":" ws string ws "," ws "\"category\"" ws ":" ws category ws "," ws "\"before\"" ws ":" ws string ws "," ws "\"after\"" ws ":" ws string ws "}"
category ::= "\"person\"" | "\"organization\"" | "\"location\""
string ::= "\"" ([^"\\\x00-\x1f] | "\\" ["\\/bfnrt])* "\""
ws ::= " "?
"#;

static BACKEND: OnceLock<Option<LlamaBackend>> = OnceLock::new();
static INFERENCE: Mutex<()> = Mutex::new(());

/// CPU-only runtime for the one approved model, loaded from a local verified
/// cache. No model download, shell execution, server or endpoint is available.
pub struct LocalContextualValidator {
    model: LlamaModel,
}

impl LocalContextualValidator {
    /// Whether this CPU supports the pinned native backend's instructions.
    pub fn supported() -> bool {
        supports_bundled_cpu()
    }

    pub fn load(path: &Path) -> Result<Self, Unavailable> {
        Self::load_pinned(path, PINNED_BYTES, PINNED_SHA256)
    }

    fn load_pinned(
        path: &Path,
        pinned_bytes: u64,
        pinned_sha256: &str,
    ) -> Result<Self, Unavailable> {
        if !Self::supported() {
            return Err(Unavailable);
        }
        Self::verify_file(path, pinned_bytes, pinned_sha256)?;
        let backend = backend()?;
        let params = LlamaModelParams::default().with_n_gpu_layers(0);
        let model = LlamaModel::load_from_file(backend, path, &params).map_err(|_| Unavailable)?;
        Ok(Self { model })
    }

    fn verify_file(path: &Path, pinned_bytes: u64, pinned_sha256: &str) -> Result<(), Unavailable> {
        // Require an ordinary single file at the application cache location.
        let metadata = path.symlink_metadata().map_err(|_| Unavailable)?;
        if !metadata.file_type().is_file() || metadata.len() != pinned_bytes {
            return Err(Unavailable);
        }
        let mut reader = BufReader::new(File::open(path).map_err(|_| Unavailable)?);
        let mut hasher = Sha256::new();
        let mut bytes = 0u64;
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let count = reader.read(&mut buffer).map_err(|_| Unavailable)?;
            if count == 0 {
                break;
            }
            bytes += count as u64;
            if bytes > pinned_bytes {
                return Err(Unavailable);
            }
            hasher.update(&buffer[..count]);
        }
        if bytes != pinned_bytes || format!("{:x}", hasher.finalize()) != pinned_sha256 {
            return Err(Unavailable);
        }
        Ok(())
    }
}

fn supports_bundled_cpu() -> bool {
    // Default x86 flags of the pinned, static upstream CPU backend.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("sse4.2")
            && std::is_x86_feature_detected!("avx")
            && std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("bmi2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("f16c")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        true
    }
}

fn backend() -> Result<&'static LlamaBackend, Unavailable> {
    BACKEND
        .get_or_init(|| {
            let mut backend = LlamaBackend::init().ok()?;
            backend.void_logs();
            Some(backend)
        })
        .as_ref()
        .ok_or(Unavailable)
}

impl LocalContextualValidator {
    fn generate<T: serde::de::DeserializeOwned>(
        &self,
        prompt: &str,
        specification: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, Unavailable> {
        let _one_context = loop {
            if cancelled() {
                return Err(Unavailable);
            }
            match INFERENCE.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
                Err(TryLockError::Poisoned(_)) => return Err(Unavailable),
            }
        };
        let backend = backend()?;
        let vocab = self.model.vocab();
        let tokens = vocab.tokenize(prompt.as_bytes(), false, true);
        if tokens.is_empty() || tokens.len() + MAX_TOKENS >= CONTEXT_TOKENS as usize {
            return Err(Unavailable);
        }
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(CONTEXT_TOKENS))
            .with_n_batch(CONTEXT_TOKENS)
            .with_n_threads(THREADS)
            .with_n_threads_batch(THREADS);
        let mut context = self
            .model
            .new_context(backend, params)
            .map_err(|_| Unavailable)?;
        let mut batch = LlamaBatch::new(tokens.len(), 1);
        for (index, token) in tokens.iter().copied().enumerate() {
            batch
                .add(token, index as i32, &[0], index + 1 == tokens.len())
                .map_err(|_| Unavailable)?;
        }
        if cancelled() {
            return Err(Unavailable);
        }
        context.decode(&mut batch).map_err(|_| Unavailable)?;
        let grammar =
            LlamaSampler::grammar(&self.model, specification, "root").map_err(|_| Unavailable)?;
        let mut sampler = LlamaSampler::chain_simple([grammar, LlamaSampler::greedy()]);
        let mut result = Vec::new();
        for index in tokens.len()..tokens.len() + MAX_TOKENS {
            if cancelled() {
                return Err(Unavailable);
            }
            let token = sampler.sample(&context, -1);
            if vocab.is_eog(token) {
                break;
            }
            result.extend(vocab.token_to_piece(token, false, None));
            if result.len() > MAX_ANSWER_BYTES {
                return Err(Unavailable);
            }
            if result.last() == Some(&b'}') && serde_json::from_slice::<T>(&result).is_ok() {
                return String::from_utf8(result).map_err(|_| Unavailable);
            }
            batch.clear();
            batch
                .add(token, index as i32, &[0], true)
                .map_err(|_| Unavailable)?;
            context.decode(&mut batch).map_err(|_| Unavailable)?;
        }
        Err(Unavailable)
    }
}

impl ContextualValidator for LocalContextualValidator {
    fn complete(&self, prompt: &str) -> Result<String, Unavailable> {
        self.complete_cancellable(prompt, &|| false)
    }

    fn complete_cancellable(
        &self,
        prompt: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, Unavailable> {
        self.generate::<Response>(prompt, GRAMMAR, cancelled)
    }
}

impl crate::txt::augmentation::AugmentationValidator for LocalContextualValidator {
    fn find_candidates(&self, prompt: &str) -> Result<String, Unavailable> {
        self.find_candidates_cancellable(prompt, &|| false)
    }

    fn find_candidates_cancellable(
        &self,
        prompt: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, Unavailable> {
        self.generate::<crate::txt::augmentation::Response>(prompt, AUGMENT_GRAMMAR, cancelled)
    }
}
