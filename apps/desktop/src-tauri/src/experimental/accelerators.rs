use super::State;
#[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
use super::model_cache::AcceleratorPack;
#[cfg(feature = "cuda")]
use super::{cuda_driver, model_cache, model_preferences::ModelPreferences};
use anonym_core::inference::{
    device::{CpuFallback, DevicePreference, DeviceStatus, InferenceRole},
    ort_session,
};
#[cfg(feature = "local-llm")]
use anonym_core::txt::contextual::{LocalContextualValidator, Unavailable};
#[cfg(feature = "local-llm")]
use std::path::Path;

#[derive(Default)]
pub(super) struct Runtime {
    #[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
    _onnx: Option<(cuda_driver::LoadedDlls, model_cache::VerifiedAccelerator)>,
    #[cfg(feature = "cuda")]
    qwen: Option<Qwen>,
    requested: DevicePreference,
}

#[cfg(feature = "cuda")]
struct Qwen {
    pack: model_cache::VerifiedAccelerator,
    budget: u64,
    ordinal: u32,
}

impl Runtime {
    // Must run before model provisioning or any ORT session. Never downloads:
    // first-time packs are provisioned in the background for the next launch.
    #[cfg(feature = "cuda")]
    pub(super) fn select(probe: cuda_driver::ProbeStatus, settings: ModelPreferences) -> Self {
        let adapter = match probe {
            cuda_driver::ProbeStatus::Available { adapter } => adapter,
            probe => {
                let reason = match probe {
                    cuda_driver::ProbeStatus::Unavailable { reason } => Some(reason),
                    _ => None,
                };
                ort_session::configure_cpu(settings.inference_device, reason);
                return Self {
                    requested: settings.inference_device,
                    ..Self::default()
                };
            }
        };
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        {
            let _ = adapter;
            ort_session::configure_cpu(settings.inference_device, Some(CpuFallback::Unsupported));
            Self {
                requested: settings.inference_device,
                ..Self::default()
            }
        }
        #[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
        {
            const GIB: usize = 1024 * 1024 * 1024;
            // Keep at least 2 GiB free for runtime overhead, OS/other programs
            // and transient scratch. Keep budgets disjoint between providers.
            let available = adapter.free_bytes.saturating_sub(2 * GIB);
            let budget = if available >= 2 * GIB {
                available / 2
            } else {
                0
            };
            let qwen = (budget > 0)
                .then(|| {
                    let pack =
                        model_cache::accelerator(AcceleratorPack::CudaQwen, || false, |_, _| {})
                            .ok()?;
                    pack.path("pseudocraft-qwen-cuda-worker.exe")?;
                    Some(Qwen {
                        pack,
                        budget: budget as u64,
                        ordinal: adapter.ordinal as u32,
                    })
                })
                .flatten();
            let onnx = (|| {
                if budget == 0 {
                    return Err(CpuFallback::InsufficientMemory);
                }
                let pack = model_cache::accelerator(AcceleratorPack::CudaOnnx, || false, |_, _| {})
                    .map_err(|_| CpuFallback::MissingLibraries)?;
                let candidate = pack
                    .path("onnxruntime.dll")
                    .ok_or(CpuFallback::MissingLibraries)?;
                let libs =
                    cuda_driver::preload_ort(&pack).ok_or(CpuFallback::InitializationFailed)?;
                if !ort_session::configure_cuda(
                    candidate,
                    adapter.ordinal,
                    budget,
                    settings.inference_device,
                ) {
                    return Err(CpuFallback::InitializationFailed);
                }
                Ok((libs, pack))
            })()
            .inspect_err(|&reason| {
                ort_session::configure_cpu(settings.inference_device, Some(reason));
            })
            .ok();
            Self {
                _onnx: onnx,
                qwen,
                requested: settings.inference_device,
            }
        }
    }

    #[cfg(feature = "cuda")]
    pub(super) fn provision(
        state: &State,
        probe: cuda_driver::ProbeStatus,
        role: model_cache::AcceleratorPack,
    ) {
        if !matches!(probe, cuda_driver::ProbeStatus::Available { adapter } if adapter.free_bytes >= 4 * (1024 * 1024 * 1024))
        {
            return;
        }
        let allowed = || {
            let settings = state.model_preferences();
            settings.inference_device != DevicePreference::Cpu
                && settings.automatic_downloads
                && (role != model_cache::AcceleratorPack::CudaQwen
                    || settings.needs_contextual_model()
                    || settings.needs_nemo_llm())
        };
        if allowed() {
            let _ = model_cache::accelerator(role, allowed, |_, _| {});
        }
    }
}

impl State {
    #[cfg(feature = "local-llm")]
    pub(super) fn load_contextual_model(
        &self,
        path: &Path,
    ) -> Result<LocalContextualValidator, Unavailable> {
        #[cfg(feature = "cuda")]
        if let Some(qwen) = self.accelerators.get().and_then(|gpu| gpu.qwen.as_ref())
            && let Some(worker) = qwen.pack.path("pseudocraft-qwen-cuda-worker.exe")
            && let Ok(model) = LocalContextualValidator::load_cuda_worker_on_device(
                path,
                &worker,
                qwen.budget,
                Some(qwen.ordinal),
            )
        {
            return Ok(model);
        }
        LocalContextualValidator::load(path)
    }

    pub(super) fn device_reports(&self) -> [DeviceStatus; 5] {
        let qwen = self.qwen_device_report();
        [
            ort_session::device_status(InferenceRole::Gliner),
            ort_session::device_status(InferenceRole::Ocr),
            ort_session::device_status(InferenceRole::Orientation),
            ort_session::device_status(InferenceRole::Slanet),
            qwen,
        ]
    }

    fn qwen_device_report(&self) -> DeviceStatus {
        let (requested, reason) = self.qwen_policy();
        let settings = self.model_preferences();
        if settings.needs_nemo_model() && !settings.needs_nemo_llm() {
            return DeviceStatus {
                requested,
                used: None,
                fallback: None,
            };
        }
        if settings.needs_nemo_llm()
            && let Ok(status) = self.nemo_qwen_device.try_lock()
        {
            return status.unwrap_or(DeviceStatus {
                requested,
                used: None,
                fallback: reason,
            });
        }
        #[cfg(feature = "local-llm")]
        if let Ok(model) = self.contextual_validator.try_lock()
            && let Some(model) = model.as_ref()
        {
            let current = model.backend_status();
            return if current.requested == DevicePreference::Cpu
                && requested != DevicePreference::Cpu
            {
                DeviceStatus::cpu(requested, reason)
            } else {
                DeviceStatus {
                    requested,
                    ..current
                }
            };
        }
        DeviceStatus {
            requested,
            used: None,
            fallback: reason,
        }
    }

    fn qwen_policy(&self) -> (DevicePreference, Option<CpuFallback>) {
        #[cfg(feature = "cuda")]
        let probe = self.accelerator_probe.get().copied().unwrap_or_default();
        let requested = self
            .accelerators
            .get()
            .map_or(default_device(), |r| r.requested);
        #[cfg(feature = "cuda")]
        let reason = match probe {
            cuda_driver::ProbeStatus::Unavailable { reason } => Some(reason),
            cuda_driver::ProbeStatus::Available { .. }
                if self
                    .accelerators
                    .get()
                    .is_some_and(|runtime| runtime.qwen.is_none()) =>
            {
                Some(CpuFallback::MissingLibraries)
            }
            _ => None,
        };
        #[cfg(not(feature = "cuda"))]
        let reason = None;
        (requested, reason)
    }

    pub(super) fn nemo_detection_device(&self) -> DevicePreference {
        self.qwen_policy().0
    }

    #[cfg(not(test))]
    pub(super) fn nemo_qwen_backend(&self) -> anonym_core::nemo_runtime::NemoQwenBackend {
        #[cfg(feature = "cuda")]
        use anonym_core::nemo_runtime::NemoCudaWorker;
        use anonym_core::nemo_runtime::NemoQwenBackend;
        let (requested, fallback) = self.qwen_policy();
        #[cfg(feature = "cuda")]
        let cuda = self
            .accelerators
            .get()
            .and_then(|gpu| gpu.qwen.as_ref())
            .and_then(|qwen| {
                Some(NemoCudaWorker {
                    path: qwen.pack.path("pseudocraft-qwen-cuda-worker.exe")?,
                    memory_budget_bytes: qwen.budget,
                    cuda_ordinal: Some(qwen.ordinal),
                })
            });
        NemoQwenBackend {
            requested,
            #[cfg(feature = "cuda")]
            cuda,
            #[cfg(not(feature = "cuda"))]
            cuda: None,
            fallback,
        }
    }

    #[cfg(not(test))]
    pub(super) fn note_nemo_qwen_backend(&self, status: DeviceStatus) {
        if let Ok(mut report) = self.nemo_qwen_device.lock() {
            *report = Some(status);
        }
    }
}

fn default_device() -> DevicePreference {
    if cfg!(feature = "cuda") {
        DevicePreference::Auto
    } else {
        DevicePreference::Cpu
    }
}
