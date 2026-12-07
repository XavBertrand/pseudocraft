//! Rule-isolation diagnostic on the pinned public synthetic FR-PII-Bench.
use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{ByteSpan, Category, TxtSession},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const PIN: &str = "8b828450534ed43c640f616502c8a6e49b59eefb33032eac951948dcf9e8f9f6";

// This diagnostic deliberately isolates the deterministic rules. The production
// baseline in m7_qualification still always runs its real ONNX model.
struct RulesOnly;
impl InferenceEngine for RulesOnly {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(Vec::new())
    }
}
#[derive(Deserialize)]
struct Entry {
    text: String,
    doc_type: String,
    entities: Vec<Gold>,
}
#[derive(Deserialize)]
struct Gold {
    start: usize,
    end: usize,
    label: String,
    text: String,
}
fn detect(text: &str, span: ByteSpan) -> Result<(bool, bool), &'static str> {
    let report = TxtSession::with_seed([0x31; 32])
        .detect(text.as_bytes(), &mut RulesOnly)
        .map_err(|_| "rules probe failed")?;
    let exact = |entity: &anonym_core::txt::Detection| {
        entity.category() == Category::Nir && entity.span() == span
    };
    Ok((
        report.entities.iter().any(exact),
        report.identifier_reviews().iter().any(exact),
    ))
}
fn run() -> Result<serde_json::Value, &'static str> {
    let filename = std::env::args_os()
        .nth(1)
        .ok_or("expected pinned FR-PII-Bench JSONL")?;
    let bytes = std::fs::read(filename).map_err(|_| "cannot read approved corpus")?;
    if bytes.len() != 304578 || format!("{:x}", Sha256::digest(&bytes)) != PIN {
        return Err("unrecognized corpus fingerprint");
    }
    let raw = std::str::from_utf8(&bytes).map_err(|_| "invalid corpus encoding")?;
    let mut groups = BTreeMap::<&str, [usize; 6]>::new();
    for line in raw.lines() {
        let doc: Entry = serde_json::from_str(line).map_err(|_| "invalid corpus row")?;
        let label_family = match doc.doc_type.as_str() {
            "bulletin_paie" => "accepted_standard_label",
            "contrat_travail" => "indirect_registration_wording",
            "mail_client" => "colloquial_abbreviation",
            _ => "other_template",
        };
        for gold in doc.entities.into_iter().filter(|e| e.label == "NIR") {
            let at = |i| {
                doc.text
                    .char_indices()
                    .map(|(offset, _)| offset)
                    .chain(std::iter::once(doc.text.len()))
                    .nth(i)
                    .ok_or("invalid annotation offset")
            };
            let span = ByteSpan {
                start: at(gold.start)?,
                end: at(gold.end)?,
            };
            if doc.text.get(span.start..span.end) != Some(gold.text.as_str()) {
                return Err("annotation surface differs");
            }
            let prefix = &doc.text[..span.start];
            // Insert a recognized label at the original position, keeping the
            // original NIR, its separators, and all other characters unchanged.
            let marker = " NIR : ";
            let mut observed = String::new();
            observed.push_str(prefix);
            observed.push_str(marker);
            observed.push_str(&doc.text[span.start..]);
            let (baseline, baseline_review) = detect(&doc.text, span)?;
            let controlled = ByteSpan {
                start: span.start + marker.len(),
                end: span.end + marker.len(),
            };
            let (relabeled, relabeled_review) = detect(&observed, controlled)?;
            let counters = groups.entry(label_family).or_default();
            counters[0] += 1;
            counters[1] += usize::from(baseline);
            counters[2] += usize::from(baseline_review);
            counters[3] += usize::from(relabeled);
            counters[4] += usize::from(relabeled_review);
            counters[5] += usize::from(gold.text.contains(' '));
        }
    }
    Ok(
        serde_json::json!({"version":1,"corpus_sha256":PIN,"scope":"deterministic_rules_isolation_only",
        "columns":["gold","original_rule_detection","original_pending_review","relabeled_rule_detection",
            "relabeled_pending_review","ascii_space"], "groups":groups}),
    )
}
fn main() -> std::process::ExitCode {
    if let Ok(result) = run() {
        println!("{result}");
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("M7 NIR trace failed; use the pinned public JSONL.");
        std::process::ExitCode::FAILURE
    }
}
