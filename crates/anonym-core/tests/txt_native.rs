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
