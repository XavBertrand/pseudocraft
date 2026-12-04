//! Read-only OCR preview. Deliberately never returns a data type usable by the
//! anonymization or export protocols. OCR is a hypothesis, not a coverage proof.
use std::{
    io::{BufReader, Cursor, Read},
    path::Path,
    sync::Arc,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ColorType, ImageEncoder, codecs::png::PngEncoder};
use ort::{session::Session, value::Tensor};
use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{files, pdf};

const DPI: f32 = 200.0;
const MAX_RASTER_AREA: u32 = 6_000_000;
const MAX_RASTER_SIDE: u32 = 3000;
const MAX_LINES: usize = 180;
const MAX_WORDS: usize = 1500;
const MAX_WIDTH: usize = 2048;
const HEIGHT: usize = 48;
pub mod cache;
#[cfg(feature = "pdf-compat-research")]
pub mod compat_fusion;
pub mod orientation;
#[cfg(windows)]
mod pdfium;
pub mod structure;

use orientation::{Classifier, Decision, QuarterTurn};
use structure::{PageKind, Source, SourceLine};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    File(files::Error),
    Pdf(pdf::Refusal),
    OutOfRange,
    MissingAssets,
    BadAssets,
    Runtime,
    Engine,
    Limit,
    Render,
}

pub struct Document {
    renderer: Option<PageRenderer>,
    #[cfg(windows)]
    pdfium: Option<pdfium::Document>,
    pages: Vec<pdf::OcrPageAdmission>,
    // Only the pre-existing strict native extractor may populate this field.
    native: Option<pdf::Projection>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    NeedsReview,
    NotProcessed,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub page: usize,
    pub page_count: usize,
    pub page_kind: pdf::OcrPageKind,
    pub image: String,
    pub lines: Vec<Line>,
    pub coverage: Coverage,
    pub notices: Vec<&'static str>,
    pub orientation: Decision,
    pub structure: structure::PageStructure,
    /// Unrotated PDF crop in points, and the PDF-declared clockwise turn.
    pub pdf_crop: [f32; 4],
    pub pdf_rotation: u16,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub text: String,
    /// Left, top, right, bottom as fractions of the original displayed page.
    pub bounds: [f32; 4],
    /// Min/max rectangle in the original PDF's coordinate system (points).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf_bounds: Option<[f32; 4]>,
}

fn kind(page_kind: pdf::OcrPageKind) -> PageKind {
    match page_kind {
        pdf::OcrPageKind::Native => PageKind::Native,
        pdf::OcrPageKind::Scanned => PageKind::Scan,
        pdf::OcrPageKind::Mixed => PageKind::Mixed,
        pdf::OcrPageKind::Indeterminate => PageKind::Unknown,
    }
}

fn pdf_bounds([l, t, r, b]: [f32; 4], page: pdf::OcrPageAdmission) -> Option<[f32; 4]> {
    let [x0, y0, x1, y1] = page.crop;
    let (w, h) = (x1 - x0, y1 - y0);
    Some(match page.pdf_rotation {
        0 => [x0 + l * w, y1 - b * h, x0 + r * w, y1 - t * h],
        90 => [x0 + t * w, y0 + l * h, x0 + b * w, y0 + r * h],
        180 => [x1 - r * w, y0 + t * h, x1 - l * w, y0 + b * h],
        270 => [x1 - b * w, y1 - r * h, x1 - t * w, y1 - l * h],
        _ => return None,
    })
}

fn native_lines(
    projection: &pdf::Projection,
    index: usize,
    page: pdf::OcrPageAdmission,
) -> Option<Vec<SourceLine>> {
    // Do not assume that native glyph coordinates and the visual viewport
    // agree under an unverified crop or rotation.
    if page.pdf_rotation != 0 {
        return None;
    }
    let [x0, y0, x1, y1] = page.crop;
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (mut text, mut bbox) = (
        String::new(),
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
    );
    let mut lines = Vec::new();
    let flush = |text: &mut String, bbox: &mut [f32; 4], lines: &mut Vec<SourceLine>| {
        if !text.trim().is_empty() && bbox.iter().all(|p| p.is_finite()) {
            lines.push(SourceLine {
                text: std::mem::take(text),
                bounds: [bbox[0] / w, bbox[1] / h, bbox[2] / w, bbox[3] / h]
                    .map(|p| p.clamp(0.0, 1.0)),
                source: Source::Native,
            });
        } else {
            text.clear();
        }
        *bbox = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
    };
    for span in projection.spans.iter().filter(|s| s.page == index) {
        match &span.origin {
            pdf::Origin::Glyph { quad } => {
                text.push_str(projection.text.get(span.start..span.end)?);
                for [x, y] in quad {
                    bbox[0] = bbox[0].min(*x);
                    bbox[1] = bbox[1].min(*y);
                    bbox[2] = bbox[2].max(*x);
                    bbox[3] = bbox[3].max(*y);
                }
            }
            pdf::Origin::WordBreak => text.push(' '),
            pdf::Origin::CellBreak => flush(&mut text, &mut bbox, &mut lines),
            _ => flush(&mut text, &mut bbox, &mut lines),
        }
    }
    flush(&mut text, &mut bbox, &mut lines);
    (!lines.is_empty()
        && lines.len() <= MAX_LINES
        && lines
            .iter()
            .all(|l| l.bounds[0] < l.bounds[2] && l.bounds[1] < l.bounds[3]))
    .then_some(lines)
}

impl Document {
    pub fn page_count(&self) -> usize {
        #[cfg(windows)]
        if let Some(pdfium) = self.pdfium.as_ref() {
            return pdfium.page_count();
        }
        self.pages.len()
    }

    /// The packaged Windows OCR preview uses only the broker on this route.
    /// No fallback to a different token or in-process parser on its failure.
    pub fn open_desktop(path: &Path, assets: &Path) -> Result<Self, Error> {
        #[cfg(windows)]
        if option_env!("PSEUDOCRAFT_PDFIUM_WORKER_SHA256").is_some() {
            let (_, bytes) = files::read_ocr_pdf_source(path).map_err(Error::File)?;
            return Ok(Self {
                renderer: None,
                pdfium: Some(pdfium::Document::open(bytes, assets)?),
                pages: Vec::new(),
                native: None,
            });
        }
        let _ = assets;
        Self::open(path)
    }

    pub fn open(path: &Path) -> Result<Self, Error> {
        let (_, bytes) = files::read_ocr_pdf_source(path).map_err(Error::File)?;
        let pdf::OcrSource { bytes, pages } = pdf::prepare_ocr(bytes).map_err(Error::Pdf)?;
        let bytes = Arc::new(bytes);
        let mut renderer = PageRenderer::new(
            bytes.clone(),
            RenderConfig {
                reject_oversize: true,
                ..Default::default()
            },
        );
        if renderer.page_count() != pages.len() {
            return Err(Error::Render);
        }
        let native = pages
            .iter()
            .any(|p| {
                p.eligible && matches!(p.kind, pdf::OcrPageKind::Native | pdf::OcrPageKind::Mixed)
            })
            .then(|| pdf::verified_ocr_text(&bytes, &mut renderer))
            .flatten();
        Ok(Self {
            renderer: Some(renderer),
            #[cfg(windows)]
            pdfium: None,
            pages,
            native,
        })
    }

    pub fn preview(&mut self, engine: &mut Reader, page: usize) -> Result<Page, Error> {
        self.preview_with_rotation(engine, page, None)
    }

    pub fn preview_with_rotation(
        &mut self,
        engine: &mut Reader,
        page: usize,
        manual: Option<QuarterTurn>,
    ) -> Result<Page, Error> {
        #[cfg(windows)]
        if let Some(pdfium) = self.pdfium.as_mut() {
            return pdfium.preview(engine, page, manual);
        }
        let admission = *self.pages.get(page).ok_or(Error::OutOfRange)?;
        let page_kind = admission.kind;
        let mut result = Page {
            page,
            page_count: self.pages.len(),
            page_kind,
            image: String::new(),
            lines: Vec::new(),
            coverage: Coverage::NotProcessed,
            notices: Vec::new(),
            orientation: Decision::unavailable(),
            structure: structure::analyze(Vec::new(), kind(page_kind)),
            pdf_crop: admission.crop,
            pdf_rotation: admission.pdf_rotation,
        };
        if !admission.eligible {
            result.notices.push("page_not_admitted");
            return Ok(result);
        }
        let raster = self
            .renderer
            .as_mut()
            .ok_or(Error::Render)?
            .render(RenderRequest {
                page,
                kind: RequestKind::Pixels,
                scale: DPI / 72.0,
                ..Default::default()
            });
        let (w, h) = (raster.width, raster.height);
        if raster.error.is_some() || !raster.warnings.is_empty() {
            result.notices.push("render_unavailable");
            return Ok(result);
        }
        if w == 0
            || h == 0
            || w > MAX_RASTER_SIDE
            || h > MAX_RASTER_SIDE
            || w.checked_mul(h).is_none_or(|a| a > MAX_RASTER_AREA)
            || raster.rgba.len() != (w * h * 4) as usize
        {
            result.notices.push("raster_budget");
            return Ok(result);
        }
        let gray = raster
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let luma = (77 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32) / 256;
                (luma + (255 - p[3] as u32)).min(255) as u8
            })
            .collect::<Vec<_>>();
        let mut png = Vec::new();
        if PngEncoder::new(&mut png)
            .write_image(&gray, w, h, ColorType::L8.into())
            .is_err()
        {
            result.notices.push("render_unavailable");
            return Ok(result);
        }
        result.image = STANDARD.encode(png);
        let native = self
            .native
            .as_ref()
            .and_then(|p| native_lines(p, page, admission));
        let source_lines = if matches!(page_kind, pdf::OcrPageKind::Native) && native.is_some() {
            if let Some(turn) = manual {
                result.orientation = Decision::manual(turn);
            }
            native
                .unwrap_or_default()
                .into_iter()
                .map(|l| {
                    let b = l.bounds;
                    (l, b)
                })
                .collect()
        } else {
            let targeted = if matches!(page_kind, pdf::OcrPageKind::Mixed) {
                native.and_then(|lines| {
                    let region = RasterRegion::disjoint(admission, &lines, w, h)?;
                    Some((region, lines))
                })
            } else {
                None
            };
            if targeted.is_none() {
                if page_kind == pdf::OcrPageKind::Mixed {
                    result.notices.push("mixed_raster_only");
                } else if page_kind == pdf::OcrPageKind::Native {
                    result.notices.push("native_unverified");
                }
            }
            let region = targeted.as_ref().map(|(r, _)| *r);
            let decision = manual.map(Decision::manual).unwrap_or_else(|| {
                engine
                    .orientation
                    .as_mut()
                    .and_then(|c| {
                        if let Some(rect) = region {
                            let block = rect.copy(&raster.rgba, w, 4);
                            c.classify_rgba(&block, rect.w(), rect.h()).ok()
                        } else {
                            c.classify_rgba(&raster.rgba, w, h).ok()
                        }
                    })
                    .unwrap_or_else(Decision::unavailable)
            });
            if matches!(
                decision.status,
                orientation::Status::Unavailable | orientation::Status::Uncertain
            ) {
                result.notices.push("rotation_uncertain");
            }
            result.orientation = decision;
            // Keep the original display PNG. Geometry travels through the inverse turn.
            drop(raster);
            let (gray, w_scan, h_scan) = if let Some(rect) = region {
                (rect.copy(&gray, w, 1), rect.w(), rect.h())
            } else {
                (gray, w, h)
            };
            let mut source_lines: Vec<_> = targeted
                .into_iter()
                .flat_map(|(_, lines)| lines)
                .map(|l| {
                    let b = l.bounds;
                    (l, b)
                })
                .collect();
            let scanned = decision
                .applied
                .rotate_gray(gray, w_scan, h_scan)
                .ok()
                .and_then(|(g, rw, rh)| engine.read(&g, rw, rh).ok());
            if let Some(lines) = scanned {
                if lines.is_empty() {
                    result.notices.push("empty_raster_transcript");
                }
                source_lines.extend(map_ocr_lines(
                    lines,
                    decision.applied,
                    region.map(|r| r.normalized(w, h)),
                ));
            } else {
                result.notices.push("recognition_unavailable");
                if source_lines.is_empty() {
                    return Ok(result);
                }
            }
            source_lines
        };
        if source_lines.is_empty() {
            result.notices.push("empty_transcript");
        }
        if source_lines.iter().any(|(l, _)| l.text.trim().is_empty()) {
            result.notices.push("unreadable_lines");
        }
        result.coverage = Coverage::NeedsReview;
        result.structure = structure::analyze_with_order_bounds(source_lines, kind(page_kind));
        result.lines = result
            .structure
            .lines
            .iter()
            .map(|l| Line {
                text: l.text.clone(),
                bounds: l.bounds,
                pdf_bounds: pdf_bounds(l.bounds, admission),
            })
            .collect();
        Ok(result)
    }
}

#[derive(Clone, Copy)]
struct RasterRegion {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl RasterRegion {
    fn w(self) -> u32 {
        self.right - self.left
    }
    fn h(self) -> u32 {
        self.bottom - self.top
    }

    fn disjoint(
        page: pdf::OcrPageAdmission,
        native: &[SourceLine],
        w: u32,
        h: u32,
    ) -> Option<Self> {
        if page.pdf_rotation != 0 {
            return None;
        }
        let [ix0, iy0, ix1, iy1] = page.image_bounds?;
        let [x0, y0, x1, y1] = page.crop;
        let (dw, dh) = (x1 - x0, y1 - y0);
        let rect = Self {
            left: (((ix0 - x0) / dw * w as f32).floor() as u32).min(w),
            top: (((y1 - iy1) / dh * h as f32).floor() as u32).min(h),
            right: (((ix1 - x0) / dw * w as f32).ceil() as u32).min(w),
            bottom: (((y1 - iy0) / dh * h as f32).ceil() as u32).min(h),
        };
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return None;
        }
        let [l, t, r, b] = rect.normalized(w, h);
        let margin = 0.003;
        // Never deduplicate by strings. Separate native and raster evidence
        // only if their painted geometries are conservatively disjoint.
        native
            .iter()
            .all(|n| {
                let [nl, nt, nr, nb] = n.bounds;
                nr + margin < l || r + margin < nl || nb + margin < t || b + margin < nt
            })
            .then_some(rect)
    }

    fn normalized(self, w: u32, h: u32) -> [f32; 4] {
        [
            self.left as f32 / w as f32,
            self.top as f32 / h as f32,
            self.right as f32 / w as f32,
            self.bottom as f32 / h as f32,
        ]
    }

    fn copy(self, pixels: &[u8], stride: u32, channels: usize) -> Vec<u8> {
        let start = self.left as usize * channels;
        let len = self.w() as usize * channels;
        let mut out = Vec::with_capacity(len * self.h() as usize);
        for row in self.top..self.bottom {
            let i = row as usize * stride as usize * channels + start;
            out.extend_from_slice(&pixels[i..i + len]);
        }
        out
    }
}

fn map_ocr_lines(
    lines: Vec<Line>,
    turn: QuarterTurn,
    place: Option<[f32; 4]>,
) -> impl Iterator<Item = (SourceLine, [f32; 4])> {
    let move_into = move |[l, t, r, b]: [f32; 4]| {
        if let Some([x, y, x2, y2]) = place {
            [
                x + l * (x2 - x),
                y + t * (y2 - y),
                x + r * (x2 - x),
                y + b * (y2 - y),
            ]
        } else {
            [l, t, r, b]
        }
    };
    lines.into_iter().map(move |l| {
        (
            SourceLine {
                text: l.text,
                bounds: move_into(turn.inverse_bounds(l.bounds)),
                source: Source::Ocr,
            },
            move_into(l.bounds),
        )
    })
}

pub struct Reader {
    detector: ocrs::OcrEngine,
    latin: Session,
    alphabet: Vec<String>,
    orientation: Option<Classifier>,
}

fn asset(path: &Path, expected: &str, max: u64) -> Result<Vec<u8>, Error> {
    files::validate_local(path, false).map_err(|error| {
        if error == files::Error::ReadFailed {
            Error::MissingAssets
        } else {
            Error::BadAssets
        }
    })?;
    let file = files::open_read(path).map_err(|_| Error::MissingAssets)?;
    if !file.metadata().is_ok_and(|m| m.is_file() && m.len() <= max) {
        return Err(Error::BadAssets);
    }
    let mut bytes = Vec::new();
    BufReader::new(file)
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::BadAssets)?;
    if bytes.len() as u64 > max || format!("{:x}", Sha256::digest(&bytes)) != expected {
        return Err(Error::BadAssets);
    }
    Ok(bytes)
}

impl Reader {
    pub fn load(dir: &Path, runtime: &Path) -> Result<Self, Error> {
        let detection = asset(
            &dir.join(cache::DETECTOR.name),
            cache::DETECTOR.sha256,
            cache::DETECTOR.bytes,
        )?;
        let latin = asset(
            &dir.join(cache::LATIN.name),
            cache::LATIN.sha256,
            cache::LATIN.bytes,
        )?;
        anonym_core::inference::direct::initialize_pinned_runtime(runtime)
            .map_err(|_| Error::Runtime)?;
        let detective = rten::Model::load(detection).map_err(|_| Error::Engine)?;
        let detector = ocrs::OcrEngine::new(ocrs::OcrEngineParams {
            detection_model: Some(detective),
            ..Default::default()
        })
        .map_err(|_| Error::Engine)?;
        let latin = Session::builder()
            .and_then(|b| b.with_intra_threads(1))
            .and_then(|b| b.with_inter_threads(1))
            .and_then(|b| b.commit_from_memory(&latin))
            .map_err(|_| Error::Engine)?;
        let mut alphabet = latin
            .metadata()
            .and_then(|m| m.custom("character"))
            .map_err(|_| Error::BadAssets)?
            .ok_or(Error::BadAssets)?
            .lines()
            .map(str::to_string)
            .collect::<Vec<_>>();
        alphabet.push(" ".into());
        if alphabet.len() != 503 || latin.inputs.len() != 1 || latin.outputs.len() != 1 {
            return Err(Error::BadAssets);
        }
        Ok(Self {
            detector,
            latin,
            alphabet,
            orientation: asset(
                &dir.join(cache::ORIENTATION.name),
                cache::ORIENTATION.sha256,
                cache::ORIENTATION.bytes,
            )
            .ok()
            .and_then(|bytes| Classifier::load(&bytes).ok()),
        })
    }

    fn read(&mut self, gray: &[u8], w: u32, h: u32) -> Result<Vec<Line>, Error> {
        let input = self
            .detector
            .prepare_input(ocrs::ImageSource::from_bytes(gray, (w, h)).map_err(|_| Error::Engine)?)
            .map_err(|_| Error::Engine)?;
        let words = self
            .detector
            .detect_words(&input)
            .map_err(|_| Error::Engine)?;
        if words.len() > MAX_WORDS {
            return Err(Error::Limit);
        }
        let lines = self.detector.find_text_lines(&input, &words);
        if lines.len() > MAX_LINES {
            return Err(Error::Limit);
        }
        let mut result = Vec::with_capacity(lines.len());
        for rects in lines {
            let Some(rect) = rten_imageproc::bounding_rect(rects.iter()) else {
                continue;
            };
            let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
            if [left, top, right, bottom].iter().any(|x| !x.is_finite())
                || left >= right
                || top >= bottom
            {
                return Err(Error::Engine);
            }
            let pad = (bottom - top).mul_add(0.13, 1.0).ceil();
            let x0 = (left - pad).floor().clamp(0.0, w as f32) as u32;
            let y0 = (top - pad).floor().clamp(0.0, h as f32) as u32;
            let x1 = (right + pad).ceil().clamp(0.0, w as f32) as u32;
            let y1 = (bottom + pad).ceil().clamp(0.0, h as f32) as u32;
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let (cw, ch) = (x1 - x0, y1 - y0);
            let line = (y0..y1)
                .flat_map(|y| {
                    let start = (y * w + x0) as usize;
                    gray[start..start + cw as usize].iter().copied()
                })
                .collect::<Vec<_>>();
            // Keep each detected region even if no text can be read from it.
            let text = if let Some(data) = input_tensor(line, cw, ch) {
                let (width, data) = data;
                let tensor =
                    Tensor::from_array(([1usize, 3, HEIGHT, width], data.into_boxed_slice()))
                        .map_err(|_| Error::Engine)?;
                let outputs = self
                    .latin
                    .run(ort::inputs![tensor].map_err(|_| Error::Engine)?)
                    .map_err(|_| Error::Engine)?;
                let (shape, scores) = outputs[0]
                    .try_extract_raw_tensor::<f32>()
                    .map_err(|_| Error::Engine)?;
                if shape.len() != 3
                    || shape[0] != 1
                    || shape[2] != 504
                    || scores.len() > 504 * MAX_WIDTH
                {
                    return Err(Error::Engine);
                }
                decode(scores, &self.alphabet)?
            } else {
                String::new()
            };
            result.push(Line {
                text,
                pdf_bounds: None,
                bounds: [
                    x0 as f32 / w as f32,
                    y0 as f32 / h as f32,
                    x1 as f32 / w as f32,
                    y1 as f32 / h as f32,
                ],
            });
        }
        Ok(result)
    }
}

fn input_tensor(line: Vec<u8>, w: u32, h: u32) -> Option<(usize, Vec<f32>)> {
    if w == 0 || h == 0 || h > 180 {
        return None;
    }
    let active = (HEIGHT * w as usize).div_ceil(h as usize);
    if active == 0 || active > MAX_WIDTH {
        return None;
    }
    let width = active.max(320);
    let gray = image::GrayImage::from_raw(w, h, line)?;
    let gray = image::imageops::resize(
        &gray,
        active as u32,
        HEIGHT as u32,
        image::imageops::FilterType::Triangle,
    );
    let mut data = vec![0.0; 3 * HEIGHT * width];
    for ch in 0..3 {
        for y in 0..HEIGHT {
            for x in 0..active {
                data[(ch * HEIGHT + y) * width + x] =
                    f32::from(gray.as_raw()[y * active + x]) / 127.5 - 1.0;
            }
        }
    }
    Some((width, data))
}

fn decode(scores: &[f32], alphabet: &[String]) -> Result<String, Error> {
    let count = alphabet.len() + 1;
    let mut previous = 0;
    let mut text = String::new();
    for row in scores.chunks_exact(count) {
        if row.iter().any(|v| !v.is_finite()) {
            return Err(Error::Engine);
        }
        let ix = row
            .iter()
            .enumerate()
            .fold(0, |best, (i, &v)| if v > row[best] { i } else { best });
        if ix != 0 && ix != previous {
            text.push_str(&alphabet[ix - 1]);
        }
        previous = ix;
    }
    Ok(text)
}

pub(crate) fn jpeg_dimensions(raw: &[u8]) -> Option<(u32, u32)> {
    use image::ImageDecoder;
    image::codecs::jpeg::JpegDecoder::new(Cursor::new(raw))
        .ok()
        .map(|d| d.dimensions())
}

/// Research-only bridge for a single supervised worker frame. Never used by
/// the desktop or by either document import/export entry point.
#[cfg(any(feature = "pdf-compat-research", windows))]
pub mod compat_research {
    use super::*;
    use std::io::Read;

    #[derive(Debug, PartialEq, Eq)]
    pub enum FrameError {
        Header,
        Budget,
        Payload,
    }

    #[derive(Clone)]
    pub struct Frame {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    }

    fn header<const N: usize>(input: &mut impl Read, expected: &[u8; N]) -> Result<(), FrameError> {
        let mut bytes = [0; N];
        input
            .read_exact(&mut bytes)
            .map_err(|_| FrameError::Header)?;
        (bytes == *expected).then_some(()).ok_or(FrameError::Header)
    }

    fn dimension(input: &mut impl Read, delimiter: u8) -> Result<u32, FrameError> {
        let (mut value, mut digits) = (0, 0);
        loop {
            let mut byte = [0];
            input
                .read_exact(&mut byte)
                .map_err(|_| FrameError::Header)?;
            if byte[0] == delimiter && digits != 0 {
                return Ok(value);
            }
            if !byte[0].is_ascii_digit() || (digits == 0 && byte[0] == b'0') {
                return Err(FrameError::Header);
            }
            digits += 1;
            if digits > 4 {
                return Err(FrameError::Budget);
            }
            value = value * 10 + u32::from(byte[0] - b'0');
        }
    }

    impl Frame {
        /// Accept only the producer's fixed P5 framing:
        /// `P5 LF unsigned SP unsigned LF 255 LF`, then exact pixels and EOF.
        /// Never parses a PDF or tolerates PNM comments, metadata or trailing frames.
        pub fn read(mut input: impl Read) -> Result<Self, FrameError> {
            header(&mut input, b"P5\n")?;
            let width = dimension(&mut input, b' ')?;
            let height = dimension(&mut input, b'\n')?;
            header(&mut input, b"255\n")?;
            let area = width.checked_mul(height).ok_or(FrameError::Budget)?;
            if width > MAX_RASTER_SIDE || height > MAX_RASTER_SIDE || area > MAX_RASTER_AREA {
                return Err(FrameError::Budget);
            }
            let mut pixels = vec![0; area as usize];
            input
                .read_exact(&mut pixels)
                .map_err(|_| FrameError::Payload)?;
            let mut trailing = [0];
            if input.read(&mut trailing).map_err(|_| FrameError::Payload)? != 0 {
                return Err(FrameError::Payload);
            }
            Ok(Self {
                width,
                height,
                pixels,
            })
        }

        #[cfg(windows)]
        pub(super) fn write_png(&self, out: &mut Vec<u8>) -> Result<(), Error> {
            PngEncoder::new(out)
                .write_image(&self.pixels, self.width, self.height, ColorType::L8.into())
                .map_err(|_| Error::Render)
        }

        pub fn dimensions(&self) -> [u32; 2] {
            [self.width, self.height]
        }

        /// Count dark pixels in a finite normalized rectangle, stopping near
        /// immediately once the caller's threshold has been met. Invalid boxes
        /// are unknown, not blank. This is never proof a region holds text.
        pub fn dark_pixels(&self, [l, t, r, b]: [f32; 4], tone: u8, stop: usize) -> Option<usize> {
            if !(0. <= l && l < r && r <= 1. && 0. <= t && t < b && b <= 1.) || stop == 0 {
                return None;
            }
            let w = self.width as usize;
            let h = self.height as usize;
            let scale = |p, n| (f64::from(p) * n as f64).clamp(0.0, n as f64);
            let x0 = scale(l, w).floor() as usize;
            let x1 = scale(r, w).ceil() as usize;
            let y0 = scale(t, h).floor() as usize;
            let y1 = scale(b, h).ceil() as usize;
            let mut found = 0;
            for y in y0..y1 {
                for &v in &self.pixels[y * w + x0..y * w + x1] {
                    if v < tone {
                        found += 1;
                        if found == stop {
                            return Some(found);
                        }
                    }
                }
            }
            Some(found)
        }
    }

    /// The raster is unknown PDF content, without trusted native provenance.
    /// Returned geometry uses the original (unrotated-for-OCR) worker frame,
    /// not PDF points. No object here can certify extraction coverage.
    pub struct ResultPage {
        pub orientation: Decision,
        pub structure: structure::PageStructure,
    }

    impl Reader {
        pub fn recognize_worker_frame(
            &mut self,
            frame: Frame,
            manual: Option<QuarterTurn>,
        ) -> Result<ResultPage, Error> {
            let Frame {
                width,
                height,
                pixels,
            } = frame;
            let decision = manual.map(Decision::manual).unwrap_or_else(|| {
                self.orientation
                    .as_mut()
                    .and_then(|classifier| {
                        // LCNet consumes opaque RGB; temporary RGBA allocation is bounded
                        // by the already validated 6 MP frame and drops before recognition.
                        let rgba: Vec<u8> = pixels.iter().flat_map(|&p| [p, p, p, 255]).collect();
                        classifier.classify_rgba(&rgba, width, height).ok()
                    })
                    .unwrap_or_else(Decision::unavailable)
            });
            let (gray, w, h) = decision
                .applied
                .rotate_gray(pixels, width, height)
                .map_err(|_| Error::Render)?;
            let lines = self.read(&gray, w, h)?;
            let structure = structure::analyze_with_order_bounds(
                map_ocr_lines(lines, decision.applied, None).collect(),
                PageKind::Unknown,
            );
            Ok(ResultPage {
                orientation: decision,
                structure,
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn canonical_frame_preserves_payload_whitespace() {
            let f = Frame::read(b"P5\n2 2\n255\n\x0a\x20\x00\xff".as_slice()).unwrap();
            assert_eq!(f.dimensions(), [2, 2]);
            assert_eq!(f.pixels, [10, 32, 0, 255]);
        }

        #[test]
        fn rejects_ambiguous_headers_and_out_of_budget_dimensions() {
            for invalid in [
                b"P5\r\n1 1\r\n255\r\nX".as_slice(),
                b"P5\n# comment\n1 1\n255\nX".as_slice(),
                b"P5\n01 1\n255\nX".as_slice(),
                b"P5\n0 1\n255\nX".as_slice(),
                b"P5\n1  1\n255\nX".as_slice(),
                b"P5\n1 1\n65535\nX".as_slice(),
            ] {
                assert!(matches!(Frame::read(invalid), Err(FrameError::Header)));
            }
            for oversized in [
                b"P5\n3001 1\n255\n".as_slice(),
                b"P5\n3000 2001\n255\n".as_slice(),
                b"P5\n99999999999999999 1\n255\n".as_slice(),
            ] {
                assert!(matches!(Frame::read(oversized), Err(FrameError::Budget)));
            }
        }

        #[test]
        fn rejects_truncated_payload_and_trailing_bytes_or_frames() {
            for invalid in [
                b"P5\n2 1\n255\nX".as_slice(),
                b"P5\n1 1\n255\nX\n".as_slice(),
                b"P5\n1 1\n255\nXP5\n1 1\n255\nX".as_slice(),
            ] {
                assert!(matches!(Frame::read(invalid), Err(FrameError::Payload)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_blank_separates_repeated_letters() {
        let alphabet = vec!["A".into(), "B".into()];
        let scores = [0., 1., 0., 0., 1., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.];
        assert_eq!(decode(&scores, &alphabet), Ok("AAB".into()));
        assert_eq!(decode(&[f32::NAN, 0., 0.], &alphabet), Err(Error::Engine));
    }

    #[test]
    fn preprocessing_keeps_aspect_ratio_and_has_a_width_cap() {
        let (width, data) = input_tensor(vec![255; 200 * 50], 200, 50).unwrap();
        assert_eq!(width, 320);
        assert_eq!(data.len(), 3 * 48 * 320);
        assert_eq!(data[191], 1.0);
        assert_eq!(data[192], 0.0);
        assert!(input_tensor(vec![0; 100], 100, 1).is_none());
    }

    #[test]
    fn preview_components_can_live_in_the_shared_desktop_state() {
        fn send<T: Send>() {}
        send::<Document>();
        send::<Reader>();
    }
}

#[cfg(test)]
mod document_tests {
    use super::*;

    fn page() -> pdf::OcrPageAdmission {
        pdf::OcrPageAdmission {
            kind: pdf::OcrPageKind::Mixed,
            crop: [10., 20., 210., 420.],
            pdf_rotation: 0,
            eligible: true,
            image_bounds: Some([10., 20., 210., 320.]),
        }
    }
    fn native(bounds: [f32; 4]) -> SourceLine {
        SourceLine {
            text: "Mentions fictives".into(),
            bounds,
            source: Source::Native,
        }
    }
    #[test]
    fn disjoint_zones_allow_mixed_fusion_but_an_overlap_does_not() {
        let region =
            RasterRegion::disjoint(page(), &[native([0.1, 0.07, 0.8, 0.18])], 200, 400).unwrap();
        assert_eq!(region.normalized(200, 400), [0., 0.25, 1., 1.]);
        assert!(
            RasterRegion::disjoint(page(), &[native([0.1, 0.24, 0.8, 0.3])], 200, 400).is_none()
        );
    }
    #[test]
    fn normalized_boxes_keep_the_original_pdf_coordinate_mapping() {
        let mut admission = page();
        let rect = [0.25, 0.25, 0.75, 0.5];
        assert_eq!(pdf_bounds(rect, admission), Some([60., 220., 160., 320.]));
        admission.pdf_rotation = 90;
        assert_eq!(pdf_bounds(rect, admission), Some([60., 120., 110., 320.]));
    }
}
