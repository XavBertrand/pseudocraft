//! Optional, read-only Windows PDFium route. Only this bounded wire format
//! crosses from the untrusted worker into OCR. No execution or request relay.
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

use pseudocraft_windows_sandbox_probe::{Request, Sandbox};
use serde::Deserialize;

use super::*;

const ENGINE: &str = "pdfium-159.0.8149.0";
const DLL_PIN: &str = "42d87f68957d745ce9377dfb1d8d63691e19082a7ec29ff421d22779d3142b29";
const FILE_CAP: u64 = 16 * 1024 * 1024;
const FILE_SHARE_READ: u32 = 1;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
const MAX_PAGES: usize = 32;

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
        let bounded = |v: Option<f32>| v.is_some_and(|p| p.is_finite() && p > 0. && p <= 4096.);
        if index != page.index
            || !match page.status.as_str() {
                "geometry_read" => {
                    bounded(page.width_pt)
                        && bounded(page.height_pt)
                        && page.render_budget_200dpi.is_some()
                }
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
}

impl Document {
    pub(super) fn open(pdf: Vec<u8>, assets: &Path) -> Result<Self, Error> {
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
        Ok(Self {
            sandbox,
            _pinned_files: pinned,
            stage,
            pdf,
            pages,
        })
    }

    pub(super) fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn raster(&mut self, page: usize, dpi: u16) -> Result<compat_research::Frame, Error> {
        let bytes = self
            .sandbox
            .request(self.stage.path(), &self.pdf, Request::Render { page, dpi })
            .map_err(|_| Error::Render)?;
        compat_research::Frame::read(Cursor::new(bytes)).map_err(|_| Error::Render)
    }

    pub(super) fn preview(
        &mut self,
        engine: &mut Reader,
        page: usize,
        manual: Option<QuarterTurn>,
    ) -> Result<Page, Error> {
        let meta = self.pages.get(page).ok_or(Error::OutOfRange)?;
        let mut result = Page {
            page,
            page_count: self.page_count(),
            page_kind: pdf::OcrPageKind::Indeterminate,
            image: String::new(),
            lines: Vec::new(),
            coverage: Coverage::NotProcessed,
            notices: vec!["pdfium_raster_review"],
            orientation: Decision::unavailable(),
            structure: structure::analyze(Vec::new(), PageKind::Unknown),
            // Coordinates for this route are fractions of the rendered frame
            // only. PDF points and intrinsic rotation are not attested by IPC.
            pdf_crop: [0.; 4],
            pdf_rotation: 0,
        };
        let (Some(width), Some(height)) = (meta.width_pt, meta.height_pt) else {
            result.notices.push("render_unavailable");
            return Ok(result);
        };
        // Bounded downscaling for large pages; never relax the frame budget.
        // Leave one-pixel and area headroom for PDFium's outward rounding.
        let dpi = (200.0_f32
            .min(2998.0 * 72.0 / width.max(height))
            .min(72.0 * (5_990_000.0 / (width * height)).sqrt()))
        .floor() as u16;
        if dpi < 36 {
            result.notices.push("raster_budget");
            return Ok(result);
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
        match engine.recognize_worker_frame(frame, manual) {
            Ok(read) => {
                result.orientation = read.orientation;
                if matches!(
                    result.orientation.status,
                    orientation::Status::Unavailable | orientation::Status::Uncertain
                ) {
                    result.notices.push("rotation_uncertain");
                }
                result.structure = read.structure;
                result.lines = result
                    .structure
                    .lines
                    .iter()
                    .map(|line| Line {
                        text: line.text.clone(),
                        bounds: line.bounds,
                        pdf_bounds: None,
                    })
                    .collect();
                if result.lines.is_empty() {
                    result.notices.push("empty_transcript");
                } else if result.lines.iter().any(|line| line.text.trim().is_empty()) {
                    result.notices.push("unreadable_lines");
                }
                result.coverage = Coverage::NeedsReview;
            }
            Err(_) => result.notices.push("recognition_unavailable"),
        }
        Ok(result)
    }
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

        let mut opened = Document::open(source, assets).expect("LPAC application transport");
        assert_eq!(opened.page_count(), 1);
        let image = opened
            .raster(0, 72)
            .expect("LPAC PDFium render on an independent PDF");
        assert_eq!(image.dimensions(), [71, 72]);
        assert_eq!(image.dark_pixels([0., 0.8, 0.2, 1.], 32, 4), Some(4));
        assert_eq!(image.dark_pixels([0.8, 0., 1., 0.2], 32, 4), Some(0));
        assert!(opened.raster(1, 72).is_err());
        assert!(Document::open(b"%PDF-1.4\n".to_vec(), assets).is_err());
    }
}
