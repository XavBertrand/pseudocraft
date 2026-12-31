//! Persistence DTO for pre-review detections; not a public review/report DTO.
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource,
    FamilyAttributionProof, NemoProductObservation, TxtError, TxtSession, case_memory::CaseMemory,
    decode, detection::Identity, identity::incompatible_full_names,
};
use crate::inference::{
    nemo_evidence::{NemoEvidence, NemoEvidenceOmission},
    nominal_evidence::NominalEvidence,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_PRODUCT_ROWS: usize = 32_768;
const MAX_NOMINAL_FUNCTIONAL_ROWS: usize = 65_536;
fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Copy, Eq, PartialEq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewEvidenceAvailability {
    Complete,
    RetainedSubset,
    Unavailable,
    OmittedRowLimit,
    OmittedSnapshotLimit,
    OmittedOnReopen,
    InvalidTrace,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(tag = "availability", content = "data", rename_all = "snake_case")]
enum SavedEvidence<T> {
    #[default]
    Unavailable,
    Complete(T),
    RowLimit,
    SnapshotLimit,
    InvalidTrace,
}

impl<T> SavedEvidence<T> {
    fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable)
    }

    fn availability(&self) -> ReviewEvidenceAvailability {
        match self {
            Self::Unavailable => ReviewEvidenceAvailability::Unavailable,
            Self::Complete(_) => ReviewEvidenceAvailability::Complete,
            Self::RowLimit => ReviewEvidenceAvailability::OmittedRowLimit,
            Self::SnapshotLimit => ReviewEvidenceAvailability::OmittedSnapshotLimit,
            Self::InvalidTrace => ReviewEvidenceAvailability::InvalidTrace,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FunctionalReviewEvidence {
    product: Vec<NemoProductObservation>,
    family_attributions: Vec<FamilyAttributionProof>,
}

impl FunctionalReviewEvidence {
    fn checked_for_source(&self, source: &str, entities: &[Item]) -> bool {
        fn bounded_token(token: &str) -> bool {
            !token.is_empty()
                && token.len() <= 128
                && token.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':' | b'/')
                })
        }
        let bounded =
            |span: ByteSpan| span.start < span.end && source.get(span.start..span.end).is_some();
        let entity_spans = || {
            entities
                .iter()
                .filter(|e| e.category == Category::Person)
                .map(|e| e.span)
                .collect::<BTreeSet<_>>()
        };
        self.product.len() <= MAX_PRODUCT_ROWS
            && self.family_attributions.len() <= MAX_PRODUCT_ROWS
            && self.product.iter().all(|row| {
                bounded(ByteSpan {
                    start: row.raw.start,
                    end: row.raw.end,
                }) && bounded_token(&row.raw.label)
                    && bounded_token(&row.raw.source)
                    && row
                        .raw
                        .score
                        .is_none_or(|score| (0.0..=1.0).contains(&score))
            })
            && self
                .product
                .windows(2)
                .all(|pair| pair[0].raw.end <= pair[1].raw.start)
            && (self.family_attributions.is_empty() || {
                let persons = entity_spans();
                let mut seen = BTreeSet::new();
                self.family_attributions.iter().all(|row| {
                    bounded(row.anchor)
                        && persons.contains(&row.span)
                        && row.span != row.anchor
                        && seen.insert(row.span)
                })
            })
    }
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detector: Option<crate::inference::Detector>,
    #[serde(default, skip_serializing_if = "NemoEvidence::is_unavailable")]
    nemo_native_evidence: NemoEvidence,
    /// Functional input for group proposals plus the original automatic proof edges.
    #[serde(default, skip_serializing_if = "SavedEvidence::is_unavailable")]
    functional_review_evidence: SavedEvidence<FunctionalReviewEvidence>,
    #[serde(default, skip_serializing_if = "SavedEvidence::is_unavailable")]
    functional_nominal_evidence: SavedEvidence<NominalEvidence>,
    /// Raw C11 trace is RAM-only by design; this non-content marker prevents
    /// reporting a genuinely omitted ledger as zero C11 observations.
    #[serde(default, skip_serializing_if = "is_false")]
    c11_diagnostic_omitted: bool,
    /// What the case had replaced when the review was opened, so that the
    /// copy reopens to the same review however often it is corrected. A copy
    /// saved before has none.
    #[serde(default, skip_serializing_if = "CaseMemory::is_empty")]
    case_memory: CaseMemory,
    /// The passages of a Word text; none for any other source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    passages: Vec<ByteSpan>,
    /// The questions about a name typed for a voice. Read by every build, and
    /// used by one which reads recordings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    voiced: Vec<ByteSpan>,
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
        #[cfg(feature = "nominal-dictionary")]
        if report.lexical_staging.is_some() {
            // The desktop lexical draft format and migration are CP6 work.
            // Never reopen an unapproved lexical report as a legacy draft.
            return Err(TxtError::StaleReport);
        }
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
            detector: report.detector.clone(),
            nemo_native_evidence: report.nemo_native_evidence().clone(),
            functional_review_evidence: if report.nemo_profile().is_none() {
                SavedEvidence::Unavailable
            } else if report.nemo_product_observations().len() > MAX_PRODUCT_ROWS
                || report.family_attribution_proofs().len() > MAX_PRODUCT_ROWS
            {
                SavedEvidence::RowLimit
            } else {
                SavedEvidence::Complete(FunctionalReviewEvidence {
                    product: report.nemo_product_observations().to_vec(),
                    family_attributions: report.family_attribution_proofs().to_vec(),
                })
            },
            functional_nominal_evidence: if !report.c11_functional_nominal().is_available() {
                SavedEvidence::Unavailable
            } else if report.c11_functional_nominal().observations().len()
                > MAX_NOMINAL_FUNCTIONAL_ROWS
            {
                SavedEvidence::RowLimit
            } else {
                SavedEvidence::Complete(report.c11_functional_nominal().clone())
            },
            c11_diagnostic_omitted: false,
            case_memory: (*report.case_memory).clone(),
            passages: report.passages.clone(),
            #[cfg(feature = "spoken")]
            voiced: report.voiced.iter().copied().collect(),
            #[cfg(not(feature = "spoken"))]
            voiced: Vec::new(),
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

    /// The basis of a names review: the sealed inspection the name plan is
    /// computed from, before any choice. An edited report is refused.
    #[cfg(feature = "nominal-dictionary")]
    pub fn capture_names(report: &DetectionReport) -> Result<Self, TxtError> {
        let seal = super::staging::seal(report)?;
        if !matches!(
            report.lexical_staging,
            Some(super::staging::ExportStaging::Unprepared(state)) if state == seal
        ) {
            return Err(TxtError::StaleReport);
        }
        let mut plain = report.clone();
        plain.lexical_staging = None;
        Self::capture(&plain)
    }

    /// `restore` for a names review, sealed again so that the same plan can be
    /// computed. The model's rows are all required: without them some names
    /// would no longer be replaced.
    #[cfg(feature = "nominal-dictionary")]
    pub fn restore_names(
        &self,
        input: &[u8],
        historical: &TxtSession,
        current: &TxtSession,
    ) -> Result<DetectionReport, TxtError> {
        let complete = ReviewEvidenceAvailability::Complete;
        if self.persisted_functional_availability() != complete
            || self.persisted_functional_nominal_availability() != complete
        {
            return Err(TxtError::StaleReport);
        }
        let mut report = self.restore(input, historical, current)?;
        if !report.c11_functional_nominal().is_available() {
            return Err(TxtError::StaleReport);
        }
        report.case_memory = std::sync::Arc::new(self.case_memory.clone());
        report.lexical_staging = Some(super::staging::ExportStaging::Unprepared(
            super::staging::seal(&report)?,
        ));
        Ok(report)
    }

    pub fn record_c11_diagnostic_omission(&mut self) {
        self.c11_diagnostic_omitted = true;
    }

    pub fn persisted_c11_diagnostic_availability(&self) -> ReviewEvidenceAvailability {
        if self.c11_diagnostic_omitted {
            ReviewEvidenceAvailability::OmittedOnReopen
        } else {
            ReviewEvidenceAvailability::Unavailable
        }
    }

    pub fn persisted_functional_availability(&self) -> ReviewEvidenceAvailability {
        self.functional_review_evidence.availability()
    }

    pub fn persisted_functional_nominal_availability(&self) -> ReviewEvidenceAvailability {
        self.functional_nominal_evidence.availability()
    }

    /// The current dictionary needs a new review basis. Keep the historical
    /// availability and original evidence; never infer or synthesize missing rows.
    pub fn recapture_reopened(
        report: &DetectionReport,
        previous: &Self,
        body: &str,
    ) -> Result<Self, TxtError> {
        // Only rebind evidence restored from this exact, authenticated review.
        // Draft text excludes the optional UTF-8 BOM, while source_digest
        // protects the complete original bytes.
        if report.source_digest != previous.source_digest
            || report.historical_occurrence_scope != Some(previous.occurrence_scope)
        {
            return Err(TxtError::StaleReport);
        }
        let plain_digest: [u8; 32] = Sha256::digest(body.as_bytes()).into();
        if plain_digest != previous.source_digest {
            let mut original = Sha256::new();
            original.update(b"\xef\xbb\xbf");
            original.update(body.as_bytes());
            if <[u8; 32]>::from(original.finalize()) != previous.source_digest {
                return Err(TxtError::StaleReport);
            }
        }
        let mut current = Self::capture(report)?;
        // The model which read the text, never the one now installed.
        current.detector = previous.detector.clone();
        current.functional_review_evidence = previous.checked_functional(body);
        current.functional_nominal_evidence = previous.checked_nominal(body);
        current.c11_diagnostic_omitted = previous.c11_diagnostic_omitted;
        Ok(current)
    }

    fn checked_functional(&self, body: &str) -> SavedEvidence<FunctionalReviewEvidence> {
        match &self.functional_review_evidence {
            SavedEvidence::Complete(rows) if !rows.checked_for_source(body, &self.entities) => {
                SavedEvidence::InvalidTrace
            }
            evidence => evidence.clone(),
        }
    }

    fn checked_nominal(&self, body: &str) -> SavedEvidence<NominalEvidence> {
        match &self.functional_nominal_evidence {
            SavedEvidence::Complete(rows)
                if !rows.is_available()
                    || rows.observations().len() > MAX_NOMINAL_FUNCTIONAL_ROWS
                    || !rows.checked_for_source(body) =>
            {
                SavedEvidence::InvalidTrace
            }
            evidence => evidence.clone(),
        }
    }

    /// Optional metadata must never displace a separately valid old-style review.
    pub fn without_large_nemo_evidence(&self, record_omission: bool) -> Option<Self> {
        if self.nemo_native_evidence.is_unavailable() {
            return None;
        }
        let mut smaller = self.clone();
        smaller.nemo_native_evidence = if record_omission {
            NemoEvidence::Omitted {
                reason: NemoEvidenceOmission::SnapshotLimit,
            }
        } else {
            NemoEvidence::Unavailable
        };
        Some(smaller)
    }

    pub fn without_large_functional_evidence(&self) -> Option<Self> {
        if !matches!(self.functional_review_evidence, SavedEvidence::Complete(_)) {
            return None;
        }
        let mut smaller = self.clone();
        smaller.functional_review_evidence = SavedEvidence::SnapshotLimit;
        Some(smaller)
    }

    pub fn without_large_functional_nominal_evidence(&self) -> Option<Self> {
        if !matches!(self.functional_nominal_evidence, SavedEvidence::Complete(_)) {
            return None;
        }
        let mut smaller = self.clone();
        smaller.functional_nominal_evidence = SavedEvidence::SnapshotLimit;
        Some(smaller)
    }

    /// Last resort at the byte cap: use the exact legacy storage shape. A
    /// reopened review will report former evidence as unknown, never empty.
    pub fn without_review_evidence_metadata(&self) -> Option<Self> {
        if self.functional_review_evidence.is_unavailable()
            && self.functional_nominal_evidence.is_unavailable()
            && !self.c11_diagnostic_omitted
            && self.nemo_native_evidence.is_unavailable()
        {
            return None;
        }
        let mut smaller = self.clone();
        smaller.functional_review_evidence = SavedEvidence::Unavailable;
        smaller.functional_nominal_evidence = SavedEvidence::Unavailable;
        smaller.c11_diagnostic_omitted = false;
        smaller.nemo_native_evidence = NemoEvidence::Unavailable;
        Some(smaller)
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
            || self.passages.len() > body.len()
            || self
                .passages
                .iter()
                .any(|p| body.get(p.start..p.end).is_none())
            || self.passages.windows(2).any(|p| p[0].end > p[1].start)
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
        if self.voiced.iter().any(|&span| span.slice(body).is_err()) {
            return Err(TxtError::StaleReport);
        }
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
        let (nemo_product_observations, family_attribution_proofs) = match self
            .checked_functional(body)
        {
            SavedEvidence::Complete(rows) => (rows.product.into(), rows.family_attributions.into()),
            _ => (Default::default(), Default::default()),
        };
        Ok(DetectionReport {
            nemo_profile: self.nemo_profile,
            nemo_llm_enabled: self.nemo_llm_enabled,
            detector: self.detector.clone(),
            nemo_product_observations,
            family_attribution_proofs,
            #[cfg(feature = "nominal-dictionary")]
            lexical_staging: None,
            c11_functional_nominal: match self.checked_nominal(body) {
                SavedEvidence::Complete(rows) => rows,
                _ => NominalEvidence::default(),
            }
            .into(),
            nemo_native_evidence: if self.nemo_native_evidence.checked_for_source(body) {
                self.nemo_native_evidence.clone()
            } else {
                NemoEvidence::Omitted {
                    reason: NemoEvidenceOmission::InvalidTrace,
                }
            }
            .into(),
            case_memory: Default::default(),
            entities,
            observations: Default::default(),
            recovery_budget: Default::default(),
            identifier_reviews,
            homonym_reviews,
            keepable_remainders: Default::default(),
            #[cfg(feature = "spoken")]
            voiced: self.voiced.iter().copied().collect(),
            passages: self.passages.clone(),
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
    fn functional_evidence_round_trips_source_geometry_and_legacy_unknown() {
        use crate::inference::nominal_evidence::{NominalHypothesis, NominalRole};
        let input = "Mme Éloïse Brumelle. Contact : test@example.invalid.";
        let start = input.find("Éloïse").unwrap();
        let end = start + "Éloïse Brumelle".len();
        let product = NemoProductObservation {
            raw: crate::inference::NemoEntity {
                start,
                end,
                label: "person_name".into(),
                source: "fallback".into(),
                score: Some(0.9),
            },
            mapped_category: Some(Category::Person),
            disposition: super::super::NemoDisposition::ReviewRequired,
        };
        let report = TxtSession::with_seed([42; 32]);
        let model = &mut FirstPlace;
        let mut basis =
            ReviewBasis::capture(&report.detect(input.as_bytes(), model).unwrap()).unwrap();
        basis.functional_review_evidence = SavedEvidence::Complete(FunctionalReviewEvidence {
            product: vec![product],
            family_attributions: Vec::new(),
        });
        basis.functional_nominal_evidence = SavedEvidence::Complete(
            NominalEvidence::from_source(
                input,
                [NominalHypothesis {
                    start,
                    end,
                    role: NominalRole::FullName,
                    score: 0.9,
                }],
            )
            .unwrap(),
        );
        basis.record_c11_diagnostic_omission();

        let serialized = serde_json::to_string(&basis).unwrap();
        assert!(!serialized.contains("Brumelle"));
        let saved: ReviewBasis = serde_json::from_str(&serialized).unwrap();
        let reopened = saved.restore(input.as_bytes(), &report, &report).unwrap();
        assert_eq!(reopened.nemo_product_observations().len(), 1);
        assert_eq!(reopened.c11_functional_nominal().observations().len(), 1);
        let other_body = input.replacen("Éloïse", "Éloïze", 1);
        assert!(matches!(
            ReviewBasis::recapture_reopened(&reopened, &saved, &other_body),
            Err(TxtError::StaleReport)
        ));
        let mut other_scope = saved.clone();
        other_scope.occurrence_scope[0] ^= 1;
        assert!(matches!(
            ReviewBasis::recapture_reopened(&reopened, &other_scope, input),
            Err(TxtError::StaleReport)
        ));
        let recaptured = ReviewBasis::recapture_reopened(&reopened, &saved, input).unwrap();
        assert_eq!(
            recaptured.persisted_functional_availability(),
            ReviewEvidenceAvailability::Complete
        );
        assert_eq!(
            recaptured.persisted_functional_nominal_availability(),
            ReviewEvidenceAvailability::Complete
        );
        assert_eq!(
            recaptured.persisted_c11_diagnostic_availability(),
            ReviewEvidenceAvailability::OmittedOnReopen
        );

        let trimmed = saved.without_large_functional_nominal_evidence().unwrap();
        let trimmed_report = trimmed.restore(input.as_bytes(), &report, &report).unwrap();
        let again = ReviewBasis::recapture_reopened(&trimmed_report, &trimmed, input).unwrap();
        assert_eq!(
            again.persisted_functional_nominal_availability(),
            ReviewEvidenceAvailability::OmittedSnapshotLimit
        );
        assert_eq!(trimmed_report.nemo_product_observations().len(), 1);
        assert!(!trimmed_report.c11_functional_nominal().is_available());

        let legacy = saved.without_review_evidence_metadata().unwrap();
        let old_json = serde_json::to_string(&legacy).unwrap();
        assert!(!old_json.contains("functional"));
        let legacy: ReviewBasis = serde_json::from_str(&old_json).unwrap();
        let old_report = legacy.restore(input.as_bytes(), &report, &report).unwrap();
        let old_rebound = ReviewBasis::recapture_reopened(&old_report, &legacy, input).unwrap();
        assert_eq!(
            old_rebound.persisted_functional_availability(),
            ReviewEvidenceAvailability::Unavailable
        );
        assert_eq!(
            old_rebound.persisted_functional_nominal_availability(),
            ReviewEvidenceAvailability::Unavailable
        );
        assert!(old_report.nemo_product_observations().is_empty());
        assert!(!old_report.c11_functional_nominal().is_available());

        let mut damaged = saved;
        if let SavedEvidence::Complete(rows) = &mut damaged.functional_review_evidence {
            rows.product[0].raw.start += 1; // split the multibyte É
        }
        let reopened = damaged.restore(input.as_bytes(), &report, &report).unwrap();
        assert!(reopened.nemo_product_observations().is_empty());
        let again = ReviewBasis::recapture_reopened(&reopened, &damaged, input).unwrap();
        assert_eq!(
            again.persisted_functional_availability(),
            ReviewEvidenceAvailability::InvalidTrace
        );
        assert!(saved_source_changed_is_stale(&again, input, &report));
    }

    fn saved_source_changed_is_stale(
        basis: &ReviewBasis,
        input: &str,
        session: &TxtSession,
    ) -> bool {
        matches!(
            basis.restore(format!("{input}!").as_bytes(), session, session),
            Err(TxtError::StaleReport)
        )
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
