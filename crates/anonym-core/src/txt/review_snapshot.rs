//! Persistence DTO for pre-review detections; not a public review/report DTO.
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError,
    TxtSession, decode, detection::Identity,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewBasis {
    source_digest: [u8; 32],
    dictionary_digest: [u8; 32],
    occurrence_scope: [u8; 32],
    entities: Vec<Item>,
    pending: Vec<Item>,
    claims: Vec<(ByteSpan, Vec<Identity>)>,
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
            dictionary_digest: report.dictionary_digest.ok_or(TxtError::StaleReport)?,
            occurrence_scope: report
                .historical_occurrence_scope
                .or(report.dictionary_digest)
                .ok_or(TxtError::StaleReport)?,
            entities: report.entities.iter().map(Item::from).collect(),
            pending: report.identifier_reviews.iter().map(Item::from).collect(),
            claims: report
                .identity_claims
                .iter()
                .map(|(span, identities)| (*span, identities.clone()))
                .collect(),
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
        {
            return Err(TxtError::StaleReport);
        }
        let restore_items = |items: &[Item], disjoint: bool| -> Result<Vec<Detection>, TxtError> {
            let mut end = 0;
            items
                .iter()
                .map(|item| {
                    item.span.slice(body)?;
                    if (disjoint && item.span.start < end)
                        || item.identity.as_ref().is_some_and(|id| {
                            id.canonical.is_empty() || !id.form.valid_for(item.category)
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
            entities,
            identifier_reviews,
            identity_claims,
            reviewed_aliases: Vec::new(),
            review_choices: BTreeMap::new(),
            review_prepared: false,
            export_guard: Vec::new(),
            source_digest: self.source_digest,
            historical_occurrence_scope: Some(self.occurrence_scope),
            dictionary_digest: Some(current.dictionary_digest()?),
        })
    }
}
