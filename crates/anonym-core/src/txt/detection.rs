#[cfg(feature = "identity-diagnostics")]
use super::identity_diagnostics::{self as diagnostics, Event, Reason, Stage};

macro_rules! trace_detection {
    ($item:expr, $stage:ident, $reason:ident) => {
        #[cfg(feature = "identity-diagnostics")]
        diagnostics::emit(|| Event::detection($item, Stage::$stage, Reason::$reason));
    };
}

macro_rules! trace_related {
    ($item:expr, $stage:expr, $reason:ident, $related:expr) => {
        #[cfg(feature = "identity-diagnostics")]
        diagnostics::emit(|| Event {
            related_span: Some($related),
            ..Event::detection($item, $stage, Reason::$reason)
        });
    };
}

use super::protected::ProtectedRanges;
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, OcrNirField,
    TxtError,
    arbitration::{Reconciliation, reconcile, structured},
    decode,
    identity::{
        AliasLists, PersonCues, following_legal_form, incompatible_full_names, organization_name,
        organization_owners, organization_seed, organization_spelling, person_name, person_owners,
        person_spelling, preceding_legal_form, remove_accents, same_person_spelling,
        spelled_medical_title, surname_particle,
    },
    name_recovery,
    observations::{
        Admission, Evidence as ObservationEvidence, ObservationOrigin, ObservationRegistry,
    },
    pseudonyms::Dictionary,
    rules,
    surface::{boundary, canonical, fold_grapheme, name_hyphen, restoration_boundary, word},
    validation::{CandidateContext, ContextualDecision},
};
use crate::inference::{InferenceEngine, InferenceError, InferenceInput};
use aho_corasick::AhoCorasick;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Form {
    Full,
    Surname,
    Initial,
    Acronym,
    Given,
    Reversed,
    GivenSurnameInitial,
    PersonInitialism,
    OrganizationShort,
    OrganizationLegal,
    PartialSurnameInitial,
}

impl Form {
    pub(super) fn valid_for(self, category: Category) -> bool {
        match self {
            Self::Full => matches!(category, Category::Person | Category::Organization),
            Self::Acronym | Self::OrganizationShort | Self::OrganizationLegal => {
                category == Category::Organization
            }
            _ => category == Category::Person,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub canonical: String,
    pub form: Form,
}

const LABELS: [(&str, Category); 13] = [
    ("person", Category::Person),
    ("organization", Category::Organization),
    ("location", Category::Location),
    ("email", Category::Email),
    ("phone_number", Category::PhoneNumber),
    ("iban", Category::Iban),
    ("credit_card", Category::CreditCard),
    ("bank_account", Category::BankAccount),
    ("address", Category::Address),
    ("license_plate", Category::LicensePlate),
    ("passport", Category::Passport),
    ("username", Category::Username),
    ("url", Category::Url),
];

pub fn detect(input: &[u8], model: &mut dyn InferenceEngine) -> Result<DetectionReport, TxtError> {
    detect_with_history(input, model, None, &[])
}

pub(super) fn detect_with_history(
    input: &[u8],
    model: &mut dyn InferenceEngine,
    history: Option<&Dictionary>,
    ocr_nir_fields: &[OcrNirField],
) -> Result<DetectionReport, TxtError> {
    detect_with_policy(input, model, history, ocr_nir_fields, false, false)
}

/// The ranges rules already read as identifiers.
pub(super) fn recognized(
    candidates: &[Detection],
    verified: &[Detection],
    reviews: &[Detection],
) -> Vec<Detection> {
    candidates
        .iter()
        .filter(|d| {
            d.category.requires_masking() || matches!(d.category, Category::Siren | Category::Siret)
        })
        .chain(verified)
        .chain(reviews)
        .cloned()
        .collect()
}

pub(super) fn detect_with_policy(
    input: &[u8],
    model: &mut dyn InferenceEngine,
    history: Option<&Dictionary>,
    ocr_nir_fields: &[OcrNirField],
    lexical: bool,
    hybrid_temporal: bool,
) -> Result<DetectionReport, TxtError> {
    let (text, _) = decode(input)?;
    let labels: Vec<_> = LABELS.iter().map(|(label, _)| label.to_string()).collect();
    let iban = rules::iban_amount_boundaries(text)?;
    let protected = ProtectedRanges::find_with_iban_splits(text, &iban.splits);
    if iban.malformed.iter().any(|&span| protected.overlaps(span)) {
        return Err(TxtError::UnmaskedCritical);
    }
    let mut observations = ObservationRegistry::default();
    let mut candidates = rules::detections_observed(text, Some(&mut observations));
    let (mut verified_identifiers, mut identifier_reviews) =
        rules::account_identifiers(text, &iban);
    if iban.malformed.iter().any(|span| {
        verified_identifiers
            .iter()
            .chain(&identifier_reviews)
            .any(|d| {
                d.span.start < span.end
                    && span.start < d.span.end
                    && !(d.span == *span && d.category == Category::SensitiveData)
            })
    }) {
        return Err(TxtError::UnmaskedCritical);
    }
    // A deterministic candidate crossing a newly reserved malformed field
    // must not be discarded by ordinary overlap reconciliation.
    if iban.malformed.iter().any(|field| {
        candidates.iter().any(|d| {
            field.start < d.span.end
                && d.span.start < field.end
                && !(field.start <= d.span.start && d.span.end <= field.end)
        })
    }) {
        return Err(TxtError::UnmaskedCritical);
    }
    for (items, admission) in [
        (&verified_identifiers, Admission::Accepted),
        (&identifier_reviews, Admission::ReviewRequired),
    ] {
        for item in items {
            let observation = observations.rule(item);
            observation.admission = admission;
            if protected.overlaps(item.span) {
                observation.reject(ObservationEvidence::ProtectedRange);
            }
        }
    }
    observations.reject_protected_rules(|span| protected.overlaps(span));
    #[cfg(feature = "identity-diagnostics")]
    for item in candidates
        .iter()
        .chain(&verified_identifiers)
        .chain(&identifier_reviews)
    {
        trace_detection!(item, Rules, Proposed);
    }
    // A social security number is one, whatever amount it seems to hold.
    let unprotected_rule = |item: &Detection| {
        let keep = item.category == Category::Nir || !protected.overlaps(item.span);
        if !keep {
            trace_detection!(item, RuleFiltering, ProtectedRange);
        }
        keep
    };
    verified_identifiers.retain(unprotected_rule);
    identifier_reviews.retain(unprotected_rule);
    if !ocr_nir_fields.is_empty() && ocr_nir_fields.len() <= 1024 {
        let overlaps =
            |left: ByteSpan, right: ByteSpan| left.start < right.end && right.start < left.end;
        let filtered: Vec<_> = ocr_nir_fields
            .iter()
            .copied()
            .filter_map(|field| {
                let (detection, automatic) =
                    super::critical_fields::ocr_nir_candidate(text, field)?;
                let span = detection.span;
                if protected.overlaps(span)
                    || field.label.is_some_and(|label| protected.overlaps(label))
                    || verified_identifiers
                        .iter()
                        .chain(&identifier_reviews)
                        .any(|existing| overlaps(existing.span, span))
                    || candidates.iter().any(|other| {
                        matches!(
                            other.category,
                            Category::Siren
                                | Category::Siret
                                | Category::CaseId
                                | Category::EmployeeId
                                | Category::StudentId
                                | Category::Date
                        ) && overlaps(other.span, span)
                    })
                {
                    return None;
                }
                Some((field.label, detection, automatic))
            })
            .collect();
        for (i, (label, detection, automatic)) in filtered.iter().enumerate() {
            if filtered.iter().enumerate().any(|(j, (other, item, _))| {
                i != j
                    && (label.zip(*other).is_some_and(|(a, b)| overlaps(a, b))
                        || overlaps(detection.span, item.span)
                        || label.is_some_and(|a| overlaps(a, item.span))
                        || other.is_some_and(|b| overlaps(detection.span, b)))
            }) {
                // Even an ambiguous pair must not manufacture an association.
                continue;
            }
            let observation = observations.add(
                detection.span,
                detection.category,
                ObservationOrigin::OcrGeometry,
                None,
                vec![ObservationEvidence::Geometry],
            );
            observation.admission = if *automatic {
                Admission::Accepted
            } else {
                Admission::ReviewRequired
            };
            if *automatic {
                verified_identifiers.push(detection.clone());
            } else {
                identifier_reviews.push(detection.clone());
            }
        }
    }
    // Full deterministic ranges take priority over partial model or phone
    // guesses, before the latter can seed aliases or create overlapping reviews.
    let mut reserved = verified_identifiers.clone();
    reserved.extend(
        candidates
            .iter()
            .filter(|item| {
                matches!(
                    item.category,
                    Category::EmployeeId
                        | Category::StudentId
                        | Category::DrivingLicence
                        | Category::IdentityCard
                        | Category::LicensePlate
                        | Category::Organization
                        | Category::Location
                        | Category::Person
                ) && !protected.overlaps(item.span)
            })
            .cloned(),
    );
    reserved.extend(identifier_reviews.iter().cloned());
    reserved.sort_by_key(Detection::span);
    candidates.retain(unprotected_rule);
    let mut account_reserved = verified_identifiers.clone();
    account_reserved.extend(identifier_reviews.iter().cloned());
    account_reserved.sort_by_key(Detection::span);
    without_review_overlaps(&mut candidates, &account_reserved);
    candidates.extend(verified_identifiers);
    if let Some(output) = model.final_nemo_entities(text)? {
        let functional_nominal = model.take_c11_functional_nominal();
        let checked_c11_source = output.profile == crate::inference::NemoProfile::ExperimentalS2
            && !output.llm_enabled
            && functional_nominal.is_available()
            && functional_nominal.checked_for_source(text);
        if lexical && !checked_c11_source {
            return Err(TxtError::StaleReport);
        }
        let mut report = super::nemo_adapter::integrate(
            input,
            text,
            output,
            candidates,
            super::nemo_adapter::IndependentReviews {
                pending: identifier_reviews,
                malformed_ibans: &iban.malformed,
                checked_c11_source,
                lexical_temporal: lexical && cfg!(feature = "nominal-dictionary"),
                hybrid_temporal: hybrid_temporal && lexical && cfg!(feature = "nominal-dictionary"),
            },
            observations,
            |reason, completed, total| model.report_nemo_product_failure(reason, completed, total),
        )?;
        if report.nemo_profile == Some(crate::inference::NemoProfile::ExperimentalS2) {
            if checked_c11_source {
                report.c11_functional_nominal = functional_nominal.into();
            }
            if !lexical {
                super::nemo_identity::assign_established_people(
                    text,
                    &protected,
                    history,
                    &mut report,
                );
                if let Some(history) = history {
                    suggest_nemo_history(text, &protected, history, &mut report);
                }
            }
        }
        return Ok(report);
    }
    if lexical {
        return Err(TxtError::StaleReport);
    }
    // The route of the names adds these once it knows what is recognized.
    let doubtful =
        rules::doubtful_identifiers(text, &recognized(&candidates, &[], &identifier_reviews));
    reserved.extend(doubtful.iter().cloned());
    reserved.sort_by_key(Detection::span);
    identifier_reviews.extend(doubtful);
    identifier_reviews.sort_by_key(Detection::span);
    let mut deterministic_categories = BTreeMap::<ByteSpan, Option<Category>>::new();
    for item in candidates
        .iter()
        .filter(|item| item.category.requires_masking())
    {
        deterministic_categories
            .entry(item.span)
            .and_modify(|previous| {
                if *previous != Some(item.category) {
                    *previous = None;
                }
            })
            .or_insert(Some(item.category));
    }
    let reserved_ends: Vec<_> = reserved
        .iter()
        .scan(0, |end, item| {
            *end = (*end).max(item.span.end);
            Some(*end)
        })
        .collect();
    let reserved_overlaps = |span: ByteSpan| {
        reserved
            .partition_point(|item| item.span.start < span.end)
            .checked_sub(1)
            .is_some_and(|index| reserved_ends[index] > span.start)
    };
    let mut rule_phones: Vec<_> = candidates
        .iter()
        .filter(|item| {
            item.category == Category::PhoneNumber && item.source == DetectionSource::Rule
        })
        .map(Detection::span)
        .collect();
    rule_phones.sort_unstable();
    rule_phones.dedup();
    let output = model.infer_for_detection(InferenceInput {
        text,
        labels: &labels,
        threshold: 0.55,
    })?;
    let mut recovery_budget = super::RecoveryBudget {
        model_pool_limited: output.recovery_observations_limited,
        ..super::RecoveryBudget::default()
    };
    for (span, recovery_only) in output.spans.into_iter().map(|span| (span, false)).chain(
        output
            .recovery_observations
            .into_iter()
            .map(|span| (span, true)),
    ) {
        span.surface(text).inspect_err(|_error| {
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::emit(|| Event {
                source: Some(DetectionSource::Model),
                ..Event::span(
                    Stage::ModelAdmission,
                    Reason::InvalidByteSpan,
                    ByteSpan {
                        start: span.start,
                        end: span.end,
                    },
                )
            });
        })?;
        let category = LABELS
            .iter()
            .find_map(|&(label, category)| (label == span.label).then_some(category))
            .ok_or(InferenceError::InvalidOutput)
            .inspect_err(|_error| {
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::emit(|| Event {
                    source: Some(DetectionSource::Model),
                    ..Event::span(
                        Stage::ModelAdmission,
                        Reason::InvalidModelLabel,
                        ByteSpan {
                            start: span.start,
                            end: span.end,
                        },
                    )
                });
            })?;
        let mut detection = Detection {
            span: ByteSpan {
                start: span.start,
                end: span.end,
            },
            category,
            confidence: Confidence(span.score),
            source: DetectionSource::Model,
            identity: None,
        };
        let observation = observations.add(
            detection.span,
            category,
            ObservationOrigin::PrimaryModel,
            Some(detection.confidence),
            vec![ObservationEvidence::ModelPrediction],
        );
        trace_detection!(&detection, ModelAdmission, Proposed);
        if recovery_only || span.score <= 0.55 {
            observation.reject(ObservationEvidence::BelowThreshold);
            trace_detection!(&detection, ModelAdmission, BelowOrEqualThreshold);
            continue;
        }
        #[cfg(feature = "identity-diagnostics")]
        let initial_span = detection.span;
        refine(text, &mut detection, &protected);
        if category == Category::Iban
            && let Ok(surface) = detection.span.slice(text)
            && let Some(prefix) = rules::iban_field_prefix(surface)
        {
            detection.span.start += prefix;
        }
        observation.evaluated = (detection.span, category);
        if category == Category::PhoneNumber {
            let at = rule_phones.partition_point(|phone| phone.start < detection.span.start);
            if let Some(prefix) = rule_phones.get(at).copied()
                && prefix.start == detection.span.start
                && rule_phones
                    .get(at + 1)
                    .is_none_or(|next| next.start != prefix.start)
                && rules::separate_phone_tail(text, prefix, detection.span.end)
            {
                observation.reject(ObservationEvidence::SeparatePhoneField);
                trace_related!(
                    &detection,
                    Stage::ModelAdmission,
                    SeparatePhoneField,
                    prefix
                );
                continue;
            }
        }
        let completed_organization = (category == Category::Organization)
            .then(|| complete_organization_word(text, detection.span))
            .flatten()
            .filter(|span| !protected.overlaps(*span) && !reserved_overlaps(*span));
        if let Some(completed) = completed_organization {
            detection.span = completed;
        }
        observation.evaluated = (detection.span, category);
        #[cfg(feature = "identity-diagnostics")]
        if initial_span != detection.span {
            trace_related!(&detection, Stage::ModelAdmission, Refined, initial_span);
        }
        let Ok(surface) = detection.span.slice(text) else {
            observation.reject(ObservationEvidence::InvalidRefinement);
            trace_detection!(&detection, ModelAdmission, InvalidByteSpan);
            continue;
        };
        // A malformed-field review covers its own bytes, never a competing
        // admitted model observation extending outside its proved boundary.
        if iban.malformed.iter().any(|field| {
            field.start < detection.span.end
                && detection.span.start < field.end
                && !(field.start <= detection.span.start && detection.span.end <= field.end)
        }) {
            return Err(TxtError::UnmaskedCritical);
        }
        if protected.overlaps(detection.span) {
            observation.reject(ObservationEvidence::ProtectedRange);
            trace_detection!(&detection, ModelAdmission, ProtectedRange);
            continue;
        }
        let already_reserved = reserved_overlaps(detection.span);
        if !already_reserved && !surface.chars().any(char::is_alphanumeric) {
            observation.reject(ObservationEvidence::NotAlphanumeric);
            trace_detection!(&detection, ModelAdmission, NotAlphanumeric);
            continue;
        }
        if !already_reserved && category == Category::Person && person_coordination(surface) {
            observation.reject(ObservationEvidence::CoordinatedNames);
            trace_detection!(&detection, ModelAdmission, CoordinatedNames);
            continue;
        }
        if !already_reserved
            && category == Category::Person
            && matches!(
                canonical(surface).as_str(),
                "les parties"
                    | "parties"
                    | "la partie"
                    | "maître"
                    | "maitre"
                    | "madame"
                    | "monsieur"
            )
        {
            observation.reject(ObservationEvidence::NotAName);
            trace_detection!(&detection, ModelAdmission, NotAName);
            continue;
        }
        match (CandidateContext {
            source: text,
            span: detection.span,
            surface,
            category,
            reserved: already_reserved,
            deterministic_category: deterministic_categories
                .get(&detection.span)
                .copied()
                .flatten(),
            completed_organization: completed_organization.is_some(),
            nominative_cue: category == Category::Person
                && titled_name(text, detection.span.start, detection.span.end),
        })
        .decide()
        {
            ContextualDecision::Accept => {
                observation.admission = Admission::Accepted;
                trace_detection!(&detection, ModelAdmission, Accepted);
                candidates.push(detection);
            }
            ContextualDecision::Review(reason) => {
                observation.against.extend(reason);
                observation.admission = Admission::ReviewRequired;
                trace_detection!(&detection, ModelAdmission, ReviewRequired);
                identifier_reviews.push(detection);
            }
            ContextualDecision::Reject(reason) => {
                observation.reject(reason);
                if reason == ObservationEvidence::ReservedRange {
                    trace_detection!(&detection, ModelAdmission, ReservedRange);
                } else {
                    trace_detection!(&detection, ModelAdmission, ModelValidationReject);
                }
            }
            ContextualDecision::Reclassify(authoritative) => {
                // A separate accepted deterministic detection already owns
                // this exact range. Keep model provenance, not a second mask.
                observation.evaluated.1 = authoritative;
                observation
                    .favorable
                    .push(ObservationEvidence::DeterministicCategory);
                observation.admission =
                    Admission::Reclassified(ObservationEvidence::DeterministicCategory);
                trace_detection!(&detection, ModelAdmission, ReservedRange);
            }
        }
    }
    identifier_reviews.sort_by_key(|item| (item.span, item.category));
    identifier_reviews.dedup_by_key(|item| (item.span, item.category));
    // Withhold automatic candidates overlapping any pending identifier. This
    // also keeps those candidates from seeding document-wide propagation.
    without_review_overlaps(&mut candidates, &identifier_reviews);
    #[cfg(feature = "identity-diagnostics")]
    {
        for item in &identifier_reviews {
            trace_detection!(item, IdentifierReview, ReviewRequired);
        }
        for item in &candidates {
            trace_detection!(item, SeedInput, Proposed);
        }
    }
    let (mut seeds, seed_conflicts) = resolve_seeds(text, candidates);
    if !seed_conflicts.is_empty() {
        identifier_reviews.extend(seed_conflicts);
        identifier_reviews.sort_by_key(|item| (item.span, item.category));
        identifier_reviews.dedup_by_key(|item| (item.span, item.category));
        without_review_overlaps(&mut seeds, &identifier_reviews);
    }
    observations.mark_seeds(&seeds);
    #[cfg(feature = "identity-diagnostics")]
    for item in &seeds {
        trace_detection!(item, SeedOutput, Accepted);
    }
    let (mut entities, mut alias_reviews, mut identity_claims) =
        propagate(text, seeds, &protected, history, Some(&mut observations))?;
    without_review_overlaps(&mut alias_reviews, &reserved);
    without_review_overlaps(&mut alias_reviews, &identifier_reviews);
    identifier_reviews.extend(alias_reviews);
    identifier_reviews.sort_by_key(|item| (item.span, item.category));
    identifier_reviews.dedup_by_key(|item| (item.span, item.category));
    without_review_overlaps(&mut entities, &identifier_reviews);
    observations.mark_propagation(&entities, &identifier_reviews);
    let additional = name_recovery::recover(
        text,
        &entities,
        &identifier_reviews,
        &protected,
        model,
        &mut observations,
        &mut recovery_budget,
    )?;
    for item in additional {
        if !item.owners.is_empty() {
            identity_claims.insert(item.detection.span, item.owners);
        }
        identifier_reviews.push(item.detection);
    }
    identifier_reviews.sort_by_key(|item| (item.span, item.category));
    #[cfg(feature = "identity-diagnostics")]
    {
        for item in &entities {
            diagnostics::emit_identity(item, Stage::FinalEntity, Reason::Accepted, None);
        }
        for item in &identifier_reviews {
            diagnostics::emit_identity(
                item,
                Stage::FinalReview,
                Reason::ReviewRequired,
                identity_claims.get(&item.span).map(Vec::len),
            );
        }
    }
    let homonym_reviews = incompatible_full_names(text, &identifier_reviews);
    Ok(DetectionReport {
        nemo_profile: None,
        nemo_llm_enabled: None,
        nemo_product_observations: Default::default(),
        c11_functional_nominal: Default::default(),
        case_memory: Default::default(),
        family_attribution_proofs: Default::default(),
        #[cfg(feature = "nominal-dictionary")]
        lexical_staging: None,
        nemo_native_evidence: Default::default(),
        entities,
        observations: observations.into_observations(),
        recovery_budget,
        identifier_reviews,
        homonym_reviews,
        keepable_remainders: Default::default(),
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
        dictionary_digest: None,
    })
}

// A model span can end inside a word. Offer the completed span for review,
// without auto-assigning its identity or changing restoration boundaries.
fn complete_organization_word(text: &str, span: ByteSpan) -> Option<ByteSpan> {
    let raw = &text[span.start..span.end];
    let tail = &text[span.end..];
    let uppercase_piece = |value: &str| {
        (2..=12).contains(&value.chars().count()) && value.chars().all(char::is_uppercase)
    };
    // A clipped uppercase OCR fragment can also stop on an internal '!' that
    // separates two uppercase pieces on the continued line. It is an
    // ambiguous name range to review, not a basis for changing the source.
    let noisy_uppercase = raw
        .rsplit_once('\n')
        .and_then(|(_, line)| line.trim_start().strip_suffix('!'))
        .is_some_and(uppercase_piece);
    let ordinary_cut = raw.chars().next_back().is_some_and(word);
    if (!ordinary_cut && !noisy_uppercase) || !tail.starts_with(char::is_alphabetic) {
        return None;
    }
    let extension = tail
        .char_indices()
        .take_while(|(i, ch)| {
            *i < 128
                && (ch.is_alphabetic()
                    || unicode_normalization_alignments::char::is_combining_mark(*ch))
        })
        .last()
        .map(|(i, ch)| i + ch.len_utf8())?;
    if noisy_uppercase && !uppercase_piece(&tail[..extension]) {
        return None;
    }
    let end = span.end + extension;
    restoration_boundary(text, span.start, end).then_some(ByteSpan {
        start: span.start,
        end,
    })
}

pub(super) fn without_review_overlaps(candidates: &mut Vec<Detection>, reviews: &[Detection]) {
    if reviews.is_empty() {
        return;
    }
    candidates.sort_by_key(Detection::span);
    let mut reviews = reviews.iter().peekable();
    let mut furthest_end = 0;
    // Candidate ends need not be sorted until after overlap resolution. Check
    // upcoming reviews separately so a wide candidate cannot hide a disjoint one.
    candidates.retain(|candidate| {
        while let Some(review) = reviews.next_if(|review| review.span.start <= candidate.span.start)
        {
            furthest_end = furthest_end.max(review.span.end);
        }
        let keep = furthest_end <= candidate.span.start
            && reviews
                .peek()
                .is_none_or(|review| review.span.start >= candidate.span.end);
        if !keep {
            trace_detection!(candidate, RuleFiltering, PendingReviewOverlap);
        }
        keep
    });
}

fn refine(text: &str, detection: &mut Detection, protected: &ProtectedRanges) {
    static ORGANIZATION_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^(?:(?:établissement|dénomination|raison sociale)[ \t]*[:\t][ \t]*|pôle[ \t]+conformité[ \t]*\r?\n)"
    ).unwrap()
    });
    static CABINET_ROLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^cabinet(?:[\p{Zs}\t]*:[\p{Zs}\t]*|[\p{Zs}\t]+)").unwrap()
    });
    static LOCATION_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:salle[ \t]+de|commune[ \t]+de|ville[ \t]+de)[ \t]+").unwrap()
    });
    let surface = &text[detection.span.start..detection.span.end];
    let pattern = match detection.category {
        Category::Organization => Some(&*ORGANIZATION_FIELD),
        Category::Location => Some(&*LOCATION_FIELD),
        _ => None,
    };
    let prefix = (detection.category == Category::Person)
        .then(|| super::identity::historical_person_title_end(surface))
        .flatten()
        .or_else(|| pattern.and_then(|pattern| pattern.find(surface).map(|prefix| prefix.end())))
        .or_else(|| {
            (detection.category == Category::Organization)
                .then(|| CABINET_ROLE.find(surface))
                .flatten()
                .filter(|prefix| {
                    protected.overlaps(ByteSpan {
                        start: detection.span.start,
                        end: detection.span.start + prefix.end(),
                    })
                })
                .map(|prefix| prefix.end())
        });
    if let Some(prefix) = prefix {
        let value = &surface[prefix..];
        if value.starts_with(char::is_uppercase)
            || (detection.category == Category::Person
                && value
                    .split_whitespace()
                    .next()
                    .is_some_and(surname_particle)
                && value.chars().any(char::is_uppercase))
        {
            detection.span.start += prefix;
        }
    }
    let surface = &text[detection.span.start..detection.span.end];
    detection.span.start += surface.len() - surface.trim_start().len();
    detection.span.end = detection.span.start + surface.trim().len();
    if detection.category == Category::Organization && detection.span.start < detection.span.end {
        let name = organization_name(&text[detection.span.start..detection.span.end]);
        if name.prefix.is_empty()
            && let Some(width) = preceding_legal_form(&text[..detection.span.start])
        {
            detection.span.start -= width;
        }
        // An explicitly registered name may be truncated by the model at a
        // hyphen. Mask the complete lexical compound rather than emitting a
        // substitution key that the restoration boundary must reject.
        static COMPOUND_TAIL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(?:[-\u{2010}\u{2011}]\p{Lu}[\p{L}\p{M}]{1,39}){1,2}").unwrap()
        });
        let explicit = organization_name(&text[detection.span.start..detection.span.end]);
        if !explicit.prefix.is_empty()
            && explicit.suffix.is_empty()
            && explicit.has_uppercase_legal_form()
            && let Some(tail) = COMPOUND_TAIL.find(&text[detection.span.end..])
            && restoration_boundary(text, detection.span.start, detection.span.end + tail.end())
        {
            detection.span.end += tail.end();
        }
        if explicit.suffix.is_empty()
            && let Some(width) = following_legal_form(&text[detection.span.end..])
            && bounded_end(text, detection.span.end + width)
        {
            detection.span.end += width;
        }
    }
}

fn resolve(
    candidates: Vec<Detection>,
    #[cfg(feature = "identity-diagnostics")] stage: Stage,
) -> Reconciliation {
    reconcile(candidates, |_candidate, _winner| {
        #[cfg(feature = "identity-diagnostics")]
        if let Some(winner) = _winner {
            trace_related!(_candidate, stage, OverlappingWinner, winner.span);
        } else {
            diagnostics::emit_identity(_candidate, stage, Reason::Accepted, None);
        }
    })
}

fn person_coordination(surface: &str) -> bool {
    surface
        .split(|c: char| !c.is_alphabetic())
        .any(|token| token.eq_ignore_ascii_case("et") || token.eq_ignore_ascii_case("ou"))
        || surface.contains('&')
        || surface.split_once(',').is_some_and(|(left, right)| {
            person_name(left.trim()).is_some() && person_name(right.trim()).is_some()
        })
}

/// Keep the ordinary resolver for crossing spans. Reconsider containment only
/// when the complete candidate has evidence beyond its own model score.
fn resolve_seeds(text: &str, candidates: Vec<Detection>) -> (Vec<Detection>, Vec<Detection>) {
    let named = |item: &Detection| {
        item.source == DetectionSource::Model
            && matches!(item.category, Category::Person | Category::Organization)
    };
    let mut witnesses = BTreeMap::<_, (usize, usize)>::new();
    for item in candidates
        .iter()
        .filter(|item| named(item) && item.confidence.0 >= 0.90)
    {
        let span = item.span;
        let key = (item.category, canonical(&text[span.start..span.end]));
        let edges = witnesses.entry(key).or_insert((span.end, span.start));
        edges.0 = edges.0.min(span.end);
        edges.1 = edges.1.max(span.start);
    }
    let mut complete: Vec<_> = candidates
        .iter()
        .filter(|item| named(item))
        .filter(|item| {
            let ByteSpan { start, end } = item.span;
            let surface = &text[start..end];
            let parts: Vec<_> = surface.split_whitespace().collect();
            if !boundary(text, start, end, true) {
                trace_detection!(item, SeedContainment, Boundary);
                return false;
            }
            let repeated = witnesses
                .get(&(item.category, canonical(surface)))
                .is_some_and(|&(first_end, last_start)| first_end <= start || last_start >= end);
            let qualifies = match item.category {
                Category::Person => {
                    name_parts(&parts) && (repeated || titled_name(text, start, end))
                }
                Category::Organization => {
                    let name = organization_name(surface);
                    organization_seed(surface)
                        && (repeated
                            || ((!name.prefix.is_empty() || !name.suffix.is_empty())
                                && bounded_end(text, end)))
                }
                _ => false,
            };
            if !qualifies {
                trace_detection!(item, SeedContainment, MissingCorroboration);
            }
            qualifies
        })
        .cloned()
        .collect();
    complete.sort_by_key(|item| (Reverse(item.span.end - item.span.start), item.span));

    let Reconciliation { automatic, review } = resolve(
        candidates,
        #[cfg(feature = "identity-diagnostics")]
        Stage::SeedResolve,
    );
    let mut accepted: BTreeMap<_, _> = automatic
        .into_iter()
        .map(|item| (item.span.start, item))
        .collect();
    for item in complete {
        let ByteSpan { start, end } = item.span;
        if let Some((_, _winner)) = accepted
            .range(..start)
            .next_back()
            .filter(|(_, prev)| prev.span.end > start)
        {
            trace_related!(&item, Stage::SeedContainment, CrossingSpan, _winner.span);
            continue;
        }
        // Never join several accepted people, even if a model labels the
        // combined surface as a single name. Do not displace other categories.
        let mut overlaps = accepted.range(start..end).map(|(_, item)| item);
        if let Some(fragment) = overlaps.next()
            && overlaps.next().is_none()
            && fragment.source == DetectionSource::Model
            && fragment.category == item.category
            && fragment.span.end <= end
            && fragment.span != item.span
        {
            let fragment_start = fragment.span.start;
            trace_related!(
                &item,
                Stage::SeedContainment,
                ReplacedContainedModelFragment,
                fragment.span
            );
            accepted.remove(&fragment_start);
            accepted.insert(start, item);
        } else {
            trace_detection!(&item, SeedContainment, NoSingleContainedModelFragment);
        }
    }
    (accepted.into_values().collect(), review)
}

fn bounded_end(text: &str, end: usize) -> bool {
    text[end..]
        .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n'))
        .starts_with([',', '.', ';', ':', ')', '\r', '\n'])
        || text[end..].trim().is_empty()
}

pub(super) fn titled_name(text: &str, start: usize, end: usize) -> bool {
    bounded_end(text, end) && surname_context(text, start)
}

#[derive(Default)]
struct Claims {
    full: BTreeMap<String, BTreeSet<Category>>,
    aliases: BTreeMap<String, BTreeMap<(Category, Identity), Evidence>>,
}

#[derive(Default)]
struct Evidence {
    current: bool,
    historical: bool,
    reviewed: bool,
    repeat: Option<RepeatPerson>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum RepeatPerson {
    Review,
    Exact,
}

fn repeated_person_seed(surface: &str, score: f32) -> Option<RepeatPerson> {
    if person_name(surface).is_some()
        && surface.split_whitespace().all(|word| {
            surname_particle(word) || word.chars().filter(|c| c.is_alphabetic()).count() >= 2
        })
    {
        return Some(
            if score >= 0.85 && name_parts(&surface.split_whitespace().collect::<Vec<_>>()) {
                RepeatPerson::Exact
            } else {
                RepeatPerson::Review
            },
        );
    }
    // A standalone detection does not identify a person elsewhere. Offer
    // review only for a similarly name-shaped occurrence, never for lowercase prose.
    (score >= 0.75
        && surface.starts_with(char::is_uppercase)
        && surface.chars().all(char::is_alphabetic)
        && surface.chars().count() >= 4
        && !surname_particle(surface))
    .then_some(RepeatPerson::Review)
}

fn elided_repeat(text: &str, span: ByteSpan) -> bool {
    let mut before = text[..span.start].chars().rev();
    matches!(before.next(), Some('\'' | '’'))
        && matches!(before.next(), Some('d' | 'D'))
        && before.next().is_none_or(|c| !word(c) && !name_hyphen(c))
        && restoration_boundary(text, span.start, span.end)
        && !text[span.end..].starts_with(['\'', '’'])
}

fn repeated_person_context(text: &str, span: ByteSpan) -> bool {
    let next = text[span.end..].trim_start_matches(|c: char| c.is_whitespace() && !c.is_control());
    let prefix =
        text[..span.start].trim_end_matches(|c: char| c.is_whitespace() && !c.is_control());
    let joins_word = |edge: Option<char>| edge.is_some_and(|c| c.is_alphabetic() || name_hyphen(c));
    // Do not recover a suffix or a prefix of a different (possibly longer)
    // name, or jump across a table separator. Titles are handled separately.
    !(text[..span.start].len() != prefix.len()
        && prefix
            .rsplit(|c: char| !c.is_alphabetic())
            .next()
            .is_some_and(|s| s.starts_with(char::is_uppercase))
        && !surname_context(text, span.start)
        && !spelled_medical_title(text, span.start)
        || text[span.end..].len() != next.len()
            && (next.starts_with(char::is_uppercase)
                || next.split_whitespace().next().is_some_and(surname_particle))
        || joins_word(text[..span.start].chars().next_back())
        || joins_word(text[span.end..].chars().next()))
}

impl Claims {
    fn alias(&mut self, value: &str, category: Category, form: Form, owner: &str) {
        self.aliases
            .entry(match_key(value))
            .or_default()
            .entry((
                category,
                Identity {
                    canonical: owner.to_owned(),
                    form,
                },
            ))
            .or_default()
            .current = true;
    }

    fn repeat_person(&mut self, value: &str, owner: &str, policy: RepeatPerson) {
        let evidence = self
            .aliases
            .entry(match_key(value))
            .or_default()
            .entry((
                Category::Person,
                Identity {
                    canonical: owner.to_owned(),
                    form: Form::Full,
                },
            ))
            .or_default();
        evidence.repeat = Some(evidence.repeat.map_or(policy, |old| old.max(policy)));
    }

    fn include_history(&mut self, history: &Dictionary) {
        let mut saved = Self::default();
        let mut linked = BTreeSet::new();
        for (category, owner) in history.identity_bases() {
            if category == Category::Person
                && let Some(parts) = person_name(owner)
            {
                person_aliases(&mut saved, parts.given, parts.middle, parts.surname, owner);
            }
        }
        for (category, surface, owner, form) in history.identity_surfaces() {
            if category == Category::Organization
                && matches!(form, Some(Form::Full | Form::OrganizationLegal))
                && organization_seed(surface)
            {
                organization_aliases(&mut saved, surface, owner, "");
            }
            if let Some(form) = form.filter(|form| *form != Form::Full) {
                saved.alias(surface, category, form, owner);
            }
            if form != Some(Form::Full) {
                linked.insert((match_key(surface), category, owner.to_owned()));
            }
        }
        for (key, entries) in saved.aliases {
            let current = self.aliases.entry(key.clone()).or_default();
            for (category, identity) in entries.into_keys() {
                let reviewed =
                    linked.contains(&(key.clone(), category, identity.canonical.clone()));
                let evidence = current.entry((category, identity)).or_default();
                evidence.historical = true;
                evidence.reviewed = reviewed;
            }
        }
    }
}

type NameOwners = BTreeMap<String, String>;
type NameGroup = (Category, String);

fn full_spelling(category: Category, surface: &str) -> Option<String> {
    match category {
        Category::Person if person_name(surface).is_some() && !person_coordination(surface) => {
            Some(remove_accents(&person_spelling(surface)))
        }
        Category::Organization if organization_seed(surface) => {
            organization_spelling(organization_name(surface).body)
        }
        _ => None,
    }
}

fn compatible_full_form(category: Category, spelling: &str, current: &str, prior: &str) -> bool {
    if category == Category::Person {
        let current = person_spelling(current);
        let prior = person_spelling(prior);
        current == prior || current == spelling || prior == spelling
    } else {
        let current: BTreeSet<_> = organization_name(current).legal_forms().collect();
        let prior: BTreeSet<_> = organization_name(prior).legal_forms().collect();
        current.is_empty() || prior.is_empty() || current == prior
    }
}

/// Reconcile complete, currently detected names with the owners of reviewed spellings.
fn reconcile_history(
    text: &str,
    seeds: &[Detection],
    history: &Dictionary,
    people: &mut NameOwners,
    organizations: &mut NameOwners,
) -> BTreeMap<ByteSpan, Vec<Identity>> {
    let mut spellings = BTreeMap::<_, Vec<_>>::new();
    for (category, surface, owner, form) in history.identity_surfaces() {
        if matches!(form, Some(Form::Full | Form::OrganizationLegal))
            && let Some(spelling) = full_spelling(category, surface)
        {
            spellings
                .entry((category, spelling))
                .or_default()
                .push((surface, owner));
        }
    }
    let mut groups = BTreeMap::<NameGroup, (Vec<(&str, ByteSpan)>, BTreeSet<&str>)>::new();
    for seed in seeds {
        let surface = &text[seed.span.start..seed.span.end];
        let Some(spelling) = full_spelling(seed.category, surface) else {
            continue;
        };
        let key = canonical(surface);
        let owners = if seed.category == Category::Person {
            &*people
        } else {
            &*organizations
        };
        let group = owners.get(&key).cloned().unwrap_or(key);
        let (members, candidates) = groups.entry((seed.category, group)).or_default();
        members.push((surface, seed.span));
        if let Some(saved) = spellings.get(&(seed.category, spelling.clone())) {
            let exact: Vec<_> = saved
                .iter()
                .filter(|(prior, _)| *prior == surface)
                .collect();
            let legal = organization_name(surface);
            let bare_organization =
                seed.category == Category::Organization && legal.legal_forms().next().is_none();
            if !bare_organization && !exact.is_empty() {
                candidates.extend(exact.iter().map(|(_, owner)| *owner));
            } else if !exact.is_empty()
                || seed.confidence.0 >= 0.90
                || (seed.category == Category::Person
                    && titled_name(text, seed.span.start, seed.span.end))
                || (seed.category == Category::Organization && legal.has_uppercase_legal_form())
            {
                candidates.extend(
                    saved
                        .iter()
                        .filter(|(prior, owner)| {
                            compatible_full_form(seed.category, &spelling, surface, prior)
                                && (seed.category != Category::Organization
                                    || bare_organization
                                    || saved.iter().all(|(other, other_owner)| {
                                        owner != other_owner
                                            || compatible_full_form(
                                                seed.category,
                                                &spelling,
                                                surface,
                                                other,
                                            )
                                    }))
                        })
                        .map(|(_, owner)| *owner),
                );
            }
        }
    }
    let mut uses = BTreeMap::<_, BTreeSet<_>>::new();
    let mut claimed_spans = BTreeMap::new();
    for (group @ (category, _), (members, candidates)) in &groups {
        for owner in candidates {
            for &(surface, span) in members {
                if let Some(spelling) = full_spelling(*category, surface) {
                    uses.entry((*category, *owner, spelling))
                        .or_default()
                        .insert(group);
                }
                if candidates.len() == 1 {
                    claimed_spans.insert(span, (*owner, group));
                }
            }
        }
    }
    let coordinated: BTreeSet<_> = seeds
        .windows(2)
        .filter_map(|pair| {
            let (left, right) = (&pair[0], &pair[1]);
            let (left_owner, left_group) = claimed_spans.get(&left.span)?;
            let (right_owner, right_group) = claimed_spans.get(&right.span)?;
            (left.category == right.category
                && left_owner == right_owner
                && left_group != right_group
                && matches!(
                    canonical(text[left.span.end..right.span.start].trim()).as_str(),
                    "et" | "ou" | "&"
                ))
            .then_some([*left_group, *right_group])
        })
        .flatten()
        .cloned()
        .collect();
    let conflicting: BTreeSet<_> = uses
        .values()
        .filter(|groups| groups.len() > 1)
        .flatten()
        .copied()
        .cloned()
        .chain(coordinated)
        .collect();
    let mut conflicts = BTreeMap::new();
    for (group, (members, candidates)) in groups {
        let Some(&owner) = candidates.first() else {
            continue;
        };
        if candidates.len() > 1 || conflicting.contains(&group) {
            for (_, span) in members {
                conflicts.insert(
                    span,
                    candidates
                        .iter()
                        .map(|owner| Identity {
                            canonical: (*owner).to_owned(),
                            form: Form::Full,
                        })
                        .collect(),
                );
            }
            continue;
        }
        let owners = if group.0 == Category::Person {
            &mut *people
        } else {
            &mut *organizations
        };
        for (surface, _) in members {
            owners.insert(canonical(surface), owner.to_owned());
        }
    }
    conflicts
}

fn suggest_nemo_history(
    text: &str,
    protected: &ProtectedRanges,
    history: &Dictionary,
    report: &mut DetectionReport,
) {
    // Use the historical full-person comparison with the current document's
    // competing spellings. Only confirmed dictionary owners can be proposed.
    // No detection is promoted out of mandatory review.
    let seeds: Vec<_> = report
        .identifier_reviews
        .iter()
        .filter(|item| {
            let raw = &report.nemo_product_observations;
            let row = raw.get(raw.partition_point(|row| row.raw.end <= item.span.start));
            item.source == DetectionSource::Nemo
                && item.category == Category::Person
                && row.is_some_and(|row| {
                    row.raw.label == "person_name"
                        && row.raw.start <= item.span.start
                        && row.raw.end == item.span.end
                        && matches!(
                            row.disposition,
                            super::NemoDisposition::ReviewRequired
                                | super::NemoDisposition::CivilTitleReview
                        )
                })
                && !protected.overlaps(item.span)
                && restoration_boundary(text, item.span.start, item.span.end)
                && person_name(&text[item.span.start..item.span.end]).is_some()
        })
        .cloned()
        .collect();
    if seeds.is_empty() || seeds.windows(2).any(|p| p[0].span.end > p[1].span.start) {
        return;
    }
    let mut people = NameOwners::new();
    let conflicts = reconcile_history(text, &seeds, history, &mut people, &mut NameOwners::new());
    for seed in seeds {
        if conflicts.contains_key(&seed.span) || report.homonym_reviews.contains(&seed.span) {
            continue;
        }
        let spelling = canonical(&text[seed.span.start..seed.span.end]);
        if let Some(owner) = people.get(&spelling).filter(|owner| **owner != spelling) {
            report.identity_claims.insert(
                seed.span,
                vec![Identity {
                    canonical: owner.clone(),
                    form: Form::Full,
                }],
            );
        }
    }
}

fn match_key(text: &str) -> String {
    canonical(text).chars().map(match_char).collect()
}

fn match_char(ch: char) -> char {
    if name_hyphen(ch) {
        '-'
    } else if ch.is_whitespace() && !matches!(ch, '\r' | '\n') {
        ' '
    } else {
        ch
    }
}

fn name_components(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|ch: char| ch.is_whitespace() || name_hyphen(ch))
        .filter(|part| !part.is_empty() && !surname_particle(part))
}

fn person_aliases(claims: &mut Claims, given: &str, middle: &str, surname: &str, owner: &str) {
    let claim = |claims: &mut Claims, value: &str, form| {
        let folded = remove_accents(value);
        claims.alias(value, Category::Person, form, owner);
        if folded != value {
            claims.alias(&folded, Category::Person, form, owner);
        }
    };
    let Some(first) = given.chars().next() else {
        return;
    };
    let last_components: Vec<_> = name_components(surname).collect();
    if surname.chars().filter(|ch| ch.is_alphabetic()).count() < 3 || last_components.is_empty() {
        return;
    }
    claim(claims, surname, Form::Surname);
    let spaced_surname = surname.replace(name_hyphen, " ");
    if spaced_surname != surname {
        claim(claims, &spaced_surname, Form::Surname);
    }
    if given.chars().filter(|ch| ch.is_alphabetic()).count() >= 3 {
        claim(claims, given, Form::Given);
        let spaced_given = given.replace(name_hyphen, " ");
        if spaced_given != given {
            claim(claims, &spaced_given, Form::Given);
        }
        if !middle.is_empty() {
            claim(claims, &format!("{given} {middle}"), Form::Given);
        }
    }
    claim(claims, &format!("{surname} {given}"), Form::Reversed);
    if let Some(last) = last_components[0].chars().next() {
        claim(
            claims,
            &format!("{given} {last}."),
            Form::GivenSurnameInitial,
        );
    }
    if last_components.len() > 1 && !surname.split_whitespace().any(surname_particle) {
        claim(
            claims,
            &format!("{first}. {}", last_components[0]),
            Form::PartialSurnameInitial,
        );
    }
    let initials = |name| {
        name_components(name)
            .filter_map(|word| word.chars().next())
            .collect::<String>()
    };
    let given_initials = initials(given);
    let all_initials = format!("{given_initials}{}", initials(middle));
    let surname_initials = initials(surname);
    claim(claims, &format!("{first}. {surname}"), Form::Initial);
    for leading in [given_initials.as_str(), all_initials.as_str()] {
        let initialism = format!("{leading}{surname_initials}");
        if (2..=8).contains(&initialism.chars().count()) {
            claim(claims, &initialism, Form::PersonInitialism);
        }
        if leading.chars().count() > 1 {
            let dotted: Vec<_> = leading.chars().map(|ch| format!("{ch}.")).collect();
            for format in [
                leading.to_owned(),
                dotted.concat(),
                dotted.join("-"),
                dotted.join(" "),
            ] {
                claim(claims, &format!("{format} {surname}"), Form::Initial);
            }
        }
    }
}

fn organization_aliases(claims: &mut Claims, surface: &str, owner: &str, tail: &str) {
    static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)^(?:[\p{Zs}\t]*\([\p{Zs}\t]*ci-après(?:[\p{Zs}\t]+(?:dénommée?|appelée?))?|[\p{Zs}\t]*,[\p{Zs}\t]*(?:dite?|dénommée?|appelée?))[\p{Zs}\t]+(?:«([^»\r\n]{2,64})»|"([^"\r\n]{2,64})")"#).unwrap()
    });
    let name = organization_name(surface);
    let body = name.body;
    if let Some(alias) = DECLARATION
        .captures(tail)
        .and_then(|item| item.get(1).or_else(|| item.get(2)))
        .map(|matched| matched.as_str().trim())
    {
        if (2..=8).contains(&alias.len()) && alias.bytes().all(|ch| ch.is_ascii_uppercase()) {
            claims.alias(alias, Category::Organization, Form::Acronym, owner);
        } else if let Some(stem) = alias.split_whitespace().next()
            && organization_stem(stem)
            && canonical(body)
                .strip_prefix(&canonical(alias))
                .is_some_and(|tail| tail.starts_with(char::is_whitespace))
        {
            claims.alias(
                alias,
                Category::Organization,
                Form::OrganizationShort,
                owner,
            );
        }
    }
    if let Some(stem) = body.split_whitespace().next()
        && organization_stem(stem)
    {
        claims.alias(stem, Category::Organization, Form::OrganizationShort, owner);
    }

    let folded = canonical(body);
    let alternative_join = if folded.contains(" & ") {
        folded.replace(" & ", " et ")
    } else {
        folded.replace(" et ", " & ")
    };
    let spaced = body.replace(name_hyphen, " ");
    for legal in name.legal_forms() {
        let dotted: String = legal.chars().flat_map(|initial| [initial, '.']).collect();
        for body in [body, spaced.as_str(), alternative_join.as_str()] {
            if body != surface {
                claims.alias(body, Category::Organization, Form::OrganizationShort, owner);
            }
            for legal in [legal, dotted.as_str()] {
                for variant in [
                    format!("{legal} {body}"),
                    format!("{body} {legal}"),
                    format!("{body}, {legal}"),
                    format!("{body} ({legal})"),
                ] {
                    claims.alias(
                        &variant,
                        Category::Organization,
                        Form::OrganizationLegal,
                        owner,
                    );
                }
            }
        }
    }
}

fn organization_stem(stem: &str) -> bool {
    let folded = canonical(stem);
    folded.chars().count() >= 4
        && stem.chars().all(|ch| word(ch) || name_hyphen(ch))
        && !matches!(
            folded.as_str(),
            "groupe"
                | "cabinet"
                | "société"
                | "association"
                | "banque"
                | "entreprise"
                | "institut"
                | "service"
                | "direction"
                | "centre"
                | "agence"
                | "établissement"
                | "sarl"
                | "sasu"
                | "eurl"
        )
}

pub(super) type Propagated = (
    Vec<Detection>,
    Vec<Detection>,
    BTreeMap<ByteSpan, Vec<Identity>>,
);

pub(super) fn propagate(
    text: &str,
    mut seeds: Vec<Detection>,
    protected: &ProtectedRanges,
    history: Option<&Dictionary>,
    mut observations: Option<&mut ObservationRegistry>,
) -> Result<Propagated, TxtError> {
    let lists = AliasLists::find(text);
    let mut people = person_owners(text, &seeds, &lists);
    let subject = rules::school_subject(text).filter(|subject| {
        seeds.iter().any(|seed| {
            seed.category == Category::Person
                && seed.source == DetectionSource::Rule
                && seed.span.start == subject.start
                && seed.span.end == subject.start + subject.name.len()
        })
    });
    let subject_owner = subject
        .as_ref()
        .map(|s| canonical(&format!("{} {}", s.given, s.surname)));
    if let Some(subject) = &subject
        && let Some(owner) = &subject_owner
    {
        people.insert(canonical(subject.name), owner.clone());
        people.insert(owner.clone(), owner.clone());
    }
    let mut organizations = organization_owners(text, &seeds);
    let mut conflicts = history.map_or_else(BTreeMap::new, |history| {
        reconcile_history(text, &seeds, history, &mut people, &mut organizations)
    });
    let homonyms = incompatible_full_names(text, &seeds);
    for &span in &homonyms {
        conflicts.entry(span).or_default();
        if let Some(registry) = observations.as_deref_mut() {
            let observation = registry.add(
                span,
                Category::Person,
                ObservationOrigin::IdentityReconciliation,
                None,
                vec![ObservationEvidence::ModelOrRuleProtection],
            );
            observation
                .against
                .push(ObservationEvidence::ContradictoryFullName);
            observation.admission = Admission::ReviewRequired;
        }
    }
    let mut reviews: Vec<_> = seeds
        .iter()
        .filter(|seed| conflicts.contains_key(&seed.span))
        .cloned()
        .collect();
    let mut claims = Claims::default();
    for seed in &mut seeds {
        let surface = seed.span.slice(text)?;
        let key = canonical(surface);
        if key.chars().count() >= 4 {
            claims
                .full
                .entry(key.clone())
                .or_default()
                .insert(seed.category);
        }
        if homonyms.contains(&seed.span) {
            // Keep an exact-spelling lead for sensitivity, but never let the
            // automatic owner of a conflicting homonym generate shorter names.
            claims.repeat_person(surface, &key, RepeatPerson::Review);
            continue;
        }
        // A weaker plausible full person can block an alias. It cannot establish one.
        if seed.category == Category::Person
            && let Some(parts) = person_name(surface)
        {
            let owner = people.get(&key).cloned().unwrap_or_else(|| key.clone());
            if owner != key
                || history.is_some_and(|history| history.has_identity_base(seed.category, &owner))
            {
                seed.identity = Some(Identity {
                    canonical: owner.clone(),
                    form: Form::Full,
                });
            }
            let owner_parts = person_name(&owner).unwrap_or(parts);
            person_aliases(
                &mut claims,
                owner_parts.given,
                owner_parts.middle,
                owner_parts.surname,
                &owner,
            );
            // The representative carries the compound boundary. Never derive shorter
            // aliases from a spaced spelling that the simple parser split differently.
            if same_person_spelling(owner_parts.given, parts.given)
                && same_person_spelling(owner_parts.surname, parts.surname)
            {
                person_aliases(
                    &mut claims,
                    parts.given,
                    parts.middle,
                    parts.surname,
                    &owner,
                );
            }
        }
        if seed.category == Category::Organization {
            let owner = organizations.get(&key).unwrap_or(&key);
            if owner != &key
                || history.is_some_and(|history| history.has_identity_base(seed.category, owner))
            {
                seed.identity = Some(Identity {
                    canonical: owner.clone(),
                    form: Form::Full,
                });
            }
            if organization_seed(surface) {
                organization_aliases(&mut claims, surface, owner, &text[seed.span.end..]);
            }
        }
    }

    #[cfg(feature = "identity-diagnostics")]
    for seed in &seeds {
        if matches!(
            seed.category,
            Category::Person | Category::Organization | Category::Location
        ) {
            let owners = conflicts.get(&seed.span);
            let reason = if owners.is_some() {
                Reason::HistoricalConflict
            } else if seed.identity.is_some() {
                Reason::OwnerLinked
            } else {
                Reason::Standalone
            };
            diagnostics::emit_identity(seed, Stage::IdentityClaim, reason, owners.map(Vec::len));
        }
    }

    let mut strong_owners = BTreeSet::new();
    let mut person_cues = BTreeMap::<String, PersonCues>::new();
    let mut repeat_cues = BTreeMap::<String, PersonCues>::new();
    let mut school_owners = BTreeMap::<_, BTreeSet<String>>::new();
    let mut list_owners = BTreeMap::<_, BTreeSet<_>>::new();
    for seed in &seeds {
        let surface = seed.span.slice(text)?;
        let key = canonical(surface);
        let eligible = match seed.category {
            Category::Person => {
                person_name(surface).is_some()
                    && name_parts(&surface.split_whitespace().collect::<Vec<_>>())
            }
            Category::Organization => organization_seed(surface),
            Category::Location => {
                surface.chars().count() >= 5 && surface.starts_with(char::is_uppercase)
            }
            Category::Date | Category::Username => false,
            _ => seed.source == DetectionSource::Rule,
        };
        let owner = seed.identity.as_ref().map_or(&key, |item| &item.canonical);
        if seed.category == Category::Person
            && !conflicts.contains_key(&seed.span)
            && claims.full.get(&key).is_some_and(|set| set.len() == 1)
            && let Some(policy) = repeated_person_seed(surface, seed.confidence.0)
        {
            repeat_cues
                .entry(owner.clone())
                .or_default()
                .record(text, seed.span.start, surface);
            claims.repeat_person(surface, owner, policy);
        }
        if !eligible || conflicts.contains_key(&seed.span) {
            continue;
        }
        if seed.category == Category::Person
            && seed.source == DetectionSource::Rule
            && let Some(role) = rules::school_person_role(&text[..seed.span.start])
        {
            school_owners.entry(role).or_default().insert(owner.clone());
        }
        if let Some(index) = lists.entry(text, seed.span) {
            list_owners
                .entry(index)
                .or_default()
                .insert((seed.category, owner.clone()));
        }
        if seed.confidence.0 >= 0.90 && claims.full.get(&key).is_some_and(|set| set.len() == 1) {
            if seed.category == Category::Person {
                person_cues.entry(owner.clone()).or_default().record(
                    text,
                    seed.span.start,
                    surface,
                );
            }
            strong_owners.insert((seed.category, owner.clone()));
            claims.alias(surface, seed.category, Form::Full, owner);
        }
    }
    if let Some(history) = history {
        claims.include_history(history);
    }
    let scoped_subject = subject.zip(subject_owner).and_then(|(subject, owner)| {
        (people.get(&canonical(subject.name)) == Some(&owner)).then(|| {
            (
                canonical(subject.given),
                owner,
                rules::school_subject_ranges(text, subject.end),
            )
        })
    });
    let patterns = claims.aliases;
    let matcher = AhoCorasick::new(patterns.keys()).map_err(|_| TxtError::Integrity)?;
    let assignments: Vec<_> = patterns.values().collect();
    let mut coordinates = Vec::new();
    let folded = if text.is_ascii() {
        match_key(text)
    } else {
        let mut folded = String::with_capacity(text.len());
        coordinates.push(0);
        for (start, grapheme) in text.grapheme_indices(true) {
            folded.extend(fold_grapheme(grapheme).map(match_char));
            coordinates.resize(folded.len() + 1, usize::MAX);
            coordinates[folded.len()] = start + grapheme.len();
        }
        folded
    };
    let mut additions = Vec::new();
    let mut alias_owners = BTreeMap::<_, BTreeSet<_>>::new();
    for found in matcher.find_overlapping_iter(&folded) {
        let offset = |index| coordinates.get(index).copied().unwrap_or(index);
        let (start, end) = (offset(found.start()), offset(found.end()));
        if start == usize::MAX || end == usize::MAX {
            continue;
        }
        let span = ByteSpan { start, end };
        let regular_boundary = boundary(text, start, end, true);
        if (!regular_boundary && !elided_repeat(text, span)) || protected.overlaps(span) {
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::emit(|| {
                Event::span(
                    Stage::Propagation,
                    if protected.overlaps(span) {
                        Reason::ProtectedRange
                    } else {
                        Reason::AliasBoundary
                    },
                    span,
                )
            });
            continue;
        }
        let first = seeds.partition_point(|seed| seed.span.end <= start);
        let overlaps = || {
            seeds[first..]
                .iter()
                .take_while(|seed| seed.span.start < end)
        };
        if overlaps().any(|seed| {
            seed.span.start < start
                || seed.span.end > end
                || seed.source == DetectionSource::Rule
                || structured(seed.category)
        }) {
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::emit(|| Event::span(Stage::Propagation, Reason::OverlappingSeed, span));
            continue;
        }

        let local = lists
            .entry(text, span)
            .and_then(|index| list_owners.get(&index));
        let entries = assignments[found.pattern().as_usize()];
        // A one-word model hit is evidence of sensitivity, not a second
        // person. In individual school observations only, a uniquely
        // anchored student can own that exact, capitalised given name.
        if let Some((given, owner, ranges)) = &scoped_subject {
            let surface = &text[start..end];
            let scoped = regular_boundary
                && surface.starts_with(char::is_uppercase)
                && canonical(surface) == *given
                && ranges.iter().any(|r| r.start <= start && end <= r.end)
                && school_observation_verb(text, start, end)
                && repeated_person_context(text, span)
                && !conflicts.contains_key(&span)
                && !entries.iter().any(|((kind, id), ev)| {
                    *kind == Category::Person
                        && id.canonical != *owner
                        && (id.form != Form::Full || id.canonical != *given || ev.historical)
                })
                && entries.keys().any(|(kind, id)| {
                    *kind == Category::Person && id.canonical == *owner && id.form == Form::Given
                })
                && overlaps().all(|s| s.category == Category::Person && s.span == span);
            if scoped {
                if let Some(registry) = observations.as_deref_mut() {
                    let observation = registry.add(
                        span,
                        Category::Person,
                        ObservationOrigin::Propagation,
                        None,
                        vec![ObservationEvidence::LocalIdentity],
                    );
                    let identity = Identity {
                        canonical: owner.clone(),
                        form: Form::Given,
                    };
                    observation.identities.push(identity.clone());
                    observation.locally_supported.push(identity);
                }
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::emit(|| {
                    Event::span(Stage::Propagation, Reason::ScopedGivenName, span)
                });
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::evidence(
                    span,
                    Category::Person,
                    owner,
                    Form::Given,
                    diagnostics::EvidenceState::LegacyProposed,
                );
                alias_owners
                    .entry((Category::Person, given.clone()))
                    .or_default()
                    .insert(owner.clone());
                additions.push(Detection {
                    span,
                    category: Category::Person,
                    confidence: Confidence(1.0),
                    source: DetectionSource::Propagation,
                    identity: Some(Identity {
                        canonical: owner.clone(),
                        form: Form::Given,
                    }),
                });
                continue;
            }
        }
        let same_role_owners = (!school_owners.is_empty())
            .then(|| rules::school_person_role(&text[..start]))
            .flatten()
            .and_then(|role| school_owners.get(&role))
            .filter(|_| {
                text[end..]
                    .split(['\t', '\r', '\n'])
                    .next()
                    .is_some_and(|tail| tail.trim().is_empty())
            });
        let in_list = local.is_some_and(|owners| {
            entries.keys().any(|(category, identity)| {
                owners.contains(&(*category, identity.canonical.clone()))
            })
        });
        let list_entry = lists.entry(text, span).is_some();
        let locally_applicable = |category: &Category, identity: &Identity, evidence: &Evidence| {
            if !rules::contextual_repeat_allowed(*category, &text[..start], &text[end..]) {
                return false;
            }
            let school_context = *category == Category::Person
                && matches!(identity.form, Form::Given | Form::Surname)
                && same_role_owners.is_some_and(|owners| owners.contains(&identity.canonical));
            let local_owner = local
                .is_some_and(|owners| owners.contains(&(*category, identity.canonical.clone())));
            let current = evidence.current
                && (!in_list || identity.form == Form::Full || local_owner)
                && (school_context || alias_context(text, start, end, identity.form, in_list));
            let historical = evidence.historical
                && alias_context(
                    text,
                    start,
                    end,
                    identity.form,
                    local_owner || (evidence.reviewed && list_entry),
                )
                && (identity.form != Form::Acronym
                    || list_entry
                    || organization_cue(&text[..start]));
            regular_boundary
                && (current || historical)
                && (identity.form != Form::Full
                    || (overlaps().all(|seed| seed.category == *category)
                        && (matches!(category, Category::Person | Category::Organization)
                            || canonical(&text[start..end]) == identity.canonical)))
        };
        let applicable = entries.iter().filter(|((category, identity), evidence)| {
            locally_applicable(category, identity, evidence)
        });
        let exact_model =
            |category| overlaps().any(|seed| seed.span == span && seed.category == category);
        // Model detection supports sensitivity at this position. It cannot
        // choose an owner for an otherwise unqualified shared given name.
        if applicable.clone().next().is_none() && exact_model(Category::Person) {
            let owners: BTreeSet<_> = entries
                .keys()
                .filter(|(category, identity)| {
                    *category == Category::Person && identity.form == Form::Given
                })
                .map(|(_, identity)| &identity.canonical)
                .collect();
            if owners.len() > 1 {
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::emit(|| {
                    Event::span(Stage::Propagation, Reason::SharedGivenName, span)
                });
                reviews.push(Detection {
                    span,
                    category: Category::Person,
                    confidence: Confidence(0.90),
                    source: DetectionSource::Propagation,
                    identity: None,
                });
            }
        }
        if applicable.clone().next().is_none()
            && let Some((&(category, _), _)) = entries
                .iter()
                .find(|((category, _), evidence)| evidence.reviewed && exact_model(*category))
        {
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::emit(|| {
                Event::span(Stage::Propagation, Reason::UnqualifiedReviewedAlias, span)
            });
            reviews.push(Detection {
                span,
                category,
                confidence: Confidence(0.90),
                source: DetectionSource::Propagation,
                identity: None,
            });
        }
        // Prune a candidate only if its independently observed full-name title
        // contradicts this occurrence and another candidate has an explicit
        // compatible title. Unknown or contradictory-in-itself evidence never
        // eliminates an owner. Repeated short spellings with different owners
        // are still blocked below, irrespective of individual context.
        let civil_title = |category: Category, identity: &Identity| {
            if category != Category::Person || identity.form != Form::Surname {
                return None;
            }
            person_cues
                .get(&identity.canonical)
                .and_then(|cues| cues.civil_title_matches(text, start, &text[start..end]))
        };
        let matching_title = applicable
            .clone()
            .any(|((category, identity), _)| civil_title(*category, identity) == Some(true));
        let mut observed_categories = BTreeMap::new();
        if let Some(registry) = observations.as_deref_mut() {
            // Keep local applicability separate from an explicit contradiction.
            // Neither invalidates an independently observed source span.
            for ((category, identity), witness) in entries {
                let id = *observed_categories.entry(*category).or_insert_with(|| {
                    let id = registry.len();
                    registry.add(
                        span,
                        *category,
                        ObservationOrigin::Propagation,
                        None,
                        Vec::new(),
                    );
                    id
                });
                let observation = registry.at(id);
                observation.identities.push(identity.clone());
                let local = locally_applicable(category, identity, witness);
                let contradictory = civil_title(*category, identity) == Some(false);
                if !local {
                    observation.unqualified.push(identity.clone());
                    if !observation
                        .against
                        .contains(&ObservationEvidence::MissingLocalSupport)
                    {
                        observation
                            .against
                            .push(ObservationEvidence::MissingLocalSupport);
                    }
                }
                if contradictory {
                    observation.incompatible.push(identity.clone());
                    if !observation
                        .against
                        .contains(&ObservationEvidence::ContradictoryTitle)
                    {
                        observation
                            .against
                            .push(ObservationEvidence::ContradictoryTitle);
                    }
                } else if local {
                    observation.locally_supported.push(identity.clone());
                    if !observation
                        .favorable
                        .contains(&ObservationEvidence::LocalIdentity)
                    {
                        observation
                            .favorable
                            .push(ObservationEvidence::LocalIdentity);
                    }
                }
            }
        }
        #[cfg(feature = "identity-diagnostics")]
        for ((category, identity), witness) in entries {
            use diagnostics::{EvidenceState, LocalFilter};
            if !diagnostics::evidence_room() {
                break;
            }
            if !matches!(category, Category::Person | Category::Organization) {
                continue;
            }
            let title = civil_title(*category, identity);
            let filter =
                if !rules::contextual_repeat_allowed(*category, &text[..start], &text[end..]) {
                    LocalFilter::RepeatContextRejected
                } else if !locally_applicable(category, identity, witness) {
                    LocalFilter::ApplicabilityRejected
                } else if matching_title && title == Some(false) {
                    LocalFilter::CivilTitleRejected
                } else {
                    LocalFilter::Passed
                };
            diagnostics::evidence(
                span,
                *category,
                &identity.canonical,
                identity.form,
                EvidenceState::Local {
                    filter,
                    current: witness.current,
                    historical: witness.historical,
                    reviewed: witness.reviewed,
                    strong_anchor: strong_owners.contains(&(*category, identity.canonical.clone())),
                    civil_title_matches: title,
                },
            );
        }
        let mut applicable = applicable.filter(|((category, identity), _)| {
            !matching_title || civil_title(*category, identity) != Some(false)
        });
        let has_strong_owner = applicable.clone().any(|((category, identity), evidence)| {
            evidence.historical || strong_owners.contains(&(*category, identity.canonical.clone()))
        });
        // An exact repeat of an accepted name is stronger evidence than a
        // shortened alias, but it does not qualify its owner for any new
        // aliases. Keep low-confidence and one-word repeats in review.
        let fallback = || {
            entries.iter().filter(|((category, identity), evidence)| {
                *category == Category::Person
                    && identity.form == Form::Full
                    && evidence.repeat.is_some()
            })
        };
        let Some(((category, identity), _)) = applicable.next() else {
            let surface = &text[start..end];
            let has_name_shape = person_name(surface).is_some()
                || (surface.starts_with(char::is_uppercase) && bounded_end(text, end));
            // Do not turn a different accepted detection into a different
            // pending label merely because its spelling matches a name.
            if !has_name_shape
                || overlaps().next().is_some()
                || !repeated_person_context(text, span)
            {
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::emit(|| Event::span(Stage::Propagation, Reason::RepeatContext, span));
                continue;
            }
            let mut matching = fallback();
            let Some(((category, identity), evidence)) = matching.next() else {
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::emit(|| {
                    Event::span(Stage::Propagation, Reason::NoCompatibleEvidence, span)
                });
                continue;
            };
            let contradicted = repeat_cues
                .get(&identity.canonical)
                .is_some_and(|cues| cues.contradicts(text, start, surface));
            if contradicted
                && let Some(registry) = observations.as_deref_mut()
                && let Some(&id) = observed_categories.get(category)
            {
                let observation = registry.at(id);
                observation.incompatible.push(identity.clone());
                observation
                    .against
                    .push(ObservationEvidence::ContradictoryTitle);
            }
            let exact = regular_boundary
                && evidence.repeat == Some(RepeatPerson::Exact)
                && name_parts(&surface.split_whitespace().collect::<Vec<_>>())
                && !contradicted
                && matching.next().is_none()
                && entries.keys().all(|(other_category, other)| {
                    *other_category == *category && other.canonical == identity.canonical
                });
            let detection = Detection {
                span,
                category: *category,
                confidence: Confidence(0.90),
                source: DetectionSource::Propagation,
                identity: exact.then(|| identity.clone()),
            };
            if exact {
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::evidence(
                    span,
                    *category,
                    &identity.canonical,
                    identity.form,
                    diagnostics::EvidenceState::LegacyProposed,
                );
                trace_detection!(&detection, Propagation, RepeatedExact);
                additions.push(detection);
            } else {
                trace_detection!(&detection, Propagation, RepeatedUncertain);
                reviews.push(detection);
            }
            continue;
        };
        let ambiguous = applicable.any(|((other_category, other), _)| {
            category != other_category || identity.canonical != other.canonical
        });
        if !has_strong_owner {
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::emit(|| Event {
                category: Some(*category),
                ..Event::span(Stage::Propagation, Reason::NoStrongOwner, span)
            });
            continue;
        }
        // A spelled professional title is sufficient only in combination with
        // an independently qualified full name and no other plausible owner.
        // Do not infer the surname's owner from the title or uniqueness alone.
        let person_title_conflict = *category == Category::Person
            && identity.form == Form::Surname
            && (person_cues
                .get(&identity.canonical)
                .is_some_and(|cues| cues.contradicts(text, start, &text[start..end]))
                || (spelled_medical_title(text, start)
                    && !person_cues
                        .get(&identity.canonical)
                        .is_some_and(|cues| cues.corroborates_medical_title(start))));
        if ambiguous
            || person_title_conflict
            || (*category == Category::Organization
                && identity.form != Form::Full
                && overlaps().any(|seed| seed.category != Category::Organization))
        {
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::emit(|| Event {
                category: Some(*category),
                ..Event::span(
                    Stage::Propagation,
                    if ambiguous {
                        Reason::MultipleOwners
                    } else if person_title_conflict {
                        Reason::ContradictoryPersonTitle
                    } else {
                        Reason::ConflictingCategory
                    },
                    span,
                )
            });
            reviews.push(Detection {
                span,
                category: *category,
                confidence: Confidence(0.90),
                source: DetectionSource::Propagation,
                identity: None,
            });
            continue;
        }
        if *category == Category::Organization
            && matches!(identity.form, Form::Full | Form::OrganizationShort)
            && organization_name(&text[start..end])
                .legal_forms()
                .next()
                .is_none()
            && (following_legal_form(&text[end..])
                .is_some_and(|width| bounded_end(text, end + width))
                || preceding_legal_form(&text[..start]).is_some())
        {
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::emit(|| Event {
                category: Some(*category),
                ..Event::span(Stage::Propagation, Reason::IncompleteLegalForm, span)
            });
            continue;
        }
        if identity.form != Form::Full {
            alias_owners
                .entry((*category, canonical(&text[start..end])))
                .or_default()
                .insert(identity.canonical.clone());
        }
        #[cfg(feature = "identity-diagnostics")]
        diagnostics::evidence(
            span,
            *category,
            &identity.canonical,
            identity.form,
            diagnostics::EvidenceState::LegacyProposed,
        );
        additions.push(Detection {
            span,
            category: *category,
            confidence: Confidence(0.90),
            source: DetectionSource::Propagation,
            identity: Some(identity.clone()),
        });
    }
    additions.retain(|candidate| {
        let surface = &text[candidate.span.start..candidate.span.end];
        if alias_owners
            .get(&(candidate.category, canonical(surface)))
            .is_some_and(|owners| owners.len() > 1)
        {
            #[cfg(feature = "identity-diagnostics")]
            if let Some(identity) = &candidate.identity {
                diagnostics::evidence(
                    candidate.span,
                    candidate.category,
                    &identity.canonical,
                    identity.form,
                    diagnostics::EvidenceState::LegacyRevoked,
                );
            }
            trace_detection!(candidate, Propagation, MultipleOwners);
            let mut review = candidate.clone();
            review.identity = None;
            reviews.push(review);
            false
        } else {
            true
        }
    });
    let matched: BTreeMap<_, _> = additions
        .iter()
        .map(|item| ((item.span, item.category), item))
        .collect();
    let mut envelopes = BTreeMap::<Category, Vec<(usize, usize)>>::new();
    for &(span, category) in matched.keys() {
        let edges = envelopes.entry(category).or_default();
        let longest = edges.last().map_or(span.end, |&(_, end)| end.max(span.end));
        edges.push((span.start, longest));
    }
    for seed in &mut seeds {
        if let Some(item) = matched.get(&(seed.span, seed.category)) {
            seed.identity = item.identity.clone();
        } else if seed.identity.is_none()
            && alias_owners.contains_key(&(seed.category, canonical(seed.span.slice(text)?)))
            && !envelopes.get(&seed.category).is_some_and(|edges| {
                let i = edges.partition_point(|&(start, _)| start <= seed.span.start);
                i > 0 && edges[i - 1].1 >= seed.span.end
            })
        {
            // An independently accepted short span can share the literal key
            // while referring to somebody else. Require an explicit decision.
            reviews.push(seed.clone());
        }
    }
    additions.retain(|item| {
        let keep = !seeds
            .binary_search_by_key(&item.span.start, |seed| seed.span.start)
            .is_ok_and(|index| {
                seeds[index].span == item.span && seeds[index].category == item.category
            });
        if !keep {
            trace_detection!(item, Consolidation, ExactDuplicateOfSeed);
        }
        keep
    });
    // Replace strictly contained same-category model fragments using corroborated full names.
    let full: BTreeMap<_, _> = additions
        .iter()
        .filter(|item| {
            item.identity
                .as_ref()
                .is_some_and(|identity| identity.form == Form::Full)
        })
        .map(|item| (item.span.start, item))
        .collect();
    let max_width = full
        .values()
        .map(|item| item.span.end - item.span.start)
        .max()
        .unwrap_or_default();
    seeds.retain(|seed| {
        let earliest = seed.span.end.saturating_sub(max_width);
        let keep = seed.source != DetectionSource::Model
            || earliest > seed.span.start
            || !full
                .range(earliest..=seed.span.start)
                .any(|(_, item)| item.span.end >= seed.span.end && item.category == seed.category);
        if !keep {
            trace_detection!(seed, Consolidation, CoveredModelFragment);
        }
        keep
    });
    seeds.extend(additions);
    let Reconciliation {
        automatic: entities,
        review: conflicts_for_review,
    } = resolve(
        seeds,
        #[cfg(feature = "identity-diagnostics")]
        Stage::Consolidation,
    );
    reviews.extend(conflicts_for_review);
    // A longer, corroborated identity may already cover a possible short form.
    reviews.retain(|review| {
        let i = entities.partition_point(|item| item.span.end <= review.span.start);
        let keep = entities.get(i).is_none_or(|item| {
            item.span.start > review.span.start
                || item.span.end < review.span.end
                || item.span == review.span
        });
        if !keep {
            trace_detection!(review, Consolidation, CoveredReview);
        }
        keep
    });
    if let Some(history) = history {
        for item in &entities {
            let surface = item.span.slice(text)?;
            let conflict = history.has_separate_full_name(item, surface)
                || item.identity.as_ref().map_or_else(
                    || history.has_alias_owner(item.category, surface),
                    |identity| history.identity_conflict(item.category, surface, identity),
                );
            if conflict {
                reviews.push(item.clone());
            }
        }
    }
    let Reconciliation {
        automatic: mut reviews,
        review: unresolved,
    } = resolve(
        reviews,
        #[cfg(feature = "identity-diagnostics")]
        Stage::IdentifierReview,
    );
    reviews.extend(unresolved);
    reviews.sort_by_key(|item| (item.span, item.category));
    for item in &reviews {
        let candidates = conflicts.entry(item.span).or_default();
        candidates.extend(item.identity.clone());
        if let Some(matches) = patterns.get(&match_key(item.span.slice(text)?)) {
            candidates.extend(matches.keys().filter_map(|(category, identity)| {
                #[cfg(feature = "identity-diagnostics")]
                if *category == item.category {
                    diagnostics::evidence(
                        item.span,
                        *category,
                        &identity.canonical,
                        identity.form,
                        diagnostics::EvidenceState::SpellingClaim,
                    );
                }
                (*category == item.category).then_some(identity.clone())
            }));
        }
    }
    Ok((entities, reviews, conflicts))
}

fn school_observation_verb(text: &str, start: usize, end: usize) -> bool {
    static VERB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:participe|fournit|obtient|est|doit|progresse|fait|peut|poursuit|",
            r"semble|dispose|gagne|travaille|s['’]implique|a|avait)\b"
        ))
        .unwrap()
    });
    let horizontal = |c: char| c.is_whitespace() && !c.is_control();
    let after = &text[end..];
    let trimmed = after.trim_start_matches(horizontal);
    if trimmed.len() < after.len() && VERB.is_match(trimmed) {
        return true;
    }
    // Recognised comments may wrap mid-sentence. Accept a single line
    // wrap after an inline given name, not a standalone adjacent cell.
    let before = text[..start]
        .rsplit(['\t', '\n', '\r'])
        .next()
        .unwrap_or("");
    before.split_whitespace().take(3).count() == 3
        && trimmed
            .strip_prefix("\r\n")
            .or_else(|| trimmed.strip_prefix('\n'))
            .is_some_and(|next| VERB.is_match(next.trim_start_matches(horizontal)))
}

fn name_parts(parts: &[&str]) -> bool {
    (2..=6).contains(&parts.len())
        && parts[0].starts_with(char::is_uppercase)
        && parts[parts.len() - 1].starts_with(char::is_uppercase)
        && parts.iter().all(|part| {
            part.starts_with(char::is_uppercase)
                && part.chars().all(|c| {
                    super::surface::word(c) && !c.is_numeric()
                        || name_hyphen(c)
                        || matches!(c, '\'' | '’')
                })
                || surname_particle(part)
        })
}

fn surname_context(text: &str, start: usize) -> bool {
    static SURNAME_CUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:\b(?:mme\.?|m\.|monsieur|madame|mlle\.?|me|maître|dr\.?)[\p{Zs}\t]+|(?:^|\n)[ \t]*(?:dest\.|destinataire|en copie|copie|nom)[ \t]*:[\p{Zs}\t]*)$"
    ).unwrap()
    });
    SURNAME_CUE.is_match(&text[..start])
}

fn organization_cue(before: &str) -> bool {
    static CUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:société|cabinet|entreprise|association|groupe|raison sociale|dénomination|établissement)(?:[\p{Zs}\t]*:[\p{Zs}\t]*|[\p{Zs}\t]+)$").unwrap()
    });
    CUE.is_match(before)
}

fn alias_context(text: &str, start: usize, end: usize, form: Form, in_list: bool) -> bool {
    static GIVEN_CUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|\n)[ \t]*(?:prénom|prénoms)(?:[\p{Zs}]+(?:du[\p{Zs}]+bénéficiaire|de[\p{Zs}]+la[\p{Zs}]+bénéficiaire))?[ \t]*:[\p{Zs}\t]*$|\b(?:bonjour|bonsoir|merci)[\p{Zs}\t]+$").unwrap()
    });
    static REVERSED_CUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[\t\n])[\p{Zs}]*nom[\p{Zs}]+et[\p{Zs}]+prénoms?[\p{Zs}]*:[\p{Zs}]*$")
            .unwrap()
    });
    static SHORT_DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:\([\p{Zs}\t]*ci-après(?:[\p{Zs}\t]+(?:dénommée?|appelée?))?|,[\p{Zs}\t]*(?:dite?|dénommée?|appelée?))[\p{Zs}\t]+[«"][\p{Zs}\t]*$"#).unwrap()
    });
    static ORGANIZATION_CONTINUATION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{Zs}\t]+(?:&|et[\p{Zs}\t]+\p{Lu})").unwrap());
    let surface = &text[start..end];
    let capitalized_last = || {
        surface
            .split_whitespace()
            .next_back()
            .is_some_and(|part| part.starts_with(char::is_uppercase))
    };
    let no_name_continuation = || {
        !text[end..]
            .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n'))
            .starts_with(char::is_uppercase)
    };
    let organization_boundary = || {
        no_name_continuation()
            && !ORGANIZATION_CONTINUATION.is_match(&text[end..])
            && !text[end..]
                .trim_start_matches([' ', '\t', '\u{a0}', '\u{202f}'])
                .starts_with(':')
    };
    match form {
        Form::Full => true,
        Form::Acronym => surface.bytes().all(|b| b.is_ascii_uppercase()) && organization_boundary(),
        Form::OrganizationShort => {
            surface.starts_with(char::is_uppercase)
                && organization_boundary()
                && (in_list
                    || organization_cue(&text[..start])
                    || (text[end..].trim_start().starts_with(['»', '"'])
                        && SHORT_DECLARATION.is_match(&text[..start])))
        }
        Form::OrganizationLegal => {
            organization_name(surface).has_uppercase_legal_form() && organization_boundary()
        }
        Form::PersonInitialism => in_list && surface.chars().all(char::is_uppercase),
        Form::Given => {
            surface.starts_with(char::is_uppercase)
                && (in_list || (bounded_end(text, end) && GIVEN_CUE.is_match(&text[..start])))
        }
        Form::Reversed => {
            (in_list && surface.starts_with(char::is_uppercase))
                || (REVERSED_CUE.is_match(&text[..start])
                    && text[end..]
                        .split(['\t', '\r', '\n'])
                        .next()
                        .is_some_and(|tail| tail.trim().is_empty()))
        }
        Form::GivenSurnameInitial | Form::PartialSurnameInitial => {
            in_list && surface.starts_with(char::is_uppercase)
        }
        Form::Initial => {
            surface.split_whitespace().next().is_some_and(|prefix| {
                prefix
                    .chars()
                    .filter(|ch| ch.is_alphabetic())
                    .all(char::is_uppercase)
            }) && capitalized_last()
                && no_name_continuation()
        }
        Form::Surname => {
            capitalized_last()
                && (in_list
                    || ((surname_context(text, start) || spelled_medical_title(text, start))
                        && no_name_continuation()))
        }
    }
}

#[cfg(test)]
mod c11_nominal_carrier_tests {
    use crate::inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
        NemoProfile,
        nominal_evidence::{NominalEvidence, NominalHypothesis, NominalRole},
    };
    struct Injected {
        profile: NemoProfile,
        llm_enabled: bool,
        pool: NominalEvidence,
    }
    impl InferenceEngine for Injected {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            unreachable!()
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(Some(NemoOutput {
                profile: self.profile,
                llm_enabled: self.llm_enabled,
                evidence: Default::default(),
                entities: vec![NemoEntity {
                    start: 5,
                    end: 15,
                    label: "person_name".into(),
                    source: "fallback".into(),
                    score: Some(0.9),
                }],
            }))
        }
        fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
            std::mem::take(&mut self.pool)
        }
    }

    #[test]
    fn c11_nominal_pool_attaches_only_for_current_no_llm_s2_source() {
        let source = "Mme. Lion Aubry répond.";
        let observation = NominalHypothesis {
            start: 5,
            end: 9,
            role: NominalRole::FirstName,
            score: 0.9,
        };
        for (pool_source, profile, llm_enabled, expected) in [
            (source, NemoProfile::ExperimentalS2, false, true),
            (
                "Mme. Lise Aubry répond.",
                NemoProfile::ExperimentalS2,
                false,
                false,
            ),
            (source, NemoProfile::ExperimentalS2, true, false),
            (source, NemoProfile::LegalFr, false, false),
        ] {
            let mut inference = Injected {
                profile,
                llm_enabled,
                pool: NominalEvidence::from_source(pool_source, [observation]).unwrap(),
            };
            let report = super::detect(source.as_bytes(), &mut inference).unwrap();
            assert_eq!(report.c11_functional_nominal().is_available(), expected);
            if expected {
                assert_eq!(
                    report.c11_functional_nominal().roles_at(5, 9),
                    &[observation]
                );
            }
        }
    }
}
