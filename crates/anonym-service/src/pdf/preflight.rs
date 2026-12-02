use std::collections::{BTreeMap, BTreeSet};

use flate2::{Decompress, FlushDecompress, Status};
use lopdf::{Dictionary, Document, Encoding, LoadOptions, Object, Stream, content::Content};

use super::{MAX_INPUT, Refusal, Warning};

const MAX_PAGES: usize = 32;
const MAX_OBJECTS: usize = 512;
const MAX_DECODED: usize = 512 * 1024;
const MAX_STREAM: usize = 128 * 1024;
const MAX_CMAP: usize = 16 * 1024;
const MAX_OPERATORS: usize = 12_000;
const MAX_GLYPHS: usize = 64_000;
const MAX_PAGE_GLYPHS: usize = 8_000;
const MAX_COORDINATE: f32 = 4096.0;

pub(super) struct Evidence {
    pub width: f32,
    pub height: f32,
    pub glyphs: BTreeMap<String, usize>,
}

pub(super) fn check(bytes: &[u8]) -> Result<(Vec<Evidence>, Vec<Warning>), Refusal> {
    if bytes.len() > MAX_INPUT {
        return Err(Refusal::InputTooLarge);
    }
    let bytes = bytes.trim_ascii_end();
    let supported_version = bytes.strip_prefix(b"%PDF-").is_some_and(|version| {
        matches!(
            version.get(..3),
            Some([b'1', b'.', b'0'..=b'7']) | Some(b"2.0")
        )
    });
    if !supported_version || !matches!(bytes.get(8), Some(b'\n' | b'\r')) {
        return Err(Refusal::InvalidPdf);
    }
    let active_objects = check_xref(bytes)?;
    let doc = Document::load_mem_with_options(
        bytes,
        LoadOptions {
            strict: true,
            max_decompressed_size: Some(MAX_STREAM),
            ..Default::default()
        },
    )
    .map_err(|_| Refusal::InvalidPdf)?;
    if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
        return Err(Refusal::Encrypted);
    }
    let unsupported = Refusal::UnsupportedProfile { page: None };
    if !active_objects
        .iter()
        .copied()
        .eq(doc.objects.keys().copied())
    {
        return Err(Refusal::InvalidPdf);
    }
    if !only_keys(&doc.trailer, &[b"Size", b"Root", b"ID", b"Info"])
        || doc.objects.values().any(|obj| {
            matches!(obj, Object::Stream(stream) if stream.dict.has(b"Type")
                && stream.dict.get(b"Type").and_then(Object::as_name).ok() == Some(b"ObjStm"))
        })
    {
        return Err(unsupported);
    }
    let catalog = doc.catalog().map_err(|_| Refusal::InvalidPdf)?;
    if !only_keys(catalog, &[b"Type", b"Pages"]) || !is_type(catalog, b"Catalog") {
        return Err(unsupported);
    }
    let root = catalog
        .get(b"Pages")
        .and_then(Object::as_reference)
        .map_err(invalid)?;
    let tree = doc.get_dictionary(root).map_err(invalid)?;
    if !only_keys(
        tree,
        &[
            b"Type",
            b"Count",
            b"Kids",
            b"Resources",
            b"MediaBox",
            b"CropBox",
            b"Rotate",
        ],
    ) || !is_type(tree, b"Pages")
    {
        return Err(unsupported);
    }
    let pages = tree
        .get(b"Kids")
        .and_then(Object::as_array)
        .map_err(invalid)?;
    if pages.len() > MAX_PAGES {
        return Err(Refusal::TooManyPages);
    }
    if pages.is_empty()
        || tree.get(b"Count").and_then(Object::as_i64).ok() != Some(pages.len() as i64)
    {
        return Err(Refusal::InvalidPdf);
    }
    let mut budget = Budget::default();
    let mut seen = BTreeSet::new();
    let mut evidence = Vec::with_capacity(pages.len());
    let mut warnings = vec![Warning::VisibleTextOnly];
    for (page, entry) in pages.iter().enumerate() {
        let id = entry.as_reference().map_err(invalid)?;
        if !seen.insert(id) {
            return Err(Refusal::InvalidPdf);
        }
        let dict = doc.get_dictionary(id).map_err(invalid)?;
        if !is_type(dict, b"Page")
            || dict.get(b"Parent").and_then(Object::as_reference).ok() != Some(root)
            || !only_keys(
                dict,
                &[
                    b"Type",
                    b"Parent",
                    b"MediaBox",
                    b"CropBox",
                    b"Rotate",
                    b"Resources",
                    b"Contents",
                ],
            )
        {
            return Err(Refusal::UnsupportedProfile { page: Some(page) });
        }
        let (width, height) = page_dimensions(dict, tree, page, &mut warnings)?;
        let resources = inherited(dict, tree, b"Resources")
            .ok_or(Refusal::InvalidPdf)
            .and_then(|obj| doc.dereference(obj).map_err(invalid))
            .and_then(|(_, obj)| obj.as_dict().map_err(invalid))?;
        let fonts = fonts(resources, &doc, page, &mut budget)?;
        let contents = dict.get_deref(b"Contents", &doc).map_err(invalid)?;
        let mut text = TextEvidence::default();
        match contents {
            Object::Stream(stream) => text.read(stream, &fonts, page, &mut budget)?,
            Object::Array(streams) if !streams.is_empty() && streams.len() <= 16 => {
                for stream in streams {
                    let stream = doc
                        .dereference(stream)
                        .and_then(|(_, obj)| obj.as_stream())
                        .map_err(invalid)?;
                    text.read(stream, &fonts, page, &mut budget)?;
                }
            }
            _ => return Err(Refusal::UnsupportedProfile { page: Some(page) }),
        }
        if text.glyphs.is_empty() {
            return Err(Refusal::NoNativeText { page });
        }
        evidence.push(Evidence {
            width,
            height,
            glyphs: text.glyphs,
        });
    }
    Ok((evidence, warnings))
}

fn invalid(_: lopdf::Error) -> Refusal {
    Refusal::InvalidPdf
}

fn check_xref(bytes: &[u8]) -> Result<BTreeSet<lopdf::ObjectId>, Refusal> {
    let tail = bytes.strip_suffix(b"%%EOF").ok_or(Refusal::InvalidPdf)?;
    let marker = b"startxref";
    let offset = tail
        .windows(marker.len())
        .rposition(|window| window == marker)
        .ok_or(Refusal::InvalidPdf)?;
    let digits = tail[offset + marker.len()..].trim_ascii();
    if digits.is_empty() || digits.len() > 8 || !digits.iter().all(u8::is_ascii_digit) {
        return Err(Refusal::InvalidPdf);
    }
    let index: usize = std::str::from_utf8(digits)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or(Refusal::InvalidPdf)?;
    let xref = tail.get(index..offset).ok_or(Refusal::InvalidPdf)?;
    let unsupported = Refusal::UnsupportedProfile { page: None };
    if !xref.starts_with(b"xref") || xref.len() > 16 * 1024 {
        return Err(unsupported);
    }
    let trailer_offset = xref
        .windows(7)
        .position(|window| window == b"trailer")
        .ok_or(Refusal::InvalidPdf)?;
    let trailer = &xref[trailer_offset + 7..];
    // Refuse escaped keys here before the general parser can follow xref or encryption links.
    if trailer.contains(&b'#')
        || [b"/Prev".as_slice(), b"/XRefStm"]
            .iter()
            .any(|key| trailer.windows(key.len()).any(|window| window == *key))
    {
        return Err(unsupported);
    }
    if trailer.windows(8).any(|window| window == b"/Encrypt") {
        return Err(Refusal::Encrypted);
    }
    let mut lines = xref[4..trailer_offset]
        .split(|byte| matches!(byte, b'\n' | b'\r'))
        .map(<[u8]>::trim_ascii)
        .filter(|line| !line.is_empty());
    let mut seen = BTreeSet::new();
    let mut active = BTreeSet::new();
    while let Some(header) = lines.next() {
        let header = fields(header);
        let [first, count] = header.as_slice() else {
            return Err(Refusal::InvalidPdf);
        };
        let first = unsigned(first)?;
        let end = first.checked_add(unsigned(count)?).ok_or(unsupported)?;
        if end as usize > MAX_OBJECTS {
            return Err(unsupported);
        }
        for number in first..end {
            if !seen.insert(number) {
                return Err(Refusal::InvalidPdf);
            }
            let entry = fields(lines.next().ok_or(Refusal::InvalidPdf)?);
            let [position, generation, state] = entry.as_slice() else {
                return Err(Refusal::InvalidPdf);
            };
            let position = unsigned(position)? as usize;
            let generation =
                u16::try_from(unsigned(generation)?).map_err(|_| Refusal::InvalidPdf)?;
            match *state {
                b"f" => {}
                b"n" if number != 0 && position < index => {
                    let prefix = format!("{number} {generation} obj");
                    let object = &bytes[position..index];
                    let rest = object
                        .strip_prefix(prefix.as_bytes())
                        .ok_or(Refusal::InvalidPdf)?;
                    if !rest.first().is_some_and(u8::is_ascii_whitespace) {
                        return Err(Refusal::InvalidPdf);
                    }
                    active.insert((number, generation));
                }
                _ => return Err(Refusal::InvalidPdf),
            }
        }
    }
    if active.is_empty() || !seen.contains(&0) {
        return Err(Refusal::InvalidPdf);
    }
    Ok(active)
}

fn fields(line: &[u8]) -> Vec<&[u8]> {
    line.split(|byte| matches!(byte, b' ' | b'\t'))
        .filter(|field| !field.is_empty())
        .take(4)
        .collect()
}

fn unsigned(bytes: &[u8]) -> Result<u32, Refusal> {
    if !bytes.iter().all(u8::is_ascii_digit) {
        return Err(Refusal::InvalidPdf);
    }
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|value| value.parse().ok())
        .ok_or(Refusal::InvalidPdf)
}

fn only_keys(dict: &Dictionary, allowed: &[&[u8]]) -> bool {
    dict.iter()
        .all(|(key, _)| allowed.contains(&key.as_slice()))
}

fn is_type(dict: &Dictionary, name: &[u8]) -> bool {
    dict.get(b"Type").and_then(Object::as_name).ok() == Some(name)
}

fn inherited<'a>(dict: &'a Dictionary, tree: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    dict.get(key).or_else(|_| tree.get(key)).ok()
}

fn page_dimensions(
    dict: &Dictionary,
    tree: &Dictionary,
    page: usize,
    warnings: &mut Vec<Warning>,
) -> Result<(f32, f32), Refusal> {
    fn bounds(value: &Object) -> Option<[f32; 4]> {
        let [a, b, c, d] = value.as_array().ok()?.as_slice() else {
            return None;
        };
        let rect = [number(a)?, number(b)?, number(c)?, number(d)?];
        (rect[0] < rect[2] && rect[1] < rect[3]).then_some(rect)
    }
    let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
    let media = inherited(dict, tree, b"MediaBox")
        .and_then(bounds)
        .ok_or(unsupported)?;
    let [x0, y0, x1, y1] = if let Some(crop) = inherited(dict, tree, b"CropBox") {
        let crop = bounds(crop).ok_or(unsupported)?;
        if crop[0] < media[0] || crop[1] < media[1] || crop[2] > media[2] || crop[3] > media[3] {
            return Err(unsupported);
        }
        warnings.push(Warning::CropApplied { page });
        crop
    } else {
        media
    };
    let rotation = inherited(dict, tree, b"Rotate")
        .map(Object::as_i64)
        .transpose()
        .map_err(invalid)?
        .unwrap_or(0);
    if !matches!(rotation, 0 | 90 | 180 | 270) {
        return Err(unsupported);
    }
    if rotation != 0 {
        warnings.push(Warning::RotationApplied { page });
    }
    let (w, h) = (x1 - x0, y1 - y0);
    Ok(if rotation % 180 == 0 { (w, h) } else { (h, w) })
}

#[derive(Default)]
struct Budget {
    decoded: usize,
    operators: usize,
    glyphs: usize,
}

impl Budget {
    fn decode(&mut self, stream: &Stream, page: usize, limit: usize) -> Result<Vec<u8>, Refusal> {
        if !only_keys(&stream.dict, &[b"Length", b"Filter"])
            || stream.dict.has(b"Filter")
                && stream.dict.get(b"Filter").and_then(Object::as_name).ok() != Some(b"FlateDecode")
        {
            return Err(Refusal::UnsupportedProfile { page: Some(page) });
        }
        let limit = limit.min(MAX_DECODED - self.decoded);
        let exceeded = Refusal::DecodedResourceLimit { page };
        let raw = &stream.content;
        if stream.dict.get(b"Length").and_then(Object::as_i64).ok() != Some(raw.len() as i64) {
            return Err(Refusal::InvalidPdf);
        }
        let bytes = if stream.dict.has(b"Filter") {
            // The general PDF parser permits raw deflate fallback and partial output.
            // This profile requires a complete zlib stream, with its checksum.
            let mut decoder = Decompress::new(true);
            let mut output = vec![0; limit + 1];
            let status = decoder.decompress(raw, &mut output, FlushDecompress::Finish);
            let length = decoder.total_out() as usize;
            if length > limit {
                return Err(exceeded);
            }
            if status.ok() != Some(Status::StreamEnd) || decoder.total_in() != raw.len() as u64 {
                return Err(Refusal::InvalidPdf);
            }
            output.truncate(length);
            output
        } else {
            if raw.len() > limit {
                return Err(exceeded);
            }
            raw.clone()
        };
        self.decoded += bytes.len();
        Ok(bytes)
    }
}

type Fonts = BTreeMap<Vec<u8>, BTreeMap<u8, String>>;

fn fonts(
    resources: &Dictionary,
    doc: &Document,
    page: usize,
    budget: &mut Budget,
) -> Result<Fonts, Refusal> {
    let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
    let mapping = Refusal::UnreliableMapping { page };
    if let Ok(objects) = resources.get_deref(b"XObject", doc) {
        for (_, object) in objects.as_dict().map_err(invalid)?.iter() {
            let stream = doc
                .dereference(object)
                .and_then(|(_, obj)| obj.as_stream())
                .map_err(invalid)?;
            if stream.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image") {
                return Err(Refusal::ImageContent { page });
            }
        }
    }
    if !only_keys(resources, &[b"Font", b"ProcSet"]) {
        return Err(unsupported);
    }
    let dict = resources
        .get_deref(b"Font", doc)
        .and_then(Object::as_dict)
        .map_err(invalid)?;
    if dict.len() > 8 {
        return Err(Refusal::WorkLimit { page });
    }
    let mut fonts = Fonts::new();
    for (name, object) in dict.iter() {
        let font = doc
            .dereference(object)
            .and_then(|(_, obj)| obj.as_dict())
            .map_err(invalid)?;
        if !is_type(font, b"Font")
            || font.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Type1")
            || font.get(b"BaseFont").and_then(Object::as_name).ok() != Some(b"Helvetica")
            || !only_keys(
                font,
                &[
                    b"Type",
                    b"Subtype",
                    b"BaseFont",
                    b"Encoding",
                    b"ToUnicode",
                    b"Name",
                ],
            )
        {
            return Err(unsupported);
        }
        let mut baseline = font.clone();
        baseline.remove(b"ToUnicode");
        let ligature = match baseline.get(b"Encoding").map_err(|_| mapping)? {
            Object::Name(name) if name == b"WinAnsiEncoding" => false,
            Object::Dictionary(encoding)
                if only_keys(encoding, &[b"BaseEncoding", b"Differences"])
                    && encoding.get(b"BaseEncoding").and_then(Object::as_name).ok()
                        == Some(b"WinAnsiEncoding")
                    && matches!(encoding.get(b"Differences").and_then(Object::as_array).map(|a| a.as_slice()), Ok([Object::Integer(142), Object::Name(name)]) if name == b"fi") =>
            {
                baseline.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
                true
            }
            _ => return Err(mapping),
        };
        let encoding = baseline.get_font_encoding(doc).map_err(|_| mapping)?;
        let cmap = if font.has(b"ToUnicode") {
            let stream = font
                .get_deref(b"ToUnicode", doc)
                .and_then(Object::as_stream)
                .map_err(invalid)?;
            // Keep the accepted CMap subset small and exclude inheritance and range expansion.
            let bytes = budget.decode(stream, page, MAX_CMAP)?;
            if stream.dict.has(b"Filter")
                || bytes.windows(7).any(|w| w == b"usecmap" || w == b"bfrange")
            {
                return Err(mapping);
            }
            let mut unicode_font = font.clone();
            unicode_font.remove(b"Encoding");
            match unicode_font
                .get_font_encoding_with_limit(doc, MAX_CMAP)
                .map_err(|_| mapping)?
            {
                Encoding::UnicodeMapEncoding(map) => Some(map),
                _ => return Err(mapping),
            }
        } else {
            None
        };
        let mut valid = BTreeMap::new();
        for code in (32..=126).chain(128..=255) {
            if matches!(code, 129 | 141 | 143 | 144 | 157 | 173 | 160) {
                continue;
            }
            let expected = if ligature && code == 142 {
                "fi".to_owned()
            } else {
                encoding.bytes_to_string(&[code]).map_err(|_| mapping)?
            };
            if expected.is_empty() || expected.chars().any(|c| c.is_control() || c == '\u{fffd}') {
                continue;
            }
            if let Some(map) = &cmap
                && map
                    .get(code.into(), 1)
                    .and_then(|utf16| String::from_utf16(&utf16).ok())
                    .as_deref()
                    != Some(expected.as_str())
            {
                continue;
            }
            valid.insert(code, expected);
        }
        fonts.insert(name.clone(), valid);
    }
    Ok(fonts)
}

#[derive(Default)]
struct TextEvidence {
    glyphs: BTreeMap<String, usize>,
    glyph_count: usize,
}

fn number(obj: &Object) -> Option<f32> {
    let value = obj.as_float().ok()?;
    (value.is_finite() && value.abs() <= MAX_COORDINATE).then_some(value)
}

impl TextEvidence {
    fn read(
        &mut self,
        stream: &Stream,
        fonts: &Fonts,
        page: usize,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        let bytes = budget.decode(stream, page, MAX_STREAM)?;
        let content = Content::decode_strict(&bytes).map_err(invalid)?;
        budget.operators += content.operations.len();
        if budget.operators > MAX_OPERATORS {
            return Err(Refusal::WorkLimit { page });
        }
        let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
        let mut font = None;
        let mut in_text = false;
        let mut positioned = false;
        for op in content.operations {
            let args = op.operands.as_slice();
            match (op.operator.as_str(), args) {
                ("BI" | "ID" | "EI", _) => return Err(Refusal::ImageContent { page }),
                ("BT", []) if !in_text => {
                    in_text = true;
                    positioned = false;
                    font = None;
                }
                ("ET", []) if in_text => in_text = false,
                ("Tf", [Object::Name(name), size])
                    if in_text && number(size).is_some_and(|n| (4.0..=96.0).contains(&n)) =>
                {
                    font = Some(fonts.get(name).ok_or(Refusal::UnreliableMapping { page })?);
                }
                ("Tm", [a, b, c, d, x, y]) if in_text => {
                    let matrix = [number(a), number(b), number(c), number(d)];
                    if !matches!(
                        matrix,
                        [Some(1.0), Some(0.0), Some(0.0), Some(1.0)]
                            | [Some(0.0), Some(1.0), Some(-1.0), Some(0.0)]
                            | [Some(-1.0), Some(0.0), Some(0.0), Some(-1.0)]
                            | [Some(0.0), Some(-1.0), Some(1.0), Some(0.0)]
                    ) || number(x).is_none()
                        || number(y).is_none()
                    {
                        return Err(unsupported);
                    }
                    positioned = true;
                }
                ("Td" | "TD", [x, y]) if in_text && number(x).is_some() && number(y).is_some() => {
                    positioned = true
                }
                ("T*", []) if in_text && positioned => {}
                ("TL", [n]) if in_text && number(n).is_some_and(|n| (0.0..=128.0).contains(&n)) => {
                }
                ("Tj", [Object::String(bytes, _)]) if in_text && positioned => {
                    self.add(bytes, font.ok_or(unsupported)?, page, budget)?;
                }
                ("TJ", [Object::Array(parts)]) if in_text && positioned => {
                    let font = font.ok_or(unsupported)?;
                    for part in parts {
                        match part {
                            Object::String(bytes, _) => self.add(bytes, font, page, budget)?,
                            _ if number(part).is_some_and(|n| n.abs() <= 2000.0) => {}
                            _ => return Err(unsupported),
                        }
                    }
                }
                _ => return Err(unsupported),
            }
        }
        if in_text {
            return Err(Refusal::InvalidPdf);
        }
        Ok(())
    }

    fn add(
        &mut self,
        bytes: &[u8],
        font: &BTreeMap<u8, String>,
        page: usize,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        self.glyph_count += bytes.len();
        budget.glyphs += bytes.len();
        if self.glyph_count > MAX_PAGE_GLYPHS || budget.glyphs > MAX_GLYPHS {
            return Err(Refusal::WorkLimit { page });
        }
        for byte in bytes {
            let text = font.get(byte).ok_or(Refusal::UnreliableMapping { page })?;
            if text != " " {
                if let Some(count) = self.glyphs.get_mut(text) {
                    *count += 1;
                } else {
                    self.glyphs.insert(text.clone(), 1);
                }
            }
        }
        Ok(())
    }
}
