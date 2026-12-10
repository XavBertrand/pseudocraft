#[cfg(all(windows, target_arch = "x86_64"))]
use super::model_cache::AcceleratorPack;
use super::{State, cuda_driver, model_cache, model_preferences::ModelPreferences};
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
    #[cfg(all(windows, target_arch = "x86_64"))]
    _onnx: Option<(cuda_driver::LoadedDlls, model_cache::VerifiedAccelerator)>,
    qwen: Option<Qwen>,
}

struct Qwen {
    pack: model_cache::VerifiedAccelerator,
    budget: u64,
    ordinal: u32,
}

impl Runtime {
    // Must run before model provisioning or any ORT session. Never downloads:
    // first-time packs are provisioned in the background for the next launch.
    pub(super) fn select(probe: cuda_driver::ProbeStatus, settings: ModelPreferences) -> Self {
        let adapter = match probe {
            cuda_driver::ProbeStatus::Available { adapter } => adapter,
            probe => {
                let reason = match probe {
                    cuda_driver::ProbeStatus::Unavailable { reason } => Some(reason),
                    _ => None,
                };
                ort_session::configure_cpu(settings.inference_device, reason);
                return Self::default();
            }
        };
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        {
            let _ = adapter;
            ort_session::configure_cpu(settings.inference_device, Some(CpuFallback::Unsupported));
            Self::default()
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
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
                if !ort_session::configure_cuda(candidate, adapter.ordinal, budget) {
                    return Err(CpuFallback::InitializationFailed);
                }
                Ok((libs, pack))
            })()
            .map_err(|reason| {
                ort_session::configure_cpu(settings.inference_device, Some(reason));
                reason
            })
            .ok();
            Self { _onnx: onnx, qwen }
        }
    }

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
            state.model_preferences().is_some_and(|settings| {
                settings.inference_device == DevicePreference::Auto
                    && settings.automatic_downloads
                    && (role != model_cache::AcceleratorPack::CudaQwen
                        || settings.needs_contextual_model())
            })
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
        let probe = self.accelerator_probe.get().copied().unwrap_or_default();
        let requested = if probe == cuda_driver::ProbeStatus::ForcedCpu {
            DevicePreference::Cpu
        } else {
            DevicePreference::Auto
        };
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
        #[cfg(feature = "local-llm")]
        if let Ok(model) = self.contextual_validator.try_lock()
            && let Some(model) = model.as_ref()
        {
            let current = model.backend_status();
            return if current.requested == DevicePreference::Cpu
                && requested == DevicePreference::Auto
            {
                DeviceStatus::cpu(requested, reason)
            } else {
                current
            };
        }
        DeviceStatus {
            requested,
            used: None,
            fallback: reason,
        }
    }
}
