//! Library-independent contract for text-span inference.

use serde::{Deserialize, Serialize};
pub mod chunks;
pub mod device;
#[cfg(feature = "native")]
pub mod direct;
#[cfg(feature = "native")]
pub mod ort_session;

pub struct InferenceInput<'a> {
    pub text: &'a str,
    pub labels: &'a [String],
    pub threshold: f32,
}

/// Half-open UTF-8 byte offsets into the original input.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct EntitySpan {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub score: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InferenceError {
    MissingAsset,
    InvalidAsset,
    Initialization,
    InvalidInput,
    InputLimit,
    Execution,
    InvalidOutput,
}

impl std::fmt::Display for InferenceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::MissingAsset => "required inference asset missing",
            Self::InvalidAsset => "inference asset integrity or format validation failed",
            Self::Initialization => "CPU inference initialization failed",
            Self::InvalidInput => "invalid inference request",
            Self::InputLimit => "input exceeds the supported inference window",
            Self::Execution => "mandatory inference failed",
            Self::InvalidOutput => "invalid inference output",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for InferenceError {}

/// Primary detections and optional lower-scoring observations, from the same
/// inference pass. Recovery observations are not admitted detections.
#[derive(Default)]
pub struct DetectionInference {
    pub spans: Vec<EntitySpan>,
    pub recovery_observations: Vec<EntitySpan>,
    pub recovery_observations_limited: bool,
}

pub trait InferenceEngine {
    fn infer(&mut self, request: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError>;

    fn infer_for_detection(
        &mut self,
        request: InferenceInput<'_>,
    ) -> Result<DetectionInference, InferenceError> {
        Ok(DetectionInference {
            spans: self.infer(request)?,
            ..DetectionInference::default()
        })
    }

    /// Optional, bounded person-only second pass. This does not change the
    /// contract of engines that only support the first document-wide pass.
    fn reread_people(
        &mut self,
        _excerpt: &str,
        _threshold: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        Ok(None)
    }
}

impl EntitySpan {
    pub fn surface<'a>(&self, input: &'a str) -> Result<&'a str, InferenceError> {
        if self.start >= self.end || self.label.is_empty() || !(0.0..=1.0).contains(&self.score) {
            return Err(InferenceError::InvalidOutput);
        }
        input
            .get(self.start..self.end)
            .ok_or(InferenceError::InvalidOutput)
    }
}
