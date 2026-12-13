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

pub fn ratio(num: usize, denom: usize) -> Option<f64> {
    (denom != 0).then(|| num as f64 / denom as f64)
}

/// Reporting-only alignment, not an engine policy/mapping. Unknown labels
/// retain their native name so exact-category mismatches remain observable.
pub fn category(label: &str) -> &str {
    match label {
        "person_name" | "full_name" | "first_name" | "middle_name" | "last_name" => "person",
        "company_name" | "organization_name" => "organization",
        "email_address" => "email",
        "credit_debit_card" | "payment_card" => "credit_card",
        _ => label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn union_and_exact_label_are_different_measures() {
        let span = |start, end, status: &str, category: &str, critical| GoldSpan {
            start,
            end,
            status: status.into(),
            category: category.into(),
            critical,
            surface: String::new(),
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
