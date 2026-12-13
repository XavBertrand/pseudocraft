//! Surface-free, local evidence. S2 may use its labels as input to advisory
//! review links, never to change protection or grant an automatic identity.
use serde::{Deserialize, Serialize};

pub(crate) const MAX_ROWS: usize = 8_192;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "availability", rename_all = "snake_case", deny_unknown_fields)]
pub enum NemoEvidence {
    /// An older snapshot or a detector that did not supply this ledger.
    #[default]
    Unavailable,
    /// Optional capture was outside its bounds or did not match the trace.
    Omitted {
        reason: NemoEvidenceOmission,
    },
    Complete {
        observations: Vec<NemoObservation>,
    },
}

impl NemoEvidence {
    pub fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable)
    }

    pub fn observations(&self) -> Option<&[NemoObservation]> {
        match self {
            Self::Complete { observations } => Some(observations),
            _ => None,
        }
    }

    pub(crate) fn checked_for_source(&self, source: &str) -> bool {
        self.observations().is_none_or(|rows| {
            rows.len() <= MAX_ROWS
                && rows.iter().all(|row| row.valid_for(source))
                && rows
                    .windows(2)
                    .all(|pair| pair[0].reference < pair[1].reference)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoEvidenceOmission {
    RowLimit,
    InvalidTrace,
    SnapshotLimit,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NemoObservationRef {
    pub detection_result_id: String,
    pub observation_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoObservationSource {
    InitialDetector,
    RegexBuiltin,
    Augmenter,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoAdmissionRoute {
    LlmValidation,
    DirectAcceptance,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoAdmissionStatus {
    Accepted,
    Rejected,
    FallbackProtected,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoAdmissionReason {
    ValidatorKeep,
    ValidatorReclass,
    ValidatorDrop,
    MissingDecisionFallback,
    LlmDisabledReview,
    UnusableReclassFallback,
    DirectAcceptance,
    AugmenterOutput,
    IneligibleLabel,
    MissingRegexEvidence,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoArbitration {
    NotAdmitted,
    SuppressedByOverlap,
    ReconciledButNotPublished,
    Published,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NemoObservation {
    pub reference: NemoObservationRef,
    /// Half-open UTF-8 bytes from the same canonical source as NemoEntity.
    pub start: usize,
    pub end: usize,
    pub proposed_label: String,
    pub effective_label: Option<String>,
    /// Native score, not a probability shared between sources. Its domain
    /// is the pair (source, source_instance); never use vendor max-score
    /// projection to recover a missing score. Regex scores are rule scores.
    pub native_score: Option<f64>,
    pub source: NemoObservationSource,
    pub source_instance: String,
    pub route: NemoAdmissionRoute,
    pub admission: NemoAdmissionStatus,
    pub reason: NemoAdmissionReason,
    pub arbitration: NemoArbitration,
}

impl NemoObservation {
    fn valid_for(&self, source: &str) -> bool {
        fn token(text: &str) -> bool {
            !text.is_empty()
                && text.len() <= 128
                && text.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':' | b'/')
                })
        }
        self.start < self.end
            && source.is_char_boundary(self.start)
            && source.is_char_boundary(self.end)
            && token(&self.reference.detection_result_id)
            && token(&self.reference.observation_id)
            && token(&self.proposed_label)
            && token(&self.source_instance)
            && self.effective_label.as_deref().is_none_or(token)
            && self.native_score.is_none_or(|s| s.is_finite())
            && (self.admission == NemoAdmissionStatus::Rejected)
                == (self.arbitration == NemoArbitration::NotAdmitted)
            && (self.admission == NemoAdmissionStatus::Rejected) == self.effective_label.is_none()
    }
}
