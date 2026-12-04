//! Research-only OCR of one bounded, supervised PDFium P5 frame on stdin.
//! No decoded pixel or recognized text is ever printed, including on failure.
use anonym_service::ocr_preview::{Reader, compat_research::Frame, orientation::QuarterTurn};
use serde::Deserialize;
use serde_json::json;
use std::{io::Read, path::PathBuf, time::Instant};
use unicode_normalization::UnicodeNormalization;

#[derive(Deserialize)]
#[serde(untagged)]
enum Truth {
    List(Vec<String>),
    Fixture { fields: Vec<String> },
}

fn normal(text: &str) -> String {
    text.nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn field_count(reference: &[String], text: &str) -> usize {
    let text = normal(text);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    reference
        .iter()
        .filter(|field| {
            let field = normal(field);
            if field.is_empty() {
                return false;
            }
            text.match_indices(&field).any(|(start, hit)| {
                !text[..start].chars().next_back().is_some_and(is_word)
                    && !text[start + hit.len()..]
                        .chars()
                        .next()
                        .is_some_and(is_word)
            })
        })
        .count()
}

fn run() -> Result<serde_json::Value, &'static str> {
    let mut manual = None;
    let mut truth = None;
    let mut paths = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--rotation" && manual.is_none() {
            manual = Some(
                args.next()
                    .and_then(|x| x.to_str().and_then(|s| s.parse::<u16>().ok()))
                    .and_then(|n| QuarterTurn::try_from(n).ok())
                    .ok_or("usage")?,
            );
        } else if arg == "--synthetic-fields" && truth.is_none() {
            let file = std::fs::File::open(args.next().ok_or("usage")?).map_err(|_| "truth")?;
            let mut bytes = Vec::new();
            file.take(65_537)
                .read_to_end(&mut bytes)
                .map_err(|_| "truth")?;
            if bytes.len() > 65_536 {
                return Err("truth");
            }
            let fields = match serde_json::from_slice::<Truth>(&bytes).map_err(|_| "truth")? {
                Truth::List(fields) | Truth::Fixture { fields } => fields,
            };
            if fields.len() > 128 || fields.iter().any(|f| f.len() > 512 || f.trim().is_empty()) {
                return Err("truth");
            }
            truth = Some(fields);
        } else {
            paths.push(PathBuf::from(arg));
            if paths.len() > 2 {
                return Err("usage");
            }
        }
    }
    let [models, runtime] = paths.as_slice() else {
        return Err("usage");
    };
    let frame = Frame::read(std::io::stdin().lock()).map_err(|_| "frame")?;
    let [width, height] = frame.dimensions();
    let start = Instant::now();
    let mut reader = Reader::load(models, runtime).map_err(|_| "models")?;
    let model_init_ms = start.elapsed().as_secs_f64() * 1_000.0;
    let start = Instant::now();
    let page = reader
        .recognize_worker_frame(frame, manual)
        .map_err(|_| "recognition")?;
    let recognition_ms = start.elapsed().as_secs_f64() * 1_000.0;
    let mut result = json!({
        "status": "needsReview",
        "width": width,
        "height": height,
        "orientation": page.orientation,
        "layout": page.structure.layout,
        "coverage": page.structure.coverage,
        "notices": page.structure.notices,
        "lineCount": page.structure.lines.len(),
        "nonemptyLines": page.structure.lines.iter().filter(|l| !l.text.trim().is_empty()).count(),
        "modelInitMs": model_init_ms,
        "recognitionMs": recognition_ms,
    });
    if let Some(fields) = truth {
        result["fieldsExact"] = json!(field_count(&fields, &page.structure.text));
        result["fieldsTotal"] = json!(fields.len());
    }
    Ok(result)
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(result) => {
            println!("{result}");
            std::process::ExitCode::SUCCESS
        }
        Err(code) => {
            println!("{}", json!({"status":"notProcessed", "code":code}));
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_field_matching_preserves_case_and_has_word_boundaries() {
        let fields = vec![
            "Éloïse Martin".to_string(),
            "AB42".to_string(),
            "XYZ".to_string(),
        ];
        assert_eq!(
            field_count(&fields, "E\u{301}loïse\tMartin ; CAB42, xyz"),
            1
        );
        assert_eq!(field_count(&fields, "Éloïse Martin (AB42) et XYZ."), 3);
    }
}
