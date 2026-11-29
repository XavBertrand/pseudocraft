//! Synthetic M2B candidate capture using the same direct model and M2 chunker.
use crate::{Case, PROTOCOL, Protocol, adapters::Direct, assets, chunks, init_runtime};
use anonym_core::inference::{EntitySpan, InferenceError, InferenceInput};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ffi::OsString, fs, io::BufWriter, path::Path};

const USAGE: &str = "gliner-bench quality <asset-dir> <onnxruntime-library> <runtime-sha256> <cases.json> <prompts.json> <output.json>";

#[derive(Deserialize, Serialize)]
struct Prompt {
    id: String,
    labels: Vec<String>,
}

#[derive(Serialize)]
struct Chunk {
    start: usize,
    end: usize,
    words: usize,
    subtokens: usize,
    input_sha256: Option<[String; 6]>,
}

#[derive(Serialize)]
struct Candidates {
    chunks: Vec<Chunk>,
    spans: Vec<EntitySpan>,
}

pub fn run(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let [root, runtime, runtime_sha, corpus, prompts, output] = args else {
        return Err(USAGE.into());
    };
    let root = Path::new(root);
    let runtime = Path::new(runtime);
    let mut verified = assets::checked_assets(root)?;
    let pinned = serde_json::from_str(include_str!("../../../tools/m2/measured-graph.json"))?;
    if verified != pinned {
        return Err(InferenceError::InvalidAsset.into());
    }
    let runtime_asset = assets::fingerprint(runtime)?;
    if Some(runtime_asset.sha256.as_str()) != runtime_sha.to_str() {
        return Err(InferenceError::InvalidAsset.into());
    }
    verified.insert("onnxruntime".into(), runtime_asset);
    let cases: Vec<Case> = serde_json::from_slice(&fs::read(corpus)?)?;
    let prompts: Vec<Prompt> = serde_json::from_slice(&fs::read(prompts)?)?;
    let protocol: Protocol = serde_json::from_str(PROTOCOL)?;
    let threads = 4;
    let floor = 0.10f32;
    let runtime = runtime
        .canonicalize()
        .map_err(|_| InferenceError::InvalidAsset)?;
    init_runtime(&runtime)?;
    let mut engine = Direct::load(root, threads, protocol.max_words, protocol.max_span_width)?;
    let mut runs = BTreeMap::new();
    for prompt in &prompts {
        let mut documents = BTreeMap::new();
        for case in &cases {
            let mut records = Candidates {
                chunks: Vec::new(),
                spans: Vec::new(),
            };
            for range in chunks::chunks(&case.text, protocol.chunk_characters) {
                let text = &case.text[range.clone()];
                let scan = engine
                    .scan(
                        InferenceInput {
                            text,
                            labels: &prompt.labels,
                            threshold: floor,
                        },
                        true,
                    )
                    .map_err(|error| format!("{} / {}: {error}", prompt.id, case.id))?;
                for mut span in scan.candidates(&prompt.labels) {
                    span.surface(text)?;
                    span.start += range.start;
                    span.end += range.start;
                    records.spans.push(span);
                }
                records.chunks.push(Chunk {
                    start: range.start,
                    end: range.end,
                    words: scan.word_count(),
                    subtokens: scan.subtokens,
                    input_sha256: scan.input_sha256,
                });
            }
            if documents.insert(&case.id, records).is_some() {
                return Err("duplicate case ID".into());
            }
        }
        if runs.insert(&prompt.id, documents).is_some() {
            return Err("duplicate prompt ID".into());
        }
    }
    let report = serde_json::json!({
        "assets": verified,
        "dataset": assets::fingerprint(Path::new(corpus))?,
        "prompts": prompts,
        "threads": threads,
        "floor": floor,
        "runs": runs,
    });
    serde_json::to_writer(BufWriter::new(fs::File::create(output)?), &report)?;
    Ok(())
}
