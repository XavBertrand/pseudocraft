use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    process::ExitCode,
    sync::Arc,
    time::Instant,
};

use m5b_native_pdf::{MAX_INPUT, extract};

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (path, samples) = match args.as_slice() {
        [path] => (path, None),
        [flag, path] if flag == "--measure" => (path, Some(101)),
        _ => return Err("usage: m5b-native-pdf [--measure] FILE".into()),
    };
    let start = Instant::now();
    let mut bytes = Vec::new();
    File::open(path)?
        .take((MAX_INPUT + 1) as u64)
        .read_to_end(&mut bytes)?;
    let bytes = Arc::new(bytes);
    let extraction_start = Instant::now();
    let projection = match extract(bytes.clone()) {
        Ok(projection) => projection,
        Err(refusal) => {
            serde_json::to_writer(io::stderr(), &refusal)?;
            eprintln!();
            return Ok(ExitCode::from(2));
        }
    };
    let first_extract_us = extraction_start.elapsed().as_micros();
    if let Some(samples) = samples {
        let first_with_read_us = start.elapsed().as_micros();
        let mut warm = Vec::with_capacity(samples);
        for _ in 0..samples {
            let time = Instant::now();
            let next = extract(bytes.clone()).map_err(|error| format!("{error:?}"))?;
            warm.push(time.elapsed().as_micros());
            if next != projection {
                return Err("projection changed between runs".into());
            }
        }
        warm.sort_unstable();
        println!(
            "{}",
            serde_json::json!({
                "first_with_read_us": first_with_read_us,
                "first_extract_us": first_extract_us,
                "warm_median_us": warm[samples / 2],
                "warm_samples": samples,
            })
        );
    } else {
        let mut out = io::stdout().lock();
        serde_json::to_writer_pretty(&mut out, &projection)?;
        writeln!(out)?;
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
