// Standalone observer of the public, unchanged PseudoCraft preview API.
// Only emits numeric timings / return status, no source path or recognized text.
use anonym_service::ocr_preview::{Document, Reader};
use std::{path::PathBuf, time::Instant};

fn main() -> Result<(), String> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let [models, runtime, pdf] = args.as_slice() else {
        return Err("Usage: native_timing <models> <runtime> <PDF>".into());
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1_000.0;
    let t = Instant::now();
    let mut doc = Document::open(pdf).map_err(|e| format!("{e:?}"))?;
    let open = ms(t);
    let t = Instant::now();
    let mut reader = Reader::load(models, runtime).map_err(|e| format!("{e:?}"))?;
    let init = ms(t);
    let mut timings = Vec::new();
    for _ in 0..4 {
        let t = Instant::now();
        doc.preview(&mut reader, 0).map_err(|e| format!("{e:?}"))?;
        timings.push(ms(t));
    }
    println!("{{\"admission_and_open_ms\":{open:.3},\"session_init_ms\":{init:.3},\"render_ocr_and_encode_ms\":{timings:?}}}");
    Ok(())
}
