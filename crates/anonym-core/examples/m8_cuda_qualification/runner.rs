//! Development-only qualification probe derived from the independent pinned M8 A/B/C probe.
//! This example does not run from the app or alter its benchmark.
use anonym_core::inference::{
    device::{DevicePreference, InferenceRole},
    ort_session::{configure_cpu, configure_cuda, device_status},
};
use anonym_core::{
    inference::{InferenceEngine, direct::ProductionModel},
    txt::{ByteSpan, Category, DetectionReport, ReviewPlan, TxtError, TxtSession},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write as _,
    path::Path,
    process::ExitCode,
    time::Instant,
};

#[derive(Deserialize)]
struct Corpus {
    partition: String,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    id: String,
    kind: String,
    text: String,
    targets: Vec<Target>,
    preserve: Vec<ByteSpan>,
}
#[derive(Deserialize)]
struct Target {
    span: ByteSpan,
    category: Category,
    critical: bool,
    identity: Option<String>,
}

trait Advice {
    fn report(
        &self,
        source: &str,
        detection: &DetectionReport,
        plan: &ReviewPlan,
        latency: &mut BTreeMap<&'static str, f64>,
    ) -> Value;
}

#[cfg(feature = "local-llm")]
mod local {
    use super::*;
    use anonym_core::txt::{
        augmentation::augment_text_progressive,
        contextual::{LocalContextualValidator, advise_review_progressive},
    };
    impl Advice for LocalContextualValidator {
        fn report(
            &self,
            source: &str,
            detection: &DetectionReport,
            plan: &ReviewPlan,
            latency: &mut BTreeMap<&'static str, f64>,
        ) -> Value {
            let when = Instant::now();
            let validation =
                advise_review_progressive(self, source, plan, usize::MAX, &|| false, &mut |_| {});
            latency.insert("validator", ms(when));
            let vp = validation.progress;
            let validation_reason = match () {
                _ if vp.eligible == 0 => "no_eligible_occurrences",
                _ if vp.cancelled => "cancelled",
                _ if vp.budget_reached => "budget_reached",
                _ if vp.invalid != 0 && vp.unexamined != 0 => "invalid_and_unexamined",
                _ if vp.invalid != 0 => "invalid_responses",
                _ if vp.unexamined != 0 => "unqueryable",
                _ => "all_eligible_examined",
            };
            let when = Instant::now();
            let raw = augment_text_progressive(self, source, usize::MAX, &|| false, &mut |_| {});
            let advice = detection.advise_local_augmentation(source.as_bytes(), &raw);
            latency.insert("augmentation", ms(when));
            let augmentation = match advice {
                Ok(a) => {
                    let p = a.progress;
                    let reason = match () {
                        _ if p.cancelled => "cancelled",
                        _ if p.window_limit_reached => "budget_reached",
                        _ if p.failed_windows != 0 => "window_failed",
                        _ if p.source_bytes == 0 => "empty_source",
                        _ if p.covered_bytes == p.source_bytes => "all_source_bytes_examined",
                        _ => "source_not_fully_examined",
                    };
                    json!({"total_windows":p.total_windows,"examined_windows":p.examined_windows,
                       "failed_windows":p.failed_windows,"unexamined_windows":p.unexamined_windows,
                       "source_bytes":p.source_bytes,"covered_bytes":p.covered_bytes,
                       "suggestions":a.suggestions,"withheld_conflicts":a.withheld_conflicts,
                       "coverage_reason":reason})
                }
                Err(_) => json!({"coverage_reason":"advice_scope_rejected"}),
            };
            json!({"validator":{"eligible":vp.eligible,"examined":vp.examined,"abstentions":vp.abstentions,
                    "invalid":vp.invalid,"unexamined":vp.unexamined,"batches":vp.processed_batches,
                    "suggestions":validation.suggestions,"coverage_reason":validation_reason},
                   "augmentation":augmentation})
        }
    }
    pub(super) fn load(
        path: &Path,
        worker: Option<&Path>,
    ) -> Result<LocalContextualValidator, &'static str> {
        worker
            .map_or_else(
                || LocalContextualValidator::load(path),
                |tool| LocalContextualValidator::load_cuda_worker(path, tool, 4 * (1 << 30)),
            )
            .map_err(|_| "pinned Qwen cannot load")
    }
}
fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}
fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}
fn covers(span: ByteSpan, spans: impl Iterator<Item = ByteSpan>) -> bool {
    let mut end = span.start;
    for r in spans {
        if r.start <= end && r.end > end {
            end = r.end;
        }
    }
    end >= span.end
}
fn status(error: TxtError) -> &'static str {
    match error {
        TxtError::ReviewRequired | TxtError::IdentityConflict => "review_required",
        TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive => "guard_blocked",
        _ => "error",
    }
}
fn restore_write(dir: &Path, id: &str, source: &[u8]) -> std::io::Result<Vec<u8>> {
    let path = dir.join(format!("{id}.txt"));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)?;
    let result = file.write_all(source).and_then(|()| file.sync_all());
    drop(file);
    let read = result.and_then(|()| fs::read(&path));
    fs::remove_file(path)?;
    read
}
fn score_identities(targets: &[Target], group: &[Option<usize>]) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for (i, a) in targets.iter().enumerate() {
        let Some(owner) = &a.identity else {
            if a.category == Category::Person {
                *counts.entry("ambiguous_reference").or_default() += 1;
            }
            continue;
        };
        for (j, b) in targets.iter().enumerate().skip(i + 1) {
            let Some(other) = &b.identity else {
                continue;
            };
            let same = owner == other;
            *counts
                .entry(if same {
                    "same_reference"
                } else {
                    "distinct_reference"
                })
                .or_default() += 1;
            let key = match (same, group[i].zip(group[j]).map(|(x, y)| x == y)) {
                (true, Some(true)) => "correct_group",
                (false, Some(false)) => "correct_non_group",
                (true, Some(false)) => "false_separation",
                (false, Some(true)) => "false_fusion",
                (true, None) => "abstained_same",
                (false, None) => "abstained_distinct",
            };
            *counts.entry(key).or_default() += 1;
        }
    }
    counts
}

fn assess(
    case: &Case,
    engine: &mut dyn InferenceEngine,
    advice: Option<&dyn Advice>,
    written: &Path,
) -> Value {
    let mut row = json!({"id":case.id,"genre":case.kind,"status":"error","written_sha256":null,
        "raw_pending":null,"prepared_pending":null,"exact_restore":null,"preserve_hits":null,
        "preserve":case.preserve.len(),"advisory":null,"predictions":{},
        "identity":score_identities(&case.targets,&vec![None;case.targets.len()]),"latency_ms":{},
        "occurrences":case.targets.iter().map(|t| json!({"span":t.span,"category":t.category,"critical":t.critical,
                        "exact_detection":false,"actual_coverage":null,"residual":null})).collect::<Vec<_>>()});
    let source = case.text.as_str();
    let input = source.as_bytes();
    let mut latency = BTreeMap::new();
    let mut session = TxtSession::with_seed([0x31; 32]);
    let when = Instant::now();
    let report = session.detect(input, engine);
    latency.insert("detection", ms(when));
    let export = (|| -> Result<(), &'static str> {
        let report = report.map_err(status)?;
        row["raw_pending"] = json!(report.identifier_reviews().len());
        let predictions: BTreeSet<_> = report
            .entities
            .iter()
            .map(|e| (e.span(), e.category()))
            .collect();
        row["detection_sha256"] = json!(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&predictions).map_err(|_| "encoding failed")?)
        ));
        let mut totals = BTreeMap::<Category, usize>::new();
        for (_, category) in &predictions {
            *totals.entry(*category).or_default() += 1;
        }
        row["predictions"] = json!(totals);
        for (i, t) in case.targets.iter().enumerate() {
            row["occurrences"][i]["exact_detection"] =
                json!(predictions.contains(&(t.span, t.category)));
        }
        let mut ready = report.clone();
        let when = Instant::now();
        let plan = session.prepare_review(input, &mut ready);
        latency.insert("review_prepare", ms(when));
        let plan = plan.map_err(status)?;
        row["prepared_pending"] = json!(plan.pending.len());
        if let Some(advice) = advice {
            row["advisory"] = advice.report(source, &report, &plan, &mut latency);
        }
        if !plan.pending.is_empty() {
            return Err("review_required");
        }
        let groups: Vec<_> = ready
            .entities
            .iter()
            .zip(&plan.proposed)
            .map(|(e, p)| (e.span(), e.category(), p.group))
            .collect();
        let when = Instant::now();
        let guard = ready.resolve_export_review(input, &plan, &[], &report);
        latency.insert("guard", ms(when));
        row["guard_masks"] = json!(guard.map_err(status)?);
        let final_types: BTreeMap<_, _> = ready
            .entities
            .iter()
            .map(|e| (e.span(), e.category()))
            .collect();
        let when = Instant::now();
        let artifact = session.rewrite(input, ready);
        latency.insert("rewrite", ms(when));
        let artifact = artifact.map_err(status)?;
        let when = Instant::now();
        let bytes = restore_write(written, &case.id, &artifact.bytes).map_err(|_| "error")?;
        latency.insert("file_write_readback", ms(when));
        if bytes != artifact.bytes {
            return Err("error");
        }
        let output = std::str::from_utf8(&bytes).map_err(|_| "error")?;
        row["written_sha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
        let when = Instant::now();
        row["exact_restore"] = json!(
            TxtSession::from_snapshot(session.snapshot()).is_ok_and(|s| s
                .restore(output)
                .plain_text
                .as_bytes()
                == input)
        );
        latency.insert("restore", ms(when));
        let actual: Vec<_> = artifact
            .replacement_spans()
            .iter()
            .filter(|r| {
                source.get(r.source.start..r.source.end) != output.get(r.output.start..r.output.end)
            })
            .collect();
        let preserve_touched: Vec<_> = case
            .preserve
            .iter()
            .copied()
            .filter(|&s| actual.iter().any(|r| overlaps(r.source, s)))
            .collect();
        row["preserve_hits"] = json!(preserve_touched.len());
        row["preserve_spans"] = json!(preserve_touched);
        let mut assigned = Vec::new();
        for (i, t) in case.targets.iter().enumerate() {
            let typed = covers(
                t.span,
                actual
                    .iter()
                    .filter(|r| final_types.get(&r.source) == Some(&t.category))
                    .map(|r| r.source),
            );
            let full = covers(t.span, actual.iter().map(|r| r.source));
            let partial = !full && actual.iter().any(|r| overlaps(r.source, t.span));
            let retained_in_own_replacement =
                regex::RegexBuilder::new(&regex::escape(&source[t.span.start..t.span.end]))
                    .case_insensitive(true)
                    .build()
                    .is_ok_and(|pattern| {
                        actual
                            .iter()
                            .filter(|r| overlaps(r.source, t.span))
                            .any(|r| pattern.is_match(&output[r.output.start..r.output.end]))
                    });
            let residual = !full || retained_in_own_replacement;
            row["occurrences"][i]["actual_coverage"] = json!(if typed {
                "full_typed"
            } else if full {
                "full_any_only"
            } else if partial {
                "partial"
            } else {
                "none"
            });
            row["occurrences"][i]["residual"] = json!(residual);
            assigned.push(if typed && !residual {
                groups
                    .iter()
                    .find(|(s, c, _)| {
                        *c == t.category
                            && s.start <= t.span.start
                            && t.span.end <= s.end
                            && actual.iter().any(|r| {
                                r.source == *s
                                    && !output[r.output.start..r.output.end]
                                        .starts_with("[IDENTITE_A_VERIFIER_")
                            })
                    })
                    .map(|(_, _, g)| *g)
            } else {
                None
            });
        }
        row["identity"] = json!(score_identities(&case.targets, &assigned));
        Ok(())
    })();
    row["status"] = json!(export.err().unwrap_or("exported"));
    row["latency_ms"] = json!(latency);
    row
}

#[cfg(all(windows, target_arch = "x86_64"))]
struct CudaDlls(Vec<*mut std::ffi::c_void>);

#[cfg(all(windows, target_arch = "x86_64"))]
impl CudaDlls {
    fn load(runtime: &Path) -> Result<Self, &'static str> {
        use std::{ffi::c_void, os::windows::ffi::OsStrExt};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        }
        let parent = runtime
            .parent()
            .ok_or("CUDA runtime pack directory is absent")?;
        if !runtime.is_absolute() {
            return Err("CUDA runtime path must be absolute");
        }
        let paths = [
            runtime.to_owned(),
            parent.join("onnxruntime_providers_shared.dll"),
            parent.join("onnxruntime_providers_cuda.dll"),
        ];
        let mut handles = Self(Vec::with_capacity(paths.len()));
        // Limit dependency lookup to the verified pack and System32; don't
        // change the host or process PATH. Hold all handles across inference.
        for path in paths {
            let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: path is absolute and NUL-terminated; hFile is reserved.
            let handle =
                unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), 0x100 | 0x800) };
            if handle.is_null() {
                return Err("verified CUDA dependencies could not be loaded");
            }
            handles.0.push(handle);
        }
        Ok(handles)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl Drop for CudaDlls {
    fn drop(&mut self) {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn FreeLibrary(handle: *mut c_void) -> i32;
        }
        for handle in self.0.drain(..).rev() {
            // SAFETY: each handle was acquired by one successful LoadLibraryExW call.
            unsafe { FreeLibrary(handle) };
        }
    }
}

fn rss() -> Option<u64> {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct C {
            bytes: u32,
            faults: u32,
            peak_ws: usize,
            working: usize,
            peak_paged: usize,
            paged: usize,
            peak_nonpaged: usize,
            nonpaged: usize,
            pagefile: usize,
            peak_pagefile: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut std::ffi::c_void,
                counters: *mut C,
                size: u32,
            ) -> i32;
        }
        let size = std::mem::size_of::<C>() as u32;
        let mut value = C {
            bytes: size,
            faults: 0,
            peak_ws: 0,
            working: 0,
            peak_paged: 0,
            paged: 0,
            peak_nonpaged: 0,
            nonpaged: 0,
            pagefile: 0,
            peak_pagefile: 0,
        };
        // SAFETY: C-layout destination remains live and the current-process pseudo handle needs no closing.
        (unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut value, size) } != 0)
            .then_some(value.peak_ws as u64)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

pub(super) fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("M8 benchmark: {message}");
            ExitCode::FAILURE
        }
    }
}
fn execute() -> Result<(), &'static str> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [
        device,
        corpus,
        model,
        runtime,
        gguf,
        out,
        written,
        cuda_ort,
        qwen_worker,
    ] = args.as_slice()
    else {
        return Err(
            "usage: m8_cuda_qualification cpu|cuda CORPUS GLINER CPU_ORT GGUF REPORT TMP_TXT CUDA_ORT CUDA_QWEN",
        );
    };
    let device = device.to_str().ok_or("invalid requested device")?;
    if !matches!(device, "cpu" | "cuda") {
        return Err("invalid requested device");
    }
    let bytes = fs::read(corpus).map_err(|_| "cannot read corpus")?;
    let data: Corpus = serde_json::from_slice(&bytes).map_err(|_| "malformed corpus")?;
    let mut ids = BTreeSet::new();
    if data.cases.is_empty()
        || data.partition != "development"
        || data.cases.iter().any(|c| {
            c.id.is_empty()
                || c.id.len() > 40
                || !c.id.contains('-')
                || !c.id.bytes().all(|v| v.is_ascii_alphanumeric() || v == b'-')
                || !ids.insert(&c.id)
                || c.targets
                    .iter()
                    .map(|t| t.span)
                    .chain(c.preserve.iter().copied())
                    .any(|s| s.start >= s.end || c.text.get(s.start..s.end).is_none())
        })
    {
        return Err("invalid public corpus, document identifier or span");
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    let _dlls = (device == "cuda")
        .then(|| CudaDlls::load(Path::new(cuda_ort)))
        .transpose()?;
    let selected = if device == "cuda" {
        configure_cuda(
            Path::new(cuda_ort).to_owned(),
            0,
            3 * (1 << 30),
            DevicePreference::Auto,
        )
    } else {
        configure_cpu(DevicePreference::Cpu, None)
    };
    if !selected {
        return Err("could not configure the requested ORT runtime");
    }
    let when = Instant::now();
    let mut engine = ProductionModel::load(Path::new(model), Path::new(runtime))
        .map_err(|_| "pinned ONNX or ORT cannot load")?;
    let onnx = ms(when);
    let when = Instant::now();
    let advice = local::load(
        Path::new(gguf),
        (device == "cuda").then_some(Path::new(qwen_worker)),
    )?;
    let gguf = ms(when);
    let rows: Vec<_> = data
        .cases
        .iter()
        .map(|c| assess(c, &mut engine, Some(&advice), Path::new(written)))
        .collect();
    let peak = rss();
    if cfg!(target_os = "windows") && peak.is_none() {
        return Err("Windows working-set reading failed");
    }
    let ort = device_status(InferenceRole::Gliner);
    let qwen = advice.backend_status();
    let result = json!({"requested":device,"backends":{"onnx_gliner":ort.used,"qwen":qwen.used},
        "device_status":{"onnx_gliner":ort,"qwen":qwen},"partition":data.partition,"os":std::env::consts::OS,"optimized":!cfg!(debug_assertions),
        "corpus_sha256":format!("{:x}",Sha256::digest(bytes)),"onnx_load_ms":onnx,"gguf_load_ms":gguf,"peak_rss_bytes":peak,"rows":rows});
    let encoded = serde_json::to_vec_pretty(&result).map_err(|_| "encoding failed")?;
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(out)
        .and_then(|mut f| f.write_all(&encoded))
        .map_err(|_| "cannot create new output")
}
