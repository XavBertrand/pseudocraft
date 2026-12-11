//! Explicit product policy, applied only after NeMo final_entities.
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError,
    arbitration::reconcile, observations::ObservationRegistry, review::identity_category,
};
use crate::inference::{InferenceError, NemoEntity, NemoOutput, NemoProfile};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NemoDisposition {
    /// Deliberately preserved as business content, not a model rejection.
    PreservedByProfile,
    CoveredByIndependentRule,
    ReviewRequired,
    Accepted,
}

#[derive(Clone, Debug)]
pub struct NemoProductObservation {
    pub raw: NemoEntity,
    pub mapped_category: Option<Category>,
    pub disposition: NemoDisposition,
}

fn product_category(label: &str, profile: NemoProfile) -> Option<Category> {
    use Category::*;
    Some(match label {
        // This is a conservative type-level profile, not a claim that every
        // standalone date or amount in a legal document is public.
        "date" | "date_time" | "time" | "court_name" | "monetary_amount"
            if profile == NemoProfile::LegalFr =>
        {
            return None;
        }
        "first_name" | "last_name" | "person_name" => Person,
        "company_name"
        | "organization_name"
        | "university"
        | "court_name"
        | "prison_detention_facility" => Organization,
        "city" | "county" | "state" | "state_or_region" | "country" | "place_name" | "landmark" => {
            Location
        }
        "street_address" | "address" => Address,
        "phone_number" => PhoneNumber,
        "email" => Email,
        "url" => Url,
        "credit_debit_card" => CreditCard,
        "iban" => Iban,
        "employee_id" => EmployeeId,
        "license_plate" => LicensePlate,
        "passport_number" => Passport,
        "user_name" => Username,
        // A birth date may be detected in a format not supported by the
        // historical date shifter. A neutral exact-span mask is reversible.
        _ => SensitiveData,
    })
}

pub(super) fn integrate(
    input: &[u8],
    text: &str,
    output: NemoOutput,
    rules: Vec<Detection>,
    mut pending: Vec<Detection>,
    observations: ObservationRegistry,
    mut failure: impl FnMut(crate::inference::NemoProductFailure, usize, usize),
) -> Result<DetectionReport, TxtError> {
    use crate::inference::NemoProductFailure;
    let bad = || TxtError::Inference(InferenceError::IncompleteAnalysis);
    let common = reconcile(rules, |_, _| {});
    pending.extend(common.review);
    let mut accepted = common.automatic;
    let independent_count = accepted.len();
    let pending_independent = pending.len();
    let mut product_observations = Vec::with_capacity(output.entities.len());
    let mut last_end = 0;
    let total = output.entities.len();
    for (index, raw) in output.entities.into_iter().enumerate() {
        let span = ByteSpan {
            start: raw.start,
            end: raw.end,
        };
        if raw.start < last_end
            || raw.label.is_empty()
            || raw.source.is_empty()
            || raw.score.is_some_and(|score| !(0.0..=1.0).contains(&score))
        {
            #[cfg(feature = "nemo-qualification")]
            eprintln!("Windows NeMo synthetic qualification: product_failure=FinalEntityContract");
            failure(NemoProductFailure::FinalEntityContract, index, total);
            return Err(bad());
        }
        span.slice(text).map_err(|_| {
            #[cfg(feature = "nemo-qualification")]
            eprintln!("Windows NeMo synthetic qualification: product_failure=FinalEntityUtf8Span");
            failure(NemoProductFailure::Utf8Span, index, total);
            bad()
        })?;
        last_end = raw.end;
        let mapped_category = product_category(&raw.label, output.profile);
        let disposition = if let Some(category) = mapped_category {
            let intersects = |d: &Detection| d.span.start < span.end && span.start < d.span.end;
            let covers = |d: &Detection| d.span.start <= span.start && span.end <= d.span.end;
            let independent = &accepted[..independent_count];
            let common_pending = &pending[..pending_independent];
            // Never replace, reject, or silently truncate an existing critical
            // obligation. A partial conflict needs a qualified policy before
            // building a review, rather than a silently incomplete export.
            if independent.iter().any(|d| {
                covers(d) && (!category.requires_masking() || d.category.requires_masking())
            }) && !common_pending.iter().any(intersects)
            {
                NemoDisposition::CoveredByIndependentRule
            } else if common_pending
                .iter()
                .any(|d| d.span == span && d.category == category && category.requires_masking())
            {
                // An existing mandatory decision still protects this exact span.
                NemoDisposition::ReviewRequired
            } else if independent.iter().any(intersects) || common_pending.iter().any(intersects) {
                #[cfg(feature = "nemo-qualification")]
                eprintln!(
                    "Windows NeMo synthetic qualification: product_failure=IndependentRuleOverlap"
                );
                failure(NemoProductFailure::IndependentRuleOverlap, index, total);
                return Err(bad());
            } else {
                let item = Detection {
                    span,
                    category,
                    confidence: Confidence(raw.score.unwrap_or_default() as f32),
                    source: DetectionSource::Nemo,
                    identity: None,
                };
                if identity_category(category) || (!output.llm_enabled && raw.source == "fallback")
                {
                    // Fallback-only output does not become an automatic mask
                    // in the explicit no-Qwen mode. A coalesced candidate
                    // with an accepted independent origin cannot have source
                    // "fallback" (N6 representative_source). First/last name
                    // still never imply that two spans share an identity.
                    pending.push(item);
                    NemoDisposition::ReviewRequired
                } else {
                    accepted.push(item);
                    NemoDisposition::Accepted
                }
            }
        } else {
            NemoDisposition::PreservedByProfile
        };
        product_observations.push(NemoProductObservation {
            raw,
            mapped_category,
            disposition,
        });
    }
    accepted.sort_by_key(Detection::span);
    pending.sort_by_key(|item| (item.span, item.category));
    pending.dedup_by_key(|item| (item.span, item.category));
    accepted.retain(|d| {
        !pending
            .iter()
            .any(|p| p.span.start < d.span.end && d.span.start < p.span.end)
    });
    Ok(DetectionReport {
        entities: accepted,
        observations: observations.into_observations(),
        recovery_budget: Default::default(),
        nemo_profile: Some(output.profile),
        nemo_llm_enabled: Some(output.llm_enabled),
        nemo_product_observations: product_observations.into(),
        nemo_native_evidence: output.evidence.into(),
        identifier_reviews: pending,
        homonym_reviews: Default::default(),
        reviewed_aliases: Vec::new(),
        identity_claims: Default::default(),
        review_choices: Default::default(),
        review_prepared: false,
        export_guard: Vec::new(),
        guard_context_conflicts: Vec::new(),
        source_digest: Sha256::digest(input).into(),
        historical_occurrence_scope: None,
        dictionary_digest: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference::{EntitySpan, InferenceEngine, InferenceInput};
    use crate::txt::{ReviewDecision, TxtSession};

    struct Replay(Option<NemoOutput>);
    impl InferenceEngine for Replay {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("NeMo must not call historical model inference")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            self.0
                .take()
                .map(Some)
                .ok_or(InferenceError::IncompleteAnalysis)
        }
    }

    fn entity(text: &str, value: &str, label: &str) -> NemoEntity {
        let start = text.find(value).unwrap();
        NemoEntity {
            start,
            end: start + value.len(),
            label: label.to_owned(),
            source: "detector".to_owned(),
            score: Some(0.82),
        }
    }

    #[test]
    fn evidence_is_local_and_does_not_change_review_or_rewrite_after_resume() {
        use crate::inference::nemo_evidence::NemoEvidence;
        use crate::txt::ReviewBasis;
        let text = "\u{feff}Élodie signe à Lyon. Contact : test@example.invalid.\r\n";
        let entity = entity(text.trim_start_matches('\u{feff}'), "Lyon", "city");
        let evidence: NemoEvidence = serde_json::from_value(serde_json::json!({
            "availability": "complete",
            "observations": [{
                "reference": {"detection_result_id":"r1","observation_id":"o1"},
                "start": entity.start, "end":entity.end, "proposed_label":"city",
                "effective_label":"city", "native_score":0.82,"source":"initial_detector",
                "source_instance":"gliner-pii-detector","route":"llm_validation","admission":"accepted",
                "reason":"validator_keep","arbitration":"published"
            }]
        })).unwrap();
        let historic = TxtSession::with_seed([42; 32]);
        let make = |evidence| {
            historic
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::LegalFr,
                        llm_enabled: true,
                        evidence,
                        entities: vec![entity.clone()],
                    })),
                )
                .unwrap()
        };
        let with = make(evidence.clone());
        let without = make(NemoEvidence::Unavailable);
        assert_eq!(
            serde_json::to_vec(&with).unwrap(),
            serde_json::to_vec(&without).unwrap()
        );
        let snapshot = ReviewBasis::capture(&with).unwrap();
        let old_snapshot = ReviewBasis::capture(&without).unwrap();
        let snapshot_json = serde_json::to_string(&snapshot).unwrap();
        assert!(!snapshot_json.contains("Lyon") && !snapshot_json.contains("Élodie"));
        let restored: ReviewBasis = serde_json::from_str(&snapshot_json).unwrap();
        let old_json = serde_json::to_string(&old_snapshot).unwrap();
        assert!(!old_json.contains("nemo_native_evidence"));
        let restored_old: ReviewBasis = serde_json::from_str(&old_json).unwrap();
        let mut a = TxtSession::from_snapshot(historic.snapshot()).unwrap();
        let mut b = TxtSession::from_snapshot(historic.snapshot()).unwrap();
        let with = restored.restore(text.as_bytes(), &historic, &a).unwrap();
        let without = restored_old
            .restore(text.as_bytes(), &historic, &b)
            .unwrap();
        assert!(with.nemo_native_evidence() == &evidence);
        assert!(without.nemo_native_evidence().is_unavailable());
        assert_eq!(
            serde_json::to_vec(&with).unwrap(),
            serde_json::to_vec(&without).unwrap()
        );
        let a_bytes = a.rewrite(text.as_bytes(), with).unwrap().bytes;
        let b_bytes = b.rewrite(text.as_bytes(), without).unwrap().bytes;
        assert_eq!(a_bytes, b_bytes);
        let pseudonymized = std::str::from_utf8(&a_bytes).unwrap();
        assert!(!pseudonymized.contains("test@example.invalid"));
        assert_eq!(
            a.restore(pseudonymized).plain_text.as_bytes(),
            text.as_bytes()
        );
        assert!(
            snapshot
                .without_large_nemo_evidence(true)
                .unwrap()
                .restore(text.as_bytes(), &historic, &a)
                .unwrap()
                .nemo_native_evidence()
                .observations()
                .is_none()
        );
        assert_eq!(
            serde_json::to_string(&snapshot.without_large_nemo_evidence(false).unwrap()).unwrap(),
            old_json
        );
    }

    #[test]
    fn no_llm_requires_explicit_review_for_fallback_without_discarding_critical_rules() {
        let text = "Courriel : test@example.invalid. Rendez-vous à Toulouse.";
        let start = text.find("Toulouse").unwrap();
        let candidate = NemoEntity {
            start,
            end: start + "Toulouse".len(),
            label: "city".to_owned(),
            source: "fallback".to_owned(),
            score: Some(0.9),
        };
        let mut session = TxtSession::with_seed([42; 32]);
        let report = session
            .detect(
                text.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    evidence: Default::default(),
                    profile: NemoProfile::LegalFr,
                    llm_enabled: false,
                    entities: vec![candidate],
                })),
            )
            .unwrap();
        assert_eq!(report.nemo_llm_enabled(), Some(false));
        assert!(matches!(
            session.rewrite(text.as_bytes(), report.clone()),
            Err(TxtError::ReviewRequired)
        ));
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_eq!(
            report.identifier_reviews()[0].category(),
            Category::Location
        );
        assert!(
            report
                .entities
                .iter()
                .any(|item| item.category() == Category::Email)
        );
    }

    #[test]
    fn exact_spans_profiles_critical_and_round_trip() {
        let input =
            "État civil : Zoé Brune | 12 rue du Lys | à Laval | 6,40 € | preuve@example.test\r\n";
        let entities = vec![
            entity(input, "Zoé", "first_name"),
            entity(input, "Brune", "last_name"),
            entity(input, "12 rue du Lys", "street_address"),
            entity(input, "Laval", "city"),
            entity(input, "6,40 €", "monetary_amount"),
            entity(input, "preuve@example.test", "email"),
        ];
        for profile in [NemoProfile::LegalFr, NemoProfile::Reference] {
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    input.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        evidence: Default::default(),
                        profile,
                        llm_enabled: true,
                        entities: entities.clone(),
                    })),
                )
                .unwrap();
            assert_eq!(report.nemo_profile(), Some(profile));
            let audit = report.nemo_product_observations();
            assert_eq!(audit.len(), 6);
            assert_eq!(audit[0].raw.start, input.find("Zoé").unwrap());
            assert_eq!(audit[0].disposition, NemoDisposition::ReviewRequired);
            assert_eq!(audit[1].disposition, NemoDisposition::ReviewRequired);
            assert_eq!(audit[2].mapped_category, Some(Category::Address));
            assert_eq!(audit[3].mapped_category, Some(Category::Location));
            assert_eq!(
                audit[5].disposition,
                NemoDisposition::CoveredByIndependentRule
            );
            assert_eq!(report.identifier_reviews().len(), 2);
            assert!(matches!(
                session.rewrite(input.as_bytes(), report.clone()),
                Err(TxtError::ReviewRequired)
            ));
            let known = report.clone();
            let plan = session
                .prepare_review(input.as_bytes(), &mut report)
                .unwrap();
            report
                .resolve_export_review(
                    input.as_bytes(),
                    &plan,
                    &[ReviewDecision::Mask, ReviewDecision::Mask],
                    &known,
                )
                .unwrap();
            let output = session.rewrite(input.as_bytes(), report).unwrap();
            let written = std::str::from_utf8(&output.bytes).unwrap();
            for value in [
                "Zoé",
                "Brune",
                "12 rue du Lys",
                "Laval",
                "preuve@example.test",
            ] {
                assert!(!written.contains(value));
            }
            assert_eq!(written.contains("6,40 €"), profile == NemoProfile::LegalFr);
            assert_eq!(
                output.restore(written).plain_text.as_bytes(),
                input.as_bytes()
            );
        }
    }

    #[test]
    fn native_taxonomy_is_mapped_without_inferring_ownership() {
        let cases = [
            ("first_name", Category::Person),
            ("last_name", Category::Person),
            ("company_name", Category::Organization),
            ("organization_name", Category::Organization),
            ("city", Category::Location),
            ("address", Category::Address),
            ("street_address", Category::Address),
            ("date_of_birth", Category::SensitiveData),
            ("password", Category::SensitiveData),
            ("national_id", Category::SensitiveData),
        ];
        for (label, category) in cases {
            for profile in [NemoProfile::Reference, NemoProfile::LegalFr] {
                assert_eq!(product_category(label, profile), Some(category));
            }
        }
        let text = "Zoé puis Zoé";
        let a = entity(text, "Zoé", "first_name");
        let b = NemoEntity {
            start: text.rfind("Zoé").unwrap(),
            end: text.len(),
            ..a.clone()
        };
        let session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                text.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    evidence: Default::default(),
                    llm_enabled: true,
                    profile: NemoProfile::Reference,
                    entities: vec![a, b],
                })),
            )
            .unwrap();
        let basis = super::super::ReviewBasis::capture(&report).unwrap();
        let reopened = basis.restore(text.as_bytes(), &session, &session).unwrap();
        assert_eq!(reopened.nemo_profile(), Some(NemoProfile::Reference));
        let plan = session
            .prepare_review(text.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 2);
        assert!(plan.pending.iter().all(|item| item.candidates.is_empty()));
    }

    #[test]
    fn invalid_geometry_and_partial_overlap_do_not_create_a_report() {
        let text = "Écrire à preuve@example.test.";
        let session = TxtSession::with_seed([42; 32]);
        let mut bad = entity(text, "Écrire", "person_name");
        bad.start = 1;
        let conflict = entity(text, "à preuve@example", "organization_name");
        struct ObservedReplay {
            replay: Replay,
            failure: Option<(crate::inference::NemoProductFailure, usize, usize)>,
        }
        impl InferenceEngine for ObservedReplay {
            fn infer(
                &mut self,
                input: InferenceInput<'_>,
            ) -> Result<Vec<EntitySpan>, InferenceError> {
                self.replay.infer(input)
            }
            fn final_nemo_entities(
                &mut self,
                input: &str,
            ) -> Result<Option<NemoOutput>, InferenceError> {
                self.replay.final_nemo_entities(input)
            }
            fn report_nemo_product_failure(
                &mut self,
                reason: crate::inference::NemoProductFailure,
                completed: usize,
                total: usize,
            ) {
                self.failure = Some((reason, completed, total));
            }
        }
        use crate::inference::NemoProductFailure;
        for (raw, expected) in [
            (bad, NemoProductFailure::Utf8Span),
            (conflict, NemoProductFailure::IndependentRuleOverlap),
        ] {
            let mut observed = ObservedReplay {
                replay: Replay(Some(NemoOutput {
                    evidence: Default::default(),
                    llm_enabled: true,
                    profile: NemoProfile::LegalFr,
                    entities: vec![raw],
                })),
                failure: None,
            };
            let result = session.detect(text.as_bytes(), &mut observed);
            assert!(matches!(
                result,
                Err(TxtError::Inference(InferenceError::IncompleteAnalysis))
            ));
            assert_eq!(observed.failure, Some((expected, 0, 1)));
        }
    }
}
