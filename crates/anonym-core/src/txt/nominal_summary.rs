//! Geometry-free nominal workload counts. Source spellings are temporary
//! grouping keys and never occur in the serializable result.
use super::{
    ByteSpan, Category, DetectionReport,
    detection::Form,
    nemo_identity::{DocumentNominalEvidence, FamilyOwners},
    nominal_context, surface,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub struct NominalSummary {
    pub pending_person_rows: usize,
    pub distinct_pending_person_spelling_count: usize,
    pub spelling_frequency_histogram: BTreeMap<usize, usize>,
    pub projected_labels_per_spelling_histogram: Option<BTreeMap<usize, usize>>,
    pub single_word_person_name_rows: Option<usize>,
    pub pending_person_rows_with_title: usize,
    pub established_full_name_anchors: usize,
    pub established_full_name_owners: usize,
    /// Cumulative evidence indicators, not attributed causes of every decision.
    pub pending_role_indicators: Option<RoleIndicators>,
}

#[derive(Default, Serialize)]
pub struct RoleIndicators {
    strong_nominal_component_conflict: usize,
    possible_nominal_component_conflict_without_two_established_roles: usize,
    explicit_family_role_conflict: usize,
    indeterminate_explicit_family_role: usize,
}

impl DetectionReport {
    pub fn nominal_summary(&self, source: &str) -> NominalSummary {
        let mut pending = BTreeMap::<ByteSpan, bool>::new();
        let mut surface_by_span = BTreeMap::new();
        let mut frequencies = BTreeMap::<String, usize>::new();
        let mut titled = 0;
        for row in self
            .identifier_reviews()
            .iter()
            .filter(|row| row.category == Category::Person)
        {
            let Ok(text) = row.span.slice(source) else {
                continue;
            };
            let included =
                nominal_context::title_prefix(text).filter(|title| title.name_start < text.len());
            let title = included.is_some()
                || nominal_context::title_before(source, row.span.start).is_some();
            let text = included.map_or(text, |t| &text[t.name_start..]);
            let spelling = surface::canonical(text)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if spelling.is_empty() || pending.insert(row.span, !spelling.contains(' ')).is_some() {
                continue;
            }
            titled += usize::from(title);
            *frequencies.entry(spelling.clone()).or_default() += 1;
            surface_by_span.insert(row.span, spelling);
        }
        let count_spelling = frequencies.len();
        let mut histogram = BTreeMap::new();
        for count in frequencies.values() {
            *histogram.entry(*count).or_default() += 1;
        }
        let mut projected = BTreeMap::<&str, BTreeSet<&str>>::new();
        let mut single_word = BTreeSet::new();
        let product = self.nemo_product_observations();
        for row in product {
            let label = row.raw.label.as_str();
            if !matches!(
                label,
                "person_name" | "first_name" | "last_name" | "middle_name"
            ) {
                continue;
            }
            let start = if matches!(row.disposition, super::NemoDisposition::CivilTitleReview) {
                source
                    .get(row.raw.start..row.raw.end)
                    .and_then(nominal_context::title_prefix)
                    .map_or(row.raw.start, |title| row.raw.start + title.name_start)
            } else {
                row.raw.start
            };
            let span = ByteSpan {
                start,
                end: row.raw.end,
            };
            if let Some(spelling) = surface_by_span.get(&span) {
                projected.entry(spelling).or_default().insert(label);
                if label == "person_name" && pending[&span] {
                    single_word.insert(span);
                }
            }
        }
        let mut label_histogram = BTreeMap::new();
        for labels in projected.values() {
            *label_histogram.entry(labels.len()).or_default() += 1;
        }
        let mut anchors = BTreeSet::new();
        let mut owners = BTreeSet::new();
        for row in &self.entities {
            if row.category == Category::Person
                && let Some(id) = row.identity.as_ref().filter(|id| id.form == Form::Full)
            {
                anchors.insert(row.span);
                owners.insert(&id.canonical);
            }
        }
        let pending_role_indicators = (!product.is_empty()).then(|| {
            let documentary = DocumentNominalEvidence::from_report(source, self);
            let typed_surnames = product
                .iter()
                .filter(|row| row.raw.label == "last_name")
                .map(|row| ByteSpan {
                    start: row.raw.start,
                    end: row.raw.end,
                })
                .collect();
            let family = FamilyOwners::build(source, self, &BTreeMap::new(), &typed_surnames);
            let mut found = RoleIndicators::default();
            for (&span, spelling) in &surface_by_span {
                let strong = documentary.has_strong_conflict(spelling);
                found.strong_nominal_component_conflict += usize::from(strong);
                found.possible_nominal_component_conflict_without_two_established_roles +=
                    usize::from(!strong && documentary.has_possible_role_conflict(spelling));
                let local = nominal_context::title_before(source, span.start);
                let included = span
                    .slice(source)
                    .ok()
                    .and_then(nominal_context::title_prefix);
                if let Some((gender, title_start)) = local
                    .map(|title| (title.gender, title.span[0]))
                    .or_else(|| included.map(|title| (title.gender, span.start + title.span[0])))
                {
                    let evidence = family.assess(source, spelling, gender, title_start).0;
                    found.explicit_family_role_conflict +=
                        usize::from(evidence.family_role_conflict);
                    found.indeterminate_explicit_family_role +=
                        usize::from(evidence.family_role_indeterminate);
                }
            }
            found
        });
        NominalSummary {
            pending_person_rows: pending.len(),
            distinct_pending_person_spelling_count: count_spelling,
            spelling_frequency_histogram: histogram,
            projected_labels_per_spelling_histogram: (!product.is_empty())
                .then_some(label_histogram),
            single_word_person_name_rows: (!product.is_empty()).then_some(single_word.len()),
            pending_person_rows_with_title: titled,
            established_full_name_anchors: anchors.len(),
            established_full_name_owners: owners.len(),
            pending_role_indicators,
        }
    }
}
