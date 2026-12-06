use anonym_core::txt::ByteSpan;
use zeroize::Zeroizing;

use crate::ocr_preview::{Page as Preview, structure};

use super::{Anomaly, Element, Frame, Origin, Page, Separator, Shape};

const UNREADABLE: &str = "[PASSAGE ILLISIBLE NON TRANSCRIT]";

/// The authoritative text and available evidence from the same preview.
/// Desktop constructs this inside the backend after ledger verification,
/// never from offsets or geometry supplied by the UI.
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
        Self {
            text: Zeroizing::new(text),
            page,
            elements,
        }
    }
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
