//! Research-only adapter for generated synthetic frames and TXT. It emits
//! recognized text, so never use it with confidential material.
use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{ReviewDecision, TxtSession},
};
use anonym_service::ocr_preview::{Reader, compat_research::Frame, orientation::QuarterTurn};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
    time::Instant,
};

const INPUT_LIMIT: u64 = 1024 * 1024;

#[cfg(target_os = "linux")]
fn cpu_ms() -> Option<f64> {
    // ISO C clock() is process CPU time. POSIX specifies 1,000,000 ticks/s.
    unsafe extern "C" {
        fn clock() -> std::ffi::c_long;
    }
    let ticks = unsafe { clock() };
    (ticks >= 0).then_some(ticks as f64 / 1000.0)
}

#[cfg(not(target_os = "linux"))]
fn cpu_ms() -> Option<f64> {
    None
}

#[cfg(target_os = "linux")]
fn peak_rss_kib() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(not(target_os = "linux"))]
fn peak_rss_kib() -> Option<u64> {
    None
}

fn read_frame(reader: &mut Reader, path: &Path, upright: bool) -> Value {
    let start = Instant::now();
    let cpu_start = cpu_ms();
    let Ok(frame) = File::open(path)
        .map_err(|_| ())
        .and_then(|file| Frame::read(file).map_err(|_| ()))
    else {
        return json!({"status":"error","error":"frame"});
    };
    let [width, height] = frame.dimensions();
    let manual = upright.then_some(QuarterTurn::Deg0);
    let Ok(result) = reader.recognize_worker_frame(frame, manual) else {
        return json!({"status":"error","error":"recognition","width":width,"height":height});
    };
    let cpu = cpu_start
        .zip(cpu_ms())
        .map(|(before, after)| after - before);
    json!({
        "status":"ok",
        "width":width,
        "height":height,
        "orientation":result.orientation,
        "lines":result.structure.lines,
        "text":result.structure.text,
        "layout":result.structure.layout,
        "coverage":result.structure.coverage,
        "notices":result.structure.notices,
        "wallMs":start.elapsed().as_secs_f64()*1000.0,
        "cpuMs":cpu,
        "peakRssKiB":peak_rss_kib(),
    })
}

struct RulesOnly;

impl InferenceEngine for RulesOnly {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(Vec::new())
    }
}

fn roundtrip() -> Result<Value, &'static str> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(INPUT_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "input")?;
    if bytes.len() as u64 > INPUT_LIMIT || bytes.starts_with(b"\xef\xbb\xbf") {
        return Err("input");
    }
    let source = std::str::from_utf8(&bytes).map_err(|_| "input")?;
    let mut session = TxtSession::with_seed([113; 32]);
    let mut report = session
        .detect(&bytes, &mut RulesOnly)
        .map_err(|_| "detect")?;
    let plan = session
        .prepare_review(&bytes, &mut report)
        .map_err(|_| "review")?;
    let known = report.clone();
    report
        .resolve_export_review(
            &bytes,
            &plan,
            &vec![ReviewDecision::Automatic; plan.pending.len()],
            &known,
        )
        .map_err(|_| "export_guard")?;
    let result = session.rewrite(&bytes, report).map_err(|_| "rewrite")?;
    let output = std::str::from_utf8(&result.bytes).map_err(|_| "encoding")?;
    let restored = result.restore(output);
    if restored.plain_text != source || restored.restored_count != result.substitution_count {
        return Err("roundtrip");
    }
    let (mut original_at, mut output_at) = (0, 0);
    let mut spans = Vec::new();
    for segment in restored.segments {
        let rendered = segment
            .original_pseudonym
            .as_deref()
            .unwrap_or(&segment.text);
        let original_end = original_at + segment.text.len();
        let output_end = output_at + rendered.len();
        if source.get(original_at..original_end) != Some(segment.text.as_str())
            || output.get(output_at..output_end) != Some(rendered)
        {
            return Err("offsets");
        }
        if segment.is_restored {
            spans.push(json!({
                "source":[original_at,original_end],
                "output":[output_at,output_end],
            }));
        }
        original_at = original_end;
        output_at = output_end;
    }
    if original_at != source.len() || output_at != output.len() {
        return Err("offsets");
    }
    Ok(json!({
        "status":"ok",
        "exact":true,
        "text":output,
        "substitutions":result.substitution_count,
        "spans":spans,
    }))
}

fn emit(out: &mut impl Write, value: &Value) -> Result<(), ()> {
    serde_json::to_writer(&mut *out, value).map_err(|_| ())?;
    writeln!(out).map_err(|_| ())?;
    out.flush().map_err(|_| ())
}

fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut out = io::stdout().lock();
    if args.len() == 1 && args[0] == "roundtrip" {
        return match roundtrip() {
            Ok(value) if emit(&mut out, &value).is_ok() => ExitCode::SUCCESS,
            Ok(_) => ExitCode::FAILURE,
            Err(error) => {
                let _ = emit(&mut out, &json!({"status":"error","error":error}));
                ExitCode::FAILURE
            }
        };
    }
    let upright = args.first().is_some_and(|arg| arg == "--upright");
    if upright {
        args.remove(0);
    }
    let [models, runtime, frames @ ..] = args.as_slice() else {
        eprintln!(
            "usage: reader [--upright] MODELS ORT frame.pgm [frame2.pgm...] | reader roundtrip"
        );
        return ExitCode::FAILURE;
    };
    if frames.is_empty() {
        eprintln!("no frames");
        return ExitCode::FAILURE;
    }
    let init = Instant::now();
    let Ok(mut reader) = Reader::load(Path::new(models), Path::new(runtime)) else {
        for _ in frames {
            if emit(&mut out, &json!({"status":"error","error":"models"})).is_err() {
                break;
            }
        }
        return ExitCode::FAILURE;
    };
    let init_ms = init.elapsed().as_secs_f64() * 1000.0;
    for (index, frame) in frames.iter().enumerate() {
        let mut value = read_frame(&mut reader, Path::new(frame), upright);
        if index == 0 {
            value["modelInitMs"] = json!(init_ms);
        }
        if emit(&mut out, &value).is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
