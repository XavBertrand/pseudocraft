use std::sync::Arc;

use lopdf::{Document, LoadOptions, Object, content::Content};
use pdfcraft_render::{PageRenderer, RenderConfig, text::TextFilter};
use serde::Serialize;

pub const MAX_INPUT: usize = 1024 * 1024;
const MAX_PAGES: usize = 32;
const MAX_OPERATORS: usize = 10_000;
const MIN_COLUMN_GUTTER: f32 = 48.0;

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    InputTooLarge,
    InvalidPdf,
    Encrypted,
    ImageContent { page: usize },
    UnsupportedProfile { page: Option<usize> },
    NoNativeText { page: usize },
    IncompleteExtraction { page: usize },
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Projection {
    pub text: String,
    pub spans: Vec<Span>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub page: usize,
    #[serde(flatten)]
    pub origin: Origin,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Origin {
    Glyph { quad: [[f32; 2]; 4] },
    WordBreak,
    LineBreak,
    ColumnBreak,
    PageBreak,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    VisibleTextOnly,
    InferredColumns { page: usize },
    CropApplied { page: usize },
    RotationApplied { page: usize },
}

fn preflight(bytes: &[u8]) -> Result<(usize, Vec<Warning>), Refusal> {
    if bytes.len() > MAX_INPUT {
        return Err(Refusal::InputTooLarge);
    }
    if !bytes.starts_with(b"%PDF-") {
        return Err(Refusal::InvalidPdf);
    }
    let options = LoadOptions {
        strict: true,
        max_decompressed_size: Some(MAX_INPUT),
        ..Default::default()
    };
    let doc = Document::load_mem_with_options(bytes, options).map_err(|_| Refusal::InvalidPdf)?;
    if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
        return Err(Refusal::Encrypted);
    }
    let catalog = doc.catalog().map_err(|_| Refusal::InvalidPdf)?;
    if doc.trailer.has(b"Prev")
        || catalog
            .iter()
            .any(|(key, _)| !matches!(key.as_slice(), b"Type" | b"Pages"))
    {
        return Err(Refusal::UnsupportedProfile { page: None });
    }
    let root = catalog
        .get(b"Pages")
        .and_then(Object::as_reference)
        .map_err(|_| Refusal::InvalidPdf)?;
    let tree = doc.get_dictionary(root).map_err(|_| Refusal::InvalidPdf)?;
    if tree
        .iter()
        .any(|(key, _)| !matches!(key.as_slice(), b"Type" | b"Count" | b"Kids"))
    {
        return Err(Refusal::UnsupportedProfile { page: None });
    }
    let pages = tree
        .get(b"Kids")
        .and_then(Object::as_array)
        .map_err(|_| Refusal::InvalidPdf)?;
    if pages.is_empty() || pages.len() > MAX_PAGES {
        return Err(Refusal::UnsupportedProfile { page: None });
    }

    let mut warnings = vec![Warning::VisibleTextOnly];
    for (page, entry) in pages.iter().enumerate() {
        let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
        let id = entry.as_reference().map_err(|_| Refusal::InvalidPdf)?;
        let dict = doc.get_dictionary(id).map_err(|_| Refusal::InvalidPdf)?;
        if dict.get(b"Type").and_then(Object::as_name).ok() != Some(b"Page")
            || dict.get(b"Parent").and_then(Object::as_reference).ok() != Some(root)
        {
            return Err(unsupported);
        }
        let resources = dict
            .get_deref(b"Resources", &doc)
            .and_then(Object::as_dict)
            .map_err(|_| Refusal::InvalidPdf)?;
        if let Ok(xobjects) = resources.get_deref(b"XObject", &doc) {
            let xobjects = xobjects.as_dict().map_err(|_| Refusal::InvalidPdf)?;
            for (_, object) in xobjects.iter() {
                let stream = doc
                    .dereference(object)
                    .and_then(|(_, object)| object.as_stream())
                    .map_err(|_| Refusal::InvalidPdf)?;
                if stream.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image") {
                    return Err(Refusal::ImageContent { page });
                }
            }
        }
        if resources
            .iter()
            .any(|(key, _)| !matches!(key.as_slice(), b"Font" | b"ProcSet"))
        {
            return Err(unsupported);
        }
        let fonts = resources
            .get_deref(b"Font", &doc)
            .and_then(Object::as_dict)
            .map_err(|_| Refusal::InvalidPdf)?;
        for (_, font) in fonts.iter() {
            let font = doc
                .dereference(font)
                .and_then(|(_, object)| object.as_dict())
                .map_err(|_| Refusal::InvalidPdf)?;
            if font.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Type1")
                || font.has(b"FontDescriptor")
                || font.get(b"BaseFont").and_then(Object::as_name).ok() != Some(b"Helvetica")
            {
                return Err(unsupported);
            }
            if font.has(b"ToUnicode") {
                let cmap = font
                    .get_deref(b"ToUnicode", &doc)
                    .and_then(Object::as_stream)
                    .map_err(|_| Refusal::InvalidPdf)?;
                if cmap.dict.has(b"Filter") || cmap.content.len() > 32 * 1024 {
                    return Err(unsupported);
                }
            }
        }
        if dict.iter().any(|(key, _)| {
            !matches!(
                key.as_slice(),
                b"Type"
                    | b"Parent"
                    | b"MediaBox"
                    | b"CropBox"
                    | b"Rotate"
                    | b"Resources"
                    | b"Contents"
            )
        }) {
            return Err(unsupported);
        }
        let stream = dict
            .get_deref(b"Contents", &doc)
            .and_then(Object::as_stream)
            .map_err(|_| Refusal::InvalidPdf)?;
        if stream.dict.has(b"Filter") {
            return Err(unsupported);
        }
        let content = Content::decode_strict(&stream.content).map_err(|_| Refusal::InvalidPdf)?;
        if content.operations.len() > MAX_OPERATORS {
            return Err(unsupported);
        }
        for op in content.operations {
            match op.operator.as_str() {
                "BI" | "ID" | "EI" => return Err(Refusal::ImageContent { page }),
                "BT" | "ET" | "Tf" | "Tm" | "Td" | "TD" | "T*" | "TL" | "Tj" | "TJ" | "Tc"
                | "Tw" | "Tz" | "Ts" | "q" | "Q" | "cm" => {}
                _ => return Err(unsupported),
            }
        }
        if dict.has(b"CropBox") {
            warnings.push(Warning::CropApplied { page });
        }
        if dict
            .get(b"Rotate")
            .and_then(Object::as_i64)
            .unwrap_or_default()
            .rem_euclid(360)
            != 0
        {
            warnings.push(Warning::RotationApplied { page });
        }
    }
    Ok((pages.len(), warnings))
}

impl Projection {
    fn push(&mut self, text: &str, page: usize, origin: Origin) {
        let start = self.text.len();
        self.text.push_str(text);
        self.spans.push(Span {
            start,
            end: self.text.len(),
            page,
            origin,
        });
    }
}

fn column_split(text: &pdfcraft_render::PageText) -> Option<(Vec<usize>, Vec<usize>)> {
    // The probe handles simple full-height horizontal columns in the displayed page.
    let glyphs = &text.glyphs;
    if glyphs.iter().any(|glyph| glyph.direction[0] < 0.99) {
        return None;
    }
    let mut intervals: Vec<_> = (0..glyphs.len()).collect();
    intervals.sort_by(|&a, &b| glyphs[a].rect[0].total_cmp(&glyphs[b].rect[0]));
    let mut right_edge = glyphs[intervals[0]].rect[2];
    let mut widest = MIN_COLUMN_GUTTER;
    let mut gutter = None;
    for &index in &intervals[1..] {
        let [left, _, right, _] = glyphs[index].rect;
        if left - right_edge > widest {
            widest = left - right_edge;
            gutter = Some(right_edge + widest / 2.0);
        }
        right_edge = right_edge.max(right);
    }
    let x = gutter?;
    let (left, right): (Vec<_>, Vec<_>) =
        (0..glyphs.len()).partition(|&index| glyphs[index].rect[0] < x);
    let multiple_lines = |indices: &[usize]| {
        indices
            .iter()
            .any(|&index| text.line_of[index] != text.line_of[indices[0]])
    };
    (multiple_lines(&left) && multiple_lines(&right)).then_some((left, right))
}

pub fn extract(bytes: Arc<Vec<u8>>) -> Result<Projection, Refusal> {
    let (pages, warnings) = preflight(&bytes)?;
    let mut renderer = PageRenderer::new(bytes, RenderConfig::default());
    if renderer.page_count() != pages {
        return Err(Refusal::InvalidPdf);
    }
    let mut result = Projection {
        text: String::new(),
        spans: Vec::new(),
        warnings,
    };
    for page in 0..pages {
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
        if text.glyphs.is_empty() {
            return Err(Refusal::NoNativeText { page });
        }
        if page > 0 {
            result.push("\n\n", page, Origin::PageBreak);
        }
        let groups = match column_split(&text) {
            Some((left, right)) => {
                result.warnings.push(Warning::InferredColumns { page });
                vec![left, right]
            }
            None => vec![(0..text.glyphs.len()).collect()],
        };
        for (group, indices) in groups.into_iter().enumerate() {
            if group > 0 {
                result.push("\n\n", page, Origin::ColumnBreak);
            }
            // Preserve the order assigned by the upstream page layout within each group.
            let mut previous = None;
            for index in indices {
                let line = text.line_of[index];
                if let Some(previous_line) = previous {
                    if line != previous_line {
                        result.push("\n", page, Origin::LineBreak);
                    } else if text.space_before[index] {
                        result.push(" ", page, Origin::WordBreak);
                    }
                }
                let glyph = &text.glyphs[index];
                result.push(&glyph.text, page, Origin::Glyph { quad: glyph.quad });
                previous = Some(line);
            }
        }
    }
    Ok(result)
}
