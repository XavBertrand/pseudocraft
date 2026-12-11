//! Explicit product policy, applied only after NeMo final_entities.
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError,
    arbitration::reconcile, observations::ObservationRegistry, protected::ProtectedRanges,
    review::identity_category, surface::restoration_boundary,
};
use crate::inference::{InferenceError, NemoEntity, NemoOutput, NemoProductFailure, NemoProfile};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NemoDisposition {
    /// Deliberately preserved as business content, not a model rejection.
    PreservedByProfile,
    CoveredByIndependentRule,
    ReviewRequired,
    /// Only the non-covered parts become neutral, mandatory review items.
    PartialIndependentCoverage {
        neutral_fragments: usize,
    },
    Accepted,
}

#[derive(Clone, Debug)]
pub struct NemoProductObservation {
    pub raw: NemoEntity,
    pub mapped_category: Option<Category>,
    pub disposition: NemoDisposition,
}

// Subtract verified independent masks from one final native range. Whitespace
// at the edges of a gap is layout, not a second mixed-category replacement.
// Keep the separator between two pseudonyms: the inverse matcher deliberately
// does not recognize keys glued to another word.
fn neutral_gaps(
    text: &str,
    span: ByteSpan,
    independent: &[Detection],
    protected: &ProtectedRanges,
) -> Result<Vec<ByteSpan>, NemoProductFailure> {
    if protected.overlaps(span) || independent.iter().any(|rule| protected.overlaps(rule.span)) {
        return Err(NemoProductFailure::IndependentRulePreservedContent);
    }
    if independent.is_empty()
        || independent
            .iter()
            .any(|rule| !rule.category.requires_masking())
    {
        return Err(NemoProductFailure::IndependentRuleUnverified);
    }
    let mut gaps = Vec::new();
    let mut cursor = span.start;
    let mut add_gap = |start: usize, end: usize, between_left: bool, between_right: bool| {
        let surface = text
            .get(start..end)
            .ok_or(NemoProductFailure::IndependentRuleUnsafeBoundary)?;
        let trimmed_start = surface.trim_start();
        let trimmed = trimmed_start.trim_end();
        if trimmed.is_empty() {
            return Ok(());
        }
        let gap = ByteSpan {
            start: end - trimmed_start.len(),
            end: end - trimmed_start.len() + trimmed.len(),
        };
        if (between_left && gap.start == start)
            || (between_right && gap.end == end)
            || !restoration_boundary(text, gap.start, gap.end)
        {
            return Err(NemoProductFailure::IndependentRuleUnsafeBoundary);
        }
        gaps.push(gap);
        Ok(())
    };
    for (index, rule) in independent.iter().enumerate() {
        if cursor < rule.span.start {
            add_gap(cursor, rule.span.start, index != 0, true)?;
        }
        cursor = rule.span.end;
    }
    if cursor < span.end {
        add_gap(cursor, span.end, true, false)?;
    }
    Ok(gaps)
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
    mut failure: impl FnMut(NemoProductFailure, usize, usize),
) -> Result<DetectionReport, TxtError> {
    let bad = || TxtError::Inference(InferenceError::IncompleteAnalysis);
    let common = reconcile(rules, |_, _| {});
    pending.extend(common.review);
    let independent = common.automatic;
    let mut accepted = Vec::new();
    let pending_independent = pending.len();
    let protected = std::cell::OnceCell::new();
    let mut product_observations = Vec::with_capacity(output.entities.len());
    let mut last_end = 0;
    let mut first_unresolved = None;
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
            // Reconciled independent automatic ranges are ordered and disjoint.
            let begin = independent.partition_point(|d| d.span.end <= span.start);
            let end = independent.partition_point(|d| d.span.start < span.end);
            let independent = &independent[begin..end];
            let common_pending = &pending[..pending_independent];
            let needs_independent_review = common_pending.iter().any(intersects);
            if independent.iter().any(|d| {
                covers(d) && (!category.requires_masking() || d.category.requires_masking())
            }) && !needs_independent_review
            {
                NemoDisposition::CoveredByIndependentRule
            } else if common_pending
                .iter()
                .any(|d| d.span == span && d.category == category && category.requires_masking())
            {
                // An existing mandatory decision still protects this exact span.
                NemoDisposition::ReviewRequired
            } else if !independent.is_empty() || needs_independent_review {
                let projection = if needs_independent_review {
                    Err(NemoProductFailure::IndependentRuleReviewPending)
                } else {
                    neutral_gaps(
                        text,
                        span,
                        independent,
                        protected.get_or_init(|| ProtectedRanges::find(text)),
                    )
                };
                let gaps = match projection {
                    Ok(gaps) => gaps,
                    Err(reason) => {
                        // Continue auditing the rest but never expose this plan.
                        first_unresolved.get_or_insert((reason, index));
                        continue;
                    }
                };
                if gaps.is_empty() {
                    NemoDisposition::CoveredByIndependentRule
                } else {
                    let neutral_fragments = gaps.len();
                    pending.extend(gaps.into_iter().map(|span| Detection {
                        span,
                        category: Category::SensitiveData,
                        confidence: Confidence(0.0),
                        source: DetectionSource::Nemo,
                        identity: None,
                    }));
                    NemoDisposition::PartialIndependentCoverage { neutral_fragments }
                }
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
    if let Some((reason, index)) = first_unresolved {
        #[cfg(feature = "nemo-qualification")]
        eprintln!("Windows NeMo synthetic qualification: product_failure={reason:?}");
        failure(reason, index, total);
        return Err(bad());
    }
    accepted.extend(independent);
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
        let text = "Objet : Écrire à preuve@example.test.";
        let session = TxtSession::with_seed([42; 32]);
        let mut bad = entity(text, "Écrire", "person_name");
        bad.start += 1;
        let conflict = entity(text, "Objet : Écrire à preuve@example", "organization_name");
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
            (
                conflict,
                NemoProductFailure::IndependentRulePreservedContent,
            ),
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

    #[test]
    fn nested_and_equal_different_categories_keep_the_original_independent_mask() {
        let text = "Contacter alpha@example.test.";
        let email = entity(text, "alpha@example.test", "email");
        for value in ["alpha", "alpha@example.test"] {
            let session = TxtSession::with_seed([42; 32]);
            let report = session
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::LegalFr,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![entity(text, value, "person_name")],
                    })),
                )
                .unwrap();
            assert!(report.identifier_reviews().is_empty());
            assert_eq!(
                report.nemo_product_observations()[0].disposition,
                NemoDisposition::CoveredByIndependentRule
            );
            assert_eq!(report.entities.len(), 1);
            assert_eq!(report.entities[0].category(), Category::Email);
            assert_eq!(
                report.entities[0].span(),
                ByteSpan {
                    start: email.start,
                    end: email.end
                }
            );
        }
    }

    #[test]
    fn pending_or_unverified_rule_and_missing_separator_remain_unresolved() {
        let text = "Sujet : Plaideur associé";
        let range = |value: &str| {
            let found = entity(text, value, "person_name");
            ByteSpan {
                start: found.start,
                end: found.end,
            }
        };
        let rule = |value, category| Detection {
            span: range(value),
            category,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        };
        let run = |value, accepted, pending, reason| {
            let mut observed = None;
            let result = integrate(
                text.as_bytes(),
                text,
                NemoOutput {
                    profile: NemoProfile::LegalFr,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![entity(text, value, "person_name")],
                },
                accepted,
                pending,
                ObservationRegistry::default(),
                |reason, index, total| observed = Some((reason, index, total)),
            );
            assert!(matches!(
                result,
                Err(TxtError::Inference(InferenceError::IncompleteAnalysis))
            ));
            assert_eq!(observed, Some((reason, 0, 1)));
        };
        run(
            "Plaideur associé",
            vec![],
            vec![rule("Plaideur", Category::Email)],
            NemoProductFailure::IndependentRuleReviewPending,
        );
        run(
            "Plaideur associé",
            vec![rule("Plaideur", Category::Location)],
            vec![],
            NemoProductFailure::IndependentRuleUnverified,
        );
        run(
            "Plaideur associé",
            vec![rule("Plai", Category::Email)],
            vec![],
            NemoProductFailure::IndependentRuleUnsafeBoundary,
        );
    }
}

#[cfg(test)]
mod independent_overlap_qualification {
    use super::*;
    use crate::inference::{EntitySpan, InferenceEngine, InferenceInput, NemoOutput};
    use crate::txt::{ReviewDecision, TxtSession};
    use std::collections::BTreeSet;

    struct Seeded(Option<NemoOutput>);
    impl InferenceEngine for Seeded {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("no historical-engine fallback or actual inference in this witness")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    fn locate(text: &str, source: &str) -> (usize, usize) {
        assert_eq!(text.match_indices(source).count(), 1);
        let start = text.find(source).unwrap();
        (start, start + source.len())
    }

    #[test]
    fn long_seeded_overlap_keeps_independent_masks_and_requires_neutral_reviews() {
        let mut text = String::new();
        for page in 1..=23 {
            use std::fmt::Write;
            if page > 1 {
                text.push_str("\r\n\x0c\r\n");
            }
            write!(text, "Dossier synthétique — page {page:02}\r\n").unwrap();
            for _ in 0..53 {
                text.push_str(
                    "La juridiction examine les demandes contradictoires et détermine la portée des pièces.\r\n",
                );
            }
            if page == 2 {
                text.push_str("Courriel exact : strict@example.test.\r\n");
            }
            if page == 9 {
                text.push_str("Mise en cause : Éloïse ; alpha@example.test.\r\n");
            }
            if page == 15 {
                text.push_str("Témoin : bravo@example.test ; Mae\u{308}lle.\r\n");
            }
            if page == 23 {
                text.push_str("Autres contacts : Chloé ; charlie@example.test référent 01 99 00 23 45 ; Paul.\r\n");
            }
        }
        assert!((100_000..128 * 1024).contains(&text.len()));
        let automatic = [
            "strict@example.test",
            "alpha@example.test",
            "bravo@example.test",
            "charlie@example.test",
            "01 99 00 23 45",
        ];
        let projected = [
            "Éloïse ;",
            "; Mae\u{308}lle",
            "Chloé ;",
            "référent",
            "; Paul",
        ];
        let expected_automatic: BTreeSet<_> = automatic.map(|s| locate(&text, s)).into();
        let expected_projected: BTreeSet<_> = projected.iter().map(|s| locate(&text, s)).collect();
        let source_input = format!("\u{feff}{text}");
        let mut expected_substitutions = expected_automatic.clone();
        expected_substitutions.extend(expected_projected.iter().copied());

        for llm_enabled in [false, true] {
            for profile in [NemoProfile::Reference, NemoProfile::LegalFr] {
                let entities = [
                    ("strict@example.test", "email"),
                    ("Éloïse ; alpha@example", "person_name"),
                    ("@example.test ; Mae\u{308}lle", "organization_name"),
                    (
                        "Chloé ; charlie@example.test référent 01 99 00 23 45 ; Paul",
                        "person_name",
                    ),
                ];
                // Anchor the suffix overlap to its unique e-mail instead of selecting
                // the shared domain blindly. All spans are original UTF-8 geometry.
                let seeds = entities
                    .into_iter()
                    .enumerate()
                    .map(|(i, (value, label))| {
                        let (start, end) = if i == 2 {
                            let anchor = text.find("bravo@example.test ; Mae\u{308}lle").unwrap();
                            let start = anchor + "bravo".len();
                            (start, start + value.len())
                        } else {
                            locate(&text, value)
                        };
                        assert_eq!(text.get(start..end), Some(value));
                        NemoEntity {
                            start,
                            end,
                            label: label.into(),
                            source: if llm_enabled { "detector" } else { "fallback" }.into(),
                            score: Some(0.82),
                        }
                    })
                    .collect::<Vec<_>>();

                let evidence = serde_json::from_value(serde_json::json!({
                    "availability": "complete",
                    "observations": seeds.iter().enumerate().map(|(i, entity)| serde_json::json!({
                        "reference": {"detection_result_id":"r1","observation_id":format!("o{}", i + 1)},
                        "start": entity.start, "end":entity.end, "proposed_label":entity.label,
                        "effective_label":entity.label, "native_score":entity.score,
                        "source":"initial_detector", "source_instance":"gliner-pii-detector",
                        "route":"llm_validation",
                        "admission": if llm_enabled { "accepted" } else { "fallback_protected" },
                        "reason": if llm_enabled { "validator_keep" } else { "llm_disabled_review" },
                        "arbitration":"published"
                    })).collect::<Vec<_>>(),
                })).unwrap();
                let mut session = TxtSession::with_seed([42; 32]);
                let report = session
                    .detect(
                        source_input.as_bytes(),
                        &mut Seeded(Some(NemoOutput {
                            profile,
                            llm_enabled,
                            evidence,
                            entities: seeds.clone(),
                        })),
                    )
                    .unwrap();
                assert_eq!(report.nemo_product_observations().len(), seeds.len());
                for (raw, seed) in report.nemo_product_observations().iter().zip(&seeds) {
                    assert_eq!((raw.raw.start, raw.raw.end), (seed.start, seed.end));
                    assert_eq!(raw.raw.label, seed.label);
                }
                assert_eq!(
                    report.nemo_product_observations()[0].disposition,
                    NemoDisposition::CoveredByIndependentRule
                );
                assert_eq!(
                    report.nemo_product_observations()[1..]
                        .iter()
                        .map(|o| o.disposition)
                        .collect::<Vec<_>>(),
                    [1, 1, 3].map(|neutral_fragments| {
                        NemoDisposition::PartialIndependentCoverage { neutral_fragments }
                    })
                );
                let evidence = report.nemo_native_evidence().clone();
                assert_eq!(evidence.observations().unwrap().len(), seeds.len());
                let review_basis = crate::txt::ReviewBasis::capture(&report).unwrap();
                let roundtrip = serde_json::from_slice::<crate::txt::ReviewBasis>(
                    &serde_json::to_vec(&review_basis).unwrap(),
                )
                .unwrap();
                let mut report = roundtrip
                    .restore(source_input.as_bytes(), &session, &session)
                    .unwrap();
                assert!(&evidence == report.nemo_native_evidence());
                let neutral = report
                    .identifier_reviews()
                    .iter()
                    .map(|review| {
                        assert_eq!(review.category, Category::SensitiveData);
                        assert!(review.identity.is_none());
                        (review.span.start, review.span.end)
                    })
                    .collect::<BTreeSet<_>>();
                assert_eq!(neutral, expected_projected);
                assert!(matches!(
                    session.rewrite(source_input.as_bytes(), report.clone()),
                    Err(TxtError::ReviewRequired)
                ));
                let known = report.clone();
                let plan = session
                    .prepare_review(source_input.as_bytes(), &mut report)
                    .unwrap();
                assert_eq!(plan.pending.len(), expected_projected.len());
                assert!(plan.pending.iter().all(|item| item.candidates.is_empty()));
                let mut rejected = report.clone();
                let mut with_keep = vec![ReviewDecision::Substitute; plan.pending.len()];
                with_keep[0] = ReviewDecision::Keep;
                assert_eq!(
                    rejected.resolve_export_review(
                        source_input.as_bytes(),
                        &plan,
                        &with_keep,
                        &known
                    ),
                    Err(TxtError::UnmaskedCritical)
                );
                // Exception only for synthetic qualification: real review remains
                // mandatory and is never auto-approved by the product.
                let decisions = vec![ReviewDecision::Substitute; plan.pending.len()];
                report
                    .resolve_export_review(source_input.as_bytes(), &plan, &decisions, &known)
                    .unwrap();
                let output = session.rewrite(source_input.as_bytes(), report).unwrap();
                let source_spans: BTreeSet<_> = output
                    .replacement_spans()
                    .iter()
                    .map(|r| (r.source.start, r.source.end))
                    .collect();
                assert_eq!(source_spans, expected_substitutions);
                assert_eq!(output.substitution_count, expected_substitutions.len());
                for fixed in automatic {
                    assert!(session.mappings().any(|m| m.original == fixed
                        && matches!(m.category, Category::Email | Category::PhoneNumber)));
                }
                assert!(
                    session
                        .mappings()
                        .all(|m| !matches!(m.category, Category::Person | Category::Organization))
                );
                let written = std::str::from_utf8(&output.bytes).unwrap();
                assert_eq!(
                    output.restore(written).plain_text.as_bytes(),
                    source_input.as_bytes()
                );
            }
        }
    }
}
