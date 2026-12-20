//! Persistence DTO for pre-review detections; not a public review/report DTO.
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError,
    TxtSession, decode, detection::Identity, identity::incompatible_full_names,
};
use crate::inference::nemo_evidence::{NemoEvidence, NemoEvidenceOmission};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewBasis {
    source_digest: [u8; 32],
    dictionary_digest: [u8; 32],
    occurrence_scope: [u8; 32],
    entities: Vec<Item>,
    pending: Vec<Item>,
    claims: Vec<(ByteSpan, Vec<Identity>)>,
    // Optional on older saved reviews: don't retroactively change an
    // existing human choice just because the engine can now flag the name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    homonym_reviews: Vec<ByteSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nemo_profile: Option<crate::inference::NemoProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nemo_llm_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "NemoEvidence::is_unavailable")]
    nemo_native_evidence: NemoEvidence,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Item {
    span: ByteSpan,
    category: Category,
    confidence: f32,
    source: DetectionSource,
    identity: Option<Identity>,
}

impl From<&Detection> for Item {
    fn from(item: &Detection) -> Self {
        Self {
            span: item.span,
            category: item.category,
            confidence: item.confidence.get(),
            source: item.source,
            identity: item.identity.clone(),
        }
    }
}

impl ReviewBasis {
    pub fn capture(report: &DetectionReport) -> Result<Self, TxtError> {
        if report.review_prepared
            || !report.review_choices.is_empty()
            || !report.reviewed_aliases.is_empty()
            || !report.export_guard.is_empty()
        {
            return Err(TxtError::StaleReport);
        }
        Ok(Self {
            source_digest: report.source_digest,
            nemo_profile: report.nemo_profile,
            nemo_llm_enabled: report.nemo_llm_enabled,
            nemo_native_evidence: report.nemo_native_evidence().clone(),
            dictionary_digest: report.dictionary_digest.ok_or(TxtError::StaleReport)?,
            occurrence_scope: report
                .historical_occurrence_scope
                .or(report.dictionary_digest)
                .ok_or(TxtError::StaleReport)?,
            entities: report.entities.iter().map(Item::from).collect(),
            pending: report.identifier_reviews.iter().map(Item::from).collect(),
            homonym_reviews: report.homonym_reviews.iter().copied().collect(),
            claims: report
                .identity_claims
                .iter()
                .map(|(span, identities)| (*span, identities.clone()))
                .collect(),
        })
    }

    /// Optional metadata must never displace a separately valid old-style review.
    pub fn without_large_nemo_evidence(&self, record_omission: bool) -> Option<Self> {
        if self.nemo_native_evidence.is_unavailable() {
            return None;
        }
        let Self {
            source_digest,
            dictionary_digest,
            occurrence_scope,
            entities,
            pending,
            claims,
            homonym_reviews,
            nemo_profile,
            nemo_llm_enabled,
            ..
        } = self;
        Some(Self {
            source_digest: *source_digest,
            dictionary_digest: *dictionary_digest,
            occurrence_scope: *occurrence_scope,
            entities: entities.clone(),
            pending: pending.clone(),
            claims: claims.clone(),
            homonym_reviews: homonym_reviews.clone(),
            nemo_profile: *nemo_profile,
            nemo_llm_enabled: *nemo_llm_enabled,
            nemo_native_evidence: if record_omission {
                NemoEvidence::Omitted {
                    reason: NemoEvidenceOmission::SnapshotLimit,
                }
            } else {
                NemoEvidence::Unavailable
            },
        })
    }

    /// Restore immutable detections bound to the exact accepted projection and
    /// inspecting dictionary. The current case dictionary will prepare a NEW
    /// review plan and recalculate its guard before applying any edits.
    pub fn restore(
        &self,
        input: &[u8],
        historical: &TxtSession,
        current: &TxtSession,
    ) -> Result<DetectionReport, TxtError> {
        let (body, _) = decode(input)?;
        if <[u8; 32]>::from(Sha256::digest(input)) != self.source_digest
            || historical.dictionary_digest()? != self.dictionary_digest
            || self.entities.len().saturating_add(self.pending.len()) > body.len()
            || self.claims.len() > body.len()
            || self.homonym_reviews.len() > self.pending.len()
        {
            return Err(TxtError::StaleReport);
        }
        let restore_items = |items: &[Item], disjoint: bool| -> Result<Vec<Detection>, TxtError> {
            let mut end = 0;
            items
                .iter()
                .map(|item| {
                    let surface = item.span.slice(body)?;
                    if (disjoint && item.span.start < end)
                        || item.identity.as_ref().is_some_and(|id| {
                            // The detector also records Full provenance for
                            // exact repetitions of non-identity entities.
                            // This is not a named identity form: it is valid
                            // only when it names this very source surface.
                            id.canonical.is_empty()
                                || !(id.form.valid_for(item.category)
                                    || (id.form == super::detection::Form::Full
                                        && id.canonical == super::surface::canonical(surface)))
                        })
                    {
                        return Err(TxtError::InvalidSpan);
                    }
                    end = item.span.end;
                    Ok(Detection {
                        span: item.span,
                        category: item.category,
                        source: item.source,
                        confidence: Confidence::new(item.confidence).ok_or(TxtError::Integrity)?,
                        identity: item.identity.clone(),
                    })
                })
                .collect()
        };
        let entities = restore_items(&self.entities, true)?;
        let identifier_reviews = restore_items(&self.pending, false)?;
        let homonym_reviews: BTreeSet<_> = self.homonym_reviews.iter().copied().collect();
        if homonym_reviews.len() != self.homonym_reviews.len()
            || (!homonym_reviews.is_empty()
                && !homonym_reviews.is_subset(&incompatible_full_names(body, &identifier_reviews)))
        {
            return Err(TxtError::Integrity);
        }
        let mut identity_claims = BTreeMap::new();
        for (span, ids) in &self.claims {
            span.slice(body)?;
            if ids.iter().any(|id| id.canonical.is_empty())
                || identity_claims.insert(*span, ids.clone()).is_some()
            {
                return Err(TxtError::Integrity);
            }
        }
        Ok(DetectionReport {
            nemo_profile: self.nemo_profile,
            nemo_llm_enabled: self.nemo_llm_enabled,
            nemo_product_observations: Default::default(),
            c11_functional_nominal: Default::default(),
            family_attribution_proofs: Default::default(),
            nemo_native_evidence: if self.nemo_native_evidence.checked_for_source(body) {
                self.nemo_native_evidence.clone()
            } else {
                NemoEvidence::Omitted {
                    reason: NemoEvidenceOmission::InvalidTrace,
                }
            }
            .into(),
            entities,
            observations: Default::default(),
            recovery_budget: Default::default(),
            identifier_reviews,
            homonym_reviews,
            identity_claims,
            reviewed_aliases: Vec::new(),
            review_choices: BTreeMap::new(),
            review_prepared: false,
            export_guard: Vec::new(),
            guard_context_conflicts: Vec::new(),
            guard_additions: Vec::new(),
            guard_additions_count: 0,
            source_digest: self.source_digest,
            historical_occurrence_scope: Some(self.occurrence_scope),
            dictionary_digest: Some(current.dictionary_digest()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
    use crate::txt::detection::Form;

    struct FirstPlace;
    impl InferenceEngine for FirstPlace {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(input
                .text
                .find("Toulouse")
                .map(|start| EntitySpan {
                    start,
                    end: start + "Toulouse".len(),
                    label: "location".into(),
                    score: 0.99,
                })
                .into_iter()
                .collect())
        }
    }

    #[test]
    fn exact_non_identity_propagation_can_reopen_but_cannot_claim_another_owner_or_form() {
        let input = "Lieu : Toulouse. La réunion se tient à Toulouse.".as_bytes();
        let historical = TxtSession::new().unwrap();
        let mut current = TxtSession::from_snapshot(historical.snapshot()).unwrap();
        let report = historical.detect(input, &mut FirstPlace).unwrap();
        let mut basis = ReviewBasis::capture(&report).unwrap();
        let repeated = report
            .entities
            .iter()
            .find(|item| {
                item.category == Category::Location && item.source == DetectionSource::Propagation
            })
            .expect("a real propagated location");
        let bytes = current.rewrite(input, report.clone()).unwrap().bytes;
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("Toulouse"));

        let resumed = basis.restore(input, &historical, &current).unwrap();
        assert_eq!(current.rewrite(input, resumed).unwrap().bytes, bytes);
        let saved = basis
            .entities
            .iter_mut()
            .find(|item| item.span == repeated.span)
            .unwrap()
            .identity
            .as_mut()
            .expect("propagation records an exact owner");
        assert_eq!(saved.form, Form::Full);
        saved.canonical = "autre ville".into();
        assert!(matches!(
            basis.restore(input, &historical, &current),
            Err(TxtError::InvalidSpan)
        ));
        let saved = basis
            .entities
            .iter_mut()
            .find(|item| item.span == repeated.span)
            .unwrap()
            .identity
            .as_mut()
            .unwrap();
        saved.form = Form::Surname;
        saved.canonical = "toulouse".into();
        assert!(matches!(
            basis.restore(input, &historical, &current),
            Err(TxtError::InvalidSpan)
        ));
    }
}
