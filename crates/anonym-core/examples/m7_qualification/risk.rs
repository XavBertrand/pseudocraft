//! Supplementary M7 qualification indicators, not product decisions.
use super::{BTreeMap, Category, Counts, ResultRow, high_risk, ratio};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub(super) struct NirCounts {
    pub annotated: usize,
    pub detected_exact: usize,
    pub exported: usize,
    pub residual: usize,
}

impl NirCounts {
    fn add(&mut self, rhs: Self) {
        self.annotated += rhs.annotated;
        self.detected_exact += rhs.detected_exact;
        self.exported += rhs.exported;
        self.residual += rhs.residual;
    }
}

/// Orthogonal key/length and separator categories. A valid checksum is not an
/// assertion that the number is allocated or conforms to all INSEE rules.
pub(super) fn nir_profile(surface: &str) -> String {
    let mut compact = String::new();
    let mut separators: u8 = 0;
    for c in surface.chars() {
        let interest = match c {
            ' ' => 1,
            '\t' | '\r' | '\n' => 2,
            '-' | '‐' | '‑' | '–' | '—' | '−' => 8,
            '.' => 16,
            '/' => 32,
            c if c.is_whitespace() => 4,
            c => {
                compact.push(c.to_ascii_uppercase());
                0
            }
        };
        separators |= interest;
    }
    let sep = match separators {
        0 => "compact",
        1 => "ascii_space",
        2 => "tab_or_linebreak",
        4 => "unicode_space",
        8 => "hyphen",
        16 => "dot",
        32 => "slash",
        _ => "mixed",
    };
    let bytes = compact.as_bytes();
    let corsica = matches!(bytes.get(5..7), Some(b"2A" | b"2B"));
    let alphabet = bytes
        .iter()
        .enumerate()
        .all(|(i, b)| b.is_ascii_digit() || (corsica && i == 6));
    let state = match (alphabet, bytes.len()) {
        (false, _) | (true, 0) => "nonstandard",
        (true, 1..=14) => "incomplete",
        (true, 15) => {
            let (body, key) = compact.split_at(13);
            let number = if corsica {
                body.replace("2A", "19").replace("2B", "18")
            } else {
                body.to_owned()
            };
            if number
                .parse::<u64>()
                .is_ok_and(|n| key.parse::<u64>() == Ok(97 - n % 97))
            {
                "valid_key"
            } else {
                "invalid_key"
            }
        }
        (true, _) => "overlong",
    };
    format!("{state}|{sep}")
}

pub(super) fn residue(count: &Counts) -> bool {
    count.residual > 0 || count.residual_causes.count() > 0
}

pub(super) fn summary(rows: &[&ResultRow]) -> serde_json::Value {
    let (mut exports, mut protected, mut nir_only, mut critical, mut combination_only) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut severity = BTreeMap::<&str, usize>::new();
    let mut combos = BTreeMap::<&str, usize>::new();
    let mut formats = BTreeMap::<&str, NirCounts>::new();
    let mut changes = BTreeMap::<Category, [usize; 3]>::new();
    let mut causes = BTreeMap::<&str, [usize; 3]>::new();
    for row in rows {
        for (f, &counts) in &row.nir_profiles {
            formats.entry(f).or_default().add(counts);
        }
        if row.status != "exported" {
            continue;
        }
        exports += 1;
        let categories = row
            .by_category
            .iter()
            .filter(|(_, c)| residue(c))
            .collect::<Vec<_>>();
        let has = |c: Category| categories.iter().any(|(label, _)| **label == c);
        let contact = [
            Category::Address,
            Category::Email,
            Category::PhoneNumber,
            Category::LicensePlate,
        ]
        .into_iter()
        .any(has);
        let name = has(Category::Person);
        let date = has(Category::Date);
        // FR-PII-Bench's projected date is explicitly DOB. Other datasets'
        // generic date labels do not imply a birth date.
        let dob = date && row.corpus == "fr-pii-bench";
        let links = [
            ("person_and_contact", name && contact),
            ("person_and_confirmed_dob", name && dob),
            ("confirmed_dob_and_address", dob && has(Category::Address)),
        ];
        for (label, present) in links {
            if present {
                *combos.entry(label).or_default() += 1;
            }
        }
        if has(Category::Nir) && dob {
            *combos.entry("nir_and_confirmed_dob").or_default() += 1;
        }
        let direct = categories.iter().any(|(category, _)| high_risk(**category));
        let linked = links.into_iter().any(|(_, present)| present);
        let class = if categories.is_empty() {
            protected += 1;
            "no_annotated_residual"
        } else if direct || linked {
            critical += 1;
            combination_only += usize::from(!direct && linked);
            "critical"
        } else if name || contact || dob {
            "important"
        } else {
            "contextual"
        };
        *severity.entry(class).or_default() += 1;
        nir_only += usize::from(categories.len() == 1 && has(Category::Nir));
        for (category, counts) in &categories {
            let c = changes.entry(**category).or_default();
            c[0] += counts.residual.max(counts.residual_causes.count());
            c[1] += 1;
            c[2] += usize::from(categories.len() == 1);
        }
        let mut per_doc = BTreeMap::<&str, usize>::new();
        for (_, c) in categories {
            let k = c.residual_causes;
            for (name, n) in [
                ("ignored", k.ignored),
                ("partial_mask", k.partial_mask),
                ("detected_not_replaced", k.detected_not_replaced),
                ("replacement_retains_surface", k.replacement_retains_surface),
            ] {
                if n != 0 {
                    *per_doc.entry(name).or_default() += n;
                }
            }
        }
        for (&name, &count) in &per_doc {
            let c = causes.entry(name).or_default();
            c[0] += count;
            c[1] += 1;
            c[2] += usize::from(per_doc.len() == 1);
        }
    }
    let mut ranked = changes.into_iter().collect::<Vec<_>>();
    ranked
        .sort_by_key(|(category, c)| (std::cmp::Reverse(c[2]), std::cmp::Reverse(c[1]), *category));
    let mut ranked_causes = causes.into_iter().collect::<Vec<_>>();
    ranked_causes
        .sort_by_key(|(name, c)| (std::cmp::Reverse(c[2]), std::cmp::Reverse(c[1]), *name));
    serde_json::json!({
        "version": 1,
        "documents_attempted": rows.len(), "exports": exports, "unassessed": rows.len() - exports,
        "protected_exports": protected, "critical_residual_exports": critical,
        "critical_combination_only_exports": combination_only,
        "without_critical_residual": exports - critical,
        "without_critical_fraction_of_exports": ratio(exports-critical, exports),
        "severity_counts": severity, "cooccurrences_in_document": combos,
        "nir_only_exports": nir_only,
        "counterfactual_protected_exports": protected + nir_only,
        "counterfactual_fraction_of_exports": ratio(protected + nir_only, exports),
        "counterfactual_fraction_of_attempted": ratio(protected + nir_only, rows.len()),
        "counterfactual_gain_exports_percentage_points": ratio(nir_only * 100, exports),
        "nir_format_and_key": formats,
        "impact_count_order": ["residual_mentions", "exports_affected", "exports_with_this_only"],
        "category_rank": ranked, "cause_rank": ranked_causes
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nir_uplift_does_not_count_exports_with_other_residues_or_blocked_documents() {
        let row = |labels: &[Category], status: &str| {
            let counts = labels
                .iter()
                .map(|&label| {
                    (
                        label,
                        Counts {
                            residual: 1,
                            ..Counts::default()
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>();
            serde_json::from_value::<ResultRow>(serde_json::json!({
                "id": "test", "corpus":"fr-pii-bench", "status":status,
                "critical":false,"expected_review":false,"by_category":counts,
                "retained_checks":0,"retention_errors":0,"identity_pairs":0,"identity_correct":0,
                "identity_merges":0,"identity_splits":0,"review_count":0,"detection_ms":0,"rewrite_ms":0
            })).unwrap()
        };
        let one = row(&[Category::Nir], "exported");
        let two = row(&[Category::Nir, Category::Date], "exported");
        let clean = row(&[], "exported");
        let combination = row(&[Category::Date, Category::Address], "exported");
        let blocked = row(&[Category::Nir], "review_required");
        let r = summary(&[&one, &two, &clean, &combination, &blocked]);
        assert_eq!(r["nir_only_exports"], 1);
        assert_eq!(r["counterfactual_protected_exports"], 2);
        assert_eq!(r["exports"], 4);
        assert_eq!(r["unassessed"], 1);
        assert_eq!(r["critical_residual_exports"], 3);
        assert_eq!(r["critical_combination_only_exports"], 1);
    }
    #[test]
    fn nir_classes_distinguish_separators_key_and_length() {
        let body = "2841279001001";
        let key = 97 - body.parse::<u64>().unwrap() % 97;
        assert_eq!(nir_profile(&format!("{body}{key:02}")), "valid_key|compact");
        assert_eq!(
            nir_profile(&format!("{body}\u{202f}{key:02}")),
            "valid_key|unicode_space"
        );
        assert_eq!(nir_profile(&format!("{body}–00")), "invalid_key|hyphen");
        assert_eq!(nir_profile(body), "incomplete|compact");
        assert_eq!(nir_profile("123#45"), "nonstandard|compact");
    }
}
