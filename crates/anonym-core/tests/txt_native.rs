#![cfg(feature = "native")]

use anonym_core::{
    inference::{InferenceError, direct::ProductionModel},
    txt::{Category, DetectionSource, TxtError, TxtSession, detect, process},
};
use std::path::PathBuf;

#[test]
fn absent_and_corrupt_pinned_assets_fail_closed() {
    let root =
        std::env::temp_dir().join(format!("pseudocraft-native-assets-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let runtime = root.join("missing-runtime");
    assert!(matches!(
        ProductionModel::load(&root, &runtime),
        Err(InferenceError::MissingAsset)
    ));
    std::fs::write(root.join("model.onnx"), b"corrupt model").unwrap();
    std::fs::write(root.join("tokenizer.json"), b"corrupt tokenizer").unwrap();
    let loaded = ProductionModel::load(&root, &runtime);
    std::fs::remove_dir_all(root).unwrap();
    assert!(matches!(loaded, Err(InferenceError::InvalidAsset)));
}

#[test]
#[ignore = "requires the pinned local model and runtime from M2"]
fn real_model_processes_unicode_long_fragments_and_fails_on_oversized_word() {
    let model_dir = PathBuf::from(
        std::env::var_os("PSEUDOCRAFT_MODEL_DIR").expect("pinned M2 model directory"),
    );
    let runtime =
        PathBuf::from(std::env::var_os("PSEUDOCRAFT_RUNTIME").expect("pinned M2 runtime path"));
    let mut model = ProductionModel::load(&model_dir, &runtime).unwrap();
    let body = format!(
        "{}\r\nMme Élise d’Aubrecourt informe Mme Zoé Vandel.\r\nContact : test@bureau.invalid.",
        "Le rapport confidentiel prévoit une signature ".repeat(88),
    );
    let mut session = TxtSession::with_seed([11; 32]);
    let result = process(body.as_bytes(), &mut model, &mut session).unwrap();
    assert!(result.detections.entities.iter().any(|item| {
        let span = item.span();
        item.source() == DetectionSource::Model
            && item.category() == Category::Person
            && body[span.start..span.end].contains("Zoé Vandel")
    }));
    assert_eq!(
        session
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        body
    );
    let before = session.mappings().count();
    let oversized = format!("{} test@ailleurs.invalid", "azerty".repeat(900));
    assert!(matches!(
        process(oversized.as_bytes(), &mut model, &mut session),
        Err(TxtError::Inference(InferenceError::InputLimit))
    ));
    assert_eq!(session.mappings().count(), before);
}

#[test]
#[ignore = "requires the pinned local model and runtime from M2"]
fn seam_keeps_valid_offsets_around_speaker_and_multiline_address() {
    let model_dir = PathBuf::from(std::env::var_os("PSEUDOCRAFT_MODEL_DIR").unwrap());
    let runtime = PathBuf::from(std::env::var_os("PSEUDOCRAFT_RUNTIME").unwrap());
    let mut model = ProductionModel::load(&model_dir, &runtime).unwrap();
    let address = "Bâtiment C\r\n12 rue du Verger Clos\r\n00000 Val-aux-Prés";
    let body = format!(
        "{}SPEAKER_01 : Mme Élodie Valette habite au {address}.",
        "La séance continue. ".repeat(40)
    );
    let report = detect(body.as_bytes(), &mut model).unwrap();
    assert!(report.entities.iter().any(|item| {
        let span = item.span();
        item.category() == Category::Address && body.get(span.start..span.end) == Some(address)
    }));
    assert!(
        report
            .entities
            .windows(2)
            .all(|pair| pair[0].span().end <= pair[1].span().start)
    );
}

#[test]
#[ignore = "requires the pinned local model and runtime from M2"]
fn m4f_pinned_documents_resolve_identity_choices_and_restore_after_reopen() {
    use anonym_core::{
        inference::{EntitySpan, InferenceEngine, InferenceInput},
        txt::ReviewDecision,
    };
    use std::collections::BTreeMap;

    struct Recorded {
        model: ProductionModel,
        spans: BTreeMap<usize, Vec<EntitySpan>>,
    }
    impl InferenceEngine for Recorded {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            // The two fixed inputs have different lengths and always use the same labels.
            let length = input.text.len();
            if let Some(spans) = self.spans.get(&length) {
                return Ok(spans.clone());
            }
            let spans = self.model.infer(input)?;
            self.spans.insert(length, spans.clone());
            Ok(spans)
        }
    }

    const A: &str = include_str!("../../../tests/fixtures/m4e/document_A.txt");
    const B: &str = include_str!("../../../tests/fixtures/m4e/document_B.txt");
    let model_dir = PathBuf::from(std::env::var_os("PSEUDOCRAFT_MODEL_DIR").unwrap());
    let runtime = PathBuf::from(std::env::var_os("PSEUDOCRAFT_RUNTIME").unwrap());
    let mut model = Recorded {
        model: ProductionModel::load(&model_dir, &runtime).unwrap(),
        spans: BTreeMap::new(),
    };
    // These seeds cover literal collisions and overlaps between initial and surname keys
    // observed with a fresh case, in addition to the frozen M4E benchmark seed.
    for seed in [2, 6, 14, 50, 0x31] {
        let mut session = TxtSession::with_seed([seed; 32]);
        let mut artifacts = Vec::new();
        for (index, input) in [A, B].into_iter().enumerate() {
            let bytes = input.as_bytes();
            let mut report = session.detect(bytes, &mut model).unwrap();
            if index == 0 {
                let mut legacy = report.clone();
                legacy
                    .resolve_identifier_reviews(&vec![true; legacy.identifier_reviews().len()])
                    .unwrap();
                let mut conflict = None;
                assert!(matches!(
                    session.rewrite_with_conflict(bytes, legacy, &mut conflict),
                    Err(TxtError::IdentityConflict)
                ));
                let conflict = conflict.unwrap();
                assert!(matches!(
                    &input[conflict.start..conflict.end],
                    "Amélie" | "Caroline" | "Fontaine" | "Marchand" | "Petit" | "Thomas" | "Émilie"
                ));
                assert_eq!(session.mappings().count(), 0);
            }
            let plan = session.prepare_review(bytes, &mut report).unwrap();
            assert_eq!(report.identifier_reviews().len(), plan.pending.len());
            assert!(!plan.pending.is_empty());
            assert!(matches!(
                session.rewrite(bytes, report.clone()),
                Err(TxtError::ReviewRequired)
            ));
            let mut used_candidate = false;
            let mut used_separate = false;
            let decisions: Vec<_> = report
                .identifier_reviews()
                .iter()
                .zip(&plan.pending)
                .map(|(item, pending)| {
                    let span = item.span();
                    let surface = &input[span.start..span.end];
                    let preferred = match surface {
                        "Émilie" => Some("Moreau-Dupont"),
                        "Fontaine" | "Amélie" => Some("Fontaine"),
                        "Petit" | "Thomas" => Some("Thomas Petit"),
                        "Marchand" => Some("Hélène Marchand"),
                        "Caroline" => Some("Saint-Clair"),
                        "Sophie" => Some("Le Gall"),
                        _ => None,
                    };
                    if !matches!(item.category(), Category::Person | Category::Organization) {
                        return ReviewDecision::Substitute;
                    }
                    if let Some(candidate) = pending.candidates.iter().position(|candidate| {
                        preferred.is_some_and(|expected| candidate.original.contains(expected))
                            && (index == 0 || candidate.saved)
                    }) {
                        used_candidate = true;
                        ReviewDecision::Link { candidate }
                    } else {
                        used_separate = true;
                        ReviewDecision::Separate
                    }
                })
                .collect();
            if index == 0 {
                assert!(used_candidate && used_separate);
            } else {
                assert!(used_candidate, "B must offer a saved identity from A");
            }
            report.resolve_review(&plan, &decisions).unwrap();
            let output = session
                .rewrite(bytes, report)
                .unwrap_or_else(|error| panic!("seed {seed}, document {index}: {error}"));
            assert!(output.substitution_count > 50);
            let output = String::from_utf8(output.bytes).unwrap();
            assert_ne!(output, input);
            artifacts.push((input, output));
            let encoded = serde_json::to_vec(&session.snapshot()).unwrap();
            session = TxtSession::from_snapshot(serde_json::from_slice(&encoded).unwrap()).unwrap();
        }
        for (input, output) in artifacts {
            assert_eq!(
                session.restore(&output).plain_text.as_bytes(),
                input.as_bytes()
            );
        }
    }
}
