use nemo_gliner2_qualification::{
    capture::MAX_CAPTURE_BYTES,
    prepare::{Processor, batch, labels, windows},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};

const SCHEMA_SHA: &str = "a643882324dfe71d122b015cb03098b3ed22e4cb428a16a73ffc188218090e8f";
const TOKENIZER_SHA: &str = "f6df10ec83bea993035b2dd7c39345a3d4fcf23421c2adb6cb4ffc1e6d1bc4b5";

fn read(path: &Path, bound: usize) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| "preflight_open")?
        .take((bound + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "preflight_read")?;
    if bytes.len() > bound {
        return Err("preflight_size_limit");
    }
    Ok(bytes)
}

fn run() -> Result<(), &'static str> {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, schemes, tokenizer] = a.as_slice() else {
        return Err("usage: preflight SOURCE.txt SCHEMAS.json TOKENIZER.json");
    };
    let bytes = read(Path::new(source), 1024 * 1024)?;
    let actual = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let source = std::str::from_utf8(actual).map_err(|_| "source_utf8")?;
    if source.contains('\0') {
        return Err("source_nul");
    }
    let docs = [source.to_owned()];
    let geometry = windows(&docs);
    if geometry.is_empty() || geometry.len() > 4096 {
        return Err("source_window_limit");
    }
    let schema = read(Path::new(schemes), 100_000)?;
    if format!("{:x}", Sha256::digest(&schema)) != SCHEMA_SHA {
        return Err("schemas_integrity");
    }
    let frozen: Value = serde_json::from_slice(&schema).map_err(|_| "schema_parse")?;
    let token_bytes = read(Path::new(tokenizer), 16_020_604)?;
    if token_bytes.len() != 16_020_604
        || format!("{:x}", Sha256::digest(&token_bytes)) != TOKENIZER_SHA
    {
        return Err("tokenizer_integrity");
    }
    let mut processor = Processor::from_path(Path::new(tokenizer)).map_err(|_| "tokenizer_load")?;
    let mut result = Vec::new();
    let mut total_bound = 0;
    for (arm, requested) in [("S0", 65), ("S1", 68), ("S2", 54)] {
        let row = &frozen["schemas"][arm];
        let listed: Vec<String> = serde_json::from_value(
            row.get("native_order")
                .unwrap_or(&row["model_order"])
                .clone(),
        )
        .map_err(|_| "schema_parse")?;
        if listed.len() != requested {
            return Err("schema_count");
        }
        let labels = labels(&listed);
        let mut largest = 0;
        let mut over_512 = 0;
        let mut span_bytes = 0;
        for group in geometry.chunks(32) {
            let rows = group
                .iter()
                .map(|w| processor.row(&source[w.byte[0]..w.byte[1]], &labels))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "tokenization")?;
            let batch = batch(&rows);
            for (mask, words) in batch.mask.iter().zip(&batch.text_tokens) {
                let active = mask.iter().filter(|v| **v != 0).count();
                if active == 0 || active > 4096 || mask.len() > 4096 || words.len() > 129 {
                    return Err("capture_shape_limit");
                }
                largest = largest.max(active);
                over_512 += usize::from(active > 512);
                span_bytes += labels.len() * words.len() * 8 * 4;
            }
        }
        let max_bytes = span_bytes + geometry.len() * 1024 * 4 + 2 * 1024 * 1024 + 44;
        total_bound += max_bytes;
        result.push(json!({"schema":arm,"windows":geometry.len(),"labels_queried":requested,
           "labels_effective":labels.len(),"max_tokens":largest,"windows_above_512":over_512,"span_f32_bytes":span_bytes,
           "capture_plaintext_upper_bytes":max_bytes,"inside_raw_capture_limit":max_bytes<=MAX_CAPTURE_BYTES}));
    }
    let fits = result.iter().all(|a| a["inside_raw_capture_limit"] == true);
    println!(
        "{}",
        json!({"preflight_only":true,"network_or_inference":false,"all_capture_bounds_fit":fits,
               "raw_three_capture_upper_bytes":total_bound,"windows":result})
    );
    if fits {
        Ok(())
    } else {
        Err("conservative_capture_upper_bound_exceeds_limit")
    }
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
