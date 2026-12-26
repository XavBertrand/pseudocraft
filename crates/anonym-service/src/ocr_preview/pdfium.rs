//! Optional, read-only Windows PDFium route. Only this bounded wire format
//! crosses from the untrusted worker into OCR. No execution or request relay.
use std::{
    fs::{File, OpenOptions},
    io::{self, Cursor, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

use pseudocraft_windows_sandbox_probe::{Request, Sandbox};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{frame::Frame, *};

const ENGINE: &str = "pdfium-159.0.8149.0";
const DLL_PIN: &str = "42d87f68957d745ce9377dfb1d8d63691e19082a7ec29ff421d22779d3142b29";
const FILE_CAP: u64 = 16 * 1024 * 1024;
const FILE_SHARE_READ: u32 = 1;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
const MAX_PAGES: usize = 32;
const MAX_SIDE_PT: f32 = 4096.;
const MIN_DPI: u16 = 36;
const PREFERRED_DPI: u16 = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    schema: u8,
    engine: String,
    status: String,
    page_count: usize,
    pages: Vec<InventoryPage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryPage {
    index: usize,
    status: String,
    width_pt: Option<f32>,
    height_pt: Option<f32>,
    render_budget_200dpi: Option<bool>,
}

#[derive(Clone, Copy)]
struct Geometry {
    width_pt: f32,
    height_pt: f32,
}

impl InventoryPage {
    fn geometry(&self) -> Option<Geometry> {
        let geometry = Geometry {
            width_pt: self.width_pt?,
            height_pt: self.height_pt?,
        };
        [geometry.width_pt, geometry.height_pt]
            .iter()
            .all(|p| p.is_finite() && *p > 0. && *p <= MAX_SIDE_PT)
            .then_some(geometry)
    }
}

impl Geometry {
    /// The producer reports the complete f32 display geometry (its result
    /// already includes declared PDF rotation). This independently enforces
    /// the size contract, not the truth of page contents.
    fn dimensions(self, dpi: u16) -> Option<[u32; 2]> {
        if !(MIN_DPI..=PREFERRED_DPI).contains(&dpi) {
            return None;
        }
        let px = |pt: f32| (f64::from(pt) * f64::from(dpi) / 72.).ceil() as u32;
        let [w, h] = [px(self.width_pt), px(self.height_pt)];
        (w > 0
            && h > 0
            && w <= MAX_RASTER_SIDE
            && h <= MAX_RASTER_SIDE
            && w.checked_mul(h)
                .is_some_and(|pixels| pixels <= MAX_RASTER_AREA))
        .then_some([w, h])
    }

    fn preview_dpi(self) -> Option<u16> {
        (MIN_DPI..=PREFERRED_DPI)
            .rev()
            .find(|&dpi| self.dimensions(dpi).is_some())
    }
}

fn read_frame(bytes: &[u8], expected: [u32; 2]) -> Result<Frame, Error> {
    let frame = Frame::read(Cursor::new(bytes)).map_err(|_| Error::Render)?;
    if frame.dimensions() != expected {
        return Err(Error::Render);
    }
    Ok(frame)
}

fn read_inventory(bytes: &[u8]) -> Result<Vec<InventoryPage>, Error> {
    if bytes.len() > 16 * 1024 {
        return Err(Error::Limit);
    }
    let report: Inspect = serde_json::from_slice(bytes).map_err(|_| Error::Render)?;
    if report.schema != 1
        || report.engine != ENGINE
        || report.status != "opened"
        || !(1..=MAX_PAGES).contains(&report.page_count)
        || report.page_count != report.pages.len()
    {
        return Err(Error::Render);
    }
    for (index, page) in report.pages.iter().enumerate() {
        if index != page.index
            || !match page.status.as_str() {
                "geometry_read" => page.geometry().is_some_and(|geometry| {
                    page.render_budget_200dpi == Some(geometry.dimensions(PREFERRED_DPI).is_some())
                }),
                "page_load" | "page_geometry_limit" => {
                    page.width_pt.is_none()
                        && page.height_pt.is_none()
                        && page.render_budget_200dpi.is_none()
                }
                _ => false,
            }
        {
            return Err(Error::Render);
        }
    }
    Ok(report.pages)
}

fn pinned(path: &Path, digest: &str) -> Result<File, Error> {
    files::validate_local(path, false).map_err(Error::File)?;
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| Error::Render)?;
    let meta = file.metadata().map_err(|_| Error::Render)?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !(1..=FILE_CAP).contains(&meta.len())
    {
        return Err(Error::Render);
    }
    let mut hash = Sha256::new();
    io::copy(&mut (&mut file).take(FILE_CAP + 1), &mut hash).map_err(|_| Error::Render)?;
    if format!("{:x}", hash.finalize()) != digest {
        return Err(Error::Render);
    }
    use std::io::Seek;
    file.rewind().map_err(|_| Error::Render)?;
    Ok(file)
}

fn stage_pin(assets: &Path, stage: &Path, leaf: &str, digest: &str) -> Result<File, Error> {
    let source = pinned(&assets.join(leaf), digest)?;
    let destination = stage.join(leaf);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&destination)
        .map_err(|_| Error::Render)?;
    io::copy(&mut source.take(FILE_CAP + 1), &mut output).map_err(|_| Error::Render)?;
    output.flush().map_err(|_| Error::Render)?;
    drop(output);
    // Keep an open read-only sharing lock on these exact staged files for
    // every request. None of the document bytes enter this directory.
    pinned(&destination, digest)
}

pub(super) struct Document {
    sandbox: Sandbox,
    _pinned_files: [File; 2],
    stage: tempfile::TempDir,
    pdf: Vec<u8>,
    pages: Vec<InventoryPage>,
    hybrid: Option<HybridDocument>,
}

impl Document {
    pub(super) fn open(pdf: Vec<u8>, assets: &Path, allow_hybrid: bool) -> Result<Self, Error> {
        let pin = option_env!("PSEUDOCRAFT_PDFIUM_WORKER_SHA256").ok_or(Error::Render)?;
        let temp = std::env::temp_dir();
        files::validate_local(&temp, false).map_err(Error::File)?;
        let stage = tempfile::Builder::new()
            .prefix("PseudoCraft.PDF.")
            .tempdir_in(&temp)
            .map_err(|_| Error::Render)?;
        let profile = stage
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(Error::Render)?;
        let mut sandbox = Sandbox::new(profile, stage.path()).map_err(|_| Error::Render)?;
        let pinned = [
            stage_pin(assets, stage.path(), "pseudocraft-pdfium-worker.exe", pin)?,
            stage_pin(assets, stage.path(), "pdfium.dll", DLL_PIN)?,
        ];
        let response = sandbox
            .request(stage.path(), &pdf, Request::Inspect)
            .map_err(|_| Error::Render)?;
        let pages = read_inventory(&response)?;
        // Do not parse again when the native route had rejected validity. No
        // alternative renderer is ever substituted for the confined worker.
        let hybrid = allow_hybrid
            .then(|| HybridDocument::new(&pdf, pages.len()))
            .flatten();
        Ok(Self {
            sandbox,
            _pinned_files: pinned,
            stage,
            pdf,
            pages,
            hybrid,
        })
    }

    pub(super) fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn raster(&mut self, page: usize, dpi: u16) -> Result<Frame, Error> {
        let expected = self
            .pages
            .get(page)
            .ok_or(Error::OutOfRange)?
            .geometry()
            .and_then(|geometry| geometry.dimensions(dpi))
            .ok_or(Error::Render)?;
        let bytes = self
            .sandbox
            .request(self.stage.path(), &self.pdf, Request::Render { page, dpi })
            .map_err(|_| Error::Render)?;
        read_frame(&bytes, expected)
    }

    pub(super) fn preview(
        &mut self,
        engine: &mut Reader,
        page: usize,
        manual: Option<QuarterTurn>,
        table_review: bool,
    ) -> Result<Page, Error> {
        let meta = self.pages.get(page).ok_or(Error::OutOfRange)?;
        // The strict PDFCraft path may prove native coverage. PDFium's
        // positioned candidates can only corroborate individual rendered lines.
        let mut result = Page {
            page,
            page_count: self.page_count(),
            page_kind: pdf::OcrPageKind::Indeterminate,
            image: String::new(),
            lines: Vec::new(),
            coverage: Coverage::NotProcessed,
            notices: vec!["pdfium_raster_review"],
            table_hints: Vec::new(),
            table_review: Default::default(),
            tatr: None,
            orientation: Decision::unavailable(),
            structure: structure::analyze(Vec::new(), PageKind::Unknown),
            // Coordinates for this route are fractions of the rendered frame
            // only. PDF points and intrinsic rotation are not attested by IPC.
            pdf_crop: [0.; 4],
            pdf_rotation: 0,
            evidence: PageEvidence::default(),
        };
        let Some(geometry) = meta.geometry() else {
            result.notices.push("render_unavailable");
            return Ok(result);
        };
        let Some(dpi) = geometry.preview_dpi() else {
            result.notices.push("raster_budget");
            return Ok(result);
        };
        if dpi < PREFERRED_DPI {
            result.notices.push("raster_reduced_resolution");
        }
        let frame = match self.raster(page, dpi) {
            Ok(frame) => frame,
            Err(_) => {
                result.notices.push("render_unavailable");
                return Ok(result);
            }
        };
        let mut png = Vec::new();
        frame.write_png(&mut png)?;
        result.image = STANDARD.encode(png);
        let dimensions = frame.dimensions();
        result.evidence.display_pixels = Some(dimensions);
        result.evidence.display_points = Some([geometry.width_pt, geometry.height_pt]);
        let selection = self.hybrid.as_ref().and_then(|hybrid| {
            hybrid.page(page, [geometry.width_pt, geometry.height_pt], dimensions)
        });
        match selection {
            Some(HybridPage::Native {
                admission,
                structure,
                glyphs,
            }) => {
                result.evidence.native_glyphs = glyphs;
                result.notices.remove(0);
                result.notices.push("verified_native_preserved");
                let decision = manual.map_or_else(Decision::unavailable, Decision::manual);
                finish(&mut result, decision, structure, Some(admission));
                if table_review {
                    let native = self.table_native(&result);
                    self.add_table_review(engine, &frame, &mut result, native);
                }
                return Ok(result);
            }
            Some(HybridPage::Targeted {
                admission,
                lines,
                glyphs,
                region,
            }) => {
                if let Some(cropped) = frame.crop(region)
                    && let Ok((decision, raster_lines)) =
                        engine.recognize_worker_lines(cropped, manual)
                {
                    result.evidence.ocr = Some(OcrTransform::new(
                        dimensions,
                        Some(region),
                        decision.applied,
                    ));
                    result.notices.remove(0);
                    result.notices.push("verified_native_preserved");
                    if raster_lines.is_empty() {
                        result.notices.push("empty_raster_transcript");
                        if !lines.is_empty() {
                            result.notices.push("ocr_partial_result");
                        }
                    }
                    let orderable = lines
                        .into_iter()
                        .map(|line| {
                            let bounds = line.bounds;
                            (line, bounds)
                        })
                        .chain(map_ocr_lines(
                            raster_lines,
                            decision.applied,
                            Some(region.normalized(dimensions[0], dimensions[1])),
                        ))
                        .collect();
                    let (structure, order) =
                        structure::analyze_with_line_order(orderable, PageKind::Mixed);
                    result.evidence.native_glyphs = place_native_glyphs(glyphs, order, &structure);
                    finish(&mut result, decision, structure, Some(admission));
                    if table_review {
                        let native = self.table_native(&result);
                        self.add_table_review(engine, &frame, &mut result, native);
                    }
                    return Ok(result);
                }
                // Failed targeted recognition must not silently return only
                // the native text while leaving the image unprocessed.
                result.notices.push("mixed_raster_only");
            }
            None => (),
        }
        let mut native = None;
        match engine.recognize_worker_frame(frame.clone(), manual) {
            Ok(read) => {
                result.evidence.ocr = Some(OcrTransform::new(
                    dimensions,
                    None,
                    read.orientation.applied,
                ));
                let mut structure = read.structure;
                if read.orientation.applied == QuarterTurn::Deg0 {
                    native = self.native_candidates(page);
                    if let Some(native) = &native {
                        let candidates = native.transcript_candidates();
                        let count;
                        (structure, count) =
                            native_review::prefer(structure, &candidates, |bounds, expected| {
                                corroborate_crop(engine, &frame, bounds, expected)
                            });
                        if count > 0 {
                            result.notices.push("corroborated_native_preserved");
                        }
                    }
                }
                finish(&mut result, read.orientation, structure, None);
            }
            Err(error) => {
                result.record_ocr_failure(error, false);
                if table_review {
                    native = self.table_native(&result);
                }
            }
        }
        let candidates = native
            .as_ref()
            .map(diagnostic::NativeV1::transcript_candidates);
        if table_review {
            self.add_table_review(engine, &frame, &mut result, native);
        }
        // After the tables, which may have taken the PDF's own text.
        if let Some(candidates) = candidates {
            let before = result.structure.text.clone();
            native_review::flag_numbers(&mut result.structure, &candidates, |bounds| {
                read_cell_crop(engine, &frame, bounds)
            });
            if result.structure.text != before {
                use_structure_lines(&mut result);
            }
        }
        if matches!(result.coverage, Coverage::NotProcessed)
            && result.lines.iter().any(|line| !line.text.trim().is_empty())
        {
            result.notices.push("ocr_partial_result");
        }
        Ok(result)
    }

    fn native_candidates(&mut self, page: usize) -> Option<diagnostic::NativeV1> {
        let g = self.pages.get(page)?.geometry()?;
        let bytes = self
            .sandbox
            .request(self.stage.path(), &self.pdf, Request::NativeV1 { page })
            .ok()
            .map(zeroize::Zeroizing::new)?;
        diagnostic::native_frame(&bytes, page, [g.width_pt, g.height_pt]).ok()
    }

    fn table_native(&mut self, page: &Page) -> Option<diagnostic::NativeV1> {
        if page.orientation.applied != QuarterTurn::Deg0 {
            return None;
        }
        self.native_candidates(page.page)
    }

    fn add_table_review(
        &mut self,
        engine: &mut Reader,
        frame: &Frame,
        page: &mut Page,
        native: Option<diagnostic::NativeV1>,
    ) {
        use self::diagnostic::{geometry_frame, page_metrics};
        use super::table_review::Status;

        if page.orientation.applied != QuarterTurn::Deg0 {
            page.table_review.status = Status::UnsupportedOrientation;
            return;
        }
        let Some(g) = self.pages[page.page].geometry() else {
            return;
        };
        let dims = [g.width_pt, g.height_pt];
        let positioned = native
            .as_ref()
            .map_or_else(Vec::new, diagnostic::NativeV1::positioned);
        let images = native
            .as_ref()
            .and_then(diagnostic::NativeV1::displayed_image_inventory);
        let mut strokes = Vec::new();
        if let Some(native) = native
            && let Ok(raw) = self.sandbox.request(
                self.stage.path(),
                &self.pdf,
                Request::GeometryV1 { page: page.page },
            )
            && let Ok(geometry) = geometry_frame(&raw, page.page, dims)
        {
            strokes = geometry.displayed_strokes();
            let (geometry, _, bounds) = page_metrics(geometry, native);
            let hints = table_review::vector(&page.structure, &geometry, &bounds, dims);
            if !hints.is_empty() {
                page.table_hints = hints;
                page.table_review.status = Status::Geometry;
                return;
            }
        }
        let allow_splits = page.evidence.native_glyphs.is_empty()
            && page.evidence.pdf_viewport.is_none()
            && page.structure.coverage != structure::Coverage::VerifiedNative;
        let reading = tatr_review::ReadingEvidence {
            positioned: &positioned,
            known_images: images.as_deref(),
            allow_reflow: allow_splits,
            allow_verified_empty_rows: false,
        };
        if let Some(mut models) = engine.take_table_transformer() {
            let (hints, tables, report) = tatr_review::analyze(
                &mut models,
                frame,
                &mut page.structure,
                reading,
                &strokes,
                |bounds| tatr_review::read_table_cell(engine, frame, bounds),
            );
            engine.tatr = Some(models);
            if report.native_grids > 0 || report.split_lines > 0 {
                use_structure_lines(page);
            }
            page.tatr = Some(report);
            page.table_hints = hints;
            if !tables.is_empty() {
                page.evidence.tatr_tables = tables;
                return;
            }
        } else {
            page.tatr = Some(TatrReport {
                status: "modelsUnavailable",
                ..Default::default()
            });
        }
        let (hints, tables, quantities, expected) =
            tatr_review::quantity::analyze(frame, &mut page.structure, &reading);
        if quantities > 0 {
            use_structure_lines(page);
            page.tatr = Some(TatrReport {
                status: "nativeQuantities",
                detected: tables.len(),
                proposals: tables.len(),
                corroborated: tables.len(),
                native_grids: tables.len(),
                quantity_rows: quantities,
                quantity_expected: expected,
                issues: if quantities < expected {
                    vec!["unverifiedQuantities"]
                } else {
                    Vec::new()
                },
                ..Default::default()
            });
            page.table_hints = hints;
            page.evidence.tatr_tables = tables;
            return;
        }
        if !page.table_hints.is_empty() {
            return;
        }
        // Do not require aligned rows, native eligibility, or a previous
        // text-only candidate. Layout::Ambiguous is a normal fallback input.
        if let Some(mut fallback) = engine.table_fallback.take() {
            let (hint, report) =
                fallback.suggest(frame, &page.structure, &positioned, |bounds, expected| {
                    match expected {
                        Some(text) => {
                            corroborate_crop(engine, frame, bounds, text).then(|| text.to_owned())
                        }
                        None => read_cell_crop(engine, frame, bounds),
                    }
                });
            page.table_hints.extend(hint);
            page.table_review = report;
            engine.table_fallback = Some(fallback);
        }
    }
}

fn use_structure_lines(page: &mut Page) {
    page.lines = page
        .structure
        .lines
        .iter()
        .map(|line| Line {
            text: line.text.clone(),
            bounds: line.bounds,
            pdf_bounds: None,
        })
        .collect();
}

fn corroborate_crop(
    engine: &mut Reader,
    frame: &Frame,
    [l, t, r, b]: [f32; 4],
    expected: &str,
) -> bool {
    let [w, h] = frame.dimensions();
    let region = RasterRegion {
        left: ((l * w as f32).floor() as u32).saturating_sub(2),
        top: ((t * h as f32).floor() as u32).saturating_sub(2),
        right: ((r * w as f32).ceil() as u32).saturating_add(2).min(w),
        bottom: ((b * h as f32).ceil() as u32).saturating_add(2).min(h),
    };
    if region.w() > 900 || region.h() > 180 {
        return false;
    }
    let Some(crop) = frame.crop(region) else {
        return false;
    };
    let [w, h] = crop.dimensions();
    let Ok(lines) = engine.read_review_crop(crop.pixels(), w, h) else {
        return false;
    };
    matches!(
        lines.as_slice(),
        [line] if !line.text.trim().is_empty()
            && line.text.split_whitespace().eq(expected.split_whitespace())
    )
}

fn read_cell_crop(engine: &mut Reader, frame: &Frame, [l, t, r, b]: [f32; 4]) -> Option<String> {
    let [w, h] = frame.dimensions();
    // Inward rounding on the horizontal axis cannot read a neighbouring
    // cell. The crop has already been intersected with the source OCR line.
    let region = RasterRegion {
        left: (l * w as f32).ceil() as u32,
        top: (t * h as f32).ceil() as u32,
        right: (r * w as f32).floor() as u32,
        bottom: (b * h as f32).floor() as u32,
    };
    if region.left >= region.right
        || region.top >= region.bottom
        || region.w() > 900
        || region.h() > 180
    {
        return None;
    }
    let crop = frame.crop(region)?;
    let [w, h] = crop.dimensions();
    let mut lines = engine.read_review_crop(crop.pixels(), w, h).ok()?;
    if lines.len() != 1 {
        return None;
    }
    lines.pop().map(|line| line.text)
}

fn finish(
    page: &mut Page,
    decision: Decision,
    structure: structure::PageStructure,
    admission: Option<pdf::OcrPageAdmission>,
) {
    page.orientation = decision;
    if admission.is_none_or(|a| a.kind != pdf::OcrPageKind::Native)
        && matches!(
            decision.status,
            orientation::Status::Unavailable | orientation::Status::Uncertain
        )
    {
        page.notices.push("rotation_uncertain");
    }
    if let Some(admission) = admission {
        page.page_kind = admission.kind;
        page.pdf_crop = admission.crop;
        page.pdf_rotation = admission.pdf_rotation;
        page.evidence.pdf_viewport = Some((admission.crop, admission.pdf_rotation));
    }
    page.lines = structure
        .lines
        .iter()
        .map(|line| Line {
            text: line.text.clone(),
            bounds: line.bounds,
            pdf_bounds: admission.and_then(|a| pdf_bounds(line.bounds, a)),
        })
        .collect();
    if page.lines.is_empty() {
        page.notices.push("empty_transcript");
    } else if page.lines.iter().any(|line| line.text.trim().is_empty()) {
        page.notices.push("unreadable_lines");
    }
    page.structure = structure;
    page.coverage = Coverage::NeedsReview;
}

pub(super) fn diagnose(
    path: &Path,
    assets: &Path,
) -> Result<diagnostic::Document, diagnostic::Error> {
    use self::diagnostic::{Error as D, assemble, geometry_frame, native_frame};

    let (_, input) = files::read_ocr_pdf_source(path).map_err(|_| D::Source)?;
    // No PDF bytes are transferred to PDFCraft or any second engine here.
    if !input.starts_with(b"%PDF-") {
        return Err(D::Source);
    }
    let mut doc = Document::open(input, assets, false).map_err(|_| D::WorkerUnavailable)?;
    let mut frames = Vec::with_capacity(doc.pages.len());
    let mut candidate_bytes = 0usize;
    for page in 0..doc.pages.len() {
        let Some(Geometry {
            width_pt,
            height_pt,
        }) = doc.pages[page].geometry()
        else {
            frames.push(None);
            continue;
        };
        let dims = [width_pt, height_pt];
        let geometry = doc
            .sandbox
            .request(doc.stage.path(), &doc.pdf, Request::GeometryV1 { page })
            .map_err(|_| D::WorkerUnavailable)?;
        let geometry = geometry_frame(&geometry, page, dims)?;
        let native = zeroize::Zeroizing::new(
            doc.sandbox
                .request(doc.stage.path(), &doc.pdf, Request::NativeV1 { page })
                .map_err(|_| D::WorkerUnavailable)?,
        );
        let native = native_frame(&native, page, dims)?;
        candidate_bytes = candidate_bytes.saturating_add(native.text_bytes());
        if candidate_bytes > diagnostic::MAX_DOCUMENT_TEXT {
            return Err(D::TextBudget);
        }
        frames.push(Some((geometry, native)));
    }
    assemble(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn pdf() -> Vec<u8> {
        // Independent, intentionally not on the research worker allowlist;
        // larger than a pipe buffer, with one filled rectangle on the page.
        let mut bytes = b"%PDF-1.4\n%\xb5\xb5\n".to_vec();
        let mut drawing = b"q 0 g 0 0 30 30 re f Q\n".to_vec();
        drawing.extend(std::iter::repeat_n(b' ', 12 * 1024));
        drawing.push(b'\n');
        let mut stream = format!("<< /Length {} >>\nstream\n", drawing.len()).into_bytes();
        stream.extend(drawing);
        stream.extend(b"endstream");
        let body: [&[u8]; 4] = [
            b"<< /Type /Catalog /Pages 2 0 R >>",
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 71 72] /Resources << >> /Contents 4 0 R >>",
            &stream,
        ];
        let mut offsets = Vec::new();
        for (i, object) in body.iter().enumerate() {
            offsets.push(bytes.len());
            writeln!(bytes, "{} 0 obj", i + 1).unwrap();
            bytes.extend(*object);
            bytes.extend(b"\nendobj\n");
        }
        let xref = bytes.len();
        bytes.extend(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            writeln!(bytes, "{offset:010} 00000 n ").unwrap();
        }
        writeln!(
            bytes,
            "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
        )
        .unwrap();
        bytes
    }

    #[test]
    fn rejects_worker_metadata_with_unknown_fields_or_wrong_count() {
        let response = |count, extra| {
            format!(
                r#"{{"schema":1,"engine":"{ENGINE}","status":"opened","page_count":{count},"pages":[{{"index":0,"status":"geometry_read","width_pt":71,"height_pt":72,"render_budget_200dpi":true{extra}}}]}}"#
            )
        };
        assert!(read_inventory(response(1, "").as_bytes()).is_ok());
        assert!(read_inventory(response(2, "").as_bytes()).is_err());
        assert!(
            read_inventory(response(1, ",\"request\":\"https://example.invalid\"").as_bytes())
                .is_err()
        );
    }

    #[test]
    fn raster_uses_page_geometry_and_checks_the_frame_independently() {
        let geometry = Geometry {
            width_pt: 71.0004,
            height_pt: 84.,
        };
        assert_eq!(geometry.dimensions(72), Some([72, 84]));
        assert_eq!(geometry.preview_dpi(), Some(200));
        assert_eq!(geometry.dimensions(MIN_DPI - 1), None);

        let geometry = Geometry {
            width_pt: MAX_SIDE_PT,
            height_pt: MAX_SIDE_PT,
        };
        let dpi = geometry.preview_dpi().unwrap();
        assert_eq!(dpi, 43);
        assert!(geometry.dimensions(dpi).is_some());
        assert_eq!(geometry.dimensions(dpi + 1), None);

        let frame = b"P5\n2 1\n255\n\x00\xff";
        assert!(read_frame(frame, [2, 1]).is_ok());
        assert!(read_frame(frame, [1, 2]).is_err());
    }

    #[test]
    fn inventory_preserves_skipped_page_indices_and_rejects_bad_budget_claims() {
        let inventory = |budget| {
            format!(
                r#"{{"schema":1,"engine":"{ENGINE}","status":"opened","page_count":2,"pages":[{{"index":0,"status":"page_load"}},{{"index":1,"status":"geometry_read","width_pt":4096,"height_pt":4096,"render_budget_200dpi":{budget}}}]}}"#
            )
        };
        let pages = read_inventory(inventory(false).as_bytes()).unwrap();
        assert!(pages[0].geometry().is_none());
        assert_eq!(pages[1].index, 1);
        assert_eq!(pages[1].geometry().unwrap().preview_dpi(), Some(43));
        assert!(read_inventory(inventory(true).as_bytes()).is_err());
    }

    #[test]
    #[ignore = "requires the pinned distribution assets, and BFE and LPAC on Windows"]
    fn packaged_worker() {
        let assets = std::env::var_os("PSEUDOCRAFT_PDFIUM_TEST_ASSETS").expect("packaged assets");
        let assets = Path::new(&assets);
        let source = pdf();
        // Direct execution must refuse before loading PDFium, even on a
        // runner that may be inside a Job (the desktop token is not LPAC).
        let direct = Command::new(assets.join("pseudocraft-pdfium-worker.exe"))
            .arg("--library")
            .arg(assets.join("pdfium.dll"))
            .arg("inspect")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut direct = direct;
        direct.stdin.take().unwrap().write_all(&source).unwrap();
        let response = direct.wait_with_output().unwrap();
        assert!(!response.status.success());
        assert!(response.stdout.is_empty());
        assert!(String::from_utf8_lossy(&response.stderr).contains("windows_confinement_required"));

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("independent.pdf");
        std::fs::write(&path, source).unwrap();
        let crate::document::Loaded::Ocr(input) =
            crate::document::load(&path).expect("application admission")
        else {
            panic!("a vector-only PDF must not become an exportable review");
        };
        // Deliberately change the path after intake. The broker must render
        // the bytes classified by the common desktop document entry point.
        std::fs::write(path, b"changed after load").unwrap();
        let mut preview = input.open(assets).expect("LPAC application transport");
        assert_eq!(preview.page_count(), 1);
        let PreviewSource::Confined(opened) = &mut preview.0 else {
            panic!("expected confined PDFium route");
        };
        let image = opened
            .raster(0, 72)
            .expect("LPAC PDFium render on an independent PDF");
        assert_eq!(image.dimensions(), [71, 72]);
        assert_eq!(image.dark_pixels([0., 0.8, 0.2, 1.], 32, 4), Some(4));
        assert_eq!(image.dark_pixels([0.8, 0., 1., 0.2], 32, 4), Some(0));
        assert!(opened.raster(1, 72).is_err());
        let mixed_path = temp.path().join("mixed.pdf");
        std::fs::write(
            &mixed_path,
            include_bytes!("../../tests/fixtures/ocr-review/mixed.pdf"),
        )
        .unwrap();
        let crate::document::Loaded::Ocr(mixed) =
            crate::document::load(&mixed_path).expect("desktop mixed intake")
        else {
            panic!("image text cannot bypass the OCR path");
        };
        let PreviewSource::Confined(mut mixed) = mixed.open(assets).expect("LPAC mixed intake").0
        else {
            panic!("the hybrid path must still use LPAC");
        };
        let geometry = mixed.pages[0].geometry().expect("display geometry");
        let frame = mixed
            .raster(0, 72)
            .expect("worker renders same verified snapshot");
        let plan = mixed.hybrid.as_ref().expect("strict hybrid plan");
        assert!(matches!(
            plan.page(
                0,
                [geometry.width_pt, geometry.height_pt],
                frame.dimensions()
            ),
            Some(HybridPage::Targeted { .. })
        ));
        assert!(Document::open(b"%PDF-1.4\n".to_vec(), assets, true).is_err());
    }
    #[test]
    #[ignore = "requires pinned binaries and Windows LPAC/BFE; run via the CI qualification step"]
    fn packaged_worker_geometry() {
        let assets = std::env::var_os("PSEUDOCRAFT_PDFIUM_TEST_ASSETS").expect("packaged assets");
        let assets = Path::new(&assets);
        let source = diagnostic::tests::ruled_pdf(0);
        // No driver can get these new verb responses by directly invoking
        // the pinned worker with a regular Windows token.
        for mode in ["geometry-v1", "native-v1"] {
            let response = Command::new(assets.join("pseudocraft-pdfium-worker.exe"))
                .arg("--library")
                .arg(assets.join("pdfium.dll"))
                .args([mode, "0"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .unwrap();
            assert!(!response.status.success());
            assert!(response.stdout.is_empty());
            assert!(
                String::from_utf8_lossy(&response.stderr).contains("windows_confinement_required")
            );
        }
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("geometry-fixture.pdf");
        std::fs::write(&path, source).unwrap();
        let d = diagnose(&path, assets).expect("two versioned LPAC requests");
        let page = &d.pages[0];
        assert_eq!(page.kind, diagnostic::PageKind::Native);
        assert!(page.text_unverified);
        assert_eq!(page.status, diagnostic::Status::Structured);
        assert_eq!(page.tables.len(), 1);
        assert_eq!((page.tables[0].rows, page.tables[0].columns), (2, 2));
        let content = &page.tables[0].cells[3].content;
        assert!(
            matches!(content, crate::document_geometry::CellContent::Elements(ids)
            if ids.len() == 1 && page.fragments[ids[0]] == "-19.60")
        );
        assert!(page.literal.is_empty());
        for turn in [90, 180, 270] {
            std::fs::write(&path, diagnostic::tests::ruled_pdf(turn)).unwrap();
            let d = diagnose(&path, assets).expect("rotated viewport in LPAC");
            let frame = d.geometry.pages()[0].frame;
            assert_eq!(
                frame.pdf_viewport,
                Some(([20., 25., 220., 205.], turn as u16))
            );
            assert_eq!(
                frame.displayed_points,
                Some(if turn == 180 {
                    [200., 180.]
                } else {
                    [180., 200.]
                })
            );
            let page = &d.pages[0];
            assert_eq!(page.fragments.len(), 4);
            assert_eq!(page.status, diagnostic::Status::Structured);
            assert_eq!(page.tables.len(), 1);
            let table = &page.tables[0];
            assert_eq!((table.rows, table.columns), (2, 2));
            assert!(
                matches!(&table.cells[3].content, crate::document_geometry::CellContent::Elements(ids)
                if ids.len() == 1 && page.fragments[ids[0]] == "-19.60")
            );
        }
    }
}
