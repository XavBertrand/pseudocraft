//! Native OCR smoke test. Use only a synthetic input whose text may be printed.
#[cfg(feature = "ocr-preview")]
fn main() -> Result<(), String> {
    use anonym_service::ocr_preview::{Document, Reader};
    use std::{path::PathBuf, time::Instant};

    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let [models, runtime, pdf] = args.as_slice() else {
        return Err("Usage on synthetic files: ocr_preview <models> <runtime> <PDF>".into());
    };
    let start = Instant::now();
    let mut document = Document::open(pdf).map_err(|e| format!("{e:?}"))?;
    let mut engine = Reader::load(models, runtime).map_err(|e| format!("{e:?}"))?;
    let mut index = 0;
    loop {
        let page = document
            .preview(&mut engine, index)
            .map_err(|e| format!("{e:?}"))?;
        let texts: Vec<_> = page.lines.iter().map(|line| line.text.as_str()).collect();
        println!(
            "{}",
            serde_json::json!({"page":page.page + 1, "lines":texts})
        );
        index += 1;
        if index >= page.page_count {
            break;
        }
    }
    eprintln!("{} ms", start.elapsed().as_millis());
    Ok(())
}

#[cfg(not(feature = "ocr-preview"))]
fn main() {
    eprintln!("Pass --features ocr-preview.");
}
