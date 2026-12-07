//! Local, snapshot-scoped geometry over an unchanged UTF-8 projection.
//! This is an in-memory contract, not a sidecar file or a frontend DTO.

use anonym_core::txt::ByteSpan;
use sha2::{Digest, Sha256};

mod mapping;
pub mod native_table;
#[cfg(feature = "ocr-preview")]
mod ocr;
#[cfg(feature = "ocr-preview")]
mod ocr_nir;
pub use mapping::{Placement, map_replacements};
#[cfg(feature = "ocr-preview")]
pub use ocr::GeneratedPage;
#[cfg(feature = "ocr-preview")]
pub(crate) use ocr_nir::fields as ocr_nir_fields;

pub const VERSION: u16 = 2;

#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    /// PDFCraft's rendered page coordinate space, in points, not raw PDF user space.
    NativeQuad([[f32; 2]; 4]),
    /// Original displayed page, normalized top-left origin, plus optional PDF user space.
    Line {
        displayed: [f32; 4],
        pdf: Option<[f32; 4]>,
    },
}

impl Shape {
    fn valid(self) -> bool {
        fn rect([l, t, r, b]: [f32; 4]) -> bool {
            [l, t, r, b].into_iter().all(f32::is_finite) && l < r && t < b
        }
        match self {
            Self::NativeQuad(quad) => quad.into_iter().flatten().all(f32::is_finite),
            Self::Line { displayed, pdf } => {
                rect(displayed)
                    && displayed.into_iter().all(|v| (0.0..=1.0).contains(&v))
                    && pdf.is_none_or(rect)
            }
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Frame {
    /// Attested unrotated crop in PDF points and PDF-declared clockwise quarter turn.
    pub pdf_viewport: Option<([f32; 4], u16)>,
    pub displayed_pixels: Option<[u32; 2]>,
    pub displayed_points: Option<[f32; 2]>,
    /// Half-open display pixel rectangle cropped before OCR and applied counter-clockwise turn.
    pub ocr_input: Option<([u32; 4], u16)>,
}

impl Frame {
    /// Map an edge coordinate of the upright OCR input to the original
    /// displayed raster. Uses continuous pixel edges, not pixel centers.
    pub fn ocr_edge_to_display(self, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
        let ([left, top, right, bottom], turn) = self.ocr_input?;
        let [page_width, page_height] = self.displayed_pixels?;
        if left >= right || top >= bottom || right > page_width || bottom > page_height {
            return None;
        }
        let (w, h) = ((right - left) as f32, (bottom - top) as f32);
        let (iw, ih) = if matches!(turn, 90 | 270) {
            (h, w)
        } else {
            (w, h)
        };
        if !(0.0..=iw).contains(&x) || !(0.0..=ih).contains(&y) {
            return None;
        }
        let [dx, dy] = match turn {
            0 => [x, y],
            90 => [w - y, x],
            180 => [w - x, h - y],
            270 => [y, h - x],
            _ => return None,
        };
        Some([left as f32 + dx, top as f32 + dy])
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Separator {
    Word,
    Line,
    Column,
    Cell,
    Page,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    NativeGlyph,
    NativeLine,
    /// Positioned PDFium text for the diagnostic, never qualified as native coverage.
    PdfiumNativeCandidate,
    OcrLine,
    // These have no reusable per-character geometry.
    UserCorrection,
    Unreadable,
    Omitted,
    Unassociated,
    Separator(Separator),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Anomaly {
    CoverageUnknown,
    UnreadableRegion,
    LayoutUnverified,
    TableUnverified,
    ConflictingSources,
    GeometryUnavailable,
    UserEdited,
    PageOmitted,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Element {
    pub bytes: ByteSpan,
    pub page: usize,
    pub origin: Origin,
    pub shape: Option<Shape>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Unstructured,
    Paragraph,
    Table,
}

#[derive(Clone, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    /// Ordered element IDs (indices in this immutable document).
    pub elements: std::ops::Range<usize>,
}

/// Qualified grid in the same display point frame as its native glyphs.
/// Neither tabs nor OCR line alignments prove a grid.
#[derive(Clone, PartialEq)]
pub struct Table {
    pub bounds: [f32; 4],
    pub rows: u32,
    pub columns: u32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, PartialEq)]
pub struct Cell {
    pub bounds: [f32; 4],
    pub row: u32,
    pub column: u32,
    pub row_span: u32,
    pub column_span: u32,
    /// Multiple runs allow multiline cells; empty is distinct from unknown.
    pub content: CellContent,
}

#[derive(Clone, PartialEq)]
pub enum CellContent {
    Empty,
    Uncertain,
    Elements(Vec<usize>),
}

#[derive(Clone, Default, PartialEq)]
pub struct Page {
    pub frame: Frame,
    pub anomalies: Vec<Anomaly>,
    pub blocks: Vec<Block>,
    pub tables: Vec<Table>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidEvidence;

pub struct Document {
    projection_sha256: [u8; 32],
    projection_len: usize,
    pages: Vec<Page>,
    elements: Vec<Element>,
}

impl Document {
    pub fn version(&self) -> u16 {
        VERSION
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    pub fn matches(&self, projection: &str) -> bool {
        self.projection_len == projection.len()
            && self.projection_sha256 == <[u8; 32]>::from(Sha256::digest(projection.as_bytes()))
    }

    pub(crate) fn new(
        projection: &str,
        mut pages: Vec<Page>,
        mut elements: Vec<Element>,
    ) -> Result<Self, InvalidEvidence> {
        if pages.is_empty() || pages.len() > 1024 || projection.len() > 128 * 1024 {
            return Err(InvalidEvidence);
        }
        let mut end = 0;
        let mut previous_page = 0;
        for (i, element) in elements.iter_mut().enumerate() {
            if element.bytes.start != end
                || element.bytes.end <= end
                || projection.get(end..element.bytes.end).is_none()
                || element.page < previous_page
            {
                return Err(InvalidEvidence);
            }
            let page = pages.get_mut(element.page).ok_or(InvalidEvidence)?;
            if element.shape.is_some_and(|shape| !shape.valid()) {
                element.shape = None;
                if !page.anomalies.contains(&Anomaly::GeometryUnavailable) {
                    page.anomalies.push(Anomaly::GeometryUnavailable);
                }
            }
            match page.blocks.last_mut() {
                Some(block) if block.elements.end == i => block.elements.end = i + 1,
                _ => page.blocks.push(Block {
                    kind: BlockKind::Unstructured,
                    elements: i..i + 1,
                }),
            }
            end = element.bytes.end;
            previous_page = element.page;
        }
        if end != projection.len() {
            return Err(InvalidEvidence);
        }
        Ok(Self {
            projection_sha256: Sha256::digest(projection).into(),
            projection_len: projection.len(),
            pages,
            elements,
        })
    }

    /// Adapt the exact, bounded projection already produced by PDFCraft.
    pub fn from_pdfcraft(projection: &crate::pdf::Projection) -> Result<Self, InvalidEvidence> {
        Self::native(
            &projection.text,
            &projection.spans,
            &projection.warnings,
            &projection.viewports,
            &projection.native_rules,
        )
    }

    pub(crate) fn native(
        text: &str,
        spans: &[crate::pdf::Span],
        warnings: &[crate::pdf::Warning],
        viewports: &[([f32; 4], u16)],
        native_rules: &[crate::pdf::PageRules],
    ) -> Result<Self, InvalidEvidence> {
        let count = spans
            .last()
            .and_then(|span| span.page.checked_add(1))
            .ok_or(InvalidEvidence)?;
        if count > 1024
            || (!viewports.is_empty() && count != viewports.len())
            || (!native_rules.is_empty() && count != native_rules.len())
        {
            return Err(InvalidEvidence);
        }
        let mut pages = vec![Page::default(); count];
        for (page, viewport) in pages.iter_mut().zip(viewports) {
            page.frame.pdf_viewport = Some(*viewport);
        }
        use crate::pdf::Warning::*;
        for warning in warnings {
            if let InferredColumns { page } | InferredTable { page } | InferredCellWrap { page } =
                *warning
                && let Some(page) = pages.get_mut(page)
                && !page.anomalies.contains(&Anomaly::LayoutUnverified)
            {
                page.anomalies.push(Anomaly::LayoutUnverified);
            }
        }
        let mut document = Self::new(
            text,
            pages,
            spans
                .iter()
                .map(|span| native_element(span, span.page))
                .collect(),
        )?;
        populate_native_tables(&mut document, text, native_rules);
        Ok(document)
    }
}

fn populate_native_tables(document: &mut Document, text: &str, strokes: &[crate::pdf::PageRules]) {
    for (index, page) in document.pages.iter_mut().enumerate() {
        let Some(Some(observed)) = strokes.get(index) else {
            continue;
        };
        if observed.is_empty() {
            continue;
        }
        let edges: Vec<_> = observed
            .iter()
            .map(|&[from, to]| native_table::Stroke { from, to })
            .collect();
        let indices = page.blocks.iter().flat_map(|b| b.elements.clone());
        let Some(runs) = native_runs(text, &document.elements, indices) else {
            page.anomalies.push(Anomaly::TableUnverified);
            continue;
        };
        let result = native_table::reconstruct(&edges, &runs, true);
        if result.abstained
            || (result.tables.is_empty() && page.anomalies.contains(&Anomaly::LayoutUnverified))
        {
            page.anomalies.push(Anomaly::TableUnverified);
        }
        page.tables = result.tables;
    }
}

fn native_runs(
    text: &str,
    elements: &[Element],
    indices: impl Iterator<Item = usize>,
) -> Option<Vec<native_table::Run>> {
    let mut runs = Vec::new();
    let mut current: Option<native_table::Run> = None;
    let mut pending = Vec::new();
    let mut ends_in_digit = false;
    for id in indices {
        let e = elements.get(id)?;
        let s = text.get(e.bytes.start..e.bytes.end)?;
        if e.origin != Origin::NativeGlyph || s.chars().all(char::is_whitespace) {
            // A word space between digit runs may be a thousands separator.
            // Keep the entire value under one owner rather than splitting it
            // across a visible rule; this does not prove a missing divider.
            if ends_in_digit
                && matches!(
                    e.origin,
                    Origin::NativeGlyph | Origin::Separator(Separator::Word)
                )
                && s.chars()
                    .all(|c| c.is_whitespace() && !matches!(c, '\n' | '\r' | '\t'))
            {
                pending.push(id);
            } else {
                runs.extend(current.take());
                pending.clear();
                ends_in_digit = false;
            }
            continue;
        }
        let Some(Shape::NativeQuad(quad)) = e.shape else {
            return None;
        };
        let [mut l, mut t] = quad[0];
        let (mut r, mut b) = (l, t);
        for [x, y] in quad {
            l = l.min(x);
            t = t.min(y);
            r = r.max(x);
            b = b.max(y);
        }
        if !pending.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) {
            runs.extend(current.take());
            pending.clear();
        }
        if let Some(run) = &mut current {
            run.bounds = [
                run.bounds[0].min(l),
                run.bounds[1].min(t),
                run.bounds[2].max(r),
                run.bounds[3].max(b),
            ];
            if !pending.is_empty() {
                run.merge_witness = false;
                run.elements.append(&mut pending);
            }
            run.elements.push(id);
        } else {
            current = Some(native_table::Run {
                bounds: [l, t, r, b],
                elements: vec![id],
                merge_witness: true,
            });
        }
        ends_in_digit = s.ends_with(|c: char| c.is_ascii_digit());
    }
    runs.extend(current);
    Some(runs)
}

pub(crate) fn native_element(span: &crate::pdf::Span, page: usize) -> Element {
    use crate::pdf::Origin as P;
    let (origin, shape) = match span.origin {
        P::Glyph { quad } => (Origin::NativeGlyph, Some(Shape::NativeQuad(quad))),
        P::WordBreak => (Origin::Separator(Separator::Word), None),
        P::LineBreak => (Origin::Separator(Separator::Line), None),
        P::ColumnBreak => (Origin::Separator(Separator::Column), None),
        P::CellBreak => (Origin::Separator(Separator::Cell), None),
        P::PageBreak => (Origin::Separator(Separator::Page), None),
    };
    Element {
        bytes: ByteSpan {
            start: span.start,
            end: span.end,
        },
        page,
        origin,
        shape,
    }
}

#[cfg(test)]
mod tests;
