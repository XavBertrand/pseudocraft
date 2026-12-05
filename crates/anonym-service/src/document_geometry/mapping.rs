use anonym_core::txt::{ByteSpan, ReplacementSpan};

use super::{Document, InvalidEvidence, Origin};

/// A replacement is atomic. Do not copy its parts into independent runs.
/// `SingleElement` isn't proof of cell ownership; a future table must verify it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Placement {
    SingleElement(usize),
    Unassigned,
}

/// Verify the replacement trace against the exact source and output. Literal
/// gaps use identical bytes and shift by the difference in preceding lengths.
pub fn map_replacements(
    document: &Document,
    source: &str,
    output: &str,
    edits: &[ReplacementSpan],
) -> Result<Vec<Placement>, InvalidEvidence> {
    if !document.matches(source) {
        return Err(InvalidEvidence);
    }
    let (mut src, mut dst, mut index) = (0, 0, 0);
    let mut result = Vec::with_capacity(edits.len());
    for edit in edits {
        let ReplacementSpan {
            source: a,
            output: b,
        } = *edit;
        let gap_a = source.get(src..a.start).ok_or(InvalidEvidence)?;
        let gap_b = output.get(dst..b.start).ok_or(InvalidEvidence)?;
        if gap_a != gap_b || !valid_span(source, a) || !valid_span(output, b) {
            return Err(InvalidEvidence);
        }
        while document
            .elements
            .get(index)
            .is_some_and(|e| e.bytes.end <= a.start)
        {
            index += 1;
        }
        let placement = match document.elements.get(index) {
            Some(element)
                if element.bytes.start <= a.start
                    && a.end <= element.bytes.end
                    && matches!(
                        element.origin,
                        Origin::NativeGlyph | Origin::NativeLine | Origin::OcrLine
                    ) =>
            {
                Placement::SingleElement(index)
            }
            _ => Placement::Unassigned,
        };
        result.push(placement);
        src = a.end;
        dst = b.end;
    }
    if source.get(src..) != output.get(dst..) {
        return Err(InvalidEvidence);
    }
    Ok(result)
}

fn valid_span(text: &str, span: ByteSpan) -> bool {
    span.start < span.end && text.get(span.start..span.end).is_some()
}
