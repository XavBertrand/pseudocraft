use super::worker::{self, CudaWorker, Task};
#[cfg(feature = "nemo-runtime")]
pub(crate) mod nemo_qwen;

use super::{ContextualValidator, MAX_ANSWER_BYTES, Response, Unavailable};
use crate::inference::device::{CpuFallback, DevicePreference, DeviceStatus, InferenceBackend};
use llama_cpp_2::{
    context::params::LlamaContextParams,
    list_llama_ggml_backend_devices,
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
    path::{Path, PathBuf},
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

/// Inference runtime for the same approved GGUF and independent validator roles.
/// The built-in CPU backend has no CUDA dependency; GPU is an optional,
/// independently pinned local worker with no sockets or shell execution.
pub struct LocalContextualValidator {
    runtime: Runtime,
    status: Mutex<DeviceStatus>,
}

enum Runtime {
    Cpu(NativeModel),
    Auto(Box<Mutex<AutoRuntime>>),
}

struct AutoRuntime {
    model: PathBuf,
    worker: PathBuf,
    memory_budget_bytes: u64,
    cuda_ordinal: Option<u32>,
    gpu: Option<CudaWorker>,
    cpu: Option<NativeModel>,
    fallback: Option<CpuFallback>,
}

struct NativeModel {
    model: LlamaModel,
}

impl LocalContextualValidator {
    /// Whether this CPU supports the pinned native backend's instructions.
    pub fn supported() -> bool {
        supports_bundled_cpu()
    }

    pub fn load(path: &Path) -> Result<Self, Unavailable> {
        let model = NativeModel::load_cpu(path)?;
        Ok(Self {
            runtime: Runtime::Cpu(model),
            status: Mutex::new(DeviceStatus::cpu(DevicePreference::Cpu, None)),
        })
    }

    /// The caller must pass the absolute worker path from the integrity-verified
    /// optional runtime pack, never from document content, PATH or user input.
    pub fn load_cuda_worker(
        model: &Path,
        verified_worker: &Path,
        memory_budget_bytes: u64,
    ) -> Result<Self, Unavailable> {
        Self::load_cuda_worker_on_device(model, verified_worker, memory_budget_bytes, None)
    }

    /// Select the driver's zero-based CUDA ordinal when the device is shared
    /// with other sessions. The caller must not pass a remapped ordinal from
    /// a different CUDA visibility environment.
    pub fn load_cuda_worker_on_device(
        model: &Path,
        verified_worker: &Path,
        memory_budget_bytes: u64,
        cuda_ordinal: Option<u32>,
    ) -> Result<Self, Unavailable> {
        if !cfg!(feature = "cuda")
            || !Self::supported()
            || !model.is_absolute()
            || !verified_worker.is_absolute()
        {
            return Err(Unavailable);
        }
        Ok(Self {
            runtime: Runtime::Auto(Box::new(Mutex::new(AutoRuntime {
                model: model.to_owned(),
                worker: verified_worker.to_owned(),
                memory_budget_bytes,
                cuda_ordinal,
                gpu: None,
                cpu: None,
                fallback: None,
            }))),
            status: Mutex::new(DeviceStatus::waiting(DevicePreference::Auto)),
        })
    }

    pub fn backend_status(&self) -> DeviceStatus {
        *self
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_status(&self, status: DeviceStatus) {
        *self
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
    }

    fn generate<T: serde::de::DeserializeOwned>(
        &self,
        task: Task,
        prompt: &str,
        specification: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, Unavailable> {
        let Runtime::Auto(state) = &self.runtime else {
            let Runtime::Cpu(cpu) = &self.runtime else {
                unreachable!()
            };
            return cpu.generate::<T>(prompt, specification, cancelled);
        };
        let mut state = lock_cancellable(state, cancelled)?;
        if state.gpu.is_none() && state.fallback.is_none() {
            match CudaWorker::spawn(
                &state.model,
                &state.worker,
                state.memory_budget_bytes,
                state.cuda_ordinal,
                cancelled,
            ) {
                Ok(worker) => state.gpu = Some(worker),
                Err(_) if cancelled() => return Err(Unavailable),
                Err(reason) => state.fallback = Some(reason),
            }
        }
        if let Some(worker) = state.gpu.as_mut() {
            match worker.generate(task, prompt, cancelled) {
                Ok(response) if serde_json::from_str::<T>(&response).is_ok() => {
                    self.set_status(DeviceStatus {
                        requested: DevicePreference::Auto,
                        used: Some(InferenceBackend::Cuda),
                        fallback: None,
                    });
                    return Ok(response);
                }
                _ => {
                    // Kill and reap the GPU subprocess before any CPU replay.
                    state.gpu.take();
                    if cancelled() {
                        return Err(Unavailable);
                    }
                    state.fallback = Some(CpuFallback::ExecutionFailed);
                }
            }
        }
        if cancelled() {
            return Err(Unavailable);
        }
        if state.cpu.is_none() {
            state.cpu = Some(NativeModel::load_cpu(&state.model)?);
        }
        self.set_status(DeviceStatus::cpu(DevicePreference::Auto, state.fallback));
        state
            .cpu
            .as_ref()
            .ok_or(Unavailable)?
            .generate::<T>(prompt, specification, cancelled)
    }
}

impl NativeModel {
    fn load_cpu(path: &Path) -> Result<Self, Unavailable> {
        Self::load_pinned(path, PINNED_BYTES, PINNED_SHA256)
    }

    fn load_pinned(
        path: &Path,
        pinned_bytes: u64,
        pinned_sha256: &str,
    ) -> Result<Self, Unavailable> {
        if !supports_bundled_cpu() {
            return Err(Unavailable);
        }
        Self::verify_file(path, pinned_bytes, pinned_sha256)?;
        let params = LlamaModelParams::default().with_n_gpu_layers(0);
        let model =
            LlamaModel::load_from_file(backend()?, path, &params).map_err(|_| Unavailable)?;
        Ok(Self { model })
    }

    fn load_cuda(path: &Path, budget: u64, ordinal: Option<u32>) -> Result<Self, CpuFallback> {
        Self::load_cuda_pinned(path, budget, ordinal, PINNED_BYTES, PINNED_SHA256, 64, 29)
    }

    fn load_cuda_pinned(
        path: &Path,
        budget: u64,
        ordinal: Option<u32>,
        pinned_bytes: u64,
        pinned_sha256: &str,
        per_layer_mib: u64,
        max_layers: u64,
    ) -> Result<Self, CpuFallback> {
        if !supports_bundled_cpu() {
            return Err(CpuFallback::Unsupported);
        }
        let backend = backend().map_err(|_| CpuFallback::InitializationFailed)?;
        if !backend.supports_gpu_offload() {
            return Err(CpuFallback::DriverUnavailable);
        }
        let device = list_llama_ggml_backend_devices()
            .into_iter()
            .filter(|device| {
                device.backend == "CUDA"
                    && ordinal.is_none_or(|id| {
                        device
                            .name
                            .strip_prefix("CUDA")
                            .and_then(|n| n.parse().ok())
                            == Some(id)
                    })
            })
            .max_by_key(|device| device.memory_free)
            .ok_or(CpuFallback::DriverUnavailable)?;
        let layers = cuda_layers_for(
            budget.min(device.memory_free as u64),
            per_layer_mib,
            max_layers,
        )
        .ok_or(CpuFallback::InsufficientMemory)?;
        Self::verify_file(path, pinned_bytes, pinned_sha256)
            .map_err(|_| CpuFallback::InitializationFailed)?;
        let params = LlamaModelParams::default()
            .with_n_gpu_layers(layers)
            .with_devices(&[device.index])
            .map_err(|_| CpuFallback::InitializationFailed)?;
        let model = LlamaModel::load_from_file(backend, path, &params)
            .map_err(|_| CpuFallback::InitializationFailed)?;
        let runtime = Self { model };
        // Prove the selected device can initialize and decode a small synthetic
        // prefill with the very same context parameters, before any real input.
        let mut context = runtime
            .model
            .new_context(backend, context_params())
            .map_err(|_| CpuFallback::InitializationFailed)?;
        let tokens = runtime.model.vocab().tokenize(b"Test", false, true);
        let token = *tokens.first().ok_or(CpuFallback::InitializationFailed)?;
        let mut batch = LlamaBatch::new(1, 1);
        batch
            .add(token, 0, &[0], true)
            .map_err(|_| CpuFallback::InitializationFailed)?;
        context
            .decode(&mut batch)
            .map_err(|_| CpuFallback::InitializationFailed)?;
        drop(context);
        Ok(runtime)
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

fn lock_cancellable<'a, T>(
    lock: &'a Mutex<T>,
    cancelled: &dyn Fn() -> bool,
) -> Result<std::sync::MutexGuard<'a, T>, Unavailable> {
    loop {
        if cancelled() {
            return Err(Unavailable);
        }
        match lock.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
            Err(TryLockError::Poisoned(_)) => return Err(Unavailable),
        }
    }
}

fn context_params() -> LlamaContextParams {
    LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(CONTEXT_TOKENS))
        .with_n_batch(CONTEXT_TOKENS)
        .with_n_threads(THREADS)
        .with_n_threads_batch(THREADS)
}

fn cuda_layers_for(bytes: u64, per_layer_mib: u64, max_layers: u64) -> Option<u32> {
    // Budget bounded independently by the verified free-memory probe and the
    // worker's live CUDA free memory. NeMo retains its CPU KV-cache policy.
    const MIB: u64 = 1024 * 1024;
    const WORKSPACE: u64 = 768 * MIB;
    let layers = (bytes.saturating_sub(WORKSPACE) / (per_layer_mib * MIB)).min(max_layers);
    (layers > 0).then_some(layers as u32)
}

impl NativeModel {
    fn generate<T: serde::de::DeserializeOwned>(
        &self,
        prompt: &str,
        specification: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, Unavailable> {
        let _one_context = lock_cancellable(&INFERENCE, cancelled)?;
        let backend = backend()?;
        let vocab = self.model.vocab();
        let tokens = vocab.tokenize(prompt.as_bytes(), false, true);
        if tokens.is_empty() || tokens.len() + MAX_TOKENS >= CONTEXT_TOKENS as usize {
            return Err(Unavailable);
        }
        let mut context = self
            .model
            .new_context(backend, context_params())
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
        self.generate::<Response>(Task::Validation, prompt, GRAMMAR, cancelled)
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
        self.generate::<crate::txt::augmentation::Response>(
            Task::Augmentation,
            prompt,
            AUGMENT_GRAMMAR,
            cancelled,
        )
    }
}

/// Entry point of the independently built worker. Protocol is private and
/// over caller-owned anonymous pipes; do not expose this as a user-facing CLI.
pub fn run_cuda_worker(
    model: &Path,
    memory_budget_bytes: u64,
    cuda_ordinal: Option<u32>,
    mut input: impl Read,
    mut output: impl std::io::Write,
) -> std::io::Result<()> {
    worker::handshake(&mut input)?;
    let runtime = NativeModel::load_cuda(model, memory_budget_bytes, cuda_ordinal);
    worker::write_response(
        &mut output,
        worker::ready_token(runtime.as_ref().map(|_| ()).map_err(|&e| e)),
    )?;
    let Ok(runtime) = runtime else {
        return Ok(());
    };
    loop {
        let request = match worker::read_request(&mut input) {
            Ok(payload) => payload,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        };
        let (task, prompt) = request
            .split_first()
            .ok_or(std::io::ErrorKind::InvalidData)?;
        let prompt = std::str::from_utf8(prompt).map_err(|_| std::io::ErrorKind::InvalidData)?;
        let answer = match *task {
            1 => runtime.generate::<Response>(prompt, GRAMMAR, &|| false),
            2 => runtime.generate::<crate::txt::augmentation::Response>(
                prompt,
                AUGMENT_GRAMMAR,
                &|| false,
            ),
            _ => return Err(std::io::ErrorKind::InvalidData.into()),
        };
        let mut payload = vec![0];
        if let Ok(answer) = answer {
            payload[0] = 1;
            payload.extend_from_slice(answer.as_bytes());
        }
        worker::write_response(&mut output, &payload)?;
    }
}

/// NeMo uses its existing local completion implementation in the isolated
/// CUDA build itself. Never pass weights, grammars or credentials over IPC.
#[cfg(feature = "nemo-runtime")]
#[doc(hidden)]
pub fn run_nemo_cuda_worker(
    model: &Path,
    memory_budget_bytes: u64,
    cuda_ordinal: Option<u32>,
    kind: crate::nemo_runtime::NemoLlmModel,
    mut input: impl Read,
    mut output: impl std::io::Write,
) -> std::io::Result<()> {
    use crate::nemo_runtime::{NemoLlmProfile, NemoRuntimeError};
    use nemo_gliner2_qualification::nemo_wire::Stage;
    worker::handshake(&mut input)?;
    let runtime = nemo_qwen::NemoQwen::load_cuda(model, kind, memory_budget_bytes, cuda_ordinal);
    worker::write_response(
        &mut output,
        worker::ready_token(runtime.as_ref().map(|_| ()).map_err(|&err| err)),
    )?;
    let Ok(runtime) = runtime else {
        return Ok(());
    };
    loop {
        let request = match worker::read_nemo_request(&mut input) {
            Ok(request) => request,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        };
        let (stage, profile, prompt): (Stage, NemoLlmProfile, String) =
            serde_json::from_slice(&request).map_err(|_| std::io::ErrorKind::InvalidData)?;
        // Request metadata is typed and restricted to the same pinned model.
        let result = if profile.model != kind || profile.validate().is_err() {
            Err(NemoRuntimeError::InvalidInput)
        } else {
            runtime.complete(stage, &prompt, &profile, &|| false)
        };
        let response = serde_json::to_vec(&result).map_err(|_| std::io::ErrorKind::InvalidData)?;
        worker::write_nemo_response(&mut output, &response)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuda_layers_for_test(bytes: u64) -> Option<u32> {
        cuda_layers_for(bytes, 64, 29)
    }

    #[cfg(not(feature = "cuda"))]
    #[test]
    fn cpu_only_build_refuses_gpu_worker_before_loading_anything() {
        let absolute = std::env::temp_dir().join("must-not-be-opened");
        assert!(
            LocalContextualValidator::load_cuda_worker_on_device(&absolute, &absolute, 1, Some(0))
                .is_err()
        );
    }

    #[test]
    fn memory_budget_keeps_workspace_and_bounds_pinned_layer_count() {
        let mib = 1024 * 1024;
        assert_eq!(cuda_layers_for_test(0), None);
        assert_eq!(cuda_layers_for_test(831 * mib), None);
        assert_eq!(cuda_layers_for_test(832 * mib), Some(1));
        assert_eq!(cuda_layers_for_test(1536 * mib), Some(12));
        assert_eq!(cuda_layers_for_test(u64::MAX), Some(29));
    }
}
