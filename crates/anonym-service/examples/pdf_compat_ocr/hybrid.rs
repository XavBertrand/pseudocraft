use anonym_service::ocr_preview::{
    compat_fusion::{FusedPreview, NativeEvidence, NativeLine, OcrRegion, fuse},
    compat_research::{Frame, ResultPage},
    orientation::QuarterTurn,
    structure::{Coverage, Notice, Source, SourceLine},
};
use serde::Deserialize;
use std::{io::Read, path::Path};

#[derive(Deserialize)]
struct Candidate {
    text: String,
    bounds: [f32; 4],
    visibility: String,
}

#[derive(Clone, Copy, Deserialize)]
struct SkippedChars {
    invisible: u32,
    uncertain: u32,
}

#[derive(Deserialize)]
pub struct Inventory {
    schema: u32,
    engine: String,
    status: String,
    index: u32,
    width_pt: f64,
    height_pt: f64,
    coverage: String,
    lines: Vec<Candidate>,
    image_bounds: Vec<[f32; 4]>,
    object_inventory_incomplete: bool,
    skipped: SkippedChars,
}

impl Inventory {
    pub fn load(path: &Path) -> Result<Self, &'static str> {
        let mut data = Vec::new();
        std::fs::File::open(path)
            .map_err(|_| "native_inventory")?
            .take(512 * 1024 + 1)
            .read_to_end(&mut data)
            .map_err(|_| "native_inventory")?;
        if data.len() > 512 * 1024 {
            return Err("native_inventory");
        }
        let val: Self = serde_json::from_slice(&data).map_err(|_| "native_inventory")?;
        if val.schema != 1
            || val.engine != "pdfium-159.0.8149.0"
            || val.status != "native_unverified"
            || val.coverage != "unverified"
            || val.index >= 32
            || [val.width_pt, val.height_pt]
                .iter()
                .any(|v| !(v.is_finite() && 0.0 < *v && *v <= 4096.))
            || val.skipped.invisible > 32768
            || val.skipped.uncertain > 32768
            || val.image_bounds.len() > 128
            || val.lines.len() > 512
            || val.lines.iter().any(|line| {
                line.visibility != "candidate"
                    || !valid(line.bounds)
                    || line.text.is_empty()
                    || line.text.len() > 2048
                    || line.text.chars().any(|c| c.is_control() && c != '\t')
            })
            || val.image_bounds.iter().any(|&b| !valid(b))
        {
            return Err("native_inventory");
        }
        Ok(val)
    }

    pub fn measurements(&self) -> (usize, bool, u32, u32) {
        (
            self.image_bounds.len(),
            self.object_inventory_incomplete,
            self.skipped.invisible,
            self.skipped.uncertain,
        )
    }

    pub fn project(self, frame: &Frame, page: &ResultPage) -> Option<(FusedPreview, usize)> {
        let turn = match page.orientation.applied {
            QuarterTurn::Deg0 => QuarterTurn::Deg0,
            QuarterTurn::Deg90 => QuarterTurn::Deg270,
            QuarterTurn::Deg180 => QuarterTurn::Deg180,
            QuarterTurn::Deg270 => QuarterTurn::Deg90,
        };
        let native = self
            .lines
            .into_iter()
            .map(|entry| {
                // A glyph box entirely without raster evidence is not added as
                // text. Nearby raster ink is necessary, never sufficient for
                // verified visible native provenance.
                let supported = frame.dark_pixels(entry.bounds, 224, 8) == Some(8);
                NativeLine {
                    line: SourceLine {
                        text: entry.text,
                        bounds: entry.bounds,
                        source: Source::Native,
                    },
                    reading_bounds: turn.inverse_bounds(entry.bounds),
                    evidence: if supported {
                        NativeEvidence::PaintedCandidate
                    } else {
                        NativeEvidence::Unverified
                    },
                }
            })
            .collect();
        let mut blank = 0;
        let ocr: Vec<_> = page
            .structure
            .lines
            .iter()
            .filter_map(|line| {
                if line.text.trim().is_empty() && frame.dark_pixels(line.bounds, 255, 1) == Some(0)
                {
                    blank += 1;
                    return None;
                }
                Some(OcrRegion {
                    text: &line.text,
                    source_bounds: line.bounds,
                    reading_bounds: turn.inverse_bounds(line.bounds),
                })
            })
            .collect();
        // Full-page OCR remains in place. The object inventory is diagnostic
        // only, because forms and inline images may not be enumerated.
        let mut preview = fuse(native, &ocr, 0)?;
        if self.skipped.invisible + self.skipped.uncertain > 0
            && !preview
                .structure
                .notices
                .contains(&Notice::UnverifiedTextLayer)
        {
            preview.structure.notices.push(Notice::UnverifiedTextLayer);
            preview.structure.coverage = Coverage::NeedsReview;
        }
        Some((preview, blank))
    }
}

fn valid([l, t, r, b]: [f32; 4]) -> bool {
    0. <= l && l < r && r <= 1. && 0. <= t && t < b && b <= 1.
}

#[cfg(test)]
mod tests {
    use super::*;
    use anonym_service::ocr_preview::{
        orientation::Decision,
        structure::{self, PageKind},
    };

    #[test]
    fn only_filters_pixel_proven_blank_and_preserves_unread_ink() {
        let frame = Frame::read(b"P5\n2 2\n255\n\xff\xff\x00\xff".as_slice()).unwrap();
        let regions = vec![
            SourceLine {
                text: String::new(),
                bounds: [0., 0., 1., 0.5],
                source: Source::Ocr,
            },
            SourceLine {
                text: String::new(),
                bounds: [0., 0.5, 0.5, 1.],
                source: Source::Ocr,
            },
        ];
        let page = ResultPage {
            orientation: Decision::manual(QuarterTurn::Deg0),
            structure: structure::analyze(regions, PageKind::Unknown),
        };
        let inventory = Inventory {
            schema: 1,
            engine: String::new(),
            status: String::new(),
            index: 0,
            width_pt: 2.,
            height_pt: 2.,
            coverage: String::new(),
            lines: Vec::new(),
            image_bounds: Vec::new(),
            object_inventory_incomplete: true,
            skipped: SkippedChars {
                invisible: 0,
                uncertain: 0,
            },
        };
        let (fusion, suppressed) = inventory.project(&frame, &page).unwrap();
        assert_eq!(suppressed, 1);
        assert_eq!(fusion.structure.lines.len(), 1);
        assert!(fusion.structure.notices.contains(&Notice::UnreadableRegion));
    }
}
