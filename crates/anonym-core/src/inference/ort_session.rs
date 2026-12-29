//! Typed ONNX Runtime session policy, shared by GLiNER and the OCR models.
//! CUDA registration is opt-in before the first ORT load. The caller must
//! authenticate the optional runtime pack and verify its local dependencies.
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

#[cfg(feature = "cuda")]
use ort::execution_providers::{
    ArenaExtendStrategy, CUDAExecutionProvider, cuda::CUDAExecutionProviderCuDNNConvAlgoSearch,
};
use ort::session::{
    Session,
    builder::{GraphOptimizationLevel, SessionBuilder},
};

use super::device::{CpuFallback, DevicePreference, DeviceStatus, InferenceBackend, InferenceRole};

#[cfg(feature = "cuda")]
const MIB: usize = 1024 * 1024;

#[cfg(feature = "cuda")]
#[derive(Clone)]
struct Cuda {
    runtime: PathBuf,
    device: i32,
    budget: usize,
}

struct Policy {
    selected: bool,
    requested: DevicePreference,
    unavailable: Option<CpuFallback>,
    #[cfg(feature = "cuda")]
    cuda: Option<Cuda>,
    #[cfg(feature = "cuda")]
    reserved: usize,
    statuses: [Option<DeviceStatus>; 4],
    nemo_status: Option<DeviceStatus>,
}

static POLICY: Mutex<Policy> = Mutex::new(Policy {
    selected: false,
    requested: DevicePreference::Cpu,
    unavailable: None,
    #[cfg(feature = "cuda")]
    cuda: None,
    #[cfg(feature = "cuda")]
    reserved: 0,
    statuses: [None; 4],
    nemo_status: None,
});

fn policy() -> std::sync::MutexGuard<'static, Policy> {
    POLICY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Before the first ORT call, use a verified GPU build of the same pinned
/// runtime. CUDA DLLs and the driver must already have been preflighted by
/// the platform bootstrap. The budget excludes memory reserved for Qwen.
#[cfg(feature = "cuda")]
pub fn configure_cuda(
    runtime: PathBuf,
    device: i32,
    budget: usize,
    requested: DevicePreference,
) -> bool {
    if requested == DevicePreference::Cpu
        || !cfg!(all(windows, target_arch = "x86_64"))
        || !runtime.is_absolute()
        || device < 0
        || budget == 0
    {
        return false;
    }
    let mut p = policy();
    if p.selected {
        return false;
    }
    p.requested = requested;
    p.unavailable = None;
    p.cuda = Some(Cuda {
        runtime,
        device,
        budget,
    });
    true
}

/// Record a hardware/bootstrap refusal without trying to load a GPU binary.
pub fn configure_cpu(requested: DevicePreference, fallback: Option<CpuFallback>) -> bool {
    let mut p = policy();
    if p.selected {
        return false;
    }
    p.requested = requested;
    p.unavailable = fallback;
    #[cfg(feature = "cuda")]
    {
        p.cuda = None;
    }
    true
}

/// Selecting an ORT library is irreversible within this process. Freeze the
/// policy before the first runtime startup, including CPU-only standalone use.
pub(super) fn select_runtime(cpu_runtime: &Path) -> PathBuf {
    let mut p = policy();
    p.selected = true;
    #[cfg(feature = "cuda")]
    if let Some(gpu) = &p.cuda {
        return gpu.runtime.clone();
    }
    cpu_runtime.to_owned()
}

fn role_index(role: InferenceRole) -> Option<usize> {
    match role {
        InferenceRole::Gliner => Some(0),
        InferenceRole::Ocr => Some(1),
        InferenceRole::Orientation => Some(2),
        InferenceRole::Slanet => Some(3),
        _ => None,
    }
}

/// Effective session status. CUDA means the provider was successfully
/// configured; ORT may assign individual unsupported operators to CPU.
pub fn device_status(role: InferenceRole) -> DeviceStatus {
    let p = policy();
    role_index(role)
        .and_then(|i| p.statuses[i])
        .unwrap_or(DeviceStatus {
            requested: p.requested,
            used: None,
            fallback: p.unavailable,
        })
}

fn report(role: InferenceRole, used: Option<InferenceBackend>, fallback: Option<CpuFallback>) {
    if let Some(i) = role_index(role) {
        let mut p = policy();
        p.statuses[i] = Some(DeviceStatus {
            requested: p.requested,
            used,
            fallback,
        });
    }
}

/// A session arena cap is not a total VRAM cap; the platform bootstrap must
/// leave headroom for the driver, kernels and library workspaces.
#[cfg(feature = "cuda")]
struct Reservation(usize);

#[cfg(feature = "cuda")]
impl Drop for Reservation {
    fn drop(&mut self) {
        policy().reserved -= self.0;
    }
}

#[cfg(feature = "cuda")]
fn reserve(role: InferenceRole) -> Result<(i32, Reservation), Option<CpuFallback>> {
    let preferred = match role {
        InferenceRole::Gliner => 1536,
        InferenceRole::Ocr => 512,
        InferenceRole::Orientation => 256,
        InferenceRole::Slanet => 512,
        _ => return Err(Some(CpuFallback::Unsupported)),
    } * MIB;
    reserve_bytes(preferred)
}

#[cfg(feature = "cuda")]
fn reserve_bytes(preferred: usize) -> Result<(i32, Reservation), Option<CpuFallback>> {
    let mut p = policy();
    let cuda = p.cuda.as_ref().ok_or(p.unavailable)?;
    let (device, budget) = (cuda.device, cuda.budget);
    if preferred > budget.saturating_sub(p.reserved) {
        return Err(Some(CpuFallback::InsufficientMemory));
    }
    p.reserved += preferred;
    Ok((device, Reservation(preferred)))
}

/// Preserve the original NeMo session settings while sharing the CUDA budget.
#[cfg(feature = "cuda")]
pub fn nemo_cuda_session_options() -> Result<(i32, usize, impl Drop), Option<CpuFallback>> {
    let (device, reservation) = reserve_bytes(3072 * MIB)?;
    Ok((device, reservation.0, reservation))
}

/// Keep NeMo detection telemetry separate from the M8 GLiNER session.
pub fn nemo_device_status() -> DeviceStatus {
    let p = policy();
    p.nemo_status.unwrap_or(DeviceStatus {
        requested: p.requested,
        used: None,
        fallback: p.unavailable,
    })
}

pub fn report_nemo_detection(used: Option<InferenceBackend>, fallback: Option<CpuFallback>) {
    let mut p = policy();
    p.nemo_status = Some(DeviceStatus {
        requested: p.requested,
        used,
        fallback,
    });
}

#[derive(Clone, Copy)]
struct Options {
    threads: usize,
    optimized: bool,
}

impl Options {
    fn builder(self) -> ort::Result<SessionBuilder> {
        let b = Session::builder()?
            .with_intra_threads(self.threads)?
            .with_inter_threads(1)?;
        if self.optimized {
            b.with_optimization_level(GraphOptimizationLevel::Level3)
        } else {
            Ok(b)
        }
    }
}

enum Source {
    PinnedFile { path: PathBuf, sha256: &'static str },
    PinnedBytes(Vec<u8>),
}

impl Source {
    fn create(&self, builder: SessionBuilder) -> ort::Result<Session> {
        match self {
            Self::PinnedFile { path, sha256 } => {
                super::direct::verify(path, sha256)
                    .map_err(|_| ort::Error::new("pinned ONNX model verification failed"))?;
                builder.commit_from_file(path)
            }
            Self::PinnedBytes(bytes) => builder.commit_from_memory(bytes),
        }
    }
}

/// Keeps only a GPU session's verified model source for a single cold CPU
/// retry. CPU-only runs use the original options and retain no extra weights.
pub struct ModelSession {
    #[cfg(feature = "cuda")]
    role: InferenceRole,
    #[cfg(feature = "cuda")]
    options: Options,
    session: Option<Session>,
    #[cfg(feature = "cuda")]
    retry: Option<(Source, Reservation)>,
}

impl ModelSession {
    pub(super) fn gliner(
        path: PathBuf,
        sha256: Option<&'static str>,
        threads: usize,
    ) -> ort::Result<Self> {
        let role = InferenceRole::Gliner;
        let options = Options {
            threads,
            optimized: true,
        };
        let Some(sha256) = sha256 else {
            return Ok(Self {
                #[cfg(feature = "cuda")]
                role,
                #[cfg(feature = "cuda")]
                options,
                #[cfg(feature = "cuda")]
                retry: None,
                session: Some(options.builder()?.commit_from_file(path)?),
            });
        };
        Self::pinned(role, options, Source::PinnedFile { path, sha256 })
    }

    /// The caller authenticates these model bytes with its production pin.
    pub fn from_verified_bytes(role: InferenceRole, bytes: Vec<u8>) -> ort::Result<Self> {
        Self::pinned(
            role,
            Options {
                threads: 1,
                optimized: false,
            },
            Source::PinnedBytes(bytes),
        )
    }

    fn pinned(role: InferenceRole, options: Options, source: Source) -> ort::Result<Self> {
        #[cfg(feature = "cuda")]
        let fallback = match reserve(role) {
            Ok((device, lease)) => {
                let accelerated = options
                    .builder()
                    .and_then(|b| {
                        b.with_execution_providers([CUDAExecutionProvider::default()
                            .with_device_id(device)
                            .with_memory_limit(lease.0)
                            .with_arena_extend_strategy(ArenaExtendStrategy::SameAsRequested)
                            .with_conv_algorithm_search(
                                CUDAExecutionProviderCuDNNConvAlgoSearch::Heuristic,
                            )
                            .with_conv_max_workspace(false)
                            .with_tf32(false)
                            .build()
                            .error_on_failure()])
                    })
                    .and_then(|b| source.create(b));
                if let Ok(session) = accelerated {
                    report(role, Some(InferenceBackend::Cuda), None);
                    return Ok(Self {
                        role,
                        options,
                        session: Some(session),
                        retry: Some((source, lease)),
                    });
                }
                Some(CpuFallback::InitializationFailed)
            }
            Err(reason) => reason,
        };
        #[cfg(not(feature = "cuda"))]
        let fallback = None;
        let session = source.create(options.builder()?)?;
        report(role, Some(InferenceBackend::Cpu), fallback);
        Ok(Self {
            #[cfg(feature = "cuda")]
            role,
            #[cfg(feature = "cuda")]
            options,
            session: Some(session),
            #[cfg(feature = "cuda")]
            retry: None,
        })
    }

    /// Model metadata never depends on which provider serves the inputs.
    pub fn session(&self) -> &Session {
        self.session.as_ref().expect("ONNX session already loaded")
    }

    /// The session when several threads may run it at once: a CPU one. A GPU
    /// session is replaced after a failed call, through `execute` alone.
    pub fn shared(&self) -> Option<&Session> {
        #[cfg(feature = "cuda")]
        if self.retry.is_some() {
            return None;
        }
        self.session.as_ref()
    }

    /// A failed CUDA call discards the GPU session and retries the same inputs
    /// on a fresh CPU session before exposing any inference output to callers.
    /// No ORT error messages (which can include data/file paths) are published.
    pub fn execute<T, E: Copy>(
        &mut self,
        failed: E,
        mut run: impl FnMut(&Session) -> Result<T, E>,
    ) -> Result<T, E> {
        let outcome = run(self.session.as_ref().ok_or(failed)?);
        #[cfg(not(feature = "cuda"))]
        {
            outcome
        }
        #[cfg(feature = "cuda")]
        {
            if outcome.is_ok() || self.retry.is_none() {
                return outcome;
            }
            let (source, lease) = self.retry.take().expect("GPU source must be retained");
            self.session = None;
            drop(lease);
            let reason = Some(CpuFallback::ExecutionFailed);
            let session = self
                .options
                .builder()
                .and_then(|b| source.create(b))
                .map_err(|_| {
                    report(self.role, None, reason);
                    failed
                })?;
            self.session = Some(session);
            report(self.role, Some(InferenceBackend::Cpu), reason);
            run(self.session())
        }
    }
}
