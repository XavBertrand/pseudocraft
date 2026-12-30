//! Feature-gated resolver isolation with synthetic mention boundaries.
//! Reference owner/group labels are deliberately not accepted here.

use super::{ByteSpan, Category, Detection, DetectionReport, Sha256, TxtError, TxtSession, decode};
use crate::txt::{
    Confidence, DetectionSource,
    detection::{propagate, without_review_overlaps},
    identity_diagnostics::{Event, Reason, Stage, emit, emit_identity},
    protected::ProtectedRanges,
};
use serde::Deserialize;
use sha2::Digest;
use std::collections::BTreeMap;

const MAX_FIXTURE_BYTES: usize = 1024 * 1024;
const MAX_MENTIONS: usize = 4096;

/// Exact UTF-8 byte offsets, excluding any BOM.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExactIdentityMention {
    pub span: ByteSpan,
    pub category: Category,
}

impl TxtSession {
    /// Start the real resolver with exact person/organization mention ranges.
    ///
    /// Bypasses inference, detection rules and initial arbitration. Normal
    /// downstream propagation may still propose other ranges or require review.
    /// This is not a document confidentiality benchmark or export path:
    /// unrelated sensitive values were not detected.
    pub fn diagnostic_exact_mentions(
        &self,
        input: &[u8],
        mentions: &[ExactIdentityMention],
    ) -> Result<DetectionReport, TxtError> {
        if input.len() > MAX_FIXTURE_BYTES || mentions.len() > MAX_MENTIONS {
            return Err(TxtError::InvalidSpan);
        }
        let (text, _) = decode(input)?;
        let protected = ProtectedRanges::find(text);
        let mut seeds = Vec::with_capacity(mentions.len());
        for item in mentions {
            let surface = item.span.slice(text)?;
            if surface.trim() != surface
                || !surface.chars().any(char::is_alphanumeric)
                || protected.overlaps(item.span)
                || !matches!(item.category, Category::Person | Category::Organization)
            {
                return Err(TxtError::InvalidSpan);
            }
            seeds.push(Detection {
                span: item.span,
                category: item.category,
                confidence: Confidence(1.0),
                source: DetectionSource::Model,
                identity: None,
            });
        }
        seeds.sort_unstable_by_key(Detection::span);
        if seeds
            .windows(2)
            .any(|pair| pair[0].span.end > pair[1].span.start)
        {
            return Err(TxtError::InvalidSpan);
        }
        for seed in &seeds {
            emit(|| Event::detection(seed, Stage::SeedInput, Reason::Proposed));
        }
        let (mut entities, mut identifier_reviews, identity_claims) = propagate(
            text,
            seeds,
            &protected,
            Some(&self.revision.dictionary),
            None,
        )?;
        identifier_reviews.sort_by_key(|item| (item.span, item.category));
        identifier_reviews.dedup_by_key(|item| (item.span, item.category));
        without_review_overlaps(&mut entities, &identifier_reviews);
        for entity in &entities {
            emit_identity(entity, Stage::FinalEntity, Reason::Accepted, None);
        }
        for item in &identifier_reviews {
            emit_identity(
                item,
                Stage::FinalReview,
                Reason::ReviewRequired,
                identity_claims.get(&item.span).map(Vec::len),
            );
        }
        let homonym_reviews =
            crate::txt::identity::incompatible_full_names(text, &identifier_reviews);
        Ok(DetectionReport {
            nemo_profile: None,
            detector: None,
            nemo_llm_enabled: None,
            nemo_product_observations: Default::default(),
            c11_functional_nominal: Default::default(),
            case_memory: Default::default(),
            family_attribution_proofs: Default::default(),
            #[cfg(feature = "nominal-dictionary")]
            lexical_staging: None,
            nemo_native_evidence: Default::default(),
            entities,
            homonym_reviews,
            keepable_remainders: Default::default(),
            #[cfg(feature = "spoken")]
            voiced: Default::default(),
            passages: Vec::new(),
            observations: Default::default(),
            recovery_budget: Default::default(),
            identifier_reviews,
            reviewed_aliases: Vec::new(),
            identity_claims,
            review_choices: BTreeMap::new(),
            review_prepared: false,
            export_guard: Vec::new(),
            guard_context_conflicts: Vec::new(),
            guard_additions: Vec::new(),
            guard_additions_count: 0,
            source_digest: Sha256::digest(input).into(),
            historical_occurrence_scope: None,
            dictionary_digest: Some(self.dictionary_digest()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::txt::ReviewDecision;

    #[test]
    fn exact_mentions_use_real_review_and_preserve_original_bytes() {
        let text = "Équipe : Alice Clerval signe. Notre référence : AB-4356.";
        let start = text.find("Alice Clerval").unwrap();
        let fixture = [ExactIdentityMention {
            span: ByteSpan {
                start,
                end: start + "Alice Clerval".len(),
            },
            category: Category::Person,
        }];
        let mut session = TxtSession::with_seed([8; 32]);
        let mut report = session
            .diagnostic_exact_mentions(text.as_bytes(), &fixture)
            .unwrap();
        assert_eq!(report.entities.len(), 1);
        assert_eq!(report.entities[0].span(), fixture[0].span);
        let plan = session
            .prepare_review(text.as_bytes(), &mut report)
            .unwrap();
        let known = report.clone();
        let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
        report
            .resolve_export_review(text.as_bytes(), &plan, &decisions, &known)
            .unwrap();
        let result = session.rewrite(text.as_bytes(), report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert!(!output.contains("Alice Clerval"));
        assert!(output.contains("AB-4356"));
        assert_eq!(result.restore(output).plain_text, text);
    }

    #[test]
    fn invalid_oracle_ranges_and_non_identity_categories_are_rejected() {
        let text = "Émilie Aulnay";
        let session = TxtSession::with_seed([8; 32]);
        let full = ExactIdentityMention {
            span: ByteSpan {
                start: 0,
                end: text.len(),
            },
            category: Category::Person,
        };
        let invalid = [
            vec![ExactIdentityMention {
                span: ByteSpan {
                    start: 1,
                    end: text.len(),
                },
                ..full
            }],
            vec![full, full],
            vec![ExactIdentityMention {
                category: Category::Nir,
                ..full
            }],
        ];
        for items in invalid {
            assert!(matches!(
                session.diagnostic_exact_mentions(text.as_bytes(), &items),
                Err(TxtError::InvalidSpan)
            ));
        }
    }
}
