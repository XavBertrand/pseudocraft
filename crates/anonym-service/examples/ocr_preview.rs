//! Native OCR smoke test. Default output includes text: use only synthetic
//! documents unless selecting the content-free --stats / --admission-only modes.
#[cfg(feature = "ocr-preview")]
fn main() -> Result<(), String> {
    use anonym_service::ocr_preview::{Coverage, Document, Reader};
    use std::{path::PathBuf, time::Instant};

    let mut args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let stat = args.first().is_some_and(|s| s.as_os_str() == "--stats");
    let admission = args
        .first()
        .is_some_and(|s| s.as_os_str() == "--admission-only");
    if stat || admission {
        args.remove(0);
    }
    let [models, runtime, pdf] = args.as_slice() else {
        return Err(
            "Usage: ocr_preview [--stats|--admission-only] <models> <runtime> <PDF>".into(),
        );
    };
    let start = Instant::now();
    let mut document = Document::open(pdf).map_err(|e| format!("{e:?}"))?;
    if admission {
        println!("{}", serde_json::json!({"pageCount":document.page_count()}));
        return Ok(());
    }
    let mut engine = Reader::load(models, runtime).map_err(|e| format!("{e:?}"))?;
    for index in 0..document.page_count() {
        let start = Instant::now();
        let page = document
            .preview(&mut engine, index)
            .map_err(|e| format!("{e:?}"))?;
        let mut fields = serde_json::json!({
            "page":index+1, "kind":page.page_kind, "coverage":page.coverage,
            "rotation":page.orientation, "layout":page.structure.layout, "notices":page.notices,
            "lineCount":page.lines.len(),
            "nonemptyLines":page.lines.iter().filter(|l| !l.text.trim().is_empty()).count(),
            "nativeLines":page.structure.lines.iter().filter(|l| l.source == anonym_service::ocr_preview::structure::Source::Native).count(),
            "needsReview":matches!(page.coverage,Coverage::NeedsReview),
            "ms":start.elapsed().as_secs_f64()*1000.0,
        });
        if !stat {
            fields["tableCandidate"] = serde_json::json!(&page.structure.table_candidate);
            fields["lines"] = serde_json::json!(
                page.lines
                    .iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>()
            );
        }
        println!("{fields}");
    }
    eprintln!("{} ms", start.elapsed().as_millis());
    Ok(())
}

#[cfg(not(feature = "ocr-preview"))]
fn main() {
    eprintln!("Pass --features ocr-preview.");
}
