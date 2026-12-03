#![forbid(unsafe_code)]

//! Isolated, synthetic-only OCR benchmark. No production input or export.

use pdfcraft_ocr::{
    DETECTION_MODEL, DETECTION_MODEL_SHA256, Ocr, RECOGNITION_MODEL, RECOGNITION_MODEL_SHA256,
};
use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind, text::TextFilter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

mod paddle;
mod targeted;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const DPI: u32 = 200;
const RUNS: usize = 3;
const MAX_INPUT: usize = 1024 * 1024;
const MAX_PIXELS: usize = 5_000_000;
const MAX_TEXT: u64 = 8192;
const TIMEOUT: Duration = Duration::from_secs(30);
const FRA_SHA: &str = "ced037562e8c80c13122dece28dd477d399af80911a28791a66a63ac1e3445ca";
const CORPUS: [&str; 5] = [
    "scan-clean",
    "scan-degraded",
    "scan-sideways",
    "page-mixed",
    "document-mixed",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    name: String,
    sha256: String,
    pages: Vec<Oracle>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Oracle {
    kind: PageKind,
    reference: String,
    fields: BTreeMap<String, String>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum PageKind {
    Scan,
    Native,
    Mixed,
}

#[derive(Debug, Serialize)]
struct Score {
    character_errors: usize,
    reference_characters: usize,
    word_errors: usize,
    reference_words: usize,
    exact_fields: BTreeMap<String, bool>,
    identifiers_after_space_removal: BTreeMap<String, bool>,
    median_ms: f64,
    nonempty: bool,
}
#[derive(Debug, Serialize)]
struct PageScore {
    fixture: String,
    page: usize,
    kind: PageKind,
    native_glyphs: usize,
    raster_size: [u32; 2],
    raster_ms: f64,
    ocrs: Score,
    tesseract_fra: Score,
    #[serde(skip_serializing_if = "Option::is_none")]
    targeted: Option<targeted::Evaluation>,
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > max {
        return Err("invalid resource size".into());
    }
    Ok(bytes)
}
fn asset(dir: &Path, name: &str, digest: &str) -> Result<Vec<u8>> {
    let bytes = read(&dir.join(name), 20 * 1024 * 1024)?;
    if sha(&bytes) != digest {
        return Err(format!("asset hash mismatch: {name}").into());
    }
    Ok(bytes)
}
fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn distance<T: PartialEq>(reference: &[T], actual: &[T]) -> usize {
    let mut previous: Vec<_> = (0..=actual.len()).collect();
    let mut row = previous.clone();
    for (i, expected) in reference.iter().enumerate() {
        row[0] = i + 1;
        for (j, observed) in actual.iter().enumerate() {
            row[j + 1] = (previous[j + 1] + 1)
                .min(row[j] + 1)
                .min(previous[j] + usize::from(expected != observed));
        }
        std::mem::swap(&mut previous, &mut row);
    }
    previous[actual.len()]
}
fn measure(oracle: &Oracle, actual: &str, median_ms: f64) -> Score {
    let words_ref: Vec<_> = oracle.reference.split_whitespace().collect();
    let words_actual: Vec<_> = actual.split_whitespace().collect();
    let ref_chars: Vec<_> = words_ref.join(" ").chars().collect();
    let actual_chars: Vec<_> = words_actual.join(" ").chars().collect();
    let exact_fields = oracle
        .fields
        .iter()
        .map(|(name, value)| {
            let tokens: Vec<_> = value.split_whitespace().collect();
            let found =
                !tokens.is_empty() && words_actual.windows(tokens.len()).any(|w| w == tokens);
            (name.clone(), found)
        })
        .collect();
    // Diagnostic only: a different grouping is distinguishable from digits
    // actually lost or changed. Require the complete value in its labeled line.
    let compact = |text: &str| text.split_whitespace().collect::<String>();
    let identifiers_after_space_removal = oracle
        .fields
        .iter()
        .filter(|(name, _)| matches!(name.as_str(), "iban" | "nir"))
        .map(|(name, value)| {
            let expected = compact(value);
            let found =
                actual
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .any(|(label, value)| {
                        label.trim().eq_ignore_ascii_case(name) && compact(value) == expected
                    });
            (name.clone(), found)
        })
        .collect();
    Score {
        character_errors: distance(&ref_chars, &actual_chars),
        reference_characters: ref_chars.len(),
        word_errors: distance(&words_ref, &words_actual),
        reference_words: words_ref.len(),
        exact_fields,
        identifiers_after_space_removal,
        median_ms,
        nonempty: !words_actual.is_empty(),
    }
}
fn repeat(oracle: &Oracle, mut run: impl FnMut() -> Result<String>) -> Result<Score> {
    let mut samples = Vec::new();
    let mut first: Option<String> = None;
    for _ in 0..RUNS {
        let start = Instant::now();
        let current = run()?;
        samples.push(elapsed(start));
        if current.len() > MAX_TEXT as usize {
            return Err("OCR text limit exceeded".into());
        }
        if first.as_ref().is_some_and(|earlier| earlier != &current) {
            return Err("OCR output is not repeatable".into());
        }
        first = Some(current);
    }
    samples.sort_by(f64::total_cmp);
    Ok(measure(
        oracle,
        first.as_deref().unwrap_or_default(),
        samples[RUNS / 2],
    ))
}

fn tess(exe: &Path, assets: &Path, pgm: &[u8], psm: &str, tsv: bool) -> Result<String> {
    let mut command = Command::new(exe);
    command
        .args(["stdin", "stdout", "--tessdata-dir"])
        .arg(assets)
        .args(["--dpi", &DPI.to_string(), "-l", "fra", "--psm", psm])
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if tsv {
        command.args(["-c", "tessedit_create_tsv=1"]);
    }
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().ok_or("missing OCR stdin")?;
    let stdout = child.stdout.take().ok_or("missing OCR stdout")?;
    thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(pgm));
        let reader = scope.spawn(move || {
            let mut out = Vec::new();
            stdout.take(MAX_TEXT + 1).read_to_end(&mut out)?;
            Ok::<_, std::io::Error>(out)
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(
                        "Tesseract process exceeded its bound or failed to report status".into(),
                    );
                }
            }
        };
        writer.join().map_err(|_| "OCR writer failed")??;
        let bytes = reader.join().map_err(|_| "OCR reader failed")??;
        if !status.success() || bytes.len() > MAX_TEXT as usize {
            return Err("Tesseract failed or exceeded text limit".into());
        }
        Ok(String::from_utf8(bytes)?)
    })
}

fn rasters(rgba: &[u8], width: u32, height: u32) -> Result<(Vec<u8>, Vec<u8>)> {
    let size = (width as usize)
        .checked_mul(height as usize)
        .ok_or("pixel overflow")?;
    if size == 0 || size > MAX_PIXELS || rgba.len() != size * 4 {
        return Err("pixel size invalid".into());
    }
    let mut pgm = format!("P5\n{width} {height}\n255\n").into_bytes();
    pgm.reserve(size);
    let mut gray_rgba = Vec::with_capacity(size * 4);
    for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
        // PDFCraft gives premultiplied RGBA; composite on white before measuring.
        let gray =
            ((299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) + 500) / 1000) as u8;
        let gray = gray.saturating_add(255 - a);
        pgm.push(gray);
        gray_rgba.extend_from_slice(&[gray, gray, gray, 255]);
    }
    Ok((gray_rgba, pgm))
}

fn bench(
    corpus: &Path,
    assets: &Path,
    tesseract: &Path,
    best: Option<&Path>,
    paddle_worker: Option<(&Path, &Path)>,
) -> Result<serde_json::Value> {
    let fixtures: Vec<Fixture> =
        serde_json::from_slice(&read(&corpus.join("manifest.json"), 16 * 1024)?)?;
    if !fixtures.iter().map(|f| f.name.as_str()).eq(CORPUS) {
        return Err("not the generated OCR corpus".into());
    }
    let version = Command::new(tesseract).arg("--version").output()?;
    if !version.status.success() {
        return Err("could not check Tesseract version".into());
    }
    asset(assets, "fra.traineddata", FRA_SHA)?;
    if let Some(best) = best {
        asset(best, "fra.traineddata", targeted::BEST_SHA)?;
    }
    let mut paddle = paddle_worker
        .map(|(python, model)| paddle::Paddle::spawn(python, model))
        .transpose()?;
    let start = Instant::now();
    let engine = Ocr::from_bytes(
        asset(assets, DETECTION_MODEL, DETECTION_MODEL_SHA256)?,
        asset(assets, RECOGNITION_MODEL, RECOGNITION_MODEL_SHA256)?,
    )?;
    let ocrs_load_ms = elapsed(start);
    let mut pages = Vec::new();
    for fixture in fixtures {
        let bytes = read(&corpus.join(format!("{}.pdf", fixture.name)), MAX_INPUT)?;
        if sha(&bytes) != fixture.sha256 || !(1..=2).contains(&fixture.pages.len()) {
            return Err("fixture hash or page count mismatch".into());
        }
        let mut renderer = PageRenderer::new(Arc::new(bytes), RenderConfig::default());
        if renderer.page_count() != fixture.pages.len() {
            return Err("renderer page count mismatch".into());
        }
        for (page, oracle) in fixture.pages.iter().enumerate() {
            let native = renderer
                .filtered_text(page, TextFilter::default())?
                .glyphs
                .len();
            if (native == 0) != matches!(oracle.kind, PageKind::Scan) {
                return Err("fixture does not match expected native-text presence".into());
            }
            let start = Instant::now();
            let rendered = renderer.render(RenderRequest {
                page,
                kind: RequestKind::Pixels,
                scale: DPI as f32 / 72.0,
                ..Default::default()
            });
            let raster_ms = elapsed(start);
            if rendered.error.is_some() || !rendered.warnings.is_empty() {
                return Err("incomplete synthetic PDF render".into());
            }
            let (w, h) = (rendered.width, rendered.height);
            let (rgba, pgm) = rasters(&rendered.rgba, w, h)?;
            let ocrs = repeat(oracle, || {
                let lines = engine.recognize(&rgba, w, h)?;
                Ok(lines
                    .iter()
                    .map(|line| line.text())
                    .collect::<Vec<_>>()
                    .join("\n"))
            })?;
            let tesseract_fra = repeat(oracle, || tess(tesseract, assets, &pgm, "3", false))?;
            let targeted = best
                .map(|best| {
                    targeted::evaluate(
                        tesseract,
                        (assets, best, paddle.as_mut()),
                        &rgba,
                        (w, h),
                        native,
                        oracle,
                    )
                })
                .transpose()?;
            pages.push(PageScore {
                fixture: fixture.name.clone(),
                page: page + 1,
                kind: oracle.kind,
                native_glyphs: native,
                raster_size: [w, h],
                raster_ms,
                ocrs,
                tesseract_fra,
                targeted,
            });
        }
    }
    let mut report = serde_json::json!({
        "dpi": DPI, "measurements_per_engine_per_page": RUNS,
        "tesseract_version": String::from_utf8_lossy(&version.stdout).lines().next().unwrap_or(""),
        "ocrs_load_ms_including_integrity": ocrs_load_ms,
        "assets_sha256": { "ocrs_detection": DETECTION_MODEL_SHA256, "ocrs_recognition": RECOGNITION_MODEL_SHA256, "tesseract_fra": FRA_SHA },
        "pages": pages,
    });
    if let Some(worker) = paddle {
        report["paddle"] = serde_json::json!({
            "model_sha256": paddle::SHA,
            "execution_provider": "CPUExecutionProvider",
            "threads": 1,
            "startup": worker.startup,
        });
    }
    Ok(report)
}

fn main() -> Result<()> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let (corpus, assets, tesseract, best, paddle_worker) = match args.as_slice() {
        [corpus, assets, tesseract] => (corpus, assets, tesseract, None, None),
        [corpus, assets, tesseract, flag, best] if flag == Path::new("--targeted") =>
            (corpus, assets, tesseract, Some(best.as_path()), None),
        [corpus, assets, tesseract, flag, best, paddle, python, model]
            if flag == Path::new("--targeted") && paddle == Path::new("--paddle") =>
            (corpus, assets, tesseract, Some(best.as_path()), Some((python.as_path(), model.as_path()))),
        _ => return Err("usage: m5d-ocr-bench <generated-corpus-dir> <asset-dir> <tesseract> [--targeted <best-asset-dir> [--paddle <python-executable> <latin-model.onnx>]]".into()),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&bench(corpus, assets, tesseract, best, paddle_worker)?)?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_sensitive_values_do_not_forgive_accents_or_substrings() {
        let oracle = Oracle {
            kind: PageKind::Scan,
            reference: "Éloïse FR00 100 000".into(),
            fields: BTreeMap::from([
                ("name".into(), "Éloïse".into()),
                ("iban".into(), "FR00 100 000".into()),
            ]),
        };
        let score = measure(&oracle, "Eloïse FR00\n100 0000", 0.0);
        assert_eq!(score.character_errors, 2);
        assert_eq!(score.word_errors, 2);
        assert!(score.exact_fields.values().all(|matched| !matched));
        let score = measure(&oracle, "Éloïse FR00\n100 000", 0.0);
        assert_eq!(score.character_errors, 0);
        assert!(score.exact_fields.values().all(|matched| *matched));
        let diagnostic = measure(&oracle, "IBAN : FR00100000", 0.0);
        assert!(diagnostic.identifiers_after_space_removal["iban"]);
        assert!(!diagnostic.exact_fields["iban"]);
        let overlong = measure(&oracle, "IBAN : FR001000000", 0.0);
        assert!(!overlong.identifiers_after_space_removal["iban"]);
    }
    #[test]
    fn raster_buffers_share_white_composite() {
        let (rgba, pgm) = rasters(&[0, 0, 0, 0, 0, 0, 0, 255], 2, 1).unwrap();
        assert_eq!(rgba, [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(pgm, b"P5\n2 1\n255\n\xff\x00");
        assert!(rasters(&[0; 7], 2, 1).is_err());
    }
}
