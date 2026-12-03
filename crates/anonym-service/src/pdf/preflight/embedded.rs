use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Encoding, Object};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use super::{Budget, MAX_CMAP, Refusal, decode_cmap, is_type, only_keys};

const MAX_FONT: usize = 256 * 1024;
const MAX_CODES: usize = 8192;

pub(super) fn cid_font(
    font: &Dictionary,
    doc: &Document,
    page: usize,
    budget: &mut Budget,
) -> Result<BTreeMap<u16, String>, Refusal> {
    let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
    let mapping = Refusal::UnreliableMapping { page };
    if font.get(b"Encoding").and_then(Object::as_name).ok() != Some(b"Identity-H")
        || !only_keys(
            font,
            &[
                b"Type",
                b"Subtype",
                b"BaseFont",
                b"Encoding",
                b"DescendantFonts",
                b"ToUnicode",
                b"Name",
            ],
        )
    {
        return Err(unsupported);
    }
    let descendants = font
        .get_deref(b"DescendantFonts", doc)
        .and_then(Object::as_array)
        .map_err(|_| mapping)?;
    let [descendant] = descendants.as_slice() else {
        return Err(mapping);
    };
    let cid = doc
        .dereference(descendant)
        .and_then(|(_, obj)| obj.as_dict())
        .map_err(|_| mapping)?;
    if !is_type(cid, b"Font")
        || cid.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"CIDFontType2")
        || !only_keys(
            cid,
            &[
                b"Type",
                b"Subtype",
                b"BaseFont",
                b"CIDSystemInfo",
                b"FontDescriptor",
                b"DW",
                b"W",
                b"CIDToGIDMap",
            ],
        )
    {
        return Err(unsupported);
    }
    let system = cid
        .get_deref(b"CIDSystemInfo", doc)
        .and_then(Object::as_dict)
        .map_err(|_| mapping)?;
    if !only_keys(system, &[b"Registry", b"Ordering", b"Supplement"])
        || system.get(b"Registry").and_then(Object::as_str).ok() != Some(b"Adobe")
        || system.get(b"Ordering").and_then(Object::as_str).ok() != Some(b"Identity")
        || system.get(b"Supplement").and_then(Object::as_i64).ok() != Some(0)
    {
        return Err(unsupported);
    }
    let descriptor = cid
        .get_deref(b"FontDescriptor", doc)
        .and_then(Object::as_dict)
        .map_err(|_| mapping)?;
    if !is_type(descriptor, b"FontDescriptor")
        || !only_keys(
            descriptor,
            &[
                b"Type",
                b"FontName",
                b"Flags",
                b"FontBBox",
                b"ItalicAngle",
                b"Ascent",
                b"Descent",
                b"CapHeight",
                b"XHeight",
                b"StemV",
                b"StemH",
                b"FontFile2",
                b"CIDSet",
                b"MissingWidth",
            ],
        )
    {
        return Err(unsupported);
    }
    let stream = descriptor
        .get_deref(b"FontFile2", doc)
        .and_then(Object::as_stream)
        .map_err(|_| mapping)?;
    let font_bytes = budget.decode_with_keys(stream, doc, page, MAX_FONT, &[b"Length1"])?;
    if stream.dict.get(b"Length1").and_then(Object::as_i64).ok() != Some(font_bytes.len() as i64)
        || font_bytes.get(..4) != Some(&[0, 1, 0, 0])
    {
        return Err(mapping);
    }
    let face = FontRef::new(&font_bytes).map_err(|_| mapping)?;
    let charmap = face.charmap();
    let glyphs = face.outline_glyphs();
    if !charmap.has_map() {
        return Err(mapping);
    }
    use skrifa::raw::TableProvider;
    let glyph_count = usize::from(face.maxp().map_err(|_| mapping)?.num_glyphs());
    if glyph_count == 0 || glyph_count > MAX_CODES {
        return Err(Refusal::WorkLimit { page });
    }
    let gid_map = match cid.get_deref(b"CIDToGIDMap", doc) {
        Ok(Object::Name(name)) if name == b"Identity" => None,
        Ok(Object::Stream(stream)) => {
            let bytes = budget.decode(stream, doc, page, MAX_CODES * 2)?;
            if bytes.is_empty() || bytes.len() % 2 != 0 {
                return Err(mapping);
            }
            Some(bytes)
        }
        // Identity is the specified default for CIDFontType2.
        Err(_) if !cid.has(b"CIDToGIDMap") => None,
        _ => return Err(mapping),
    };
    let raw_cmap = font
        .get_deref(b"ToUnicode", doc)
        .and_then(Object::as_stream)
        .map_err(|_| mapping)?;
    let bytes = budget.decode(raw_cmap, doc, page, MAX_CMAP)?;
    if bytes.windows(7).any(|window| window == b"usecmap") {
        return Err(mapping);
    }
    let Encoding::UnicodeMapEncoding(cmap) = decode_cmap(bytes, doc, page)? else {
        return Err(mapping);
    };
    let codes = gid_map.as_ref().map_or(glyph_count, |data| data.len() / 2);
    let mut approved = BTreeMap::new();
    for code in 0..codes {
        let gid = gid_map.as_ref().map_or(code as u16, |data| {
            u16::from_be_bytes([data[code * 2], data[code * 2 + 1]])
        });
        if gid == 0
            || usize::from(gid) >= glyph_count
            || glyphs.get(GlyphId::new(u32::from(gid))).is_none()
        {
            continue;
        }
        let Some(text) = cmap
            .get(code as u32, 2)
            .and_then(|utf16| String::from_utf16(&utf16).ok())
        else {
            continue;
        };
        let mut chars = text.chars();
        let scalar = match (chars.next(), chars.next()) {
            (Some(ch), None) => Some(ch),
            _ => ligature_scalar(&text),
        };
        if let Some(ch) = scalar
            && (ch == ' ' || !ch.is_whitespace())
            && !ch.is_control()
            && !matches!(ch, '\u{00ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fffd}')
            && charmap.map(ch) == Some(GlyphId::new(u32::from(gid)))
        {
            approved.insert(code as u16, text);
        }
    }
    if approved.is_empty() {
        return Err(mapping);
    }
    Ok(approved)
}

pub(super) fn ligature_scalar(text: &str) -> Option<char> {
    match text {
        "ff" => Some('ﬀ'),
        "fi" => Some('ﬁ'),
        "fl" => Some('ﬂ'),
        "ffi" => Some('ﬃ'),
        "ffl" => Some('ﬄ'),
        _ => None,
    }
}
