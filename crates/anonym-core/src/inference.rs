//! Library-independent contract for text-span inference.

use serde::{Deserialize, Serialize};
pub mod chunks;
pub mod device;
#[cfg(feature = "native")]
pub mod direct;
pub mod nemo_evidence;
pub mod nominal_evidence;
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
    IncompleteAnalysis,
    Cancelled,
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
            Self::IncompleteAnalysis => "incomplete alternative analysis",
            Self::Cancelled => "inference cancelled",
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

/// A complete alternative detector result, after native reconciliation and
/// before any PseudoCraft business mapping. Not a GLiNER-v1 prediction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoProfile {
    #[default]
    Reference,
    LegalFr,
    ExperimentalS2,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NemoEntity {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub source: String,
    pub score: Option<f64>,
}

pub struct NemoOutput {
    pub profile: NemoProfile,
    pub llm_enabled: bool,
    pub evidence: nemo_evidence::NemoEvidence,
    pub entities: Vec<NemoEntity>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoProductFailure {
    FinalEntityContract,
    Utf8Span,
    IndependentRuleReviewPending,
    IndependentRuleUnverified,
    IndependentRuleGuardAnchor,
    IndependentRulePreservedContent,
    IndependentRuleUnsafeBoundary,
}

/// Which model read a document, kept with its analysis and its export. An
/// analysis without one predates this record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Detector {
    pub model: String,
    pub variant: String,
    pub revision: String,
}

pub trait InferenceEngine {
    /// The default path is M8, unchanged. An alternative runtime may only
    /// return a result after checking full coverage; failure is not M8 fallback.
    fn final_nemo_entities(&mut self, _text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        Ok(None)
    }

    /// One-shot, source-bound C11 observations from the preceding successful
    /// final_nemo_entities call. Does not confer detection or identity authority.
    fn take_c11_functional_nominal(&mut self) -> nominal_evidence::NominalEvidence {
        nominal_evidence::NominalEvidence::default()
    }

    /// The model behind the preceding final_nemo_entities call, when it is
    /// one the application records.
    fn detector(&self) -> Option<Detector> {
        None
    }

    /// Optional local diagnosis only; never alters product admission.
    fn report_nemo_product_failure(
        &mut self,
        _reason: NemoProductFailure,
        _completed: usize,
        _total: usize,
    ) {
    }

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
