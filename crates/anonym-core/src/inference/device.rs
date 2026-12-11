//! Backend-neutral inference policy and status. Native loaders own platform
//! discovery; a candidate backend is not reported as used until it works.

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DevicePreference {
    #[default]
    Auto,
    Cpu,
    Cuda,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceBackend {
    Cpu,
    Cuda,
    Metal,
    CoreMl,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceRole {
    Gliner,
    Ocr,
    Orientation,
    Slanet,
    Qwen,
}

impl InferenceRole {
    /// Engine capability, not a claim that the backend is implemented or installed.
    pub const fn supports(self, backend: InferenceBackend) -> bool {
        match (self, backend) {
            (_, InferenceBackend::Cpu | InferenceBackend::Cuda) => true,
            (Self::Qwen, InferenceBackend::Metal) => true,
            (Self::Qwen, InferenceBackend::CoreMl) | (_, InferenceBackend::Metal) => false,
            (_, InferenceBackend::CoreMl) => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuFallback {
    Unsupported,
    DriverUnavailable,
    MissingLibraries,
    InsufficientMemory,
    InitializationFailed,
    ExecutionFailed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DeviceStatus {
    pub requested: DevicePreference,
    pub used: Option<InferenceBackend>,
    pub fallback: Option<CpuFallback>,
}

impl DeviceStatus {
    pub const fn waiting(requested: DevicePreference) -> Self {
        Self {
            requested,
            used: None,
            fallback: None,
        }
    }

    pub const fn cpu(requested: DevicePreference, fallback: Option<CpuFallback>) -> Self {
        Self {
            requested,
            used: Some(InferenceBackend::Cpu),
            fallback: match requested {
                DevicePreference::Cpu => None,
                DevicePreference::Auto | DevicePreference::Cuda => fallback,
            },
        }
    }
}

/// Reservation ledger shared by sessions on the same adapter. The caller
/// supplies a current free-byte observation from the native driver. Reservations
/// are conservative upper bounds, not measurements of actual device usage.
#[derive(Clone, Default)]
pub struct MemoryBudget(Arc<Mutex<u64>>);

#[must_use]
pub struct Reservation {
    reserved: u64,
    budget: MemoryBudget,
}

impl MemoryBudget {
    pub fn reserve(
        &self,
        estimate: u64,
        free_bytes: u64,
        headroom: u64,
    ) -> Result<Reservation, CpuFallback> {
        let mut reserved = self
            .0
            .lock()
            .map_err(|_| CpuFallback::InitializationFailed)?;
        let next = reserved
            .checked_add(estimate)
            .filter(|&next| estimate > 0 && next <= free_bytes.saturating_sub(headroom))
            .ok_or(CpuFallback::InsufficientMemory)?;
        *reserved = next;
        Ok(Reservation {
            reserved: estimate,
            budget: self.clone(),
        })
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if let Ok(mut reserved) = self.budget.0.lock() {
            *reserved -= self.reserved;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_request_from_effective_cpu_fallback() {
        let ready = DeviceStatus::cpu(DevicePreference::Auto, Some(CpuFallback::MissingLibraries));
        assert_eq!(ready.used, Some(InferenceBackend::Cpu));
        assert_eq!(ready.fallback, Some(CpuFallback::MissingLibraries));
        assert_eq!(DeviceStatus::waiting(DevicePreference::Auto).used, None);
        assert_eq!(
            DeviceStatus::cpu(DevicePreference::Cpu, Some(CpuFallback::MissingLibraries)).fallback,
            None
        );
    }

    #[test]
    fn backend_capabilities_differ_by_engine() {
        assert!(InferenceRole::Qwen.supports(InferenceBackend::Metal));
        assert!(!InferenceRole::Qwen.supports(InferenceBackend::CoreMl));
        assert!(InferenceRole::Orientation.supports(InferenceBackend::CoreMl));
        assert!(!InferenceRole::Gliner.supports(InferenceBackend::Metal));
    }

    #[test]
    fn shared_reservations_fail_closed_and_release() {
        let budget = MemoryBudget::default();
        let lease = budget.reserve(6, 12, 3).unwrap();
        assert!(matches!(
            budget.clone().reserve(4, 12, 3),
            Err(CpuFallback::InsufficientMemory)
        ));
        assert!(budget.reserve(1, 0, 3).is_err());
        drop(lease);
        assert!(budget.reserve(4, 12, 3).is_ok());
    }
}
