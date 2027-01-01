//! Local-only census of a frozen Rust review plan. Nothing here changes review,
//! establishes an identity, adjudicates a false positive, or permits export.

use anonym_core::txt::{
    ByteSpan, Category, DetectionReport, NemoDisposition, NemoObservationMeaning,
    NemoProductObservation, ReviewPlan,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

type Counts = BTreeMap<&'static str, usize>;

#[derive(Serialize)]
pub(super) struct RowHint {
    group_status: &'static str,
    exclusive_observed_reason: &'static str,
    product_join: &'static str,
    label_family: &'static str,
    shape_hint: &'static str,
    human_truth: &'static str,
}

pub(super) struct Census {
    pub(super) aggregate: Value,
    // Optional join for a private worksheet. Duplicate pending ranges cannot
    // be joined by geometry alone and are deliberately absent from this map.
    pub(super) by_span: BTreeMap<ByteSpan, RowHint>,
}

fn add(counts: &mut Counts, key: &'static str) {
    *counts.entry(key).or_default() += 1;
}

fn row_label(row: &NemoProductObservation) -> &'static str {
    match row.raw.label.as_str() {
        "person_name" | "person" | "full_name" | "first_name" | "last_name" | "middle_name" => {
            "nominal"
        }
        "organization_name" | "company_name" => "organization",
        "date_of_birth" => "date_of_birth",
        "date" => "date_other",
        "email" => "email",
        "phone_number" => "phone",
        "iban" => "iban",
        "address" | "street_address" | "city" | "postcode" | "state" | "country" => "location",
        _ => "other_product_label",
    }
}

fn human_unchecked_shape(
    surface: &str,
    family: &'static str,
    meaning: Option<NemoObservationMeaning>,
) -> &'static str {
    use NemoObservationMeaning::*;
    match meaning {
        Some(DocumentSalutation) => return "document_salutation_context_evidence",
        Some(SubordinatePronoun) => return "subordinate_pronoun_context_evidence",
        Some(GenericNominalRole | DocumentedProfessionalRole | ContextualRoleFragment) => {
            return "documented_role_context_evidence";
        }
        Some(BirthDate) => return "birth_date_context_evidence",
        Some(
            ProceduralDate
            | DocumentaryDate
            | JudgmentPronouncementDate
            | MisclassifiedDocumentaryDate,
        ) => {
            return "documentary_date_context_evidence";
        }
        Some(Age) => return "age_context_evidence",
        Some(Duration) => return "duration_context_evidence",
        Some(EmailAddress) => return "email_parser_accepts",
        Some(TransmissionMedium | DatedCorrespondenceReference) => {
            return "correspondence_context_evidence";
        }
        Some(DocumentedMiddleGivenName) => return "middle_name_context_evidence",
        _ => {}
    }
    let surface = surface.trim();
    if family == "email" {
        return if surface.contains('@') {
            "email_label_with_at_sign_unqualified"
        } else {
            "email_label_without_at_sign_unqualified"
        };
    }
    if matches!(family, "date_of_birth" | "date_other") {
        return if surface.chars().any(|c| c.is_ascii_digit()) {
            "temporal_label_with_digit_unqualified"
        } else {
            "temporal_label_without_digit_unqualified"
        };
    }
    if !matches!(family, "nominal" | "organization") {
        return "shape_not_classified";
    }

    // Fixed lexical/structural hints only; a homograph might be a real person,
    // a span can contain additional evidence, and unknown is never safe.
    let lower = surface.to_lowercase();
    if matches!(
        lower.as_str(),
        "m." | "mr" | "mr." | "mme" | "mlle" | "monsieur" | "madame" | "mademoiselle" | "dr."
    ) {
        return "civil_title_only_lexical_hint";
    }
    if matches!(
        lower.as_str(),
        "il" | "elle" | "ils" | "elles" | "on" | "nous" | "vous" | "je" | "tu"
    ) {
        return "pronoun_lexical_hint";
    }
    if matches!(
        lower.as_str(),
        "père"
            | "mère"
            | "parent"
            | "parents"
            | "fils"
            | "fille"
            | "enfant"
            | "enfants"
            | "juge"
            | "greffier"
            | "greffière"
            | "médecin"
            | "infirmier"
            | "infirmière"
            | "avocat"
            | "avocate"
    ) {
        return "generic_role_word_lexical_hint";
    }
    let first = lower.split_whitespace().next();
    if first.is_some_and(|first| {
        matches!(
            first,
            "m." | "mr"
                | "mr."
                | "mme"
                | "mlle"
                | "monsieur"
                | "madame"
                | "mademoiselle"
                | "dr"
                | "dr."
        )
    }) {
        return "civil_title_with_tail_shape_not_standalone";
    }
    if surface.contains(['\n', '\r', ',', ':', ';']) {
        return "nominal_internal_separator_shape";
    }
    if surface.split_whitespace().count() > 1 {
        "nominal_multiword_shape_unqualified"
    } else {
        "nominal_single_token_unqualified"
    }
}

fn overlapping_pending_geometry(sorted: &[ByteSpan], max_ends: &[usize], span: ByteSpan) -> bool {
    let same_start = sorted.partition_point(|other| other.start < span.start);
    let right = sorted.partition_point(|other| other.start < span.end);
    let earlier_overlap = same_start != 0 && max_ends[same_start - 1] > span.start;
    earlier_overlap || right - same_start > 1
}

pub(super) fn build(
    source: &str,
    report: &DetectionReport,
    plan: &ReviewPlan,
    usable: &BTreeSet<ByteSpan>,
    in_proposal: &BTreeSet<ByteSpan>,
) -> Result<Census, &'static str> {
    let pending = report.identifier_reviews();
    if pending.len() != plan.pending.len() {
        return Err("diagnostic review shape mismatch");
    }
    let mut pending_geometry: Vec<_> = pending.iter().map(|row| row.span()).collect();
    pending_geometry.sort_unstable();
    let mut pending_multiplicity = BTreeMap::<ByteSpan, usize>::new();
    for span in pending_geometry.iter().copied() {
        *pending_multiplicity.entry(span).or_default() += 1;
    }
    let pending_set: BTreeSet<_> = pending_multiplicity.keys().copied().collect();
    if !usable.is_subset(in_proposal) || !in_proposal.is_subset(&pending_set) {
        return Err("diagnostic proposal is not bound to the review");
    }
    let mut max_end = 0;
    let prefix_max_end: Vec<_> = pending_geometry
        .iter()
        .map(|span| {
            max_end = max_end.max(span.end);
            max_end
        })
        .collect();
    let raw = report.nemo_product_observations();
    if raw
        .iter()
        .any(|row| row.raw.start >= row.raw.end || source.get(row.raw.start..row.raw.end).is_none())
        || raw
            .windows(2)
            .any(|pair| pair[0].raw.end > pair[1].raw.start)
    {
        return Err("diagnostic product geometry invalid");
    }

    let mut by_span = BTreeMap::new();
    let mut group_statuses = Counts::new();
    let mut reasons = Counts::new();
    let mut joins = Counts::new();
    let mut labels = Counts::new();
    let mut hints = Counts::new();
    let mut no_usable_rows = 0usize;
    for (row, prepared) in pending.iter().zip(&plan.pending) {
        let span = row.span();
        let surface = source
            .get(span.start..span.end)
            .filter(|value| !value.is_empty())
            .ok_or("diagnostic pending geometry invalid")?;
        let pending_overlap =
            overlapping_pending_geometry(&pending_geometry, &prefix_max_end, span);
        let duplicate = pending_multiplicity[&span] > 1;

        let left_raw = raw.partition_point(|product| product.raw.end <= span.start);
        let right_raw = raw.partition_point(|product| product.raw.start < span.end);
        let (join, aligned) = match &raw[left_raw..right_raw] {
            [] => ("no_overlapping_product_observation", None),
            [only] if only.raw.start == span.start && only.raw.end == span.end => {
                ("exact_product_range", Some(only))
            }
            [only]
                if only.disposition == NemoDisposition::CivilTitleReview
                    && only.raw.start < span.start
                    && only.raw.end == span.end =>
            {
                ("civil_title_refined_range_shape", Some(only))
            }
            [_] => ("overlap_without_exact_product_join", None),
            _ => ("multiple_overlapping_product_observations", None),
        };
        let group_status = if duplicate {
            "ambiguous_duplicate_range_group_join"
        } else if usable.contains(&span) {
            "usable_proposal"
        } else if in_proposal.contains(&span) {
            "proposed_but_no_usable_proposal"
        } else {
            "never_proposed"
        };
        add(&mut group_statuses, group_status);
        let family = aligned.map_or("unjoined_product_label", row_label);
        // Only exact alignment permits the detector's semantic hint. Never
        // suggest that the trimmed name is itself the removed civil title.
        let meaning = aligned
            .filter(|_| join == "exact_product_range")
            .and_then(|row| row.semantic_meaning(source));
        let hint = human_unchecked_shape(surface, family, meaning);
        let reason = match group_status {
            "usable_proposal" => "usable_proposal",
            "ambiguous_duplicate_range_group_join" => "pending_range_is_not_a_unique_row",
            _ if pending_overlap => "overlapping_pending_ranges",
            "proposed_but_no_usable_proposal" => "proposal_present_but_not_usable",
            _ if !matches!(row.category(), Category::Person | Category::Organization) => {
                "not_person_or_organization_category"
            }
            _ if aligned.is_none() => "nominal_row_without_aligned_product_observation",
            _ if prepared
                .candidates
                .iter()
                .any(|candidate| candidate.individual_only) =>
            {
                "aligned_nominal_row_has_individual_only_option"
            }
            _ if !prepared.candidates.is_empty() => "aligned_nominal_row_has_identity_option",
            _ => "aligned_nominal_row_no_captured_rejection_reason",
        };
        if group_status != "usable_proposal" {
            no_usable_rows += 1;
            add(&mut reasons, reason);
            add(&mut joins, join);
            add(&mut labels, family);
            add(&mut hints, hint);
        }
        if !duplicate {
            by_span.insert(
                span,
                RowHint {
                    group_status,
                    exclusive_observed_reason: reason,
                    product_join: join,
                    label_family: family,
                    shape_hint: hint,
                    human_truth: "unadjudicated",
                },
            );
        }
    }

    Ok(Census {
        aggregate: json!({
            "schema": 1,
            "basis": "observed_plan_facts_not_causal_rejections_or_truth",
            "pending_rows": pending.len(),
            "no_usable_group_rows": no_usable_rows,
            "pending_by_group_status": group_statuses,
            "no_usable_group_by_exclusive_observed_reason": reasons,
            "no_usable_group_by_exclusive_product_join": joins,
            "no_usable_group_by_exclusive_label_family": labels,
            "no_usable_group_by_exclusive_shape_hint": hints,
            "human_adjudicated_rows": 0,
            "false_positives_confirmed": Value::Null,
        }),
        by_span,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anonym_core::{
        inference::{
            EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
            NemoProfile,
        },
        txt::TxtSession,
    };

    struct Frozen(Option<NemoOutput>);
    impl InferenceEngine for Frozen {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("diagnostic test may not use inference");
        }

        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    fn canned(source: &str, rows: &[(&str, &str)]) -> Frozen {
        let entities = rows
            .iter()
            .map(|(value, label)| {
                let start = source.find(value).unwrap();
                NemoEntity {
                    start,
                    end: start + value.len(),
                    label: (*label).into(),
                    source: "fallback".into(),
                    score: Some(0.7),
                }
            })
            .collect();
        Frozen(Some(NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            evidence: Default::default(),
            entities,
        }))
    }

    #[test]
    fn census_partitions_all_pending_and_distinguishes_hints_from_truth() {
        let source = "Monsieur a signé. Elle a répondu. Père a participé.\n\nDate de naissance : 07 février 2019\nAdresse déclarée : note à Vervaine.\nMme Valérie Vernaud est entendue.";
        let mut engine = canned(
            source,
            &[
                ("Monsieur", "person_name"),
                ("Elle", "person_name"),
                ("Père", "person_name"),
                ("07 février 2019", "date_of_birth"),
                ("note à Vervaine", "email"),
                ("Mme Valérie Vernaud", "person_name"),
            ],
        );
        let session = TxtSession::with_seed([42; 32]);
        let mut report = session.detect(source.as_bytes(), &mut engine).unwrap();
        let review = session
            .prepare_review(source.as_bytes(), &mut report)
            .unwrap();
        let results = build(source, &report, &review, &BTreeSet::new(), &BTreeSet::new()).unwrap();
        let missing = results.aggregate["no_usable_group_rows"].as_u64().unwrap();
        assert_eq!(missing as usize, review.pending.len());
        for dimension in [
            "no_usable_group_by_exclusive_observed_reason",
            "no_usable_group_by_exclusive_product_join",
            "no_usable_group_by_exclusive_label_family",
            "no_usable_group_by_exclusive_shape_hint",
        ] {
            assert_eq!(
                results.aggregate[dimension]
                    .as_object()
                    .unwrap()
                    .values()
                    .map(|count| count.as_u64().unwrap())
                    .sum::<u64>(),
                missing
            );
        }
        let hints = &results.aggregate["no_usable_group_by_exclusive_shape_hint"];
        for hint in [
            "civil_title_only_lexical_hint",
            "pronoun_lexical_hint",
            "generic_role_word_lexical_hint",
            "birth_date_context_evidence",
            "email_label_without_at_sign_unqualified",
        ] {
            assert_eq!(hints[hint], 1, "{hint}");
        }
        assert_eq!(results.aggregate["false_positives_confirmed"], Value::Null);
        let aggregate = results.aggregate.to_string();
        let detailed =
            serde_json::to_string(&results.by_span.values().collect::<Vec<_>>()).unwrap();
        for secret in ["Monsieur", "Elle", "Vervaine", "Vernaud", "2022"] {
            assert!(!aggregate.contains(secret) && !detailed.contains(secret));
        }
        let titles = &results.aggregate["no_usable_group_by_exclusive_product_join"];
        assert_eq!(titles["civil_title_refined_range_shape"], 1);
    }

    #[test]
    fn pending_overlap_distinguishes_duplicates_interior_and_touching_neighbors() {
        let span = |start, end| ByteSpan { start, end };
        let sorted = [
            span(0, 3),
            span(3, 5),
            span(5, 9),
            span(5, 9),
            span(5, 17),
            span(12, 14),
            span(17, 18),
        ];
        let max_ends = [3, 5, 9, 9, 17, 17, 18];
        assert!(!overlapping_pending_geometry(&sorted, &max_ends, sorted[0]));
        assert!(!overlapping_pending_geometry(&sorted, &max_ends, sorted[1]));
        assert!(overlapping_pending_geometry(&sorted, &max_ends, sorted[2]));
        assert!(overlapping_pending_geometry(&sorted, &max_ends, sorted[4]));
        assert!(overlapping_pending_geometry(&sorted, &max_ends, sorted[5]));
        assert!(!overlapping_pending_geometry(&sorted, &max_ends, sorted[6]));
    }

    #[test]
    fn census_separates_blocked_and_usable_and_rejects_foreign_members() {
        let source = "Jean Merval signe. André Vernaud répond.";
        let mut engine = canned(
            source,
            &[
                ("Jean Merval", "person_name"),
                ("André Vernaud", "person_name"),
            ],
        );
        let session = TxtSession::with_seed([42; 32]);
        let mut report = session.detect(source.as_bytes(), &mut engine).unwrap();
        let review = session
            .prepare_review(source.as_bytes(), &mut report)
            .unwrap();
        let spans: BTreeSet<_> = report
            .identifier_reviews()
            .iter()
            .map(|row| row.span())
            .collect();
        assert_eq!(spans.len(), 2);
        let usable = BTreeSet::from([*spans.first().unwrap()]);
        let results = build(source, &report, &review, &usable, &spans).unwrap();
        assert_eq!(
            results.aggregate["pending_by_group_status"]["usable_proposal"],
            1
        );
        assert_eq!(
            results.aggregate["pending_by_group_status"]["proposed_but_no_usable_proposal"],
            1
        );
        assert_eq!(
            results.aggregate["no_usable_group_by_exclusive_observed_reason"]["proposal_present_but_not_usable"],
            1
        );
        assert!(build(source, &report, &review, &usable, &BTreeSet::new()).is_err());
    }
}
