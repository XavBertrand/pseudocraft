//! Safety witnesses for weak repeats and occurrence-specific review choices.
use super::{ByteSpan, Category, DetectionReport, TxtSession, review::ReviewDecision};
use crate::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};

thread_local! {
    static TRIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn trial() -> bool {
    TRIAL.with(|v| v.get())
}

fn experimental(input: &str, observed: &str, session: &TxtSession) -> DetectionReport {
    TRIAL.with(|v| v.set(true));
    let out = session.detect(
        input.as_bytes(),
        &mut ObservedSource {
            surface: observed,
            score: 0.79,
        },
    );
    TRIAL.with(|v| v.set(false));
    out.unwrap()
}

struct ObservedSource<'a> {
    surface: &'a str,
    score: f32,
}
impl InferenceEngine for ObservedSource<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        let start = input.text.find(self.surface).unwrap();
        Ok(vec![EntitySpan {
            start,
            end: start + self.surface.len(),
            label: "person".to_owned(),
            score: self.score,
        }])
    }
}

fn last(text: &str, surface: &str) -> ByteSpan {
    let start = text.rfind(surface).unwrap();
    ByteSpan {
        start,
        end: start + surface.len(),
    }
}

fn guarded_txt(
    mut session: TxtSession,
    input: &str,
    mut known: DetectionReport,
    choices: &[ReviewDecision],
) -> super::ProcessingResult {
    let plan = session
        .prepare_review(input.as_bytes(), &mut known)
        .unwrap();
    let mut selected = known.clone();
    selected
        .resolve_export_review(input.as_bytes(), &plan, choices, &known)
        .unwrap();
    let written = session.rewrite(input.as_bytes(), selected).unwrap();
    use std::{fs, io::Write};
    struct TempFile(std::path::PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let file = std::env::temp_dir().join(format!(
        "pseudocraft-m74-{}-{:x}.txt",
        std::process::id(),
        {
            let mut nonce = [0; 16];
            getrandom::fill(&mut nonce).unwrap();
            u128::from_ne_bytes(nonce)
        }
    ));
    let mut handle = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
        .unwrap();
    let file = TempFile(file);
    handle.write_all(&written.bytes).unwrap();
    drop(handle);
    let readback = fs::read(&file.0).unwrap();
    assert_eq!(written.bytes, readback);
    let txt = std::str::from_utf8(&readback).unwrap();
    assert_eq!(written.restore(txt).plain_text.as_bytes(), input.as_bytes());
    written
}

#[test]
fn weak_multiword_repeat_keep_prevents_a_late_unwanted_substitution() {
    // Fixture provides one false Person hit, at the beginning only. The
    // target is an ordinary expression in lowercase and has no model hit.
    let input = "Au juge revient le dossier. On écrit au juge. Contact : test@example.org";
    let target = last(input, "au juge");
    let email = last(input, "test@example.org");
    let session = TxtSession::with_seed([41; 32]);
    let known = session
        .detect(
            input.as_bytes(),
            &mut ObservedSource {
                surface: "Au juge",
                score: 0.79,
            },
        )
        .unwrap();
    assert_eq!(known.identifier_reviews().len(), 1);
    let review = &known.identifier_reviews()[0];
    assert_eq!(review.span(), target);
    assert_eq!(review.category(), Category::Person);
    assert_eq!(review.confidence().get(), 0.90);

    let a = guarded_txt(
        TxtSession::with_seed([41; 32]),
        input,
        known.clone(),
        &[ReviewDecision::Keep],
    );
    let without = experimental(input, "Au juge", &session);
    assert!(without.identifier_reviews().is_empty());
    let b = guarded_txt(session, input, without, &[]);
    let masks = |r: &super::ProcessingResult, p| {
        r.replacement_spans().iter().any(|entry| entry.source == p)
    };
    assert!(!masks(&a, target));
    assert!(masks(&b, target));
    assert!(masks(&a, email));
    assert!(masks(&b, email));
    assert!(std::str::from_utf8(&a.bytes).unwrap().contains("au juge"));
    assert!(!std::str::from_utf8(&b.bytes).unwrap().contains("au juge"));
}

#[test]
fn weak_multiword_ocr_repeat_requires_a_choice_even_without_guard_hit() {
    // The propagated text normalizes the internal tab; the guard does not.
    let input = "Li Brune donne son accord. On avise li\tbrune.";
    let target = last(input, "li\tbrune");
    let session = TxtSession::with_seed([41; 32]);
    let known = session
        .detect(
            input.as_bytes(),
            &mut ObservedSource {
                surface: "Li Brune",
                score: 0.79,
            },
        )
        .unwrap();
    assert_eq!(known.identifier_reviews().len(), 1);
    let review = &known.identifier_reviews()[0];
    assert_eq!(review.span(), target);
    assert_eq!(review.confidence().get(), 0.90);

    let a = guarded_txt(
        TxtSession::with_seed([41; 32]),
        input,
        known.clone(),
        &[ReviewDecision::Mask],
    );
    let without = experimental(input, "Li Brune", &session);
    assert!(without.identifier_reviews().is_empty());
    let b = guarded_txt(session, input, without, &[]);
    assert!(!std::str::from_utf8(&a.bytes).unwrap().contains("li\tbrune"));
    assert!(std::str::from_utf8(&b.bytes).unwrap().contains("li\tbrune"));
}

#[test]
#[cfg(feature = "native")]
#[ignore = "requires pinned offline ONNX model and runtime"]
fn public_onnx_checks_compare_historical_and_trial() {
    use crate::inference::direct::ProductionModel;
    use std::path::PathBuf;
    let assets = PathBuf::from(std::env::var_os("M74_MODELS").unwrap());
    let ort = PathBuf::from(std::env::var_os("M74_ORT").unwrap());
    let mut model = ProductionModel::load(&assets, &ort).unwrap();
    let cases: std::collections::BTreeMap<String, String> = serde_json::from_str(include_str!(
        "../../../../benchmarks/m7/identity-diagnostic/oracle_cases.json"
    ))
    .unwrap();
    let markup = regex::Regex::new(r"\{[^:{}]+:([^{}]+)\}").unwrap();
    let mut exports = 0;
    for (name, marked) in cases {
        let input = markup.replace_all(&marked, "$1");
        let mut reports = Vec::new();
        for enabled in [false, true] {
            let session = TxtSession::with_seed([41; 32]);
            TRIAL.with(|v| v.set(enabled));
            let out = session.detect(input.as_bytes(), &mut model);
            TRIAL.with(|v| v.set(false));
            let mut known = out.unwrap();
            let unprepared = known.clone();
            let _plan = session
                .prepare_review(input.as_bytes(), &mut known)
                .unwrap();
            let pending = known
                .identifier_reviews()
                .iter()
                .map(|d| (d.span(), d.category()))
                .collect::<Vec<_>>();
            let bytes = if pending.is_empty() {
                let output = guarded_txt(TxtSession::with_seed([41; 32]), &input, unprepared, &[]);
                exports += 1;
                Some(output.bytes)
            } else {
                None
            };
            reports.push((pending, bytes));
        }
        println!(
            "{name}: pending {}→{}, exported {}→{}, same state and bytes {}",
            reports[0].0.len(),
            reports[1].0.len(),
            reports[0].1.is_some(),
            reports[1].1.is_some(),
            reports[0] == reports[1]
        );
    }
    assert!(exports > 0);
}
