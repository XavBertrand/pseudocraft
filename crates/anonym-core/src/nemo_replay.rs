//! Model-free experiment path. This module is not part of the application
//! feature set. It never writes an export, guesses decisions, or applies a
//! historical decision from another scope.
use crate::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoOutput,
        NemoProductFailure, NemoProfile,
    },
    nemo_projection::{map_offsets, project, source_offsets},
    txt::{DetectionReport, OcrNirField, ReviewPlan, TxtError, TxtSession, decode},
};
use nemo_gliner2_qualification::native::{NativeResult, replay_without_llm};

pub use nemo_gliner2_qualification::{
    capture::{Capture, capture_cpu},
    infer::{Entity, EntityMap},
    prepare::labels as effective_labels,
};

/// Use the same BOM/UTF-8 contract as the product, without touching line endings.
pub fn canonical_source(input: &[u8]) -> Result<&str, ReplayError> {
    decode(input)
        .map(|(source, _)| source)
        .map_err(|_| ReplayError::Source)
}

/// A technical failure is not an empty or successful review.
pub enum ProductPhase {
    Ready {
        report: Box<DetectionReport>,
        review: Box<ReviewPlan>,
    },
    MappingBlocked {
        reason: Option<NemoProductFailure>,
        completed: usize,
        total: usize,
    },
    ReviewBlocked,
}

pub struct Replay {
    /// Contains source-derived data. Keep in memory or a local encrypted store.
    pub native: NativeResult,
    pub product: ProductPhase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplayError {
    Source,
    Native,
    OffsetContract,
    /// The product refused the replayed document: its error code and, when a
    /// proposal could not be placed, why.
    Refused {
        code: &'static str,
        reason: Option<NemoProductFailure>,
    },
}

struct ReplayedModel {
    output: Option<NemoOutput>,
    failure: Option<(NemoProductFailure, usize, usize)>,
}

impl InferenceEngine for ReplayedModel {
    fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.output
            .take()
            .map(Some)
            .ok_or(InferenceError::IncompleteAnalysis)
    }

    fn report_nemo_product_failure(
        &mut self,
        reason: NemoProductFailure,
        completed: usize,
        total: usize,
    ) {
        self.failure = Some((reason, completed, total));
    }

    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        // The replay cannot fall through to a legacy detector.
        Err(InferenceError::IncompleteAnalysis)
    }
}

/// Replay post-detector stages under the frozen rules, explicit profile and
/// caller-supplied dictionary revision. No human choices are applied.
pub fn replay(
    input: &[u8],
    neural: &EntityMap,
    session: &TxtSession,
    fields: &[OcrNirField],
    profile: NemoProfile,
) -> Result<Replay, ReplayError> {
    let (source, _) = decode(input).map_err(|_| ReplayError::Source)?;
    let native = replay_without_llm(source, neural).map_err(|_| ReplayError::Native)?;
    let offsets = source_offsets(source);
    let entities =
        map_offsets(source, &offsets, &native.final_entities).ok_or(ReplayError::OffsetContract)?;
    let mut model = ReplayedModel {
        output: Some(NemoOutput {
            profile,
            llm_enabled: false,
            entities,
            evidence: project(source, &offsets, &native.evidence, &native.final_entities),
        }),
        failure: None,
    };
    let product = match session.detect_ocr_nir(input, &mut model, fields) {
        Ok(mut report) => match session.prepare_review(input, &mut report) {
            Ok(review) => ProductPhase::Ready {
                report: Box::new(report),
                review: Box::new(review),
            },
            Err(_) => ProductPhase::ReviewBlocked,
        },
        Err(TxtError::Inference(InferenceError::IncompleteAnalysis)) => {
            let (reason, completed, total) = model.failure.map_or(
                (None, 0, native.final_entities.entities.len()),
                |(reason, index, total)| (Some(reason), index, total),
            );
            ProductPhase::MappingBlocked {
                reason,
                completed,
                total,
            }
        }
        Err(_) => ProductPhase::MappingBlocked {
            reason: None,
            completed: 0,
            total: native.final_entities.entities.len(),
        },
    };
    Ok(Replay { native, product })
}

#[cfg(all(feature = "nemo-c11", feature = "identity-diagnostics"))]
pub mod c11_archive;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::txt::Category;

    #[test]
    fn replay_keeps_review_obligations_p1_and_independent_masks_without_human_choices() {
        let input = "\u{feff}Élodie Martin écrit à preuve@example.test.\r\n";
        let value = "Élodie";
        let entity = Entity {
            char: [0, value.chars().count()],
            utf8: [0, value.len()],
            label: "first_name".into(),
            score: 0.81,
        };
        let seed = EntityMap::from([((entity.char, entity.label.clone()), entity)]);
        let mut session = TxtSession::with_seed([42; 32]);
        let run = replay(input.as_bytes(), &seed, &session, &[], NemoProfile::LegalFr).unwrap();
        assert_eq!(run.native.validation_calls, 0);
        assert_eq!(run.native.augmentation_calls, 0);
        assert!(!run.native.evidence["llm_enabled"].as_bool().unwrap());
        let ProductPhase::Ready { report, review } = run.product else {
            panic!("expected a reviewable replay");
        };
        assert_eq!(report.nemo_llm_enabled(), Some(false));
        assert!(
            report
                .entities
                .iter()
                .any(|e| e.category() == Category::Email)
        );
        assert!(
            report
                .identifier_reviews()
                .iter()
                .any(|e| e.category() == Category::Person)
        );
        assert!(!review.pending.is_empty());
        assert_eq!(report.nemo_product_observations()[0].raw.start, 0);
        assert!(session.rewrite(input.as_bytes(), *report).is_err());
    }
}
