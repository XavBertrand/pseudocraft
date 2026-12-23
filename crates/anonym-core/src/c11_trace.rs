//! Bounded, surface-free C11 nominal hypotheses; not a protection decision.
use crate::inference::nominal_evidence::{NominalEvidence, NominalRole};
pub use crate::txt::experimental_s2::{C11ProjectionEvent, C11ProjectionReason};
use nemo_gliner2_qualification::infer::{Entity, EntityMap};
use serde::Serialize;
use std::collections::BTreeMap;

pub const C11_NOMINAL_ROW_LIMIT: usize = 8_192;
pub(crate) const C11_PROJECTION_EVENT_LIMIT: usize = 1_024;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NominalLabel {
    Person,
    FullName,
    FirstName,
    LastName,
    MiddleName,
}

impl NominalLabel {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "person" => Self::Person,
            "full_name" => Self::FullName,
            "first_name" => Self::FirstName,
            "last_name" => Self::LastName,
            "middle_name" => Self::MiddleName,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::FullName => "full_name",
            Self::FirstName => "first_name",
            Self::LastName => "last_name",
            Self::MiddleName => "middle_name",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct NominalWindow {
    /// Zero-based ordinal within this one analysis, never an identity.
    pub ordinal: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NominalProjection {
    SameLabelAndSpan,
    PersonNameAtSameSpan,
    NoExactNominalProjection,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct C11NominalHypothesis {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub label: NominalLabel,
    pub score: f32,
    pub first_window: NominalWindow,
    pub best_window: NominalWindow,
    pub observations: usize,
    pub projection: NominalProjection,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NominalWindowCardinality {
    pub emitted_nominal_rows_before_cross_window_coalescing: usize,
    pub invalid_nominal_rows: usize,
    /// Unavailable if invalid rows prevent reconciliation. Counts repeated
    /// spans with the same label, not evidence votes or semantic duplicates.
    pub repeated_exact_role_range_across_windows: Option<usize>,
}

/// Geometry-based census across named pipeline stages, not semantic truth or
/// a count of observations admitted by the resolver. The candidate input is
/// the decoded, same-role coalesced C11 map. It does not contain model logits,
/// invalid/query-abstained pairs or candidates below the native extraction
/// policy. The destination is either S2 projection output (pre-vendor) or
/// validated native final entities (post-vendor, pre-product adapter).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct NominalProjectionCensus {
    pub unique_native_hypotheses: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_window_cardinality: Option<NominalWindowCardinality>,
    pub native_distinct_ranges: usize,
    pub native_hypotheses_by_role: BTreeMap<NominalRole, usize>,
    /// Native person + full_name on one exact range. This is a label-geometry
    /// alias count, not independent votes and not an identity claim.
    pub native_exact_person_full_name_alias_pairs: usize,
    /// Descriptive flag only; other projection/review clauses can retain these
    /// rows. Not an exclusive outcome or a count of candidates rejected.
    pub native_below_strict_s2_score_gate: usize,
    pub destination_nominal_rows: usize,
    pub destination_distinct_role_ranges: usize,
    pub destination_distinct_nominal_ranges: usize,
    /// These six fields partition unique_native_hypotheses exactly.
    pub exact_native_role: usize,
    pub same_range_person_alias: usize,
    pub same_range_alternative_role: usize,
    /// Historical wire key: means *geometrically contained under person_name*,
    /// not proof of correct absorption or even that the parent is a full name.
    pub absorbed_component_in_full_range: usize,
    pub other_nominal_boundary_overlap: usize,
    pub no_nominal_projection_overlap: usize,
}

impl NominalProjectionCensus {
    pub(crate) fn from_projection(native: &NominalEvidence, projected: &EntityMap) -> Self {
        Self::from_destination(
            native,
            projected.values().map(|row| (row.utf8, row.label.as_str())),
        )
    }

    /// The caller validates final scalar-to-byte geometry on the exact source
    /// and supplies the strict vendor final rows, never a post-adapter report.
    #[cfg(any(feature = "nemo-runtime", test))]
    pub(crate) fn from_vendor_final<'a>(
        native: &NominalEvidence,
        final_rows: impl IntoIterator<Item = ([usize; 2], &'a str)>,
    ) -> Self {
        Self::from_destination(native, final_rows)
    }

    fn from_destination<'a>(
        native: &NominalEvidence,
        destination: impl IntoIterator<Item = ([usize; 2], &'a str)>,
    ) -> Self {
        let mut potential: Vec<_> = destination
            .into_iter()
            .filter(|(_, label)| *label == "person_name" || NominalRole::parse(label).is_some())
            .collect();
        let destination_nominal_rows = potential.len();
        potential.sort_unstable();
        potential.dedup();
        let ends: Vec<_> = potential
            .iter()
            .scan(0, |max, (span, _)| {
                *max = (*max).max(span[1]);
                Some(*max)
            })
            .collect();

        let mut census = Self {
            unique_native_hypotheses: native.observations().len(),
            destination_nominal_rows,
            destination_distinct_role_ranges: potential.len(),
            destination_distinct_nominal_ranges: potential
                .iter()
                .enumerate()
                .filter(|(index, (span, _))| *index == 0 || potential[index - 1].0 != *span)
                .count(),
            ..Self::default()
        };
        let mut prior = None;
        let mut native_person_at_span = false;
        for hypothesis in native.observations() {
            let exact = [hypothesis.start, hypothesis.end];
            if prior != Some(exact) {
                prior = Some(exact);
                native_person_at_span = false;
                census.native_distinct_ranges += 1;
            }
            if hypothesis.role == NominalRole::Person {
                native_person_at_span = true;
            } else if hypothesis.role == NominalRole::FullName && native_person_at_span {
                census.native_exact_person_full_name_alias_pairs += 1;
            }
            *census
                .native_hypotheses_by_role
                .entry(hypothesis.role)
                .or_default() += 1;
            if hypothesis.score
                < crate::txt::experimental_s2::admission_threshold(hypothesis.role.native_label())
            {
                census.native_below_strict_s2_score_gate += 1;
            }

            let from = ends.partition_point(|end| *end <= hypothesis.start);
            let to = potential.partition_point(|(span, _)| span[0] < hypothesis.end);
            let mut overlap = false;
            let mut absorbed_component = false;
            let mut same_range_alternative = false;
            let mut same_role = false;
            let mut person_alias = false;
            for &(span, label) in &potential[from..to] {
                if span[1] <= hypothesis.start {
                    continue;
                }
                overlap = true;
                if span == exact {
                    if NominalRole::parse(label) == Some(hypothesis.role) {
                        same_role = true;
                    } else if matches!(label, "person" | "full_name" | "person_name")
                        && matches!(hypothesis.role, NominalRole::Person | NominalRole::FullName)
                    {
                        person_alias = true;
                    } else {
                        same_range_alternative = true;
                    }
                } else if label == "person_name"
                    && span[0] <= hypothesis.start
                    && hypothesis.end <= span[1]
                    && matches!(
                        hypothesis.role,
                        NominalRole::FirstName | NominalRole::LastName | NominalRole::MiddleName
                    )
                {
                    absorbed_component = true;
                }
            }
            if same_role {
                census.exact_native_role += 1;
            } else if person_alias {
                census.same_range_person_alias += 1;
            } else if same_range_alternative {
                census.same_range_alternative_role += 1;
            } else if absorbed_component {
                census.absorbed_component_in_full_range += 1;
            } else if overlap {
                census.other_nominal_boundary_overlap += 1;
            } else {
                census.no_nominal_projection_overlap += 1;
            }
        }
        census
    }
}

/// Stage durations of one C11 analysis: numbers only, nothing from the document.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct C11Timings {
    pub model_load_ms: u64,
    pub window_check_ms: u64,
    pub inference_ms: u64,
    pub s2_ms: u64,
    pub threads: usize,
    pub windows: usize,
}

/// Opt-in local serialization only. Even offsets and scores may be sensitive.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct C11NominalLedger {
    /// Set by a live analysis; a replayed or collected ledger has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timings: Option<C11Timings>,
    pub schema: u8,
    pub window_count: usize,
    pub observations: usize,
    pub invalid_observations: usize,
    pub duplicate_observations_in_retained_rows: usize,
    pub row_limit_reached: bool,
    pub hypotheses: Vec<C11NominalHypothesis>,
    /// Optional because an older/standalone capped collector cannot recover it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection_census: Option<NominalProjectionCensus>,
    /// The same full decoded C11 denominator compared to the validated vendor
    /// final rows. Absent where final-row validation was not run, never zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_projection_census: Option<NominalProjectionCensus>,
    pub(crate) reconstruction_events: Vec<C11ProjectionEvent>,
    pub(crate) reconstruction_events_truncated: bool,
}

impl C11NominalLedger {
    /// Bounded geometry and proof codes only; not for shared diagnostics.
    pub fn reconstruction_events(&self) -> (&[C11ProjectionEvent], bool) {
        (
            &self.reconstruction_events,
            self.reconstruction_events_truncated,
        )
    }
}

#[derive(Clone, Copy)]
struct Slot {
    score: f32,
    first: NominalWindow,
    best: NominalWindow,
    observations: usize,
}

pub(crate) struct NominalCollector {
    rows: BTreeMap<([usize; 2], NominalLabel), Slot>,
    row_limit: usize,
    windows: usize,
    observations: usize,
    invalid: usize,
    truncated: bool,
    /// Stages measured while collecting, for the live analysis to report.
    pub(crate) timings: C11Timings,
}

impl NominalCollector {
    pub(crate) fn new(windows: usize) -> Self {
        Self {
            rows: BTreeMap::new(),
            row_limit: C11_NOMINAL_ROW_LIMIT,
            windows,
            observations: 0,
            invalid: 0,
            truncated: false,
            timings: C11Timings::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_row_limit(&mut self, limit: usize) {
        self.row_limit = limit;
    }

    pub(crate) fn observe(&mut self, source: &str, window: NominalWindow, item: &Entity) {
        let Some(label) = NominalLabel::parse(&item.label) else {
            return;
        };
        self.observations = self.observations.saturating_add(1);
        let [start, end] = item.utf8;
        if window.ordinal >= self.windows
            || window.start > start
            || end > window.end
            || start >= end
            || source.get(start..end).is_none()
            || source.get(window.start..window.end).is_none()
            || !(0.0..=1.0).contains(&item.score)
        {
            self.invalid = self.invalid.saturating_add(1);
            return;
        }
        let key = (item.utf8, label);
        // Canonicalize signed zero so equality, tie-breaking and wire bytes agree.
        let score = if item.score == 0.0 { 0.0 } else { item.score };
        if let Some(slot) = self.rows.get_mut(&key) {
            slot.observations = slot.observations.saturating_add(1);
            slot.first = slot.first.min(window);
            if score > slot.score || (score == slot.score && window < slot.best) {
                slot.score = score;
                slot.best = window;
            }
            return;
        }
        if self.rows.len() >= self.row_limit {
            // The threshold never increases: a discarded key cannot re-enter.
            self.truncated = true;
            if self
                .rows
                .last_key_value()
                .is_none_or(|(last, _)| key >= *last)
            {
                return;
            }
            self.rows.pop_last();
        }
        self.rows.insert(
            key,
            Slot {
                score,
                first: window,
                best: window,
                observations: 1,
            },
        );
    }

    pub(crate) fn finish(&self, projected: &EntityMap) -> C11NominalLedger {
        let mut duplicates = 0usize;
        let hypotheses = self
            .rows
            .iter()
            .enumerate()
            .map(|(id, (&(span, label), slot))| {
                duplicates = duplicates.saturating_add(slot.observations.saturating_sub(1));
                // project_native_evidence keys its output in absolute UTF-8 bytes.
                let projection = if projected.contains_key(&(span, label.as_str().into())) {
                    NominalProjection::SameLabelAndSpan
                } else if projected.contains_key(&(span, "person_name".into())) {
                    NominalProjection::PersonNameAtSameSpan
                } else {
                    NominalProjection::NoExactNominalProjection
                };
                C11NominalHypothesis {
                    id,
                    start: span[0],
                    end: span[1],
                    label,
                    score: slot.score,
                    first_window: slot.first,
                    best_window: slot.best,
                    observations: slot.observations,
                    projection,
                }
            })
            .collect();
        C11NominalLedger {
            timings: None,
            schema: 2,
            reconstruction_events: Vec::new(),
            reconstruction_events_truncated: false,
            window_count: self.windows,
            observations: self.observations,
            invalid_observations: self.invalid,
            duplicate_observations_in_retained_rows: duplicates,
            row_limit_reached: self.truncated,
            hypotheses,
            projection_census: None,
            final_projection_census: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ledger_carries_durations_only_when_a_live_analysis_sets_them() {
        let mut ledger = NominalCollector::new(3).finish(&EntityMap::new());
        assert!(!serde_json::to_string(&ledger).unwrap().contains("timings"));
        ledger.timings = Some(C11Timings {
            model_load_ms: 1,
            window_check_ms: 2,
            inference_ms: 3,
            s2_ms: 4,
            threads: 5,
            windows: 6,
        });
        assert_eq!(
            serde_json::to_value(&ledger).unwrap()["timings"],
            serde_json::json!({"modelLoadMs": 1, "windowCheckMs": 2, "inferenceMs": 3,
                "s2Ms": 4, "threads": 5, "windows": 6})
        );
    }

    #[test]
    fn uncapped_stage_censuses_partition_decoded_candidates_without_asserting_truth() {
        use crate::inference::{NemoEntity, nominal_evidence::NominalHypothesis};
        use NominalRole::*;
        let source = "Ada Ève Leroux parle à Éloi.";
        let range = |text: &str| {
            let start = source.find(text).unwrap();
            [start, start + text.len()]
        };
        let hypothesis = |text, role, score| {
            let [start, end] = range(text);
            NominalHypothesis {
                start,
                end,
                role,
                score,
            }
        };
        let native = NominalEvidence::from_source(
            source,
            [
                hypothesis("Ada Ève Leroux", Person, 0.95),
                hypothesis("Ada Ève Leroux", FullName, 0.81),
                hypothesis("Ada Ève Leroux", FullName, 0.66), // duplicate, no vote
                hypothesis("Ada", FirstName, 0.80),
                hypothesis("Ève", MiddleName, 0.24), // below strict S2 threshold
                hypothesis("Leroux", LastName, 0.77),
                hypothesis("Leroux parle", Person, 0.92), // crosses nominal boundary
                hypothesis("parle", LastName, 0.78),      // no nominal output overlap
                hypothesis("Éloi", LastName, 0.79),       // exact role
                hypothesis("Éloi", FirstName, 0.80),      // another role on the same bytes
            ],
        )
        .unwrap();
        let final_row = |text, label: &str| {
            let [start, end] = range(text);
            NemoEntity {
                start,
                end,
                label: label.into(),
                source: "fallback".into(),
                score: Some(0.9),
            }
        };
        let initial = [
            final_row("Ada Ève Leroux", "person_name"),
            final_row("Éloi", "last_name"),
            final_row("parle", "sensitive_data"),
        ];
        let s2_projection = initial
            .iter()
            .map(|row| {
                let utf8 = [row.start, row.end];
                (
                    (utf8, row.label.clone()),
                    Entity {
                        utf8,
                        label: row.label.clone(),
                        char: [
                            source[..row.start].chars().count(),
                            source[..row.end].chars().count(),
                        ],
                        score: 0.9,
                    },
                )
            })
            .collect();
        let pre = NominalProjectionCensus::from_projection(&native, &s2_projection);
        let post = NominalProjectionCensus::from_vendor_final(
            &native,
            initial[..1]
                .iter()
                .map(|row| ([row.start, row.end], row.label.as_str())),
        );
        let tally = |c: &NominalProjectionCensus| {
            [
                c.exact_native_role,
                c.same_range_person_alias,
                c.same_range_alternative_role,
                c.absorbed_component_in_full_range,
                c.other_nominal_boundary_overlap,
                c.no_nominal_projection_overlap,
            ]
        };
        assert_eq!(tally(&pre), [1, 2, 1, 3, 1, 1]);
        assert_eq!(tally(&post), [0, 2, 0, 3, 1, 3]);
        assert_eq!(pre.unique_native_hypotheses, 9);
        assert_eq!(pre.native_distinct_ranges, 7);
        assert_eq!(pre.native_hypotheses_by_role[&MiddleName], 1);
        assert_eq!(pre.native_exact_person_full_name_alias_pairs, 1);
        assert_eq!(pre.native_below_strict_s2_score_gate, 1);
        assert_eq!(pre.destination_nominal_rows, 2);
        assert_eq!(post.destination_nominal_rows, 1);
        assert_eq!(
            post.native_hypotheses_by_role,
            pre.native_hypotheses_by_role
        );
        assert_eq!(post.unique_native_hypotheses, pre.unique_native_hypotheses);
        assert_eq!(
            tally(&pre).iter().sum::<usize>(),
            pre.unique_native_hypotheses
        );
        assert_eq!(
            tally(&post).iter().sum::<usize>(),
            pre.unique_native_hypotheses
        );
        assert!(!serde_json::to_string(&post).unwrap().contains("Leroux"));
    }

    #[test]
    fn bounded_ledger_keeps_earliest_keys_and_exact_retained_counts_in_either_order() {
        let source = "Éloane Terval";
        let span = |label: &str, start, end, score| Entity {
            label: label.to_owned(),
            utf8: [start, end],
            char: [0, 0],
            score,
        };
        let window = |ordinal| NominalWindow {
            ordinal,
            start: 0,
            end: source.len(),
        };
        let items = [
            (window(1), span("last_name", 8, 14, 0.93)),
            (window(1), span("first_name", 0, 7, 0.61)),
            (window(0), span("full_name", 0, 14, 0.77)),
            (window(0), span("first_name", 0, 7, 0.84)),
            (window(0), span("middle_name", 1, 7, 0.51)), // Inside É's UTF-8 bytes.
        ];
        let collect = |reverse| {
            let mut rows = NominalCollector::new(2);
            rows.row_limit = 2;
            for i in 0..items.len() {
                let (window, item) = &items[if reverse { items.len() - 1 - i } else { i }];
                rows.observe(source, *window, item);
            }
            rows.finish(&EntityMap::new())
        };
        let a = collect(false);
        assert_eq!(a, collect(true));
        assert!(a.row_limit_reached);
        assert_eq!(a.invalid_observations, 1);
        assert_eq!(a.duplicate_observations_in_retained_rows, 1);
        assert_eq!(a.hypotheses[0].score, 0.84);
        assert_eq!(a.hypotheses[0].best_window.ordinal, 0);
        let json = serde_json::to_string(&a).unwrap();
        assert!(!json.contains("Éloane") && !json.contains("Terval"));
    }
}
