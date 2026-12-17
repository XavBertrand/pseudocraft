//! Document-only NIR evidence. An OCR line has one box, not word geometry.
//! An internal numeric gap therefore warrants review, never automatic truncation.
use anonym_core::txt::{ByteSpan, OcrNirField, ocr_nir_label_prefix, ocr_nir_value_prefix};

use super::{Document, Element, Frame, Origin, Shape};

const MAX_LABELS: usize = 64;
const MAX_PAGE_BOXES: usize = 512;

#[derive(Clone, Copy)]
struct BoxedLine {
    span: ByteSpan,
    rect: [f32; 4],
    eligible: bool,
    in_header: bool,
}

impl BoxedLine {
    fn new(frame: Frame, e: &Element) -> Option<Self> {
        let Shape::Line { displayed, .. } = e.shape? else {
            return None;
        };
        let [w, h] = frame.displayed_pixels?;
        if w == 0 || h == 0 || w > 3000 || h > 3000 {
            return None;
        }
        let [l, t, r, b] = displayed;
        let (_, turn) = frame.ocr_input?;
        let (rect, width, height) = match turn {
            0 => ([l, t, r, b], w, h),
            90 => ([t, 1.0 - r, b, 1.0 - l], h, w),
            180 => ([1.0 - r, 1.0 - b, 1.0 - l, 1.0 - t], w, h),
            270 => ([1.0 - b, l, 1.0 - t, r], h, w),
            _ => return None,
        };
        let [l, t, r, b] = rect;
        Some(Self {
            span: e.bytes,
            rect: [
                l * width as f32,
                t * height as f32,
                r * width as f32,
                b * height as f32,
            ],
            eligible: e.origin == Origin::OcrLine,
            in_header: b <= 1.0 / 3.0,
        })
    }

    fn text(self, text: &str) -> &str {
        // Document::matches and its exact UTF-8 partition were checked upstream.
        &text[self.span.start..self.span.end]
    }

    fn adjacent_right(self, other: Self) -> bool {
        let [_, top, right, bottom] = self.rect;
        let [left, ot, _, ob] = other.rect;
        let h = bottom - top;
        let oh = ob - ot;
        let gap = left - right;
        gap >= 0.0
            && gap <= h.min(oh) * 4.0
            && h.max(oh) <= h.min(oh) * 1.6
            && bottom.min(ob) - top.max(ot) >= h.max(oh) * 0.65
    }

    fn occupies_gap(self, left: Self, right: Self) -> bool {
        let [l, t, r, b] = self.rect;
        let [_, lt, lr, lb] = left.rect;
        let [rl, rt, _, rb] = right.rect;
        // A partially overlapping third line is a counter-indication too.
        l < rl && r > lr && t < lb.max(rb) && b > lt.min(rt)
    }
}

/// A complete recognized NIR followed by another number inside the same line
/// is evidence for review only. Other tails (currency, percentages, punctuation,
/// ordinary words, etc.) are not evidence of this failure mode.
fn value(text: &str, base: usize) -> Option<(ByteSpan, bool)> {
    let leading = text.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
    let start = base + text.len() - leading.len();
    let len = ocr_nir_value_prefix(leading)?;
    let tail = &leading[len..];
    let trimmed = tail.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
    let isolated = trimmed.is_empty();
    if !isolated
        && (trimmed.len() == tail.len() || !trimmed.starts_with(|c: char| c.is_ascii_digit()))
    {
        return None;
    }
    Some((
        ByteSpan {
            start,
            end: start + len,
        },
        isolated,
    ))
}

fn labels(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut consumed = 0;
    text.char_indices().filter_map(move |(i, c)| {
        if i < consumed
            || !matches!(c, 's' | 'S' | 'n' | 'N')
            || text[..i]
                .chars()
                .next_back()
                .is_some_and(|p| !p.is_whitespace())
        {
            return None;
        }
        let end = ocr_nir_label_prefix(&text[i..])?;
        consumed = i + end;
        Some((i, consumed))
    })
}

/// A label that OCR lost is not inferred. Only a complete, unbroken
/// number in a header box followed by another digit run can be proposed
/// for local review. The core independently checks payroll evidence and the
/// NIR key; no unlabeled field can be automatically substituted.
fn unlabeled_value(line: BoxedLine, text: &str) -> Option<ByteSpan> {
    if !line.eligible || !line.in_header {
        return None;
    }
    let body = line.text(text);
    let mut candidates = body.char_indices().filter_map(|(i, c)| {
        if !matches!(c, '1'..='8')
            || body[..i]
                .chars()
                .next_back()
                .is_some_and(|p| !p.is_whitespace())
            || !body
                .as_bytes()
                .get(i..i + 15)?
                .iter()
                .all(u8::is_ascii_digit)
        {
            return None;
        }
        let (span, isolated) = value(&body[i..], line.span.start + i)?;
        (span.end - span.start == 15 && !isolated).then_some(span)
    });
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

/// Only backend-generated OCR geometry bound to the exact projection is used.
/// Every output retains offsets into that projection; no text is edited.
pub(crate) fn fields(doc: &Document, text: &str) -> Vec<OcrNirField> {
    if !doc.matches(text) {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut visited_labels = 0;
    for elements in doc.elements().chunk_by(|a, b| a.page == b.page) {
        let (Some(first), Some(last)) = (elements.first(), elements.last()) else {
            continue;
        };
        let Some(page) = doc.pages().get(first.page) else {
            continue;
        };
        let page_span = ByteSpan {
            start: first.bytes.start,
            end: last.bytes.end,
        };
        let lines = elements
            .iter()
            .filter_map(|e| BoxedLine::new(page.frame, e))
            .take(MAX_PAGE_BOXES + 1)
            .collect::<Vec<_>>();
        if lines.len() > MAX_PAGE_BOXES {
            continue;
        }
        let mut label_observed = false;
        // Stable in projection order, with duplicate/overlapping lines still
        // present as ambiguity evidence.
        for (i, label_line) in lines.iter().copied().enumerate() {
            if !label_line.eligible {
                continue;
            }
            let body = label_line.text(text);
            let mut found = labels(body);
            let Some((ls, le)) = found.next() else {
                continue;
            };
            label_observed = true;
            if found.next().is_some() {
                continue;
            }
            visited_labels += 1;
            if visited_labels > MAX_LABELS {
                return result;
            }
            let label = ByteSpan {
                start: label_line.span.start + ls,
                end: label_line.span.start + le,
            };
            let rest = &body[le..];
            let evidence = if rest.trim().is_empty() {
                let mut adjacent = lines
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(j, r)| *j != i && label_line.adjacent_right(*r));
                let Some((j, r)) = adjacent.next() else {
                    continue;
                };
                if !r.eligible
                    || adjacent.next().is_some()
                    || lines
                        .iter()
                        .enumerate()
                        .any(|(k, l)| k != i && k != j && l.occupies_gap(label_line, r))
                {
                    continue;
                }
                // Refuse ambiguous ownership: another label near the same box.
                if lines.iter().enumerate().any(|(k, l)| {
                    k != i
                        && k != j
                        && l.eligible
                        && l.adjacent_right(r)
                        && labels(l.text(text)).next().is_some()
                }) {
                    continue;
                }
                value(r.text(text), r.span.start)
            } else {
                // In-line exact values already go through the ordinary TXT rule.
                // A second digit run in the same box never receives end_proven.
                value(rest, label.end).filter(|(_, isolated)| !isolated)
            };
            if let Some((value, end_proven)) = evidence {
                result.push(OcrNirField {
                    label: Some(label),
                    value,
                    page: page_span,
                    end_proven,
                });
            }
        }
        if !label_observed {
            let mut candidates = lines
                .into_iter()
                .filter_map(|line| unlabeled_value(line, text));
            if let Some(value) = candidates.next()
                && candidates.next().is_none()
                && result.len() < MAX_LABELS
            {
                result.push(OcrNirField {
                    label: None,
                    value,
                    page: page_span,
                    end_proven: false,
                });
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_geometry::{Page, Separator};

    // The test numbers are invented. Geometry is derived from the exact list
    // of source boxes, never from searching a replacement string.
    fn example(lines: &[(&str, [f32; 4], Origin)], turn: u16) -> (String, Document) {
        let mut text = String::new();
        let mut elems = Vec::new();
        for &(line, coords, origin) in lines {
            if !text.is_empty() {
                let start = text.len();
                text.push('\n');
                elems.push(Element {
                    bytes: ByteSpan {
                        start,
                        end: text.len(),
                    },
                    page: 0,
                    origin: Origin::Separator(Separator::Line),
                    shape: None,
                });
            }
            let start = text.len();
            text.push_str(line);
            elems.push(Element {
                bytes: ByteSpan {
                    start,
                    end: text.len(),
                },
                page: 0,
                origin,
                shape: Some(Shape::Line {
                    displayed: coords,
                    pdf: None,
                }),
            });
        }
        let doc = Document::new(
            &text,
            vec![Page {
                frame: Frame {
                    displayed_pixels: Some([1000, 1000]),
                    ocr_input: Some(([0, 0, 1000, 1000], turn)),
                    ..Default::default()
                },
                ..Default::default()
            }],
            elems,
        )
        .unwrap();
        (text, doc)
    }

    const LABEL: (&str, [f32; 4], Origin) = ("SS :", [0.20, 0.20, 0.25, 0.22], Origin::OcrLine);
    const NUMBER: (&str, [f32; 4], Origin) =
        ("285047512345651", [0.26, 0.20, 0.39, 0.22], Origin::OcrLine);

    #[test]
    fn disjoint_neighbor_with_reordered_offsets_and_utf8_produces_exact_field() {
        let (text, doc) = example(
            &[
                NUMBER,
                ("Rémunération", [0.20, 0.06, 0.37, 0.09], Origin::OcrLine),
                LABEL,
            ],
            0,
        );
        let hints = fields(&doc, &text);
        assert_eq!(hints.len(), 1);
        let a = &hints[0];
        assert!(a.end_proven);
        assert_eq!(a.label.unwrap().slice_for_test(&text), "SS :");
        assert_eq!(a.value.slice_for_test(&text), NUMBER.0);
        assert!(fields(&doc, &text.replace("SS :", "AS :")).is_empty());
    }

    #[test]
    fn a_numbered_label_is_not_counted_twice() {
        let (text, doc) = example(&[("N° SS :", LABEL.1, Origin::OcrLine), NUMBER], 0);
        let hints = fields(&doc, &text);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].label.unwrap().slice_for_test(&text), "N° SS :");
    }

    #[test]
    fn rotated_boxes_use_upright_relation() {
        let rotate = |(s, [l, t, r, b], origin): (&'static str, [f32; 4], Origin)| {
            (s, [1.0 - b, l, 1.0 - t, r], origin)
        };
        let (text, doc) = example(&[rotate(LABEL), rotate(NUMBER)], 90);
        assert_eq!(fields(&doc, &text).len(), 1);
        assert!(fields(&doc, &text)[0].end_proven);
    }

    #[test]
    fn one_box_with_two_digit_runs_is_never_an_automatic_boundary() {
        for lines in [
            vec![("SS : 285047512345651 421", LABEL.1, Origin::OcrLine)],
            vec![LABEL, ("285047512345651 421", NUMBER.1, Origin::OcrLine)],
        ] {
            let (text, doc) = example(&lines, 0);
            let hints = fields(&doc, &text);
            assert_eq!(hints.len(), 1);
            assert!(!hints[0].end_proven);
            assert_eq!(hints[0].value.slice_for_test(&text), NUMBER.0);
        }
    }

    #[test]
    fn lost_label_is_review_only_with_unique_candidate_in_header() {
        let unlabeled = ("Élément 285047512345651 421", NUMBER.1, Origin::OcrLine);
        let (text, doc) = example(&[unlabeled], 0);
        let f = fields(&doc, &text);
        assert_eq!(f.len(), 1);
        assert!(f[0].label.is_none() && !f[0].end_proven);
        assert_eq!(f[0].value.slice_for_test(&text), NUMBER.0);
        let (text, doc) = example(&[unlabeled, unlabeled], 0);
        assert!(fields(&doc, &text).is_empty());
        let (text, doc) = example(
            &[(unlabeled.0, [0.26, 0.6, 0.39, 0.62], Origin::OcrLine)],
            0,
        );
        assert!(fields(&doc, &text).is_empty());
    }

    #[test]
    fn business_or_ambiguous_neighbors_do_not_receive_hints() {
        for entries in [
            vec![
                LABEL,
                (
                    "FR76 3000 1000 1000 0000 0000 015",
                    NUMBER.1,
                    Origin::OcrLine,
                ),
            ],
            vec![LABEL, ("285047512345651 €", NUMBER.1, Origin::OcrLine)],
            vec![LABEL, ("2850475123456515", NUMBER.1, Origin::OcrLine)],
            vec![LABEL, (NUMBER.0, NUMBER.1, Origin::UserCorrection)],
            vec![
                LABEL,
                NUMBER,
                ("12,95", [0.255, 0.20, 0.257, 0.22], Origin::OcrLine),
            ],
            vec![LABEL, (NUMBER.0, [0.26, 0.30, 0.39, 0.32], Origin::OcrLine)],
            vec![LABEL, (NUMBER.0, [0.23, 0.20, 0.39, 0.22], Origin::OcrLine)],
        ] {
            let (text, doc) = example(&entries, 0);
            assert!(fields(&doc, &text).is_empty());
        }
    }

    trait SliceForTest {
        fn slice_for_test(self, source: &str) -> &str;
    }
    impl SliceForTest for ByteSpan {
        fn slice_for_test(self, source: &str) -> &str {
            &source[self.start..self.end]
        }
    }
}
