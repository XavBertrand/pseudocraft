use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize)]
pub struct Gold {
    pub id: String,
    pub text_sha256: String,
    pub complete_sensitivity: bool,
    pub spans: Vec<GoldSpan>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GoldSpan {
    pub start: usize,
    pub end: usize,
    pub category: String,
    pub status: String,
    pub critical: bool,
    pub surface: String,
    pub identity: Option<String>,
    #[serde(default)]
    pub possible_identities: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct IdentityOracle {
    annotated_mentions: usize,
    ambiguous_mentions: usize,
    same_identity_pairs: usize,
    distinct_identity_pairs: usize,
}

/// Inventory of evaluable gold pairs, by legal category. No predictions,
/// links, candidate identities, or identity keys are emitted.
pub fn identity_oracle(gold: &Gold, category: &str) -> IdentityOracle {
    let mut groups = BTreeMap::new();
    let mut counts = IdentityOracle::default();
    for span in gold
        .spans
        .iter()
        .filter(|s| s.status == "sensitive" && s.category == category)
    {
        if !span.possible_identities.is_empty() {
            counts.ambiguous_mentions += 1;
        } else if let Some(identity) = span.identity.as_deref() {
            *groups.entry(identity).or_insert(0usize) += 1;
            counts.annotated_mentions += 1;
        }
    }
    let pairs = |n: usize| n * n.saturating_sub(1) / 2;
    counts.same_identity_pairs = groups.into_values().map(pairs).sum();
    counts.distinct_identity_pairs = pairs(counts.annotated_mentions) - counts.same_identity_pairs;
    counts
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Row<'a> {
    pub start: usize,
    pub end: usize,
    pub category: &'a str,
}

#[derive(Default, Debug, Serialize)]
pub struct Quality {
    pub predictions: usize,
    pub reference: usize,
    pub exact_matches: usize,
    pub exact_geometry_matches: usize,
    pub precision: Option<f64>,
    pub recall: Option<f64>,
    pub f1: Option<f64>,
    pub fully_covered: usize,
    pub partially_covered: usize,
    pub not_covered: usize,
    pub critical_reference: usize,
    pub critical_fully_covered: usize,
    pub explicit_invariants_touched: usize,
    pub false_positive_by_category: BTreeMap<String, usize>,
    pub false_negative_by_category: BTreeMap<String, usize>,
}

/// Count each actual queue row once. Sensitive overlap takes precedence
/// over any overlapping preservation invariant.
pub fn review_class(gold: &Gold, start: usize, end: usize, categories: &[String]) -> &'static str {
    if let [category] = categories
        && gold.spans.iter().any(|g| {
            g.start == start && g.end == end && g.category == *category && g.status == "sensitive"
        })
    {
        return "exact_sensitive";
    }
    let overlap = |g: &GoldSpan| start < g.end && g.start < end;
    if gold
        .spans
        .iter()
        .any(|g| g.status == "sensitive" && overlap(g))
    {
        "inexact_sensitive_overlap"
    } else if gold
        .spans
        .iter()
        .any(|g| g.status == "preserve" && overlap(g))
    {
        "invariant_overlap"
    } else {
        "standalone_false_positive"
    }
}

pub fn evaluate<'a>(gold: &'a Gold, rows: impl IntoIterator<Item = Row<'a>>) -> Quality {
    let rows = rows.into_iter().collect::<BTreeSet<_>>();
    let sensitive = gold
        .spans
        .iter()
        .filter(|s| s.status == "sensitive")
        .map(|s| Row {
            start: s.start,
            end: s.end,
            category: &s.category,
        })
        .collect::<BTreeSet<_>>();
    let exact = rows.intersection(&sensitive).count();
    let geo = |rows: &BTreeSet<Row<'_>>| {
        rows.iter()
            .map(|r| (r.start, r.end))
            .collect::<BTreeSet<_>>()
    };
    let mut quality = Quality {
        predictions: rows.len(),
        reference: sensitive.len(),
        exact_matches: exact,
        exact_geometry_matches: geo(&rows).intersection(&geo(&sensitive)).count(),
        precision: ratio(exact, rows.len()),
        recall: ratio(exact, sensitive.len()),
        f1: ratio(exact * 2, rows.len() + sensitive.len()),
        ..Quality::default()
    };
    for row in rows.difference(&sensitive) {
        *quality
            .false_positive_by_category
            .entry(row.category.into())
            .or_default() += 1;
    }
    for row in sensitive.difference(&rows) {
        *quality
            .false_negative_by_category
            .entry(row.category.into())
            .or_default() += 1;
    }
    // Count coverage by union of byte spans, independently of exact category.
    let geometry = geo(&rows);
    for s in &gold.spans {
        if s.status != "sensitive" {
            if geometry.iter().any(|&(a, b)| a < s.end && s.start < b) {
                quality.explicit_invariants_touched += 1;
            }
            continue;
        }
        let mut end = s.start;
        let mut overlap = false;
        for &(a, b) in geometry.range(..(s.end, 0)) {
            if b <= s.start {
                continue;
            }
            overlap = true;
            if a <= end {
                end = end.max(b);
            }
            if end >= s.end {
                break;
            }
        }
        if s.critical {
            quality.critical_reference += 1;
        }
        if end >= s.end {
            quality.fully_covered += 1;
            quality.critical_fully_covered += usize::from(s.critical);
        } else if overlap {
            quality.partially_covered += 1;
        } else {
            quality.not_covered += 1;
        }
    }
    quality
}

#[derive(Debug, Default, Serialize)]
pub struct ResidualErrors {
    exact_category: usize,
    bounds_same_category: usize,
    bounds_and_category: usize,
    no_overlap_but_detected_upstream: usize,
    no_overlap_in_recorded_inputs: usize,
}

/// Disjoint FN buckets, matched only after the engine has emitted its rows.
pub fn residual_errors(gold: &Gold, rows: &[Row<'_>], upstream: &[Row<'_>]) -> ResidualErrors {
    let mut result = ResidualErrors::default();
    for target in gold.spans.iter().filter(|s| s.status == "sensitive") {
        let overlaps = |row: &Row<'_>| row.start < target.end && target.start < row.end;
        let same_bounds = |row: &Row<'_>| row.start == target.start && row.end == target.end;
        let same_category = |row: &Row<'_>| row.category == target.category;
        if rows.iter().any(|r| same_bounds(r) && same_category(r)) {
            continue;
        }
        if rows.iter().any(same_bounds) {
            result.exact_category += 1;
        } else if rows.iter().any(|r| same_category(r) && overlaps(r)) {
            result.bounds_same_category += 1;
        } else if rows.iter().any(overlaps) {
            result.bounds_and_category += 1;
        } else if upstream.iter().any(overlaps) {
            result.no_overlap_but_detected_upstream += 1;
        } else {
            result.no_overlap_in_recorded_inputs += 1;
        }
    }
    result
}

#[derive(Debug, Serialize)]
pub struct CriticalDelta {
    start: usize,
    end: usize,
    category: String,
    lost_byte_ranges: Vec<(usize, usize)>,
}

/// Compare the actual covered bytes per critical mention. A newly covered
/// occurrence, or one still partly covered, cannot offset a lost byte.
pub fn critical_losses(gold: &Gold, before: &[Row<'_>], after: &[Row<'_>]) -> Vec<CriticalDelta> {
    fn clipped(rows: &[Row<'_>], start: usize, end: usize) -> Vec<(usize, usize)> {
        let mut spans: Vec<_> = rows
            .iter()
            .map(|r| (r.start.max(start), r.end.min(end)))
            .filter(|&(a, b)| a < b)
            .collect();
        spans.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in spans {
            if let Some(last) = merged.last_mut().filter(|last| start <= last.1) {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        merged
    }

    let mut result = Vec::new();
    for span in gold
        .spans
        .iter()
        .filter(|s| s.critical && s.status == "sensitive")
    {
        let previous = clipped(before, span.start, span.end);
        let current = clipped(after, span.start, span.end);
        let mut lost = Vec::new();
        for (mut start, end) in previous {
            for &(a, b) in &current {
                if b <= start || a >= end {
                    continue;
                }
                if a > start {
                    lost.push((start, a));
                }
                start = start.max(b);
                if start >= end {
                    break;
                }
            }
            if start < end {
                lost.push((start, end));
            }
        }
        if !lost.is_empty() {
            result.push(CriticalDelta {
                start: span.start,
                end: span.end,
                category: span.category.clone(),
                lost_byte_ranges: lost,
            });
        }
    }
    result
}

pub fn ratio(num: usize, denom: usize) -> Option<f64> {
    (denom != 0).then(|| num as f64 / denom as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_inventory_never_turns_ambiguity_or_another_category_into_a_pair() {
        let span =
            |status: &str, category: &str, identity: Option<&str>, ambiguous: bool| GoldSpan {
                start: 0,
                end: 1,
                category: category.into(),
                status: status.into(),
                critical: false,
                surface: "F".into(),
                identity: identity.map(str::to_owned),
                possible_identities: if ambiguous {
                    vec!["a".into(), "b".into()]
                } else {
                    vec![]
                },
            };
        let gold = Gold {
            id: "fixture".into(),
            text_sha256: String::new(),
            complete_sensitivity: true,
            spans: vec![
                span("sensitive", "person", Some("a"), false),
                span("sensitive", "person", Some("a"), false),
                span("sensitive", "person", Some("b"), false),
                span("sensitive", "person", None, true),
                span("sensitive", "organization", Some("b"), false),
                span("preserve", "person", Some("b"), false),
            ],
        };
        assert_eq!(
            identity_oracle(&gold, "person"),
            IdentityOracle {
                annotated_mentions: 3,
                ambiguous_mentions: 1,
                same_identity_pairs: 1,
                distinct_identity_pairs: 2,
            }
        );
    }

    #[test]
    fn retained_partial_coverage_cannot_hide_new_critical_loss() {
        let row = |start, end| Row {
            start,
            end,
            category: "person",
        };
        let gold = Gold {
            id: "synthetic".into(),
            text_sha256: String::new(),
            complete_sensitivity: true,
            spans: vec![GoldSpan {
                start: 5,
                end: 15,
                category: "person".into(),
                status: "sensitive".into(),
                critical: true,
                surface: String::new(),
                identity: None,
                possible_identities: Vec::new(),
            }],
        };
        let lost = critical_losses(&gold, &[row(5, 11)], &[row(7, 14)]);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].lost_byte_ranges, [(5, 7)]);
        assert!(critical_losses(&gold, &[row(5, 11)], &[row(4, 8), row(8, 14)]).is_empty());
    }

    #[test]
    fn union_and_exact_label_are_different_measures() {
        let span = |start, end, status: &str, category: &str, critical| GoldSpan {
            start,
            end,
            status: status.into(),
            category: category.into(),
            critical,
            surface: String::new(),
            identity: None,
            possible_identities: Vec::new(),
        };
        let gold = Gold {
            id: "A".into(),
            text_sha256: String::new(),
            complete_sensitivity: true,
            spans: vec![
                span(0, 4, "sensitive", "person", true),
                span(8, 10, "preserve", "business", false),
            ],
        };
        let row = |start, end, category| Row {
            start,
            end,
            category,
        };
        let report = evaluate(
            &gold,
            [
                row(0, 2, "person"),
                row(2, 4, "person"),
                row(8, 9, "person"),
            ],
        );
        assert_eq!(
            (
                report.exact_matches,
                report.fully_covered,
                report.critical_fully_covered
            ),
            (0, 1, 1)
        );
        assert_eq!(report.explicit_invariants_touched, 1);
        let partial = evaluate(&gold, [row(0, 1, "person"), row(2, 4, "person")]);
        assert_eq!((partial.fully_covered, partial.partially_covered), (0, 1));
        let wrong_category = evaluate(&gold, [row(0, 4, "organization")]);
        assert_eq!(
            (
                wrong_category.exact_matches,
                wrong_category.exact_geometry_matches
            ),
            (0, 1)
        );
        assert_eq!(evaluate(&gold, []).precision, None);
    }
}
