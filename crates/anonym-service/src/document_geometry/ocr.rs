use anonym_core::txt::ByteSpan;
use zeroize::Zeroizing;

use crate::ocr_preview::{Page as Preview, structure};

use super::{Anomaly, Element, Frame, Origin, Page, Separator, Shape};

const UNREADABLE: &str = "[PASSAGE ILLISIBLE NON TRANSCRIT]";

/// The authoritative text and available evidence from the same preview.
/// Desktop constructs this inside the backend after ledger verification,
/// never from offsets or geometry supplied by the UI.
#[derive(Clone)]
pub struct GeneratedPage {
    pub(crate) text: Zeroizing<String>,
    pub(crate) page: Page,
    pub(crate) elements: Vec<Element>,
}

impl From<&crate::ocr_preview::PageEvidence> for Frame {
    fn from(ev: &crate::ocr_preview::PageEvidence) -> Self {
        Self {
            pdf_viewport: ev.pdf_viewport,
            displayed_pixels: ev.display_pixels,
            displayed_points: ev.display_points,
            ocr_input: ev
                .ocr
                .as_ref()
                .map(|ocr| (ocr.display_region_pixels, u16::from(ocr.applied))),
        }
    }
}

impl GeneratedPage {
    pub fn from_preview(text: String, preview: &Preview) -> Self {
        let ev = &preview.evidence;
        let mut page = Page {
            frame: ev.into(),
            ..Page::default()
        };
        use structure::{Coverage, Notice};
        fn warn(page: &mut Page, a: Anomaly) {
            if !page.anomalies.contains(&a) {
                page.anomalies.push(a);
            }
        }
        if preview.structure.coverage != Coverage::VerifiedNative {
            warn(&mut page, Anomaly::CoverageUnknown);
        }
        for notice in &preview.structure.notices {
            warn(
                &mut page,
                match notice {
                    Notice::NoText | Notice::UnreadableRegion | Notice::UncoveredRegion => {
                        Anomaly::UnreadableRegion
                    }
                    Notice::InvalidGeometry => Anomaly::GeometryUnavailable,
                    Notice::AmbiguousLayout | Notice::UnverifiedTable => Anomaly::LayoutUnverified,
                    Notice::ConflictingSources => Anomaly::ConflictingSources,
                    _ => Anomaly::CoverageUnknown,
                },
            );
        }
        let mut elements = Vec::new();
        let mut push = |start, end, origin, shape| {
            if start < end {
                elements.push(Element {
                    bytes: ByteSpan { start, end },
                    page: preview.page,
                    origin,
                    shape,
                });
            }
        };
        if preview.structure.coverage == Coverage::VerifiedNative && text == preview.structure.text
        {
            let mut cursor = 0;
            for glyph in &ev.native_glyphs {
                push(cursor, glyph.start, Origin::Unassociated, None);
                push(
                    glyph.start,
                    glyph.end,
                    Origin::NativeGlyph,
                    Some(Shape::NativeQuad(glyph.quad)),
                );
                cursor = glyph.end;
            }
            push(cursor, text.len(), Origin::Unassociated, None);
            if ev.native_glyphs.is_empty() {
                warn(&mut page, Anomaly::GeometryUnavailable);
            }
        } else {
            let mut cursor = 0;
            for (i, line) in preview.lines.iter().enumerate() {
                if i > 0 {
                    push(cursor, cursor + 1, Origin::Separator(Separator::Line), None);
                    cursor += 1;
                }
                let (body, origin) = if line.text.trim().is_empty() {
                    warn(&mut page, Anomaly::UnreadableRegion);
                    (UNREADABLE, Origin::Unreadable)
                } else {
                    let origin = match preview
                        .structure
                        .lines
                        .get(i)
                        .filter(|s| s.bounds == line.bounds && s.text == line.text)
                        .map(|s| s.source)
                    {
                        Some(structure::Source::Native) => Origin::NativeLine,
                        Some(structure::Source::Ocr) => Origin::OcrLine,
                        None => Origin::Unassociated,
                    };
                    (line.text.as_str(), origin)
                };
                if text.get(cursor..cursor + body.len()) != Some(body) {
                    break;
                }
                let shape = Some(Shape::Line {
                    displayed: line.bounds,
                    pdf: ev.pdf_viewport.and(line.pdf_bounds),
                });
                let mut start = cursor;
                if origin == Origin::NativeLine {
                    let s = &preview.structure.lines[i];
                    let first = ev.native_glyphs.partition_point(|g| g.start < s.start);
                    for g in ev.native_glyphs[first..]
                        .iter()
                        .take_while(|g| g.start < s.end)
                    {
                        if g.start < g.end && g.end <= s.end {
                            let a = cursor + g.start - s.start;
                            let b = cursor + g.end - s.start;
                            push(start, a, origin, shape);
                            push(a, b, Origin::NativeGlyph, Some(Shape::NativeQuad(g.quad)));
                            start = b;
                        }
                    }
                }
                push(start, cursor + body.len(), origin, shape);
                cursor += body.len();
            }
            if text.get(cursor..) == Some("\n[PASSAGE ILLISIBLE NON TRANSCRIT]") {
                warn(&mut page, Anomaly::UnreadableRegion);
                push(cursor, cursor + 1, Origin::Separator(Separator::Line), None);
                push(cursor + 1, text.len(), Origin::Unreadable, None);
            }
        }
        // Never reconstruct offsets by string lookup: repeated text is common.
        let mut end = 0;
        if !elements.iter().all(|e| {
            let valid = e.bytes.start == end && text.get(end..e.bytes.end).is_some();
            end = e.bytes.end;
            valid
        }) || end != text.len()
        {
            warn(&mut page, Anomaly::GeometryUnavailable);
            elements.clear();
            if !text.is_empty() {
                elements.push(Element {
                    bytes: ByteSpan {
                        start: 0,
                        end: text.len(),
                    },
                    page: preview.page,
                    origin: Origin::Unassociated,
                    shape: None,
                });
            }
        }
        #[cfg(any(windows, test))]
        if let Some(dims) = ev.display_points {
            page.tables = tables_from_transcript(&text, preview, &elements, dims);
        }
        Self {
            text: Zeroizing::new(text),
            page,
            elements,
        }
    }
}

/// Only original line indices from a geometrically corroborated proposal
/// may enter the reviewed document. Map them to whole authoritative
/// intervals, never by re-searching the text or using the preview strings.
#[cfg(any(windows, test))]
fn tables_from_transcript(
    text: &str,
    preview: &Preview,
    elements: &[Element],
    [w, h]: [f32; 2],
) -> Vec<super::Table> {
    use super::{Cell, CellContent, Table};
    let project = |[l, t, r, b]: [f32; 4]| [l * w, t * h, r * w, b * h];
    let mut local = preview.evidence.tatr_tables.clone();
    if local.is_empty() {
        // Plain vector hints already have unique source-line IDs. Keep this
        // narrow adapter to the rectangle+single-line profile of that path.
        for hint in preview.table_hints.iter().filter(|h| h.method == "vector") {
            let Some(first) = hint.rows.first() else {
                continue;
            };
            let mut cells = Vec::new();
            for (r, row) in hint.rows.iter().enumerate() {
                for (c, &id) in row.iter().enumerate() {
                    let Some(line) = preview.lines.get(id) else {
                        continue;
                    };
                    cells.push(crate::ocr_preview::tatr_review::LocatedCell {
                        bounds: line.bounds,
                        row: r,
                        col: c,
                        rs: 1,
                        cs: 1,
                        lines: vec![id],
                    });
                }
            }
            if cells.len() != hint.rows.len() * first.len() {
                continue;
            }
            let bounds = cells.iter().map(|c| c.bounds).reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
            if let Some(bounds) = bounds {
                local.push(crate::ocr_preview::tatr_review::LocatedTable {
                    bounds,
                    rows: hint.rows.len(),
                    cols: first.len(),
                    cells,
                });
            }
        }
    }
    if local.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::with_capacity(preview.lines.len());
    if preview.structure.coverage == structure::Coverage::VerifiedNative
        && text == preview.structure.text
    {
        if preview.structure.lines.len() != preview.lines.len() {
            return Vec::new();
        }
        ranges.extend(
            preview
                .structure
                .lines
                .iter()
                .map(|l| Some((l.start, l.end))),
        );
    } else {
        let mut cursor = 0;
        for (i, line) in preview.lines.iter().enumerate() {
            if i > 0 {
                if text.get(cursor..cursor + 1) != Some("\n") {
                    return Vec::new();
                }
                cursor += 1;
            }
            let body = if line.text.trim().is_empty() {
                UNREADABLE
            } else {
                &line.text
            };
            if text.get(cursor..cursor + body.len()) != Some(body) {
                return Vec::new();
            }
            ranges.push((body != UNREADABLE).then_some((cursor, cursor + body.len())));
            cursor += body.len();
        }
    }
    let indices = |j: usize| -> Option<Vec<usize>> {
        let (start, end) = ranges.get(j).copied().flatten()?;
        let first = elements.partition_point(|e| e.bytes.end <= start);
        let last = elements.partition_point(|e| e.bytes.start < end);
        if first >= last
            || elements.get(first)?.bytes.start != start
            || elements.get(last - 1)?.bytes.end != end
        {
            return None;
        }
        Some((first..last).collect())
    };
    let mut claimed = std::collections::BTreeSet::new();
    let mut result = Vec::new();
    for t in local {
        let mut own = std::collections::BTreeSet::new();
        let cells = t
            .cells
            .into_iter()
            .map(|c| {
                let content = if c.lines.is_empty() {
                    CellContent::Empty
                } else {
                    let ids = c
                        .lines
                        .into_iter()
                        .map(indices)
                        .collect::<Option<Vec<_>>>()?
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>();
                    if ids.is_empty()
                        || ids
                            .iter()
                            .any(|&id| claimed.contains(&id) || !own.insert(id))
                    {
                        return None;
                    }
                    CellContent::Elements(ids)
                };
                Some(Cell {
                    bounds: project(c.bounds),
                    row: c.row as u32,
                    column: c.col as u32,
                    row_span: c.rs as u32,
                    column_span: c.cs as u32,
                    content,
                })
            })
            .collect::<Option<Vec<_>>>();
        if let Some(cells) = cells {
            claimed.extend(own);
            result.push(Table {
                bounds: project(t.bounds),
                rows: t.rows as u32,
                columns: t.cols as u32,
                cells,
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ocr_preview::{Coverage, Line, PageEvidence, orientation, structure::Source},
        pdf::OcrPageKind,
    };

    #[test]
    fn mixed_glyph_offsets_ignore_a_preceding_expanded_unreadable_marker() {
        let bounds = [0.1, 0.1, 0.2, 0.2];
        let mut structure = structure::analyze(Vec::new(), structure::PageKind::Mixed);
        structure.text = " \néﬁ\néﬁ".into();
        structure.lines = [
            (0, " ", Source::Ocr),
            (2, "éﬁ", Source::Native),
            (8, "éﬁ", Source::Ocr),
        ]
        .map(|(start, text, source)| structure::StructuredLine {
            start,
            end: start + text.len(),
            text: text.into(),
            source,
            bounds,
        })
        .into();
        let preview = Preview {
            page: 0,
            page_count: 1,
            page_kind: OcrPageKind::Mixed,
            image: String::new(),
            lines: structure
                .lines
                .iter()
                .map(|line| Line {
                    text: line.text.clone(),
                    bounds,
                    pdf_bounds: None,
                })
                .collect(),
            coverage: Coverage::NeedsReview,
            notices: vec!["unreadable_lines"],
            orientation: orientation::Decision::unavailable(),
            structure,
            pdf_crop: [0.; 4],
            pdf_rotation: 0,
            table_hints: Vec::new(),
            table_review: Default::default(),
            #[cfg(windows)]
            tatr: None,
            evidence: PageEvidence {
                native_glyphs: vec![crate::ocr_preview::NativeGlyph {
                    start: 2,
                    end: 7,
                    quad: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
                }],
                ..PageEvidence::default()
            },
        };
        let text = format!("{UNREADABLE}\néﬁ\néﬁ");
        let page = GeneratedPage::from_preview(text.clone(), &preview);
        let document =
            crate::document_geometry::Document::new(&text, vec![page.page], page.elements).unwrap();
        let elements = document.elements();
        assert_eq!(elements[0].origin, Origin::Unreadable);
        assert_eq!(elements[2].origin, Origin::NativeGlyph);
        assert_eq!(elements[4].origin, Origin::OcrLine);
        assert_eq!(elements[2].bytes.start, UNREADABLE.len() + 1);
        assert_eq!(elements[4].bytes.end, text.len());
        assert!(matches!(
            elements[4].shape,
            Some(Shape::Line { pdf: None, .. })
        ));
        assert!(
            document.pages()[0]
                .anomalies
                .contains(&Anomaly::UnreadableRegion)
        );
    }
}
