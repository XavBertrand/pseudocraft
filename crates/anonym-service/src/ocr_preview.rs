//! Read-only OCR preview. Deliberately never returns a data type usable by the
//! anonymization or export protocols. OCR is a hypothesis, not a coverage proof.
use std::{io::Cursor, path::Path, sync::Arc};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ColorType, ImageEncoder, codecs::png::PngEncoder};
use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind};
use serde::Serialize;

use crate::{files, pdf};

const DPI: f32 = 200.0;
const MAX_RASTER_AREA: u32 = 6_000_000;
const MAX_RASTER_SIDE: u32 = 3000;
const MAX_LINES: usize = 180;
pub mod cache;
pub mod diagnostic;
pub use diagnostic::diagnose_pdfium_geometry;
#[cfg(any(feature = "pdf-compat-research", windows))]
mod frame;
#[cfg(any(windows, test))]
mod native_review;
mod recognizer;
pub use recognizer::Reader;
#[cfg(feature = "pdf-compat-research")]
pub mod compat_fusion;
pub mod orientation;
#[cfg(windows)]
mod pdfium;
pub mod structure;
pub mod table_review;
#[cfg(any(windows, test))]
pub(crate) mod tatr_review;
#[cfg(windows)]
pub use tatr_review::Report as TatrReport;
#[cfg(any(windows, test))]
mod tatr_runtime;

use orientation::{Decision, QuarterTurn};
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
    DetectionLimit,
    RecognitionLimit,
    Render,
}

impl Error {
    fn reading_notice(self) -> &'static str {
        match self {
            Self::DetectionLimit => "ocr_detection_budget",
            Self::RecognitionLimit => "ocr_recognition_budget",
            Self::MissingAssets | Self::BadAssets => "ocr_model_unavailable",
            _ => "ocr_execution_failed",
        }
    }
}

pub struct Document(PreviewSource);

enum PreviewSource {
    Strict(Box<PdfCraftPreview>),
    #[cfg(windows)]
    Confined(Box<pdfium::Document>),
}

struct PdfCraftPreview {
    renderer: PageRenderer,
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub table_hints: Vec<table_review::Hint>,
    pub table_review: table_review::Report,
    #[cfg(windows)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tatr: Option<TatrReport>,
    /// Unrotated PDF crop in points, and the PDF-declared clockwise turn.
    pub pdf_crop: [f32; 4],
    pub pdf_rotation: u16,
    /// Internal evidence, deliberately absent from the desktop preview wire format.
    #[serde(skip)]
    pub evidence: PageEvidence,
}

impl Page {
    /// An incomplete automatic projection may be displayed as evidence, but it
    /// must never become the generated transcription without an explicit edit
    /// or omission. Shared by the desktop and the Windows qualification tool.
    pub fn requires_transcription_override(&self) -> bool {
        self.image.is_empty()
            || matches!(self.coverage, Coverage::NotProcessed)
            || self.notices.iter().any(|notice| {
                matches!(
                    *notice,
                    "recognition_unavailable"
                        | "ocr_detection_budget"
                        | "ocr_recognition_budget"
                        | "ocr_model_unavailable"
                        | "ocr_execution_failed"
                        | "ocr_partial_result"
                        | "empty_raster_transcript"
                        | "raster_budget"
                        | "page_not_admitted"
                        | "render_unavailable"
                        | "empty_transcript"
                )
            })
            || self.structure.notices.iter().any(|notice| {
                matches!(
                    notice,
                    structure::Notice::InvalidGeometry
                        | structure::Notice::AnalysisLimit
                        | structure::Notice::UncoveredRegion
                )
            })
    }

    fn record_ocr_failure(&mut self, error: Error, available_text: bool) {
        self.notices.push(error.reading_notice());
        if available_text {
            self.notices.push("ocr_partial_result");
        }
    }
}

/// Observed page geometry. Missing observations are never replaced with
/// nominal dimensions, the identity transform or a fabricated PDF crop.
#[derive(Default)]
pub struct PageEvidence {
    /// Attested PDF crop (points) and the PDF-declared clockwise quarter-turn.
    pub pdf_viewport: Option<([f32; 4], u16)>,
    /// Validated PDFium display extent, not the crop in original PDF space.
    pub display_points: Option<[f32; 2]>,
    /// Full displayed raster, before any crop or correction.
    pub display_pixels: Option<[u32; 2]>,
    pub ocr: Option<OcrTransform>,
    /// Exact PDFCraft glyph evidence, only when aligned to page structure text.
    pub native_glyphs: Vec<NativeGlyph>,
    #[cfg(any(windows, test))]
    pub(crate) tatr_tables: Vec<tatr_review::LocatedTable>,
}

/// Pixels are in the full displayed raster; the quarter-turn is CCW and
/// relative to the indicated crop, before any recognition.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OcrTransform {
    pub display_region_pixels: [u32; 4],
    pub applied: QuarterTurn,
}

impl OcrTransform {
    fn new([width, height]: [u32; 2], region: Option<RasterRegion>, applied: QuarterTurn) -> Self {
        Self {
            display_region_pixels: region.map_or([0, 0, width, height], |r| {
                [r.left, r.top, r.right, r.bottom]
            }),
            applied,
        }
    }

    /// Dimensions actually offered to the recognizer, after the quarter-turn.
    pub fn input_dimensions(self) -> Option<[u32; 2]> {
        let [l, t, r, b] = self.display_region_pixels;
        let (width, height) = (r.checked_sub(l)?, b.checked_sub(t)?);
        if width == 0 || height == 0 {
            return None;
        }
        Some(match self.applied {
            QuarterTurn::Deg0 | QuarterTurn::Deg180 => [width, height],
            QuarterTurn::Deg90 | QuarterTurn::Deg270 => [height, width],
        })
    }
}

pub struct NativeGlyph {
    /// Half-open UTF-8 bytes in the exact local `PageStructure::text`.
    pub start: usize,
    pub end: usize,
    /// Original PDFCraft quadrilateral in its displayed page coordinates.
    pub quad: [[f32; 2]; 4],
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

struct NativeLines {
    lines: Vec<SourceLine>,
    /// Parallel to lines, with offsets relative to each individual line.
    glyphs: Vec<Vec<NativeGlyph>>,
}

fn place_native_glyphs(
    mut by_input_line: Vec<Vec<NativeGlyph>>,
    order: Vec<usize>,
    structure: &structure::PageStructure,
) -> Vec<NativeGlyph> {
    let mut placed = Vec::new();
    for (input, line) in order.into_iter().zip(&structure.lines) {
        if let Some(glyphs) = by_input_line.get_mut(input) {
            placed.extend(glyphs.drain(..).map(|g| NativeGlyph {
                start: line.start + g.start,
                end: line.start + g.end,
                quad: g.quad,
            }));
        }
    }
    placed
}

fn native_lines(
    projection: &pdf::Projection,
    index: usize,
    page: pdf::OcrPageAdmission,
    keep_cells: bool,
) -> Option<NativeLines> {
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
    let mut out = NativeLines {
        lines: Vec::new(),
        glyphs: Vec::new(),
    };
    let mut glyphs = Vec::new();
    let flush = |text: &mut String,
                 bbox: &mut [f32; 4],
                 glyphs: &mut Vec<NativeGlyph>,
                 out: &mut NativeLines| {
        if !text.trim().is_empty() && bbox.iter().all(|p| p.is_finite()) {
            out.lines.push(SourceLine {
                text: std::mem::take(text),
                bounds: [bbox[0] / w, bbox[1] / h, bbox[2] / w, bbox[3] / h]
                    .map(|p| p.clamp(0.0, 1.0)),
                source: Source::Native,
            });
            out.glyphs.push(std::mem::take(glyphs));
        } else {
            text.clear();
            glyphs.clear();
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
                let start = text.len();
                text.push_str(projection.text.get(span.start..span.end)?);
                glyphs.push(NativeGlyph {
                    start,
                    end: text.len(),
                    quad: *quad,
                });
                for [x, y] in quad {
                    bbox[0] = bbox[0].min(*x);
                    bbox[1] = bbox[1].min(*y);
                    bbox[2] = bbox[2].max(*x);
                    bbox[3] = bbox[3].max(*y);
                }
            }
            pdf::Origin::WordBreak => text.push_str(projection.text.get(span.start..span.end)?),
            pdf::Origin::CellBreak if keep_cells => {
                text.push_str(projection.text.get(span.start..span.end)?);
            }
            _ => flush(&mut text, &mut bbox, &mut glyphs, &mut out),
        }
    }
    flush(&mut text, &mut bbox, &mut glyphs, &mut out);
    (!out.lines.is_empty()
        && out.lines.len() <= MAX_LINES
        && out
            .lines
            .iter()
            .all(|l| l.bounds[0] < l.bounds[2] && l.bounds[1] < l.bounds[3]))
    .then_some(out)
}

#[cfg(any(windows, test))]
struct HybridDocument {
    admissions: Vec<pdf::OcrPageAdmission>,
    native: pdf::Projection,
}

#[cfg(any(windows, test))]
enum HybridPage {
    Native {
        admission: pdf::OcrPageAdmission,
        structure: structure::PageStructure,
        glyphs: Vec<NativeGlyph>,
    },
    Targeted {
        admission: pdf::OcrPageAdmission,
        lines: Vec<SourceLine>,
        glyphs: Vec<Vec<NativeGlyph>>,
        region: RasterRegion,
    },
}

#[cfg(any(windows, test))]
fn viewport_matches(admission: pdf::OcrPageAdmission, display_size: [f32; 2]) -> bool {
    // The deployed worker reports only display width/height, not a crop
    // origin or transform. Do not equate equal dimensions with coordinates
    // on a rotated or offset page.
    let [x0, y0, x1, y1] = admission.crop;
    admission.eligible
        && admission.pdf_rotation == 0
        && x0 == 0.
        && y0 == 0.
        && [x1, y1]
            .into_iter()
            .zip(display_size)
            .all(|(proved, actual)| {
                actual.is_finite() && actual > 0. && (proved - actual).abs() <= 0.001
            })
}

#[cfg(any(windows, test))]
impl HybridDocument {
    fn new(snapshot: &[u8], worker_page_count: usize) -> Option<Self> {
        let (admissions, native) = pdf::confined_hybrid_evidence(snapshot)?;
        (!native.text.is_empty() && admissions.len() == worker_page_count)
            .then_some(Self { admissions, native })
    }

    fn page(
        &self,
        index: usize,
        display_size: [f32; 2],
        [width, height]: [u32; 2],
    ) -> Option<HybridPage> {
        let admission = *self.admissions.get(index)?;
        if !viewport_matches(admission, display_size) {
            return None;
        }
        let NativeLines { lines, glyphs } = native_lines(
            &self.native,
            index,
            admission,
            admission.kind == pdf::OcrPageKind::Native,
        )?;
        match admission.kind {
            pdf::OcrPageKind::Native => {
                let mut structure = structure::analyze(lines, PageKind::Native);
                // Keep PDFCraft's verified separators and exact reading order
                // (including tab-separated inferred cells) on native pages.
                let mut text = String::new();
                let mut glyphs = Vec::new();
                for span in self.native.spans.iter().filter(|span| {
                    span.page == index && !matches!(span.origin, pdf::Origin::PageBreak)
                }) {
                    let start = text.len();
                    text.push_str(self.native.text.get(span.start..span.end)?);
                    if let pdf::Origin::Glyph { quad } = span.origin {
                        glyphs.push(NativeGlyph {
                            start,
                            end: text.len(),
                            quad,
                        });
                    }
                }
                let mut cursor = 0;
                for line in &mut structure.lines {
                    let start = cursor + text.get(cursor..)?.find(&line.text)?;
                    let end = start + line.text.len();
                    line.start = start;
                    line.end = end;
                    cursor = end;
                }
                structure.text = text;
                Some(HybridPage::Native {
                    admission,
                    structure,
                    glyphs,
                })
            }
            pdf::OcrPageKind::Mixed => {
                let region = RasterRegion::disjoint(admission, &lines, width, height)?;
                Some(HybridPage::Targeted {
                    admission,
                    lines,
                    glyphs,
                    region,
                })
            }
            _ => None,
        }
    }
}

impl Document {
    pub fn page_count(&self) -> usize {
        match &self.0 {
            PreviewSource::Strict(preview) => preview.pages.len(),
            #[cfg(windows)]
            PreviewSource::Confined(preview) => preview.page_count(),
        }
    }

    pub(crate) fn desktop_confinement_configured() -> bool {
        cfg!(windows) && option_env!("PSEUDOCRAFT_PDFIUM_WORKER_SHA256").is_some()
    }

    pub(crate) fn open_desktop_bytes(bytes: Vec<u8>, assets: &Path) -> Result<Self, Error> {
        if Self::desktop_confinement_configured() {
            return Self::open_confined_desktop_bytes(bytes, assets, true);
        }
        Self::open_bytes(bytes)
    }

    /// The caller elected to try a strictly confined broker. Never retry
    /// open/render in-process. Optional native evidence uses strict preflight
    /// only after the broker accepts the original snapshot.
    pub(crate) fn open_confined_desktop_bytes(
        bytes: Vec<u8>,
        assets: &Path,
        allow_hybrid: bool,
    ) -> Result<Self, Error> {
        #[cfg(windows)]
        if Self::desktop_confinement_configured() {
            return Ok(Self(PreviewSource::Confined(Box::new(
                pdfium::Document::open(bytes, assets, allow_hybrid)?,
            ))));
        }
        let _ = (bytes, assets, allow_hybrid);
        Err(Error::Pdf(pdf::Refusal::InvalidPdf))
    }

    pub fn open(path: &Path) -> Result<Self, Error> {
        let (_, bytes) = files::read_ocr_pdf_source(path).map_err(Error::File)?;
        Self::open_bytes(bytes)
    }

    fn open_bytes(bytes: Vec<u8>) -> Result<Self, Error> {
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
        Ok(Self(PreviewSource::Strict(Box::new(PdfCraftPreview {
            renderer,
            pages,
            native,
        }))))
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
        self.read_page(engine, page, manual, true)
    }

    /// Recompute only the canonical review transcript during approval.
    pub fn transcript_with_rotation(
        &mut self,
        engine: &mut Reader,
        page: usize,
        manual: Option<QuarterTurn>,
    ) -> Result<Page, Error> {
        self.read_page(engine, page, manual, false)
    }

    fn read_page(
        &mut self,
        engine: &mut Reader,
        page: usize,
        manual: Option<QuarterTurn>,
        #[cfg_attr(not(windows), allow(unused_variables))] table_review: bool,
    ) -> Result<Page, Error> {
        match &mut self.0 {
            PreviewSource::Strict(preview) => preview.preview(engine, page, manual),
            #[cfg(windows)]
            PreviewSource::Confined(preview) => preview.preview(engine, page, manual, table_review),
        }
    }
}

impl PdfCraftPreview {
    fn preview(
        &mut self,
        engine: &mut Reader,
        page: usize,
        manual: Option<QuarterTurn>,
    ) -> Result<Page, Error> {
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
            table_hints: Vec::new(),
            table_review: Default::default(),
            #[cfg(windows)]
            tatr: None,
            pdf_crop: admission.crop,
            pdf_rotation: admission.pdf_rotation,
            evidence: PageEvidence {
                pdf_viewport: admission
                    .eligible
                    .then_some((admission.crop, admission.pdf_rotation)),
                ..Default::default()
            },
        };
        if !admission.eligible {
            result.notices.push("page_not_admitted");
            return Ok(result);
        }
        let raster = self.renderer.render(RenderRequest {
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
        result.evidence.display_pixels = Some([w, h]);
        let native = self
            .native
            .as_ref()
            .and_then(|p| native_lines(p, page, admission, false));
        let mut native_glyphs_by_line = Vec::new();
        let source_lines = if page_kind == pdf::OcrPageKind::Native
            && let Some(native) = native
        {
            if let Some(turn) = manual {
                result.orientation = Decision::manual(turn);
            }
            native_glyphs_by_line = native.glyphs;
            native
                .lines
                .into_iter()
                .map(|l| {
                    let b = l.bounds;
                    (l, b)
                })
                .collect()
        } else {
            let targeted = if matches!(page_kind, pdf::OcrPageKind::Mixed) {
                native.and_then(|native| {
                    let region = RasterRegion::disjoint(admission, &native.lines, w, h)?;
                    Some((region, native))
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
                .flat_map(|(_, native)| {
                    native_glyphs_by_line = native.glyphs;
                    native.lines
                })
                .map(|l| {
                    let b = l.bounds;
                    (l, b)
                })
                .collect();
            let scanned = decision
                .applied
                .rotate_gray(gray, w_scan, h_scan)
                .map_err(|_| Error::Render)
                .and_then(|(g, rw, rh)| {
                    result.evidence.ocr = Some(OcrTransform::new([w, h], region, decision.applied));
                    engine.read(&g, rw, rh)
                });
            match scanned {
                Ok(lines) => {
                    if lines.is_empty() {
                        result.notices.push("empty_raster_transcript");
                        if !source_lines.is_empty() {
                            result.notices.push("ocr_partial_result");
                        }
                    }
                    source_lines.extend(map_ocr_lines(
                        lines,
                        decision.applied,
                        region.map(|r| r.normalized(w, h)),
                    ));
                }
                Err(error) => {
                    result.record_ocr_failure(error, !source_lines.is_empty());
                    if source_lines.is_empty() {
                        return Ok(result);
                    }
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
        let (structure, order) = structure::analyze_with_line_order(source_lines, kind(page_kind));
        result.evidence.native_glyphs =
            place_native_glyphs(native_glyphs_by_line, order, &structure);
        result.structure = structure;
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

pub(crate) fn jpeg_dimensions(raw: &[u8]) -> Option<(u32, u32)> {
    use image::ImageDecoder;
    image::codecs::jpeg::JpegDecoder::new(Cursor::new(raw))
        .ok()
        .map(|d| d.dimensions())
}

#[cfg(feature = "pdf-compat-research")]
pub mod compat_research {
    pub use super::frame::{Frame, FrameError, ResultPage};
}

#[cfg(test)]
#[path = "../tests/fixtures/school-report/programmatic.rs"]
mod school_test_fixture;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confined_layout_uses_only_proved_disjoint_regions_of_the_same_viewport() {
        let bytes = include_bytes!("../tests/fixtures/ocr-review/mixed.pdf");
        assert!(HybridDocument::new(bytes, 2).is_none());
        let plan = HybridDocument::new(bytes, 1).expect("strict mixed evidence");
        let [_, _, width, height] = plan.admissions[0].crop;
        let [pixels_x, pixels_y] = [width as u32, height as u32];
        assert!(
            plan.page(0, [width + 1., height], [pixels_x, pixels_y])
                .is_none()
        );
        let HybridPage::Targeted {
            admission,
            lines,
            region,
            ..
        } = plan
            .page(0, [width, height], [pixels_x, pixels_y])
            .expect("exact worker geometry")
        else {
            panic!("must keep the verified native lines and crop only the image")
        };
        assert_eq!(admission.kind, pdf::OcrPageKind::Mixed);
        assert!(lines.iter().all(|line| line.source == Source::Native));
        assert_eq!(lines.len(), 2);
        assert!(region.w() * region.h() < pixels_x * pixels_y);
        assert!(!viewport_matches(
            pdf::OcrPageAdmission {
                pdf_rotation: 180,
                ..admission
            },
            [width, height]
        ));
        assert!(!viewport_matches(
            pdf::OcrPageAdmission {
                crop: [2., 0., width + 2., height],
                ..admission
            },
            [width, height]
        ));
        assert!(
            HybridDocument::new(
                include_bytes!("../tests/fixtures/ocr-review/printed.pdf"),
                1
            )
            .is_none()
        );
    }

    #[test]
    fn certified_native_pages_keep_exact_projection_and_byte_offsets() {
        let bytes = include_bytes!("../tests/fixtures/legal.pdf");
        let source = pdf::extract(bytes.to_vec()).expect("verified native fixture");
        let count = source.spans.last().unwrap().page + 1;
        let hybrid = HybridDocument::new(bytes, count).expect("strict native profile");
        for (page, admission) in hybrid.admissions.iter().enumerate() {
            let [_, _, width, height] = admission.crop;
            let HybridPage::Native {
                structure,
                admission,
                glyphs,
            } = hybrid
                .page(page, [width, height], [width as u32, height as u32])
                .unwrap()
            else {
                panic!("native page should not use OCR")
            };
            assert_eq!(admission.kind, pdf::OcrPageKind::Native);
            let expected: String = source
                .spans
                .iter()
                .filter(|s| s.page == page && !matches!(s.origin, pdf::Origin::PageBreak))
                .map(|s| &source.text[s.start..s.end])
                .collect();
            assert_eq!(structure.text, expected);
            let expected_glyphs: Vec<_> = source
                .spans
                .iter()
                .filter_map(|s| {
                    if s.page == page
                        && let pdf::Origin::Glyph { quad } = s.origin
                    {
                        Some((&source.text[s.start..s.end], quad))
                    } else {
                        None
                    }
                })
                .collect();
            assert!(!glyphs.is_empty());
            assert_eq!(
                glyphs
                    .into_iter()
                    .map(|glyph| { (&structure.text[glyph.start..glyph.end], glyph.quad) })
                    .collect::<Vec<_>>(),
                expected_glyphs
            );
            for line in structure.lines {
                assert_eq!(line.text, structure.text[line.start..line.end]);
            }
        }
    }

    #[test]
    fn school_strict_hybrid_plans_keep_native_cells_and_scope_ocr_to_raster() {
        let control =
            pdf::extract(school_test_fixture::bulletin(false)).expect("native school report");
        let decorated = school_test_fixture::bulletin(true);
        assert!(pdf::extract(decorated.clone()).is_err());
        let plan = HybridDocument::new(&decorated, 3).expect("strict decorative JPEG profile");
        assert_eq!(plan.native.text, control.text);
        let mut matched = 0;
        for (page, expected) in school_test_fixture::CELLS.iter().enumerate() {
            let Some(HybridPage::Targeted {
                lines,
                glyphs,
                region,
                ..
            }) = plan.page(page, [600., 800.], [600, 800])
            else {
                panic!("decorative JPEG must not replace verified native text with full OCR");
            };
            assert_eq!([region.w(), region.h()], [42, 42]);
            let orderable = lines
                .into_iter()
                .map(|line| {
                    let b = line.bounds;
                    (line, b)
                })
                .collect();
            let (layout, order) = structure::analyze_with_line_order(orderable, PageKind::Mixed);
            let placed = place_native_glyphs(glyphs, order, &layout);
            assert!(!placed.is_empty());
            for glyph in placed {
                assert!(layout.lines.iter().any(|line| {
                    line.source == Source::Native
                        && line.start <= glyph.start
                        && glyph.end <= line.end
                }));
                assert!(layout.text.get(glyph.start..glyph.end).is_some());
            }
            let cells = layout.table_candidate.expect("aligned native rows");
            assert_eq!([cells.rows, cells.columns], [3, 3]);
            for cell in cells.cells {
                assert_eq!(
                    layout.lines[cell.line].text,
                    expected[cell.row][cell.column]
                );
                assert_eq!(layout.lines[cell.line].source, Source::Native);
                matched += 1;
            }
        }
        assert_eq!(matched, 27);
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
    fn diagnostics_distinguish_budget_failures_and_ocr_unavailability() {
        assert_eq!(
            Error::DetectionLimit.reading_notice(),
            "ocr_detection_budget"
        );
        assert_eq!(
            Error::RecognitionLimit.reading_notice(),
            "ocr_recognition_budget"
        );
        assert_eq!(
            Error::MissingAssets.reading_notice(),
            "ocr_model_unavailable"
        );
        assert_eq!(Error::Engine.reading_notice(), "ocr_execution_failed");
    }

    #[test]
    fn cropped_and_rotated_ocr_evidence_describes_the_recognizer_input() {
        let region = RasterRegion {
            left: 30,
            top: 40,
            right: 130,
            bottom: 240,
        };
        let turn = QuarterTurn::Deg90;
        let transform = OcrTransform::new([400, 500], Some(region), turn);
        assert_eq!(transform.display_region_pixels, [30, 40, 130, 240]);
        assert_eq!(transform.applied, turn);
        assert_eq!(transform.input_dimensions(), Some([200, 100]));
        let original = OcrTransform::new([400, 500], None, QuarterTurn::Deg180);
        assert_eq!(original.display_region_pixels, [0, 0, 400, 500]);
        assert_eq!(original.input_dimensions(), Some([400, 500]));
        assert_eq!(
            OcrTransform {
                display_region_pixels: [3, 0, 2, 1],
                applied: turn,
            }
            .input_dimensions(),
            None
        );
    }

    #[test]
    fn internal_geometry_evidence_does_not_change_the_preview_wire_format() {
        let page = Page {
            page: 0,
            page_count: 1,
            page_kind: pdf::OcrPageKind::Indeterminate,
            image: String::new(),
            lines: Vec::new(),
            coverage: Coverage::NotProcessed,
            notices: Vec::new(),
            orientation: Decision::unavailable(),
            structure: structure::analyze(Vec::new(), PageKind::Unknown),
            table_hints: Vec::new(),
            table_review: Default::default(),
            #[cfg(windows)]
            tatr: None,
            pdf_crop: [0.; 4],
            pdf_rotation: 0,
            evidence: PageEvidence {
                display_pixels: Some([400, 500]),
                ..Default::default()
            },
        };
        let wire = serde_json::to_value(page).unwrap();
        assert!(wire.get("evidence").is_none());
        assert_eq!(wire["pdfRotation"], 0);
        assert!(wire.get("structure").is_some());
    }

    #[test]
    fn overlapping_duplicate_lines_keep_distinct_native_glyph_evidence() {
        let bounds = [0.1, 0.1, 0.8, 0.4];
        let earlier = [[1., 5.], [2., 5.], [2., 6.], [1., 6.]];
        let later = [[3., 5.], [4., 5.], [4., 6.], [3., 6.]];
        let line = |source| {
            (
                SourceLine {
                    text: "é".into(),
                    bounds,
                    source,
                },
                bounds,
            )
        };
        let (structure, order) = structure::analyze_with_line_order(
            vec![
                line(Source::Native),
                line(Source::Native),
                line(Source::Ocr),
            ],
            PageKind::Mixed,
        );
        let glyph = |quad| NativeGlyph {
            start: 0,
            end: 2,
            quad,
        };
        let touched = place_native_glyphs(
            vec![vec![glyph(earlier)], vec![glyph(later)]],
            order,
            &structure,
        );
        assert_eq!(structure.text, "é\né\né");
        assert_eq!(
            touched
                .iter()
                .map(|g| (g.start, g.end, g.quad))
                .collect::<Vec<_>>(),
            [(0, 2, earlier), (3, 5, later)]
        );
        assert_eq!(structure.lines[2].source, Source::Ocr);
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
