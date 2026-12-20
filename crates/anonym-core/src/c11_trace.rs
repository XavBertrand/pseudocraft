//! Bounded, surface-free C11 nominal hypotheses; not a protection decision.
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

/// Opt-in local serialization only. Even offsets and scores may be sensitive.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct C11NominalLedger {
    pub schema: u8,
    pub window_count: usize,
    pub observations: usize,
    pub invalid_observations: usize,
    pub duplicate_observations_in_retained_rows: usize,
    pub row_limit_reached: bool,
    pub hypotheses: Vec<C11NominalHypothesis>,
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
        }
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
            schema: 2,
            reconstruction_events: Vec::new(),
            reconstruction_events_truncated: false,
            window_count: self.windows,
            observations: self.observations,
            invalid_observations: self.invalid,
            duplicate_observations_in_retained_rows: duplicates,
            row_limit_reached: self.truncated,
            hypotheses,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
