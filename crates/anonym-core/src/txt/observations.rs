//! In-memory evidence from this analysis. No source text or serialization.
//! Observation, admission, arbitration and eventual protection are independent.

use super::{ByteSpan, Category, Confidence, Detection, DetectionSource, detection::Identity};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservationOrigin {
    Rule,
    OcrGeometry,
    PrimaryModel,
    Propagation,
    RecoveryHint,
    RecoveryModel,
    IdentityReconciliation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Evidence {
    DeterministicRule,
    Geometry,
    ModelPrediction,
    ModelBelowThreshold,
    NominativeContext,
    Formatting,
    ExplicitField,
    NamePair,
    LocalIdentity,
    BelowThreshold,
    InvalidRefinement,
    ProtectedRange,
    ReservedRange,
    SeparatePhoneField,
    NotAlphanumeric,
    CoordinatedNames,
    NotAName,
    RuleValidation,
    ExplicitNonNominativeRole,
    RoleRequiresReview,
    DeterministicCategory,
    CompletedOrganization,
    OverlappingWinner,
    MissingLocalSupport,
    NoPropagationOutcome,
    ReconciledRuleField,
    ContradictoryTitle,
    ContradictoryFullName,
    ModelOrRuleProtection,
    RecoveryWindowTooLarge,
    RecoveryModelUnavailable,
    RecoveryUnconfirmed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    Observed,
    Accepted,
    ReviewRequired,
    Rejected(Evidence),
    Reclassified(Evidence),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Arbitration {
    NotConsidered,
    CorroboratesSeed,
    ExcludedFromSeeds,
}

/// A sensitivity observation is not necessarily a reusable name anchor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LearningAuthority {
    None,
    Independent,
}

#[derive(Clone)]
pub struct Observation {
    pub span: ByteSpan,
    pub category: Category,
    pub origin: ObservationOrigin,
    pub native_confidence: Option<Confidence>,
    /// Current evaluated range and category, without deleting the original pair.
    pub evaluated: (ByteSpan, Category),
    pub favorable: Vec<Evidence>,
    pub against: Vec<Evidence>,
    pub admission: Admission,
    pub arbitration: Arbitration,
    pub(super) identities: Vec<Identity>,
    pub(super) locally_supported: Vec<Identity>,
    pub(super) unqualified: Vec<Identity>,
    pub(super) incompatible: Vec<Identity>,
}

impl Observation {
    /// Only surviving independent evidence has authority. Match the existing
    /// full-name learning threshold, not the lower protection threshold.
    pub fn learning_authority(&self) -> LearningAuthority {
        if self.admission == Admission::Accepted
            && self.arbitration == Arbitration::CorroboratesSeed
            && match self.origin {
                ObservationOrigin::Rule | ObservationOrigin::OcrGeometry => true,
                ObservationOrigin::PrimaryModel => self
                    .native_confidence
                    .is_some_and(|score| score.get() >= 0.90),
                _ => false,
            }
        {
            LearningAuthority::Independent
        } else {
            LearningAuthority::None
        }
    }

    pub fn candidate_identity_count(&self) -> usize {
        self.identities.len()
    }

    pub fn unqualified_identity_count(&self) -> usize {
        self.unqualified.len()
    }

    pub fn incompatible_identity_count(&self) -> usize {
        self.incompatible.len()
    }

    pub(super) fn reject(&mut self, reason: Evidence) {
        self.against.push(reason);
        self.admission = Admission::Rejected(reason);
    }
}

#[derive(Default)]
pub(super) struct ObservationRegistry(Vec<Observation>);

impl ObservationRegistry {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn at(&mut self, index: usize) -> &mut Observation {
        &mut self.0[index]
    }

    pub(super) fn add(
        &mut self,
        span: ByteSpan,
        category: Category,
        origin: ObservationOrigin,
        native_confidence: Option<Confidence>,
        favorable: Vec<Evidence>,
    ) -> &mut Observation {
        self.0.push(Observation {
            span,
            category,
            origin,
            native_confidence,
            evaluated: (span, category),
            favorable,
            against: Vec::new(),
            admission: Admission::Observed,
            arbitration: Arbitration::NotConsidered,
            identities: Vec::new(),
            locally_supported: Vec::new(),
            unqualified: Vec::new(),
            incompatible: Vec::new(),
        });
        self.0.last_mut().expect("just inserted")
    }

    pub(super) fn rule(&mut self, detection: &Detection) -> &mut Observation {
        self.add(
            detection.span,
            detection.category,
            ObservationOrigin::Rule,
            None,
            vec![Evidence::DeterministicRule],
        )
    }

    pub(super) fn reject_protected_rules(&mut self, overlaps: impl Fn(ByteSpan) -> bool) {
        for observation in self.0.iter_mut().filter(|item| {
            item.origin == ObservationOrigin::Rule
                && item.admission == Admission::Accepted
                && overlaps(item.span)
        }) {
            observation.reject(Evidence::ProtectedRange);
        }
    }

    pub(super) fn mark_seeds(&mut self, seeds: &[Detection]) {
        let winners: BTreeSet<_> = seeds
            .iter()
            .map(|item| {
                let score =
                    (item.source == DetectionSource::Model).then(|| item.confidence.0.to_bits());
                (item.span, item.category, item.source, score)
            })
            .collect();
        for observation in self
            .0
            .iter_mut()
            .filter(|item| item.admission == Admission::Accepted)
        {
            let (span, category) = observation.evaluated;
            let source = match observation.origin {
                ObservationOrigin::PrimaryModel => DetectionSource::Model,
                ObservationOrigin::Rule | ObservationOrigin::OcrGeometry => DetectionSource::Rule,
                _ => continue,
            };
            let score = observation.native_confidence.map(|score| score.0.to_bits());
            let exact = winners.contains(&(span, category, source, score));
            observation.arbitration = if exact {
                Arbitration::CorroboratesSeed
            } else {
                Arbitration::ExcludedFromSeeds
            };
        }
    }

    pub(super) fn mark_propagation(&mut self, entities: &[Detection], reviews: &[Detection]) {
        let admitted: BTreeSet<_> = entities
            .iter()
            .map(|item| (item.span, item.category))
            .collect();
        let pending: BTreeSet<_> = reviews
            .iter()
            .map(|item| (item.span, item.category))
            .collect();
        for observation in self
            .0
            .iter_mut()
            .filter(|item| item.origin == ObservationOrigin::Propagation)
        {
            observation.admission = if pending.contains(&observation.evaluated) {
                Admission::ReviewRequired
            } else if admitted.contains(&observation.evaluated) {
                Admission::Accepted
            } else {
                observation.against.push(Evidence::NoPropagationOutcome);
                Admission::Rejected(Evidence::NoPropagationOutcome)
            };
        }
    }

    pub(super) fn weaker_people(&self) -> BTreeSet<ByteSpan> {
        self.0
            .iter()
            .filter(|item| {
                item.category == Category::Person
                    && item.origin == ObservationOrigin::PrimaryModel
                    && item.admission == Admission::Rejected(Evidence::BelowThreshold)
                    && item
                        .native_confidence
                        .is_some_and(|score| (0.45..=0.55).contains(&score.get()))
            })
            .map(|item| item.span)
            .collect()
    }

    pub(super) fn independent_anchors(&self) -> BTreeSet<(ByteSpan, Category)> {
        self.0
            .iter()
            .filter(|item| item.learning_authority() == LearningAuthority::Independent)
            .map(|item| item.evaluated)
            .collect()
    }

    pub(super) fn into_observations(self) -> std::sync::Arc<[Observation]> {
        self.0.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
    use crate::txt::detect;

    struct Predictions(Vec<(&'static str, &'static str, f32)>);

    impl InferenceEngine for Predictions {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(self
                .0
                .iter()
                .map(|(value, label, score)| {
                    let start = input.text.find(value).unwrap();
                    EntitySpan {
                        start,
                        end: start + value.len(),
                        label: (*label).into(),
                        score: *score,
                    }
                })
                .collect())
        }
    }

    #[test]
    fn production_detect_keeps_distinct_sources_and_rejected_utf8_model_span() {
        let text = "Équipe: aide@example.invalid. Élodie Gréval signe.";
        let report = detect(
            text.as_bytes(),
            &mut Predictions(vec![
                ("aide@example.invalid", "email", 0.95),
                ("Élodie Gréval", "person", 0.55),
            ]),
        )
        .unwrap();
        let same_range: Vec<_> = report
            .observations()
            .iter()
            .filter(|item| item.span.slice(text).unwrap() == "aide@example.invalid")
            .collect();
        assert!(
            same_range
                .iter()
                .any(|item| item.origin == ObservationOrigin::Rule
                    && item.native_confidence.is_none())
        );
        assert!(
            same_range
                .iter()
                .any(|item| item.origin == ObservationOrigin::PrimaryModel
                    && item.native_confidence.unwrap().get() == 0.95)
        );
        let rejected = report
            .observations()
            .iter()
            .find(|item| item.span.slice(text).unwrap() == "Élodie Gréval")
            .unwrap();
        assert_eq!(
            rejected.admission,
            Admission::Rejected(Evidence::BelowThreshold)
        );
        assert_eq!(rejected.against, [Evidence::BelowThreshold]);
        assert_eq!(
            &text[rejected.span.start..rejected.span.end],
            "Élodie Gréval"
        );
        assert!(
            !report
                .entities
                .iter()
                .any(|item| item.span == rejected.span)
        );
        assert!(
            !serde_json::to_value(report)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("observations")
        );
    }

    #[test]
    fn equal_span_cross_category_observations_do_not_disappear_when_arbitrated() {
        let text = "Élodie Gréval signe.";
        let report = detect(
            text.as_bytes(),
            &mut Predictions(vec![
                ("Élodie Gréval", "person", 0.98),
                ("Élodie Gréval", "organization", 0.91),
            ]),
        )
        .unwrap();
        let observations: Vec<_> = report
            .observations()
            .iter()
            .filter(|item| item.origin == ObservationOrigin::PrimaryModel)
            .collect();
        assert_eq!(observations.len(), 2);
        assert!(
            observations
                .iter()
                .any(|item| item.arbitration == Arbitration::CorroboratesSeed)
        );
        assert!(
            observations
                .iter()
                .any(|item| item.arbitration == Arbitration::ExcludedFromSeeds)
        );
    }

    #[test]
    fn local_counter_evidence_does_not_remove_other_positive_evidence() {
        let mut registry = ObservationRegistry::default();
        let span = ByteSpan { start: 0, end: 3 };
        let observed = registry.add(
            span,
            Category::Person,
            ObservationOrigin::Propagation,
            None,
            vec![Evidence::LocalIdentity],
        );
        let id = |canonical: &str| Identity {
            canonical: canonical.into(),
            form: super::super::detection::Form::Surname,
        };
        observed.identities.extend([id("first"), id("second")]);
        observed.incompatible.push(id("second"));
        observed.reject(Evidence::ContradictoryTitle);
        let all = registry.into_observations();
        assert_eq!(all[0].candidate_identity_count(), 2);
        assert_eq!(all[0].incompatible_identity_count(), 1);
        assert_eq!(all[0].favorable, [Evidence::LocalIdentity]);
        assert_eq!(all[0].against, [Evidence::ContradictoryTitle]);
    }

    #[test]
    fn a_labelled_role_and_a_name_with_the_same_spelling_are_separate_occurrences() {
        let text = "Fonction : maire.\nMme MAIRE confirme.";
        let report = detect(
            text.as_bytes(),
            &mut Predictions(vec![("maire", "person", 0.96), ("MAIRE", "person", 0.96)]),
        )
        .unwrap();
        assert!(report.observations().iter().any(|record| {
            record.span.slice(text).unwrap() == "maire"
                && record.admission == Admission::Rejected(Evidence::ExplicitNonNominativeRole)
        }));
        assert!(report.entities.iter().any(|record| {
            record.span.slice(text).unwrap() == "MAIRE" && record.category == Category::Person
        }));
    }

    #[test]
    fn a_generic_title_in_prose_can_require_review_without_rejecting_a_nearby_name() {
        let text = "La juge aux affaires familiales entend Mme Élodie Gréval.";
        let report = detect(
            text.as_bytes(),
            &mut Predictions(vec![
                ("juge aux affaires familiales", "person", 0.96),
                ("Élodie Gréval", "person", 0.96),
            ]),
        )
        .unwrap();
        assert!(report.observations().iter().any(|record| {
            record.span.slice(text).unwrap() == "juge aux affaires familiales"
                && record.admission == Admission::ReviewRequired
                && record.against.contains(&Evidence::RoleRequiresReview)
        }));
        assert!(report.entities.iter().any(|record| {
            record.span.slice(text).unwrap() == "Élodie Gréval"
                && record.category == Category::Person
        }));
    }

    #[test]
    fn independent_critical_rule_overrides_only_the_model_category_for_that_span() {
        let text = "Matricule RH : XZ-9042";
        let report = detect(
            text.as_bytes(),
            &mut Predictions(vec![("XZ-9042", "person", 0.99)]),
        )
        .unwrap();
        assert!(report.observations().iter().any(|record| {
            record.category == Category::Person
                && record.evaluated.1 == Category::EmployeeId
                && record.admission == Admission::Reclassified(Evidence::DeterministicCategory)
        }));
        assert_eq!(report.entities.len(), 1);
        assert!(
            report
                .entities
                .iter()
                .any(|record| record.category == Category::EmployeeId)
        );
    }
}
