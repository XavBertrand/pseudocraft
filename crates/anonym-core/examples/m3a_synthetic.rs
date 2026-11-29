//! Synthetic-only release benchmark and manual smoke entry point.
use anonym_core::{
    inference::direct::ProductionModel,
    txt::{TxtSession, process},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::Path, time::Instant};

#[derive(Deserialize)]
struct Case {
    id: String,
    text: String,
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [root, runtime, split] = &args[..] else {
        return Err("usage: m3a_synthetic MODEL_DIR RUNTIME smoke|dev|holdout".into());
    };
    let cases: Vec<Case> = match split.to_str() {
        Some("smoke") => vec![Case {
            id: "manual-smoke".into(),
            text: "Mme Élodie Clairbois a transmis le dossier n° 24/00025. Contact : elodie@exemple.invalid.\r\n".into(),
        }],
        Some("dev") => serde_json::from_str(include_str!("../../../tests/fixtures/gliner/m2b/dev.json"))?,
        Some("holdout") => serde_json::from_str(include_str!("../../../tests/fixtures/gliner/m2b/holdout.json"))?,
        _ => return Err("unknown synthetic fixture split".into()),
    };
    let init = Instant::now();
    let mut model = ProductionModel::load(Path::new(root), Path::new(runtime))?;
    let load_ms = milliseconds(init);
    let mut records = Vec::<Value>::new();
    for case in cases {
        let mut session = TxtSession::with_seed([0x31; 32]);
        let started = Instant::now();
        let result = process(case.text.as_bytes(), &mut model, &mut session);
        let processing_ms = milliseconds(started);
        let result = result.map_err(|error| format!("{}: {error}", case.id))?;
        let output = std::str::from_utf8(&result.bytes)?;
        let reply = format!("Réponse : « {output} »\r\nCopie : « {output} »");
        let mut restoration_ms = Vec::new();
        for _ in 0..7 {
            let started = Instant::now();
            let restored = result.restore(&reply);
            restoration_ms.push(milliseconds(started));
            if restored.restored_count != 2 * result.substitution_count
                || restored.plain_text
                    != format!("Réponse : « {} »\r\nCopie : « {} »", case.text, case.text)
            {
                return Err("synthetic response restoration failed".into());
            }
        }
        records.push(json!({
            "verified_document_round_trip": true,
            "verified_response_round_trips": restoration_ms.len(),
            "id": case.id, "processing_ms": processing_ms, "restoration_ms": restoration_ms,
            "input_bytes": case.text.len(), "restoration_input_bytes": reply.len(),
            "substitution_count": result.substitution_count, "entities": result.detections.entities,
        }));
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"load_ms": load_ms, "cases": records}),
    )?;
    Ok(())
}

fn milliseconds(instant: Instant) -> f64 {
    instant.elapsed().as_secs_f64() * 1000.0
}
