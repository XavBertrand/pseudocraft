//! An explicitly requested, allowlisted pre-export review snapshot.
//! Do not serialize Review, DetectionReport, a span, or any native evidence object.
use super::{Error, Selection, Workspace, grouped_review};
use anonym_core::{
    inference::NemoProfile,
    txt::{DetectionReport, NemoDisposition},
};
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

#[derive(Serialize)]
struct Summary<'a> {
    schema: u8,
    scope: &'static str,
    final_product_observations_by_label_and_disposition:
        BTreeMap<&'a str, BTreeMap<&'static str, usize>>,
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
) -> Summary<'a> {
    let mut counts = BTreeMap::<_, BTreeMap<_, usize>>::new();
    for row in report.nemo_product_observations() {
        *counts
            .entry(label_key(&row.raw.label, queries))
            .or_default()
            .entry(disposition_key(row.disposition))
            .or_default() += 1;
    }
    let members: BTreeSet<_> = groups
        .iter()
        .flat_map(|group| {
            group
                .members
                .iter()
                .map(|member| (member.span.start, member.span.end))
        })
        .collect();
    Summary {
        schema: 1,
        scope: "rust_initial_review_before_user_edits",
        final_product_observations_by_label_and_disposition: counts,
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
        let groups = grouped_review(&operation.draft, &operation.plan)?;
        let queries =
            serde_json::from_str::<Vec<String>>(QUERY_LABELS).map_err(|_| Error::Integrity)?;
        serde_json::to_vec_pretty(&summary(report, &queries, &groups)).map_err(|_| Error::Integrity)
    }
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
