//! Live metrics for the immutable synthetic M4E sample. Standard output contains counts and offsets only.
use anonym_core::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, direct::ProductionModel,
    },
    txt::{ByteSpan, Category, DetectionReport, TxtSession, detect},
};
use serde_json::json;
use std::{collections::BTreeMap, fs::OpenOptions, io::Write, path::Path};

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
    mappings: &'a BTreeMap<String, String>,
    line: usize,
    value: &str,
) -> Option<&'a str> {
    let target = range(text, line, value);
    report
        .entities
        .iter()
        .any(|item| item.span() == target)
        .then(|| mappings.get(value).map(String::as_str))
        .flatten()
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

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (root, runtime, output) = match &args[..] {
        [root, runtime] => (root, runtime, None),
        [root, runtime, dir] => (root, runtime, Some(Path::new(dir))),
        _ => return Err("usage: m4e_identity MODEL_DIR RUNTIME [OUTPUT_DIR]".into()),
    };
    let mut model = RecordingModel {
        model: ProductionModel::load(Path::new(root), Path::new(runtime))?,
        spans: Vec::new(),
    };
    let mut active = TxtSession::with_seed([0x31; 32]);
    let mut reports = Vec::new();
    let mut reviews = Vec::new();
    let mut alias_reviews = Vec::new();
    let mut sample_spans = Vec::new();
    let mut documents = Vec::new();
    for (input, file) in [(A, "document_A.anon.txt"), (B, "document_B.anon.txt")] {
        let mut report = detect(input.as_bytes(), &mut model)?;
        if reports.is_empty() {
            sample_spans = std::mem::take(&mut model.spans);
        }
        let aliases = report
            .identifier_reviews()
            .iter()
            .filter(|item| matches!(item.category(), Category::Person | Category::Organization))
            .count();
        alias_reviews.push(aliases);
        reviews.push(report.identifier_reviews().len() - aliases);
        // Keep flagged ranges literal to measure automatic recovery before manual intervention.
        report.resolve_identifier_reviews(&vec![false; report.identifier_reviews().len()])?;
        let result = active.rewrite(input.as_bytes(), report)?;
        let emitted_text = std::str::from_utf8(&result.bytes)?;
        assert_eq!(
            result.restore(emitted_text).plain_text.as_bytes(),
            input.as_bytes()
        );
        if let Some(dir) = output {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join(file))?
                .write_all(&result.bytes)?;
        }
        documents.push(result.substitution_count);
        reports.push(result.detections);
    }
    let [a, b] = reports.as_slice() else {
        unreachable!()
    };
    let mappings: BTreeMap<_, _> = active
        .mappings()
        .map(|m| (m.original, m.pseudonym))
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
        let overlaps: Vec<_> = sample_spans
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
    let wrong = negatives
        .iter()
        .filter(|&&(text, report, line, value)| {
            let span = range(text, line, value);
            (span.start..span.end).any(|at| replaced(report, at))
        })
        .count();

    let cross = [
        (7, 3, "Valmont & Associés"),
        (708, 131, "Émilie Jeanne Moreau-Dupont"),
        (824, 10, "Valmont & Associés"),
        (825, 187, "Caroline de Saint-Clair"),
    ];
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
    println!(
        "{}",
        json!({
            "verified_round_trip": [true, true],
            "substitutions": documents,
            "identifier_values_kept_on_review": reviews,
            "alias_values_kept_on_review": alias_reviews,
            "covered_code_points": coverage, "annotated_code_points": codepoints,
            "residual_code_points": codepoints - coverage,
            "mentions_full_partial_residual": residual,
            "annotated_mentions": mentions,
            "incorrect_substitution_anchors": wrong, "negative_anchors": negatives.len(),
            "cross_document": {
                "consistent": cross_pairs.iter().filter(|(left, right)| left == right).count(),
                "evaluable": cross_pairs.len(), "pairs": cross.len(),
            },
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
