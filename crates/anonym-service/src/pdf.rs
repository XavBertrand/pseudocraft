use std::sync::Arc;

use pdfcraft_render::{PageRenderer, RenderConfig, text::TextFilter};
use serde::{Deserialize, Serialize};

mod preflight;

pub const MAX_INPUT: usize = 1024 * 1024;
const MAX_TEXT: usize = 128 * 1024;
const MIN_COLUMN_GUTTER: f32 = 48.0;
/// The part of the glyph height, close to one em, from which two glyphs of a
/// line are two words even without a space between them. Pieces of one word
/// touch or are kerned.
const MIN_WORD_GAP: f32 = 0.18;

/// Whether `next`, painted after `previous` on its line, starts another word:
/// set apart, or gone back to another column.
fn apart(previous: [f32; 4], next: [f32; 4]) -> bool {
    let height = next[3] - next[1];
    let gap = next[0] - previous[2];
    gap > MIN_WORD_GAP * height || gap < -height
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    InputTooLarge,
    TooManyPages,
    StructureLimit,
    DecodedResourceLimit { page: usize },
    WorkLimit { page: usize },
    TextLimit { page: usize },
    UnreliableMapping { page: usize },
    InvalidPdf,
    Encrypted,
    ImageContent { page: usize },
    UnsupportedProfile { page: Option<usize> },
    NoNativeText { page: usize },
    IncompleteExtraction { page: usize },
}

pub type PageRules = Option<Vec<[[f32; 2]; 2]>>;

#[derive(PartialEq, Serialize)]
pub struct Projection {
    pub text: String,
    pub spans: Vec<Span>,
    pub warnings: Vec<Warning>,
    /// Original crop and clockwise /Rotate used by PDFCraft, per source page.
    #[serde(skip)]
    pub viewports: Vec<([f32; 4], u16)>,
    /// Visible ruled-table evidence; never part of the text projection or wire format.
    #[serde(skip)]
    pub native_rules: Vec<PageRules>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub page: usize,
    #[serde(flatten)]
    pub origin: Origin,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Origin {
    Glyph { quad: [[f32; 2]; 4] },
    WordBreak,
    LineBreak,
    ColumnBreak,
    CellBreak,
    PageBreak,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    VisibleTextOnly,
    InferredColumns { page: usize },
    InferredTable { page: usize },
    InferredCellWrap { page: usize },
    CropApplied { page: usize },
    StandardFontSubstitution { page: usize },
    RotationApplied { page: usize },
}

impl Projection {
    fn push(&mut self, text: &str, page: usize, origin: Origin) -> Result<(), Refusal> {
        let start = self.text.len();
        if text.len() > MAX_TEXT - start {
            return Err(Refusal::TextLimit { page });
        }
        self.text.push_str(text);
        self.spans.push(Span {
            start,
            end: self.text.len(),
            page,
            origin,
        });
        Ok(())
    }
}

fn gutters(text: &pdfcraft_render::PageText) -> Vec<f32> {
    let glyphs = &text.glyphs;
    let mut intervals: Vec<_> = (0..glyphs.len()).collect();
    intervals.sort_by(|&a, &b| glyphs[a].rect[0].total_cmp(&glyphs[b].rect[0]));
    let mut right_edge = glyphs[intervals[0]].rect[2];
    let mut gutters = Vec::new();
    for &index in &intervals[1..] {
        let [left, _, right, _] = glyphs[index].rect;
        if left - right_edge >= MIN_COLUMN_GUTTER {
            gutters.push((right_edge + left) * 0.5);
        }
        right_edge = right_edge.max(right);
    }
    gutters
}

fn column_split(text: &pdfcraft_render::PageText, gutter: f32) -> Option<(Vec<usize>, Vec<usize>)> {
    let (left, right): (Vec<_>, Vec<_>) =
        (0..text.glyphs.len()).partition(|&index| text.glyphs[index].rect[0] < gutter);
    let extent = |indices: &[usize]| {
        let first = *indices.first()?;
        let last = *indices.last()?;
        (text.line_of[first] != text.line_of[last])
            .then_some((text.glyphs[first].rect[1], text.glyphs[last].rect[3]))
    };
    let (left_top, left_bottom) = extent(&left)?;
    let (right_top, right_bottom) = extent(&right)?;
    (left_top < right_bottom && right_top < left_bottom).then_some((left, right))
}

fn table_rows(text: &pdfcraft_render::PageText) -> Option<Vec<Vec<usize>>> {
    let glyphs = &text.glyphs;
    let mut order: Vec<_> = (0..glyphs.len()).collect();
    order.sort_by(|&a, &b| glyphs[a].rect[1].total_cmp(&glyphs[b].rect[1]));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for index in order {
        if let Some(row) = rows.last_mut()
            && glyphs[index].rect[1] - glyphs[row[0]].rect[1] <= 1.0
        {
            row.push(index);
        } else {
            rows.push(vec![index]);
        }
    }
    let mut previous = Vec::new();
    let mut found = false;
    for row in &mut rows {
        row.sort_by(|&a, &b| glyphs[a].rect[0].total_cmp(&glyphs[b].rect[0]));
        let mut starts = vec![glyphs[row[0]].rect[0]];
        for pair in row.windows(2) {
            let start = glyphs[pair[1]].rect[0];
            if start - glyphs[pair[0]].rect[2] >= MIN_COLUMN_GUTTER {
                starts.push(start);
            }
        }
        // Three aligned cells on consecutive rows distinguish the table fixtures
        // from two full-height narrative columns and from isolated wide gaps.
        found |= starts.len() >= 3
            && starts.len() == previous.len()
            && starts
                .iter()
                .zip(&previous)
                .all(|(left, right): (&f32, &f32)| (left - right).abs() <= 10.0);
        previous = starts;
    }
    found.then_some(rows)
}

#[cfg(feature = "ocr-preview")]
pub(crate) const MAX_OCR_INPUT: usize = 16 * 1024 * 1024;

#[cfg(feature = "ocr-preview")]
pub(crate) struct OcrSource {
    pub(crate) bytes: Vec<u8>,
    pub(crate) pages: Vec<OcrPageAdmission>,
}

#[cfg(feature = "ocr-preview")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OcrPageKind {
    Native,
    Scanned,
    Mixed,
    Indeterminate,
}

#[cfg(feature = "ocr-preview")]
#[derive(Debug, Clone, Copy)]
pub(crate) struct OcrPageAdmission {
    pub(crate) kind: OcrPageKind,
    pub(crate) crop: [f32; 4],
    pub(crate) pdf_rotation: u16,
    /// Validated single painted image in original PDF point coordinates, if known.
    pub(crate) image_bounds: Option<[f32; 4]>,
    /// False when the bounded visual profile cannot render this page safely.
    pub(crate) eligible: bool,
}

#[cfg(feature = "ocr-preview")]
pub(crate) fn prepare_ocr(bytes: Vec<u8>) -> Result<OcrSource, Refusal> {
    preflight::prepare_ocr(bytes)
}

/// Extract an in-memory projection with half-open UTF-8 byte spans and crop-relative quads.
/// Returns a typed refusal if the document falls outside the native-text profile.
pub fn extract(bytes: Vec<u8>) -> Result<Projection, Refusal> {
    let (pages, warnings) = preflight::check(&bytes)?;
    let mut renderer = PageRenderer::new(Arc::new(bytes), RenderConfig::default());
    if renderer.page_count() != pages.len() {
        return Err(Refusal::InvalidPdf);
    }
    let mut result = Projection {
        text: String::new(),
        spans: Vec::new(),
        warnings,
        viewports: pages.iter().map(|page| page.viewport).collect(),
        native_rules: vec![None; pages.len()],
    };
    for (page, evidence) in pages.into_iter().enumerate() {
        append_verified_page(&mut renderer, &mut result, page, evidence)?;
    }
    Ok(result)
}

/// Reuse the native cross-check for the strict, single-image OCR profile.
/// Failure never promotes unverified text and does not widen native import.
#[cfg(feature = "ocr-preview")]
pub(crate) fn verified_ocr_text(bytes: &[u8], renderer: &mut PageRenderer) -> Option<Projection> {
    let (pages, warnings) = preflight::check_ocr_evidence(bytes).ok()?;
    verified_ocr_projection(renderer, pages, warnings)
}

/// Optional text-only evidence for the original snapshot already accepted by
/// the confined worker. We use exactly the existing strict OCR preflight; it
/// does not repair or synthesize the input and does not render pixels here.
#[cfg(all(feature = "ocr-preview", any(windows, test)))]
pub(crate) fn confined_hybrid_evidence(
    bytes: &[u8],
) -> Option<(Vec<OcrPageAdmission>, Projection)> {
    // Stay within the existing native input size and the existing strict
    // OCR decoder and operator budgets. Unproven cases keep full-page OCR.
    if bytes.len() > MAX_INPUT {
        return None;
    }
    let (pages, warnings) = preflight::check_ocr_evidence(bytes).ok()?;
    let admissions = pages.iter().map(|evidence| evidence.admission).collect();
    let mut renderer = PageRenderer::new(Arc::new(bytes.to_vec()), RenderConfig::default());
    let projection = verified_ocr_projection(&mut renderer, pages, warnings)?;
    Some((admissions, projection))
}

#[cfg(feature = "ocr-preview")]
fn verified_ocr_projection(
    renderer: &mut PageRenderer,
    pages: Vec<preflight::Evidence>,
    warnings: Vec<Warning>,
) -> Option<Projection> {
    if pages.len() != renderer.page_count() {
        return None;
    }
    let mut result = Projection {
        text: String::new(),
        spans: Vec::new(),
        warnings,
        viewports: pages.iter().map(|page| page.viewport).collect(),
        native_rules: Vec::new(),
    };
    for (page, evidence) in pages.into_iter().enumerate() {
        if evidence.admission.kind == OcrPageKind::Scanned {
            continue;
        }
        let text_len = result.text.len();
        let spans_len = result.spans.len();
        let warnings_len = result.warnings.len();
        if append_verified_page(renderer, &mut result, page, evidence).is_err() {
            result.text.truncate(text_len);
            result.spans.truncate(spans_len);
            result.warnings.truncate(warnings_len);
        }
    }
    Some(result)
}

fn append_verified_page(
    renderer: &mut PageRenderer,
    result: &mut Projection,
    page: usize,
    mut evidence: preflight::Evidence,
) -> Result<(), Refusal> {
    let text = renderer
        .filtered_text(page, TextFilter::default())
        .map_err(|_| Refusal::IncompleteExtraction { page })?;
    if text.truncated
        || text.glyphs.len() != text.line_of.len()
        || text.glyphs.len() != text.space_before.len()
        || text.glyphs.iter().any(|g| {
            g.text.is_empty()
                || g.text.contains('\u{fffd}')
                || g.quad.iter().flatten().any(|n| !n.is_finite())
        })
    {
        return Err(Refusal::IncompleteExtraction { page });
    }
    let order = evidence
        .placements
        .as_mut()
        .map(|placements| {
            placements
                .match_glyphs(&text.glyphs)
                .ok_or(Refusal::IncompleteExtraction { page })
        })
        .transpose()?;
    if evidence.standard_alias {
        if !verify_standard_font_geometry(&text) {
            return Err(Refusal::IncompleteExtraction { page });
        }
        result
            .warnings
            .push(Warning::StandardFontSubstitution { page });
    }
    let mut actual = std::collections::BTreeMap::new();
    for glyph in &text.glyphs {
        if glyph.rect[0] < evidence.bounds[0] - 0.01
            || glyph.rect[1] < evidence.bounds[1] - 0.01
            || glyph.rect[2] > evidence.bounds[2] + 0.01
            || glyph.rect[3] > evidence.bounds[3] + 0.01
            || glyph.rect[2] <= glyph.rect[0]
            || glyph.rect[3] <= glyph.rect[1]
            || glyph.direction[0] < 0.999
            || glyph.direction[1].abs() > 0.001
        {
            return Err(Refusal::IncompleteExtraction { page });
        }
        if glyph.text != " " && !(order.is_some() && glyph.text == "\u{200b}") {
            *actual.entry(glyph.text.as_str()).or_insert(0) += 1;
        }
    }
    if actual.len() != evidence.glyphs.len()
        || evidence
            .glyphs
            .iter()
            .any(|(glyph, count)| actual.get(glyph.as_str()) != Some(count))
    {
        return Err(Refusal::IncompleteExtraction { page });
    }
    if text.glyphs.is_empty() {
        return Err(Refusal::NoNativeText { page });
    }
    if page > 0 && !result.text.is_empty() {
        result.push("\n\n", page, Origin::PageBreak)?;
    }
    if let Some(runs) = evidence.runs {
        return runs.append(result, &text, page);
    }
    if let Some(order) = order {
        append_skia(result, &text, order, page)?;
        if let Some(rules) = result.native_rules.get_mut(page) {
            *rules = evidence
                .placements
                .as_ref()
                .and_then(|p| p.ruled_strokes())
                .map(<[_]>::to_vec);
        }
        return Ok(());
    }
    let gutters = gutters(&text);
    let mut row_of = text.line_of.clone();
    let table = table_rows(&text);
    if let Some(rows) = &table {
        result.warnings.push(Warning::InferredTable { page });
        for (row, glyphs) in rows.iter().enumerate() {
            for &index in glyphs {
                row_of[index] = row as u32;
            }
        }
    }
    let groups = match (table, gutters.as_slice()) {
        (Some(rows), _) => vec![rows.into_iter().flatten().collect()],
        (None, [gutter]) if let Some((left, right)) = column_split(&text, *gutter) => {
            result.warnings.push(Warning::InferredColumns { page });
            vec![left, right]
        }
        _ => vec![(0..text.glyphs.len()).collect()],
    };
    for (group, indices) in groups.into_iter().enumerate() {
        if group > 0 {
            result.push("\n\n", page, Origin::ColumnBreak)?;
        }
        // Preserve the order assigned by the upstream page layout within each group.
        let mut previous: Option<usize> = None;
        for index in indices {
            let line = row_of[index];
            let glyph = &text.glyphs[index];
            if let Some(previous_index) = previous {
                let prior = &text.glyphs[previous_index];
                if line != row_of[previous_index] {
                    result.push("\n", page, Origin::LineBreak)?;
                } else {
                    let gap = glyph.rect[0] - prior.rect[2];
                    if gap >= MIN_COLUMN_GUTTER {
                        result.push("\t", page, Origin::CellBreak)?;
                    } else if text.space_before[index] || apart(prior.rect, glyph.rect) {
                        result.push(" ", page, Origin::WordBreak)?;
                    }
                }
            }
            result.push(&glyph.text, page, Origin::Glyph { quad: glyph.quad })?;
            previous = Some(index);
        }
    }
    Ok(())
}

fn append_skia(
    result: &mut Projection,
    text: &pdfcraft_render::PageText,
    order: Vec<Option<preflight::skia::Order>>,
    page: usize,
) -> Result<(), Refusal> {
    let mut placed: Vec<_> = order
        .into_iter()
        .enumerate()
        .filter_map(|(i, order)| order.map(|o| (o, i)))
        .collect();
    placed.sort_by_key(|(o, _)| o.index);
    let mut previous: Option<(preflight::skia::Order, usize)> = None;
    let mut seen_cells = Vec::new();
    for (item, i) in placed {
        if let Some((prior, p)) = previous {
            let separator = match (prior.cell, item.cell) {
                (Some(a), Some(b)) if a == b => {
                    // Google Docs paints the lines of a wrapped cell consecutively.
                    // Honor real source spaces, not physical wraps inside emails or numbers.
                    item.space.then_some((" ", Origin::WordBreak))
                }
                (Some(a), Some(b)) if (a[1] - b[1]).abs() <= 0.02 && b[0] >= a[2] => {
                    Some(("\t", Origin::CellBreak))
                }
                (Some(a), Some(b)) if b[1] <= a[1] => {
                    return Err(Refusal::IncompleteExtraction { page });
                }
                (None, None) if text.line_of[i] == text.line_of[p] => (item.space
                    || apart(text.glyphs[p].rect, text.glyphs[i].rect))
                .then_some((" ", Origin::WordBreak)),
                _ => Some(("\n", Origin::LineBreak)),
            };
            if let Some((separator, origin)) = separator {
                result.push(separator, page, origin)?;
            }
        }
        if let Some(cell) = item.cell
            && previous.is_none_or(|(p, _)| p.cell != Some(cell))
        {
            if seen_cells.contains(&cell) {
                return Err(Refusal::IncompleteExtraction { page });
            }
            seen_cells.push(cell);
        }
        let glyph = &text.glyphs[i];
        result.push(&glyph.text, page, Origin::Glyph { quad: glyph.quad })?;
        previous = Some((item, i));
    }
    if !seen_cells.is_empty() {
        result.warnings.push(Warning::InferredTable { page });
    }
    Ok(())
}

// Only admit non-embedded-font pages with separated, horizontal text lines.
// Compare positions from the renderer, not from metadata or a claimed font box.
fn verify_standard_font_geometry(text: &pdfcraft_render::PageText) -> bool {
    let mut placed: Vec<_> = text
        .glyphs
        .iter()
        .zip(&text.line_of)
        .filter(|(glyph, _)| glyph.text != " ")
        .collect();
    placed.sort_by(|(a, la), (b, lb)| la.cmp(lb).then(a.rect[0].total_cmp(&b.rect[0])));
    let mut current = None;
    let (mut current_top, mut current_bottom) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut previous_right = f32::NEG_INFINITY;
    let mut previous_bottom = f32::NEG_INFINITY;
    for (glyph, &line) in placed {
        let [x, top, right, bottom] = glyph.rect;
        if current != Some(line) {
            if current.is_some() {
                if current_top < previous_bottom - 0.1 {
                    return false;
                }
                previous_bottom = current_bottom;
            }
            current = Some(line);
            current_top = f32::INFINITY;
            current_bottom = f32::NEG_INFINITY;
            previous_right = f32::NEG_INFINITY;
        }
        // A small metric adjustment is tolerated; substantial overlap is not.
        if x < previous_right - 0.25 {
            return false;
        }
        previous_right = right;
        current_top = current_top.min(top);
        current_bottom = current_bottom.max(bottom);
    }
    current.is_some() && current_top >= previous_bottom - 0.1
}
