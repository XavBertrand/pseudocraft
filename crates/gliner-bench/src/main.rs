mod adapters;
mod assets;
mod chunks;
mod quality;

use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
use assets::Fingerprint;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, env, fs, path::PathBuf, time::Instant};

const DATASET: &str = include_str!("../../../tests/fixtures/gliner/fr-synthetic.json");
const PROTOCOL: &str = include_str!("../../../tools/m2/protocol.json");
const USAGE: &str = "gliner-bench <gline|direct> <asset-dir> <onnxruntime-library> <runtime-sha256> <output.json> [threads=4] [warmups=2] [repeats=7]";

#[derive(Deserialize)]
struct Protocol {
    labels: Vec<String>,
    threshold: f32,
    chunk_characters: usize,
    max_words: usize,
    max_span_width: usize,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    text: String,
}

#[derive(Serialize)]
struct Record {
    id: String,
    bytes: usize,
    chunks: usize,
    spans: Vec<EntitySpan>,
    samples_ms: Vec<f64>,
}

#[derive(Serialize)]
struct Report {
    engine: String,
    target: String,
    cpu: Option<String>,
    os_version: Option<String>,
    ort_build: &'static str,
    threads: usize,
    warmups: usize,
    repeats: usize,
    asset_verification_ms: f64,
    init_ms: f64,
    first_ms: f64,
    peak_rss_bytes: Option<u64>,
    executable_bytes: u64,
    assets: BTreeMap<String, Fingerprint>,
    cases: Vec<Record>,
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
    let args: Vec<_> = env::args_os().skip(1).collect();
    if cfg!(debug_assertions) {
        return Err("benchmark requires a release build".into());
    }
    if args.first().is_some_and(|value| value == "quality") {
        return quality::run(&args[1..]);
    }
    if !(5..=8).contains(&args.len()) {
        return Err(USAGE.into());
    }
    let engine = args[0].to_str().unwrap_or_default();
    if engine == "gline" && !cfg!(feature = "candidate-a") {
        return Err("gline requires a release build with the candidate-a feature".into());
    }
    if !["gline", "direct"].contains(&engine) {
        return Err(USAGE.into());
    }
    let parse = |index: usize, default| -> Result<usize, Box<dyn std::error::Error>> {
        match args.get(index) {
            Some(value) => Ok(value.to_str().ok_or(USAGE)?.parse()?),
            None => Ok(default),
        }
    };
    let (threads, warmups, repeats) = (parse(5, 4)?, parse(6, 2)?, parse(7, 7)?);
    if threads == 0 || warmups == 0 || repeats < 2 {
        return Err("threads and warmups must be positive, repeats must be at least two".into());
    }
    let root = PathBuf::from(&args[1]);
    let runtime_path = PathBuf::from(&args[2]);
    let verify_start = Instant::now();
    let mut assets = assets::checked_assets(&root)?;
    let runtime = assets::fingerprint(&runtime_path)?;
    if runtime.sha256 != args[3].to_str().ok_or(USAGE)?.to_ascii_lowercase() {
        return Err(InferenceError::InvalidAsset.into());
    }
    assets.insert("onnxruntime".into(), runtime);
    let asset_verification_ms = ms(verify_start);
    let runtime_path = runtime_path
        .canonicalize()
        .map_err(|_| InferenceError::InvalidAsset)?;
    let protocol: Protocol = serde_json::from_str(PROTOCOL)?;
    let cases: Vec<Case> = serde_json::from_str(DATASET)?;
    let init = Instant::now();
    init_runtime(&runtime_path)?;
    let mut detector: Box<dyn InferenceEngine> = match engine {
        #[cfg(feature = "candidate-a")]
        "gline" => Box::new(adapters::Gline::load(
            &root,
            threads,
            protocol.max_words,
            protocol.max_span_width,
            protocol.threshold,
        )?),
        _ => Box::new(adapters::Direct::load(
            &root,
            threads,
            protocol.max_words,
            protocol.max_span_width,
        )?),
    };
    let init_ms = ms(init);
    let first = Instant::now();
    infer_document(&mut *detector, &cases[0].text, &protocol)?;
    let first_ms = ms(first);

    let mut records = Vec::new();
    for case in cases {
        for _ in 0..warmups {
            infer_document(&mut *detector, &case.text, &protocol)?;
        }
        let mut samples_ms = Vec::with_capacity(repeats);
        let mut spans = Vec::new();
        let mut chunks = 0;
        for _ in 0..repeats {
            let start = Instant::now();
            (spans, chunks) = infer_document(&mut *detector, &case.text, &protocol)?;
            samples_ms.push(ms(start));
        }
        records.push(Record {
            id: case.id,
            bytes: case.text.len(),
            chunks,
            spans,
            samples_ms,
        });
    }
    let report = Report {
        engine: engine.to_string(),
        target: format!("{}-{}", env::consts::OS, env::consts::ARCH),
        cpu: cpu_name(),
        os_version: fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|v| v.trim().to_owned()),
        ort_build: ort::info(),
        threads,
        warmups,
        repeats,
        asset_verification_ms,
        init_ms,
        first_ms,
        peak_rss_bytes: peak_rss_bytes(),
        executable_bytes: fs::metadata(env::current_exe()?)?.len(),
        assets,
        cases: records,
    };
    let output = fs::File::create(&args[4])?;
    serde_json::to_writer_pretty(output, &report)?;
    Ok(())
}

fn init_runtime(path: &std::path::Path) -> Result<(), InferenceError> {
    // The path has already been verified; ort's loader may panic on an ABI error.
    std::panic::catch_unwind(|| {
        ort::init_from(path.to_str().ok_or(InferenceError::InvalidAsset)?)
            .with_telemetry(false)
            .commit()
            .map_err(|_| InferenceError::Initialization)
    })
    .map_err(|_| InferenceError::Initialization)??;
    Ok(())
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn infer_document(
    detector: &mut dyn InferenceEngine,
    text: &str,
    protocol: &Protocol,
) -> Result<(Vec<EntitySpan>, usize), InferenceError> {
    let chunks = chunks::chunks(text, protocol.chunk_characters);
    let mut output = Vec::new();
    for chunk in &chunks {
        let input = &text[chunk.clone()];
        for mut span in detector.infer(InferenceInput {
            text: input,
            labels: &protocol.labels,
            threshold: protocol.threshold,
        })? {
            span.surface(input)?;
            if !protocol.labels.contains(&span.label) {
                return Err(InferenceError::InvalidOutput);
            }
            span.start += chunk.start;
            span.end += chunk.start;
            output.push(span);
        }
    }
    output.sort_by(|a, b| (a.start, a.end, &a.label).cmp(&(b.start, b.end, &b.label)));
    Ok((output, chunks.len()))
}

fn cpu_name() -> Option<String> {
    if let Ok(info) = fs::read_to_string("/proc/cpuinfo") {
        return info.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "model name").then(|| value.trim().to_owned())
        });
    }
    env::var("PROCESSOR_IDENTIFIER").ok()
}

#[cfg(not(windows))]
fn peak_rss_bytes() -> Option<u64> {
    fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmHWM:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        })
}

#[cfg(windows)]
fn peak_rss_bytes() -> Option<u64> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    // The output structure is zero-initialized and valid for the duration of the Win32 call.
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = zeroed();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        counters.cb = size;
        (GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) != 0)
            .then_some(counters.PeakWorkingSetSize as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the verified external checkpoint and native runtime"]
    fn real_graph_restores_the_combining_mark_span_offsets() {
        let root = PathBuf::from(env::var_os("GLINER_M2_ASSETS").unwrap());
        let runtime = PathBuf::from(env::var_os("GLINER_M2_ORT").unwrap());
        assert!(assets::checked_assets(&root).is_ok());
        let runtime_hash = assets::fingerprint(&runtime).unwrap().sha256;
        assert_eq!(runtime_hash, env::var("GLINER_M2_ORT_SHA256").unwrap());
        ort::init_from(runtime.canonicalize().unwrap().to_str().unwrap())
            .with_telemetry(false)
            .commit()
            .unwrap();
        let protocol: Protocol = serde_json::from_str(PROTOCOL).unwrap();
        let cases: Vec<Case> = serde_json::from_str(DATASET).unwrap();
        let nfd = cases.iter().find(|case| case.id == "nfd").unwrap();
        let mut engine =
            adapters::Direct::load(&root, 4, protocol.max_words, protocol.max_span_width).unwrap();
        let (result, count) = infer_document(&mut engine, &nfd.text, &protocol).unwrap();
        let span = result
            .iter()
            .find(|span| span.start == 12 && span.end == 28)
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(span.surface(&nfd.text).unwrap(), "E\u{301}lodie Brisval");
        assert_eq!(span.label, "person");
        assert!((span.score - 0.8393359).abs() < 0.001);
        let over_limit = "mot ".repeat(protocol.max_words + 1);
        assert_eq!(
            engine.infer(InferenceInput {
                text: &over_limit,
                labels: &protocol.labels,
                threshold: protocol.threshold
            }),
            Err(InferenceError::InvalidInput)
        );
    }

    #[test]
    fn a_failed_chunk_fails_the_entire_document() {
        struct FailsSecond(bool);
        impl InferenceEngine for FailsSecond {
            fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
                if self.0 {
                    return Err(InferenceError::Execution);
                }
                self.0 = true;
                Ok(vec![EntitySpan {
                    start: 0,
                    end: 2,
                    label: "person".into(),
                    score: 0.8,
                }])
            }
        }
        let protocol = Protocol {
            labels: vec!["person".into()],
            threshold: 0.55,
            chunk_characters: 5,
            max_words: 384,
            max_span_width: 12,
        };
        assert_eq!(
            infer_document(&mut FailsSecond(false), "Éva. Éva.", &protocol),
            Err(InferenceError::Execution)
        );
    }
}
