//! Bounded non-embedded WinAnsi text using PDFCraft's fixed standard substitute.
use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object};

use super::{is_type, number, only_keys};

// Adobe Times-Roman standard advance widths for printable ASCII in WinAnsi.
// The comparable PDFCraft substitute is fixed and receives no font program.
const ASCII_WIDTHS: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

pub(super) fn claims_alias(font: &Dictionary) -> bool {
    font.get(b"BaseFont").and_then(Object::as_name).ok() == Some(b"TimesNewRomanPSMT")
}

pub(super) fn supported_alias(font: &Dictionary, doc: &Document) -> Option<BTreeMap<u16, String>> {
    // Only the exercised regular serif alias. A PDF may not supply its own
    // font program, encoding differences, glyph names, or ToUnicode table.
    if !claims_alias(font)
        || font.get(b"Encoding").and_then(Object::as_name).ok()? != b"WinAnsiEncoding"
        || !only_keys(
            font,
            &[
                b"Type",
                b"Subtype",
                b"BaseFont",
                b"FirstChar",
                b"LastChar",
                b"Widths",
                b"FontDescriptor",
                b"Encoding",
            ],
        )
    {
        return None;
    }
    let desc = font
        .get_deref(b"FontDescriptor", doc)
        .and_then(Object::as_dict)
        .ok()?;
    if !is_type(desc, b"FontDescriptor")
        || desc.get(b"FontName").and_then(Object::as_name).ok()? != b"TimesNewRomanPSMT"
        || desc.get(b"Flags").and_then(Object::as_i64).ok()? != 34
        || !only_keys(
            desc,
            &[
                b"Type",
                b"FontName",
                b"FontBBox",
                b"Flags",
                b"Ascent",
                b"Descent",
                b"CapHeight",
                b"XHeight",
                b"StemV",
                b"ItalicAngle",
                b"FontFamily",
                b"FontStretch",
                b"FontWeight",
            ],
        )
    {
        return None;
    }
    let first = u16::try_from(font.get(b"FirstChar").and_then(Object::as_i64).ok()?).ok()?;
    let last = u16::try_from(font.get(b"LastChar").and_then(Object::as_i64).ok()?).ok()?;
    let widths = font
        .get_deref(b"Widths", doc)
        .and_then(Object::as_array)
        .ok()?;
    if first < 32
        || last > 255
        || first > last
        || widths.len() != usize::from(last - first) + 1
        || !widths
            .iter()
            .all(|w| number(w).is_some_and(|n| (0.0..=2000.0).contains(&n)))
    {
        return None;
    }
    let encoding = font.get_font_encoding(doc).ok()?;
    let mut verified = BTreeMap::new();
    for code in first..=last {
        let Some(expected) = code
            .checked_sub(32)
            .and_then(|i| ASCII_WIDTHS.get(usize::from(i)))
        else {
            continue;
        };
        let width = number(&widths[usize::from(code - first)])?;
        if width != f32::from(*expected) {
            continue;
        }
        let text = encoding.bytes_to_string(&[code as u8]).ok()?;
        if text.chars().count() == 1 && text.chars().all(|c| !c.is_control() && c != '\u{fffd}') {
            verified.insert(code, text);
        }
    }
    (!verified.is_empty()).then_some(verified)
}

pub(super) fn normal_screen_state(state: &Dictionary) -> bool {
    only_keys(state, &[b"Type", b"OPM", b"OP", b"op", b"SA", b"SM"])
        && is_type(state, b"ExtGState")
        && [b"OP".as_slice(), b"op", b"SA"]
            .iter()
            .all(|key| state.get(key).and_then(Object::as_bool).ok() == Some(false))
        && state
            .get(b"OPM")
            .and_then(Object::as_i64)
            .is_ok_and(|n| matches!(n, 0 | 1))
        && state
            .get(b"SM")
            .ok()
            .and_then(number)
            .is_some_and(|n| (0.0..=0.1).contains(&n))
}

pub(super) fn scaled_horizontal(matrix: [Option<f32>; 4], rotation: i64) -> bool {
    match (matrix, rotation) {
        ([Some(a), Some(0.0), Some(0.0), Some(d)], 0) => a == d && (4.0..=96.0).contains(&a),
        ([Some(0.0), Some(b), Some(c), Some(0.0)], 90) => b == -c && (4.0..=96.0).contains(&b),
        _ => false,
    }
}
