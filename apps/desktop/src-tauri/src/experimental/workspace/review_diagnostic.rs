//! An explicitly requested, allowlisted pre-export review snapshot.
//! Do not serialize Review, DetectionReport, or native evidence objects.
mod aggregate;
mod detail;
use super::{Error, ReviewOperation, Selection, Workspace, grouped_review};
use anonym_core::{
    inference::NemoProfile,
    txt::{DetectionReport, NemoDisposition, ReviewEvidenceAvailability},
};
pub(super) use detail::ApprovedDiagnostic;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::Path,
};

const QUERY_LABELS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../crates/anonym-core/src/nemo_s2_labels.json"
));

fn label_key<'a>(label: &str, queries: &'a [String]) -> &'a str {
    match label {
        "person_name" => "person_name",
        "user_name" => "user_name",
        "state" => "state",
        "postcode" => "postcode",
        "bank_routing_number" => "bank_routing_number",
        "credit_debit_card" => "credit_debit_card",
        _ => queries
            .iter()
            .find(|query| query.as_str() == label)
            .map_or("other", String::as_str),
    }
}

fn disposition_key(disposition: NemoDisposition) -> &'static str {
    match disposition {
        NemoDisposition::PreservedHybridTemporal => "preserved_hybrid_temporal",
        NemoDisposition::PreservedDocumentaryField => "preserved_documentary_field",
        NemoDisposition::PreservedByProfile => "preserved_by_profile",
        NemoDisposition::PreservedGenericNominalRole => "preserved_generic_nominal_role",
        NemoDisposition::CoveredByIndependentRule => "covered_by_independent_rule",
        NemoDisposition::ReviewRequired => "review_required",
        NemoDisposition::CivilTitleReview => "civil_title_review",
        NemoDisposition::NeutralGeneratorReview => "neutral_generator_review",
        NemoDisposition::PartialIndependentCoverage { .. } => "partial_independent_coverage",
        NemoDisposition::OptionalRuleConflict { .. } => "optional_rule_conflict",
        NemoDisposition::Accepted => "accepted",
    }
}

#[cfg(feature = "s2-portable")]
#[derive(Serialize)]
struct C11Summary {
    windows: usize,
    nominal_observations_before_projection: usize,
    invalid_observations: usize,
    retained_rows: usize,
    duplicate_observations_in_retained_rows: usize,
    retention_limit_reached: bool,
    uncapped_projection_census: Option<anonym_core::c11_trace::NominalProjectionCensus>,
    uncapped_vendor_final_census: Option<anonym_core::c11_trace::NominalProjectionCensus>,
    rows_by_label_and_projection:
        BTreeMap<anonym_core::c11_trace::NominalLabel, BTreeMap<&'static str, usize>>,
}

#[cfg(feature = "s2-portable")]
fn c11_counts(ledger: &anonym_core::c11_trace::C11NominalLedger) -> C11Summary {
    use anonym_core::c11_trace::NominalProjection::*;
    let mut counts = BTreeMap::<_, BTreeMap<_, usize>>::new();
    for row in &ledger.hypotheses {
        let outcome = match row.projection {
            SameLabelAndSpan => "same_label_and_span",
            PersonNameAtSameSpan => "person_name_at_same_span",
            NoExactNominalProjection => "no_exact_nominal_projection",
        };
        *counts
            .entry(row.label)
            .or_default()
            .entry(outcome)
            .or_default() += 1;
    }
    C11Summary {
        windows: ledger.window_count,
        nominal_observations_before_projection: ledger.observations,
        invalid_observations: ledger.invalid_observations,
        retained_rows: ledger.hypotheses.len(),
        duplicate_observations_in_retained_rows: ledger.duplicate_observations_in_retained_rows,
        retention_limit_reached: ledger.row_limit_reached,
        uncapped_projection_census: ledger.projection_census.clone(),
        uncapped_vendor_final_census: ledger.final_projection_census.clone(),
        rows_by_label_and_projection: counts,
    }
}

#[derive(Clone, Copy, Serialize)]
struct EvidenceStatus {
    review_origin: &'static str,
    scope_of_proposals: &'static str,
    c11_before_s2: ReviewEvidenceAvailability,
    post_projection_native: ReviewEvidenceAvailability,
    c11_functional_nominal: ReviewEvidenceAvailability,
    product_and_automatic_family_proofs: ReviewEvidenceAvailability,
}

#[cfg(feature = "s2-portable")]
fn c11_diagnostic_availability(
    ledger_status: Option<(bool, bool)>,
    persisted: ReviewEvidenceAvailability,
) -> ReviewEvidenceAvailability {
    use ReviewEvidenceAvailability::*;
    match ledger_status {
        Some((false, false)) => Complete,
        Some(_) => RetainedSubset,
        None => persisted,
    }
}

fn evidence_status(operation: &ReviewOperation) -> EvidenceStatus {
    use ReviewEvidenceAvailability::*;
    use anonym_core::inference::nemo_evidence::{NemoEvidence, NemoEvidenceOmission};
    let report = operation.draft.report();
    let reopened = operation.historical_edits.is_some();
    let product = if reopened {
        operation
            .legacy_basis
            .as_ref()
            .map_or(Unavailable, |basis| basis.persisted_functional_availability())
    } else {
        Complete
    };
    let nominal = if reopened {
        operation
            .legacy_basis
            .as_ref()
            .map_or(Unavailable, |basis| basis.persisted_functional_nominal_availability())
    } else if report.c11_functional_nominal().is_available() {
        Complete
    } else {
        Unavailable
    };
    let c11 = operation
        .legacy_basis
        .as_ref()
        .map_or(Unavailable, |basis| basis.persisted_c11_diagnostic_availability());
    #[cfg(feature = "s2-portable")]
    let c11 = c11_diagnostic_availability(
        operation
            .draft
            .c11_review_evidence()
            .map(|ledger| (ledger.row_limit_reached, ledger.reconstruction_events().1)),
        c11,
    );
    let native = match report.nemo_native_evidence() {
        NemoEvidence::Unavailable => Unavailable,
        NemoEvidence::Complete { .. } => Complete,
        NemoEvidence::Omitted { reason } => match reason {
            NemoEvidenceOmission::RowLimit => OmittedRowLimit,
            NemoEvidenceOmission::SnapshotLimit => OmittedSnapshotLimit,
            NemoEvidenceOmission::InvalidTrace => InvalidTrace,
        },
    };
    EvidenceStatus {
        review_origin: if reopened { "reopened" } else { "initial" },
        scope_of_proposals: match (reopened, product) {
            (false, _) => "initial_plan",
            (true, Complete) => "recomputed_with_current_dictionary_and_restored_product_rows",
            (true, _) => "recomputed_with_current_dictionary_and_incomplete_product_evidence",
        },
        c11_before_s2: c11,
        post_projection_native: native,
        c11_functional_nominal: nominal,
        product_and_automatic_family_proofs: product,
    }
}

/// Counts only. In particular, lexical keys, text and spans never enter the
/// shareable diagnostic, and automatic rows are plans, not verified exports.
#[derive(Serialize)]
struct HybridLexicalCounts {
    planned_automatic_occurrences: usize,
    propagated_automatic_occurrences: usize,
    pending_groups: usize,
    pending_occurrences: usize,
}

#[derive(Serialize)]
struct Summary<'a> {
    schema: u8,
    scope: &'static str,
    aggregation_revision: u8,
    engine_package_version: &'static str,
    identity_engine_revision: &'static str,
    nominal_workload: anonym_core::txt::NominalSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    hybrid_lexical: Option<HybridLexicalCounts>,
    initial_no_group_reasons: Option<BTreeMap<&'static str, usize>>,
    review_counts: aggregate::ReviewCounts<'a>,
    preview_guard_additions_count: Option<usize>,
    product_semantic_meanings: Option<BTreeMap<anonym_core::txt::NemoObservationMeaning, usize>>,
    evidence_status: EvidenceStatus,
    #[cfg(feature = "s2-portable")]
    #[serde(skip_serializing_if = "Option::is_none")]
    c11_before_s2: Option<C11Summary>,
    final_product_observations_by_label_and_disposition:
        Option<BTreeMap<&'a str, BTreeMap<&'static str, usize>>>,
    rust_initial_review_rows: usize,
    rust_initial_automatic_rows: usize,
    rust_group_proposals: usize,
    rust_members_in_proposals_distinct: usize,
    rust_proposals_requiring_explicit_selection: usize,
}

fn summary<'a>(
    report: &DetectionReport,
    queries: &'a [String],
    groups: &[super::GroupedReview],
    plan: &anonym_core::txt::ReviewPlan,
    source: &str,
    preview_guard_additions_count: Option<usize>,
    evidence_status: EvidenceStatus,
    hybrid_lexical: Option<HybridLexicalCounts>,
) -> Summary<'a> {
    let mut counts = BTreeMap::<_, BTreeMap<_, usize>>::new();
    let mut meanings = BTreeMap::new();
    for row in report.nemo_product_observations() {
        if let Some(meaning) = row.semantic_meaning(source) {
            *meanings.entry(meaning).or_default() += 1;
        }
        *counts
            .entry(label_key(&row.raw.label, queries))
            .or_default()
            .entry(disposition_key(row.disposition))
            .or_default() += 1;
    }
    let members: BTreeSet<_> = groups
        .iter()
        .flat_map(|group| group.members.iter().map(|member| member.span))
        .collect();
    Summary {
        schema: 2,
        evidence_status,
        scope: "rust_initial_review_before_user_edits",
        aggregation_revision: 5,
        engine_package_version: env!("CARGO_PKG_VERSION"),
        identity_engine_revision: "c11_documentary_v4_experimental",
        nominal_workload: report.nominal_summary(source),
        initial_no_group_reasons: if hybrid_lexical.is_some() {
            None
        } else {
            anonym_core::txt::nemo_exact_group_research::exact_group_entry_census(
                source, report, plan, &members,
            )
            .ok()
        },
        hybrid_lexical,
        review_counts: aggregate::counts(report, plan, queries, groups),
        preview_guard_additions_count,
        product_semantic_meanings: (evidence_status.product_and_automatic_family_proofs
            == ReviewEvidenceAvailability::Complete)
            .then_some(meanings),
        #[cfg(feature = "s2-portable")]
        c11_before_s2: None,
        final_product_observations_by_label_and_disposition: (evidence_status
            .product_and_automatic_family_proofs
            == ReviewEvidenceAvailability::Complete)
            .then_some(counts),
        rust_initial_review_rows: report.identifier_reviews().len(),
        rust_initial_automatic_rows: report.entities.len(),
        rust_group_proposals: groups.len(),
        rust_members_in_proposals_distinct: members.len(),
        rust_proposals_requiring_explicit_selection: groups
            .iter()
            .filter(|g| g.explicit_selection)
            .count(),
    }
}

impl Workspace {
    pub(in crate::experimental) fn review_diagnostic(
        &self,
        selection: &Selection,
        token: &str,
        advanced: bool,
    ) -> Result<Vec<u8>, Error> {
        let operation = self.operation(selection, token)?;
        if self.store()?.case(&selection.case_id)?.active_revision != operation.revision_id {
            return Err(Error::StaleRevision);
        }
        let report = operation.draft.report();
        if report.nemo_profile() != Some(NemoProfile::ExperimentalS2)
            || report.nemo_llm_enabled() != Some(false)
        {
            return Err(Error::OperationUnavailable);
        }
        // The sealed hybrid draft contains all source observations. The standard
        // review plan instead indexes its filtered projection. A legacy group
        // builder must never pair one with the other.
        let (report, groups) = match &operation.hybrid_display_report {
            Some(projected) => (projected, Vec::new()),
            None => (report, grouped_review(&operation.draft, &operation.plan)?),
        };
        #[cfg(feature = "lexical-temporal-hybrid")]
        let hybrid_lexical = if operation.draft.is_hybrid() {
            let (plan, _) = operation.draft.hybrid_lexical_plan()?;
            Some(HybridLexicalCounts {
                planned_automatic_occurrences: plan.occurrences.len(),
                propagated_automatic_occurrences: plan
                    .occurrences
                    .iter()
                    .filter(|row| row.propagated)
                    .count(),
                pending_groups: plan.review_scopes.len(),
                pending_occurrences: plan.residual.len(),
            })
        } else {
            None
        };
        #[cfg(not(feature = "lexical-temporal-hybrid"))]
        let hybrid_lexical = None;
        let queries =
            serde_json::from_str::<Vec<String>>(QUERY_LABELS).map_err(|_| Error::Integrity)?;
        if advanced {
            return serde_json::to_vec_pretty(&detail::detail(
                operation,
                report,
                &queries,
                &groups,
                hybrid_lexical.as_ref(),
            ))
            .map_err(|_| Error::Integrity);
        }
        let result = summary(
            report,
            &queries,
            &groups,
            &operation.plan,
            operation.draft.text(),
            operation
                .approved
                .as_ref()
                .map(|draft| draft.report().guard_additions().1),
            evidence_status(operation),
            hybrid_lexical,
        );
        #[cfg(feature = "s2-portable")]
        let result = Summary {
            c11_before_s2: operation.draft.c11_review_evidence().map(c11_counts),
            ..result
        };
        let mut value = serde_json::to_value(&result).map_err(|_| Error::Integrity)?;
        if let Some(refused) = &operation.last_refused_preparation {
            value
                .as_object_mut()
                .ok_or(Error::Integrity)?
                .insert(
                    "lastRefusedPreparation".to_owned(),
                    serde_json::to_value(refused).map_err(|_| Error::Integrity)?,
                );
        }
        #[cfg(feature = "s2-portable")]
        let c11_timings = operation
            .draft
            .c11_review_evidence()
            .and_then(|ledger| ledger.timings)
            .map(serde_json::to_value)
            .transpose()
            .map_err(|_| Error::Integrity)?;
        #[cfg(not(feature = "s2-portable"))]
        let c11_timings = None;
        if let Some(timings) = timings_view(c11_timings, operation.names_plan_ms) {
            value
                .as_object_mut()
                .ok_or(Error::Integrity)?
                .insert("timings".to_owned(), timings);
        }
        serde_json::to_vec_pretty(&value).map_err(|_| Error::Integrity)
    }
}

/// Stage durations and the thread count: numbers only.
fn timings_view(
    c11: Option<serde_json::Value>,
    names_plan_ms: Option<u64>,
) -> Option<serde_json::Value> {
    let mut view = match c11 {
        Some(serde_json::Value::Object(fields)) => fields,
        _ => serde_json::Map::new(),
    };
    if let Some(milliseconds) = names_plan_ms {
        view.insert("namesPlanMs".to_owned(), milliseconds.into());
    }
    (!view.is_empty()).then(|| serde_json::Value::Object(view))
}

pub(in crate::experimental) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err(Error::ExportFormatMismatch);
    }
    anonym_service::files::validate_local(path, true)?;
    let parent = path.parent().ok_or(Error::InvalidSelection)?;
    let directory = parent.canonicalize().map_err(|_| Error::ExportFailed)?;
    anonym_service::files::validate_local(&directory, false)?;
    let destination = directory.join(path.file_name().ok_or(Error::InvalidSelection)?);
    let mut temporary =
        tempfile::NamedTempFile::new_in(&directory).map_err(|_| Error::ExportFailed)?;
    temporary
        .write_all(bytes)
        .map_err(|_| Error::ExportFailed)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| Error::ExportFailed)?;
    temporary.persist_noclobber(destination).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::DestinationOccupied
        } else {
            Error::ExportFailed
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "s2-portable")]
    #[test]
    fn bounded_c11_trace_is_a_retained_subset_not_complete_or_missing() {
        use ReviewEvidenceAvailability::*;
        for limits in [(true, false), (false, true), (true, true)] {
            assert_eq!(
                c11_diagnostic_availability(Some(limits), Unavailable),
                RetainedSubset
            );
        }
        assert_eq!(
            c11_diagnostic_availability(Some((false, false)), Unavailable),
            Complete
        );
        assert_eq!(
            c11_diagnostic_availability(None, OmittedOnReopen),
            OmittedOnReopen
        );
        assert_eq!(c11_diagnostic_availability(None, Unavailable), Unavailable);
    }

    #[test]
    fn only_fixed_labels_and_dispositions_enter_the_summary() {
        let queries: Vec<String> = serde_json::from_str(QUERY_LABELS).unwrap();
        assert_eq!(queries.len(), 54);
        assert_eq!(label_key("full_name", &queries), "full_name");
        assert_eq!(label_key("person_name", &queries), "person_name");
        assert_eq!(
            label_key("FICTIVE_PRIVATE_VALUE_OR_PATH", &queries),
            "other"
        );
        assert_eq!(
            disposition_key(NemoDisposition::CivilTitleReview),
            "civil_title_review"
        );
    }
}
