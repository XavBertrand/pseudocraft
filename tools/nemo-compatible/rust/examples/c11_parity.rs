//! CPython-to-ONNX exact range/label parity, scores within fixed tolerances.
use nemo_gliner2_qualification::{c11_boundary::BoundaryRuntime, prepare::Result};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    schema: u8,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    text: String,
    labels: Vec<String>,
    threshold: f32,
    expected: Vec<Mention>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mention {
    start: usize,
    end: usize,
    label: String,
    score: f32,
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mut parsed = BTreeMap::new();
    while let Some(flag) = args.next() {
        let flag = flag.to_str().ok_or("invalid flag")?.to_owned();
        if !matches!(flag.as_str(), "--pack" | "--reference" | "--ort")
            || parsed
                .insert(flag, PathBuf::from(args.next().ok_or("missing value")?))
                .is_some()
        {
            return Err("unsupported or duplicate command flag".into());
        }
    }
    let pack = parsed.remove("--pack").ok_or("missing --pack")?;
    let reference = parsed.remove("--reference").ok_or("missing --reference")?;
    let ort = parsed
        .remove("--ort")
        .or_else(|| std::env::var_os("ORT_DYLIB_PATH").map(PathBuf::from))
        .ok_or("missing --ort / ORT_DYLIB_PATH")?;
    ort::init_from(ort.to_str().ok_or("invalid ORT path")?)
        .with_telemetry(false)
        .commit()?;
    if fs::metadata(&reference)?.len() > 2_000_000 {
        return Err("C11 reference file too large".into());
    }
    let reference: Reference = serde_json::from_slice(&fs::read(reference)?)?;
    if reference.schema != 1 || !(3..=128).contains(&reference.cases.len()) {
        return Err("unsupported or insufficient C11 reference suite".into());
    }
    if !reference.cases.iter().any(|case| !case.expected.is_empty())
        || !reference.cases.iter().any(|case| !case.text.is_ascii())
        || !reference.cases.iter().any(|case| case.labels.len() >= 8)
    {
        return Err("C11 reference suite has no positive, Unicode or multi-query evidence".into());
    }
    let mut runtime = BoundaryRuntime::from_initialized_path(&pack)?;
    let mut count = 0;
    for (i, case) in reference.cases.iter().enumerate() {
        let mut expected = BTreeMap::new();
        for row in &case.expected {
            if row.start >= row.end
                || case.text.get(row.start..row.end).is_none()
                || !row.score.is_finite()
                || !(0.0..=1.0).contains(&row.score)
                || expected
                    .insert((row.start, row.end, row.label.as_str()), row.score)
                    .is_some()
            {
                return Err(format!("invalid C11 case {}", i + 1).into());
            }
        }
        let actual = runtime
            .extract(&case.text, &case.labels, case.threshold)
            .map_err(|_| format!("C11 execution failed on case {}", i + 1))?;
        if expected.len() != actual.len() {
            return Err(format!(
                "C11 case {} count differs: {} vs {}",
                i + 1,
                expected.len(),
                actual.len()
            )
            .into());
        }
        for row in actual.values() {
            let Some(&score) = expected.get(&(row.utf8[0], row.utf8[1], row.label.as_str())) else {
                return Err(format!("C11 case {} label or UTF-8 span differs", i + 1).into());
            };
            if (score - row.score).abs() > 1e-4 + score.abs() * 1e-4 {
                return Err(format!("C11 case {} score differs", i + 1).into());
            }
            count += 1;
        }
    }
    println!(
        "C11 exact label/UTF-8 parity: {} cases, {} mentions",
        reference.cases.len(),
        count
    );
    Ok(())
}
fn main() -> std::process::ExitCode {
    if run().is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        // Inputs can be private. Do not send model or source data to logs.
        eprintln!("C11 parity not qualified");
        std::process::ExitCode::FAILURE
    }
}
