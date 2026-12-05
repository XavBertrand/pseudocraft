//! Live metrics for the immutable synthetic M4E sample. Standard output may include synthetic anchor text.
use anonym_core::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, direct::ProductionModel,
    },
    txt::{
        ByteSpan, Category, DetectionReport, ReviewDecision, ReviewPlan, ReviewReason, TxtSession,
    },
};
use regex::Regex;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::Write,
    path::Path,
};

const A: &str = include_str!("../../../tests/fixtures/m4e/document_A.txt");
const B: &str = include_str!("../../../tests/fixtures/m4e/document_B.txt");

// The same 19 sensitive ranges as the frozen oracle. Titles are excluded.
const ALIASES: [(usize, &str); 19] = [
    (738, "Émilie Jeanne Moreau-Dupont"),
    (739, "Emilie Moreau-Dupont"),
    (740, "Émilie Moreau Dupont"),
    (741, "MOREAU-DUPONT Émilie"),
    (742, "MOREAU-DUPONT"),
    (743, "Moreau-Dupont"),
    (744, "E. Moreau-Dupont"),
    (745, "É. Moreau"),
    (746, "Emilie M."),
    (747, "Émilie"),
    (748, "EMD"),
    (752, "Jean-Baptiste Lefèvre"),
    (753, "Jean Baptiste Lefevre"),
    (754, "J.-B. Lefèvre"),
    (755, "J.B. Lefevre"),
    (756, "Lefèvre"),
    (757, "LEFÈVRE"),
    (758, "Jean-Baptiste"),
    (759, "JBL"),
];

fn range(text: &str, number: usize, value: &str) -> ByteSpan {
    let mut lines = text.split_inclusive('\n');
    let offset: usize = lines.by_ref().take(number - 1).map(str::len).sum();
    let start = offset + lines.next().unwrap().find(value).unwrap();
    ByteSpan {
        start,
        end: start + value.len(),
    }
}

fn replaced(report: &DetectionReport, at: usize) -> bool {
    report.entities.iter().any(|item| {
        let span = item.span();
        span.start <= at && at < span.end
    })
}

fn emitted<'a>(
    text: &str,
    report: &DetectionReport,
    mappings: &'a BTreeMap<(Category, String), String>,
    line: usize,
    value: &str,
) -> Option<&'a str> {
    let target = range(text, line, value);
    let category = report
        .entities
        .iter()
        .find(|item| item.span() == target)?
        .category();
    mappings
        .get(&(category, value.to_owned()))
        .map(String::as_str)
}

fn relative_span(span: ByteSpan, anchor: ByteSpan) -> [isize; 2] {
    [
        span.start as isize - anchor.start as isize,
        span.end as isize - anchor.end as isize,
    ]
}

fn structure(source: &str, output: &str) -> serde_json::Value {
    let euro = Regex::new(r"(?i)(\d(?:[\d\s]*\d)?(?:,\d+)?)\s*(k\s*€|€|euros?)").unwrap();
    let amounts = |text: &str| {
        let mut values: Vec<_> = euro
            .find_iter(text)
            .map(|value| {
                value
                    .as_str()
                    .to_lowercase()
                    .replace(char::is_whitespace, "")
            })
            .collect();
        values.sort_unstable();
        values
    };
    let heading = Regex::new(r"(?m)^#{1,6}[ \t]+\d+\.").unwrap();
    let headings = |text: &str| {
        heading
            .find_iter(text)
            .map(|item| item.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    let blanks = |text: &str| {
        text.lines()
            .map(|line| line.trim().is_empty())
            .collect::<Vec<_>>()
    };
    let crlf = |text: &str| text.matches("\r\n").count();
    assert_eq!(amounts(source), amounts(output));
    assert_eq!(headings(source), headings(output));
    assert_eq!(blanks(source), blanks(output));
    assert_eq!(crlf(source), crlf(output));
    json!({
        "euro_literals_preserved": amounts(source).len(),
        "numbered_headings_preserved": headings(source).len(),
        "crlf_preserved": crlf(source),
        "blank_line_positions_preserved": true,
        "artifact_sha256": format!("{:x}", Sha256::digest(output.as_bytes())),
    })
}

struct RecordingModel {
    model: ProductionModel,
    spans: Vec<EntitySpan>,
}

impl InferenceEngine for RecordingModel {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        self.spans = self.model.infer(input)?;
        Ok(self.spans.clone())
    }
}

/// Matches the desktop's grouping of structurally French IBANs and NIRs.
fn review_metrics(text: &str, report: &DetectionReport, plan: &ReviewPlan) -> serde_json::Value {
    let iban = Regex::new(r"^FR[0-9]{12}[A-Z0-9]{11}[0-9]{2}$").unwrap();
    let nir = Regex::new(r"^[1-8][0-9]{4}(?:2[AB]|[0-9]{2})[0-9]{8}$").unwrap();
    let mut groups = BTreeSet::new();
    let mut individually = 0;
    let mut reasons = BTreeMap::<&str, usize>::new();
    let mut pending = Vec::new();
    assert_eq!(report.identifier_reviews().len(), plan.pending.len());
    for (item, proposed) in report.identifier_reviews().iter().zip(&plan.pending) {
        let span = item.span();
        let value = &text[span.start..span.end];
        let key = value
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_uppercase();
        let category = item.category();
        let group = matches!(proposed.reason, ReviewReason::Identifier)
            && ((category == Category::Iban && iban.is_match(&key))
                || (category == Category::Nir && nir.is_match(&key)));
        if group {
            groups.insert((category, key));
        } else {
            individually += 1;
        }
        let reason = match proposed.reason {
            ReviewReason::Identifier => "identifier",
            ReviewReason::AmbiguousIdentity => "ambiguous_identity",
            ReviewReason::IdentityConflict => "identity_conflict",
        };
        *reasons.entry(reason).or_default() += 1;
        pending.push(json!({
            "line": 1 + text[..span.start].bytes().filter(|&b| b == b'\n').count(),
            "start": span.start, "end": span.end, "category": category,
            "reason": reason, "candidate_count": proposed.candidates.len(),
        }));
    }
    let decisions = individually + groups.len();
    json!({
        "automatic_proposals": plan.proposed.len(),
        "review_occurrences": report.identifier_reviews().len(),
        "total_proposals_including_review": plan.proposed.len() + report.identifier_reviews().len(),
        "decision_actions_after_identifier_grouping": decisions,
        "review_reasons": reasons,
        "pending": pending,
        // Analytic counts, excluding import, scrolling, optional identity bulk
        // linking and export; the old method needed one Next between cards.
        "decision_plus_preview_clicks_with_manual_next": decisions + decisions.saturating_sub(1) + 1,
        "decision_plus_preview_clicks_with_auto_next": decisions + 1,
    })
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let desktop = args.first().is_some_and(|arg| arg == "--desktop-review");
    if desktop {
        args.remove(0);
    }
    let (root, runtime, output) = match &args[..] {
        [root, runtime] => (root, runtime, None),
        [root, runtime, dir] => (root, runtime, Some(Path::new(dir))),
        _ => {
            return Err(
                "usage: m4e_identity [--desktop-review] MODEL_DIR RUNTIME [OUTPUT_DIR]".into(),
            );
        }
    };
    let mut model = RecordingModel {
        model: ProductionModel::load(Path::new(root), Path::new(runtime))?,
        spans: Vec::new(),
    };
    let mut active = TxtSession::with_seed([0x31; 32]);
    let mut reports = Vec::new();
    let mut reviews = Vec::new();
    let mut alias_reviews = Vec::new();
    let mut model_spans = Vec::new();
    let mut documents = Vec::new();
    let mut artifacts = Vec::new();
    let mut structures = Vec::new();
    let mut alias_spans = Vec::new();
    let mut versions = Vec::new();
    let mut desktop_reviews = Vec::new();
    for (input, file) in [(A, "document_A.anon.txt"), (B, "document_B.anon.txt")] {
        let mut report = active.detect(input.as_bytes(), &mut model)?;
        model_spans.push(std::mem::take(&mut model.spans));
        let plan = if desktop {
            let plan = active.prepare_review(input.as_bytes(), &mut report)?;
            desktop_reviews.push(review_metrics(input, &report, &plan));
            Some(plan)
        } else {
            None
        };
        let flagged: Vec<_> = report
            .identifier_reviews()
            .iter()
            .filter(|item| matches!(item.category(), Category::Person | Category::Organization))
            .map(|item| {
                let span = item.span();
                let preceding = &input[..span.start];
                json!({
                    "line": 1 + preceding.bytes().filter(|&b| b == b'\n').count(),
                    "column": 1 + preceding.rsplit('\n').next().unwrap().chars().count(),
                    "category": item.category(),
                    "surface": &input[span.start..span.end],
                })
            })
            .collect();
        alias_reviews.push(flagged.len());
        reviews.push(report.identifier_reviews().len() - flagged.len());
        alias_spans.push(flagged);
        // Keep flagged ranges literal to measure automatic recovery before manual intervention.
        if let Some(plan) = plan {
            report.resolve_review(&plan, &vec![ReviewDecision::Keep; plan.pending.len()])?;
        } else {
            report.resolve_identifier_reviews(&vec![false; report.identifier_reviews().len()])?;
        }
        let result = active.rewrite(input.as_bytes(), report)?;
        let emitted_text = std::str::from_utf8(&result.bytes)?;
        assert_eq!(
            result.restore(emitted_text).plain_text.as_bytes(),
            input.as_bytes()
        );
        structures.push(structure(input, emitted_text));
        if let Some(dir) = output {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join(file))?
                .write_all(&result.bytes)?;
        }
        documents.push(result.substitution_count);
        reports.push(result.detections);
        artifacts.push((input, result.bytes));
        // Round-trip the serialized dictionary before inspecting the next file.
        let snapshot = serde_json::to_value(active.snapshot())?;
        versions.push(snapshot["version"].clone());
        active = TxtSession::from_snapshot(serde_json::from_value(snapshot)?)?;
    }
    for (input, output) in &artifacts {
        assert_eq!(
            active
                .restore(std::str::from_utf8(output)?)
                .plain_text
                .as_bytes(),
            input.as_bytes()
        );
    }
    let [a, b] = reports.as_slice() else {
        unreachable!()
    };
    let mappings: BTreeMap<_, _> = active
        .mappings()
        .map(|m| ((m.category, m.original), m.pseudonym))
        .collect();
    let mut codepoints = 0;
    let mut coverage = 0;
    let mut residual = [0; 3]; // fully covered, partially covered, fully residual
    let mut mentions = Vec::new();
    for (line, value) in ALIASES {
        let span = range(A, line, value);
        let width = value.chars().count();
        let covered = value
            .char_indices()
            .filter(|(index, _)| replaced(a, span.start + index))
            .count();
        let overlaps: Vec<_> = model_spans[0]
            .iter()
            .filter(|item| item.start < span.end && item.end > span.start)
            .map(|item| {
                json!({
                    "label": item.label,
                    "start_relative": item.start as isize - span.start as isize,
                    "end_relative": item.end as isize - span.end as isize,
                    "score": item.score,
                })
            })
            .collect();
        mentions.push(json!({
            "line": line, "covered": covered, "width": width,
            "exact_replacement": a.entities.iter().any(|item| item.span() == span),
            "model_overlaps": overlaps,
        }));
        coverage += covered;
        codepoints += width;
        residual[if covered == width {
            0
        } else if covered == 0 {
            2
        } else {
            1
        }] += 1;
    }

    // Negative anchors. Frozen substitutions hit the B cabinet, ordinal and conjunction.
    let negatives = [
        (A, a, 7, "Cabinet"),
        (A, a, 182, "projet Horizon"),
        (B, b, 3, "Cabinet"),
        (B, b, 77, "5."),
        (B, b, 161, " et "),
        (B, b, 169, "revêtement blanc"),
        (B, b, 171, "petit complément"),
        (B, b, 173, "fontaine de nettoyage"),
    ];
    let negative_hits: Vec<bool> = negatives
        .iter()
        .map(|&(text, report, line, value)| {
            let span = range(text, line, value);
            (span.start..span.end).any(|at| replaced(report, at))
        })
        .collect();
    let wrong = negative_hits.iter().filter(|&&hit| hit).count();

    let cross = [
        (7, 3, "Valmont & Associés"),
        (708, 131, "Émilie Jeanne Moreau-Dupont"),
        (824, 10, "Valmont & Associés"),
        (825, 187, "Caroline de Saint-Clair"),
    ];
    let cross_boundaries: Vec<_> = cross
        .iter()
        .map(|&(left, right, value)| {
            let documents: Vec<_> = [(A, a, left), (B, b, right)]
                .into_iter()
                .enumerate()
                .map(|(index, (input, report, line))| {
                    let target = range(input, line, value);
                    let overlaps =
                        |span: ByteSpan| span.start < target.end && span.end > target.start;
                    let selected: Vec<_> = report
                        .entities
                        .iter()
                        .filter(|item| overlaps(item.span()))
                        .map(|item| {
                            json!({"category": item.category(), "source": item.source(),
                        "relative_bytes": relative_span(item.span(), target)})
                        })
                        .collect();
                    let raw: Vec<_> = model_spans[index]
                        .iter()
                        .filter_map(|item| {
                            let span = ByteSpan {
                                start: item.start,
                                end: item.end,
                            };
                            overlaps(span).then(|| {
                                json!({"label": item.label, "score": item.score,
                        "relative_bytes": relative_span(span, target)})
                            })
                        })
                        .collect();
                    json!({"line": line, "selected": selected, "model": raw})
                })
                .collect();
            json!({"surface": value, "documents": documents})
        })
        .collect();
    let within = [
        (738, "Émilie Jeanne Moreau-Dupont", 743, "Moreau-Dupont"),
        (752, "Jean-Baptiste Lefèvre", 756, "Lefèvre"),
        (763, "Sophie Le Gall", 766, "Le Gall"),
    ];
    let cross_pairs: Vec<_> = cross
        .into_iter()
        .filter_map(|(left, right, value)| {
            Some((
                emitted(A, a, &mappings, left, value)?,
                emitted(B, b, &mappings, right, value)?,
            ))
        })
        .collect();
    let within_pairs: Vec<_> = within
        .into_iter()
        .filter_map(|(full, full_name, short, surname)| {
            Some((
                emitted(A, a, &mappings, full, full_name)?,
                emitted(A, a, &mappings, short, surname)?,
            ))
        })
        .collect();
    // Additional user-reported target, separate from the frozen denominator.
    let doctor = emitted(A, a, &mappings, 218, "Hélène Marchand");
    let full_surname = doctor.and_then(|name| name.split_whitespace().last());
    let medical_aliases = [222, 234].map(|line| {
        let short = emitted(A, a, &mappings, line, "Marchand");
        json!({
            "line": line,
            "automatic_replacement": short.is_some(),
            "surname_consistent": full_surname.zip(short).map(|(full, short)| full == short),
        })
    });
    // Bounded structured controls, separate from the M4E alias annotations.
    let bad_ibans = [(A, a, 480), (B, b, 145)].map(|(input, report, line)| {
        let span = range(input, line, "FR00 00000 00000 00000000000 00");
        report
            .entities
            .iter()
            .any(|item| item.category() == Category::Iban && item.span() == span)
    });
    println!(
        "{}",
        json!({
            "desktop_reviews": desktop.then_some(desktop_reviews),
            "verified_round_trip": [true, true],
            "restored_from_final_dictionary": [true, true],
            "snapshot_versions": versions,
            "structure": structures,
            "substitutions": documents,
            "identifier_values_kept_on_review": reviews,
            "alias_values_kept_on_review": alias_reviews,
            "alias_review_spans": alias_spans,
            "covered_code_points": coverage, "annotated_code_points": codepoints,
            "residual_code_points": codepoints - coverage,
            "mentions_full_partial_residual": residual,
            "annotated_mentions": mentions,
            "incorrect_substitution_anchors": wrong, "negative_anchors": negatives.len(),
            "negative_hits_by_document": [negative_hits[..2].iter().filter(|&&hit| hit).count(), negative_hits[2..].iter().filter(|&&hit| hit).count()],
            "cross_document": {
                "consistent": cross_pairs.iter().filter(|(left, right)| left == right).count(),
                "evaluable": cross_pairs.len(), "pairs": cross.len(),
            },
            "cross_document_boundaries": cross_boundaries,
            "medical_alias_anchor": medical_aliases,
            "invalid_iban_exact_replacement": bad_ibans,
            "titled_surnames": {
                "consistent": within_pairs.iter().filter(|(full, surname)| full.split_whitespace().last() == Some(*surname)).count(),
                "evaluable": within_pairs.len(), "pairs": within.len(),
            },
        })
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    run()
}
