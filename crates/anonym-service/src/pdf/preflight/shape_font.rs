//! Independently verify remapped 8-bit TrueType subsets against known glyph outlines.
use std::collections::{BTreeMap, BTreeSet};

use lopdf::{Dictionary, Document, Encoding, Object};
use sha2::{Digest, Sha256};
use skrifa::{
    FontRef, GlyphId, MetadataProvider, Tag,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
    raw::TableProvider,
};

use super::{
    Budget, MAX_CMAP, Refusal, decode_cmap, embedded::ligature_scalar, is_type, number, only_keys,
};

const REFERENCE: &str = include_str!("../../../assets/fonts/native-pdf-outline-sha256.txt");
const MAX_FONT_BYTES: usize = 96 * 1024;
const MAX_COMMANDS: usize = 2048;

#[derive(Default)]
struct Pen {
    digest: Sha256,
    commands: usize,
}

impl Pen {
    fn add(&mut self, tag: u8, coords: &[f32]) {
        self.commands += 1;
        if self.commands <= MAX_COMMANDS {
            self.digest.update([tag]);
            for &v in coords {
                let v = if v == 0.0 { 0.0_f32 } else { v };
                self.digest.update(v.to_bits().to_be_bytes());
            }
        }
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(b'm', &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(b'l', &[x, y]);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.add(b'q', &[cx, cy, x, y]);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.add(b'c', &[cx0, cy0, cx1, cy1, x, y]);
    }
    fn close(&mut self) {
        self.add(b'z', &[]);
    }
}

fn program_signature(face: &FontRef<'_>) -> Option<String> {
    let mut sha = Sha256::new();
    for tag in [b"fpgm", b"prep", b"cvt "] {
        let data = face.table_data(Tag::new(tag))?;
        sha.update(tag);
        sha.update((data.len() as u64).to_be_bytes());
        sha.update(data.as_bytes());
    }
    Some(format!("{:x}", sha.finalize()))
}

fn fingerprint(face: &FontRef<'_>, glyph: GlyphId) -> Option<(String, f32, bool)> {
    let metrics = face.glyph_metrics(Size::unscaled(), LocationRef::default());
    let advance = metrics.advance_width(glyph)?;
    if !advance.is_finite() || !(1.0..=8192.0).contains(&advance) {
        return None;
    }
    let mut pen = Pen::default();
    pen.digest.update(advance.to_bits().to_be_bytes());
    let outline = face.outline_glyphs().get(glyph)?;
    outline
        .draw(
            DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
            &mut pen,
        )
        .ok()?;
    (pen.commands <= MAX_COMMANDS).then(|| {
        (
            format!("{:x}", pen.digest.finalize()),
            advance,
            pen.commands == 0,
        )
    })
}

fn allowed(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{00a1}'..='\u{017f}' | '\u{2010}'..='\u{2015}'
        | '\u{2018}'..='\u{201f}' | '€' | '•' | '…' | '−' | 'ﬀ'..='ﬄ')
        && c != '\u{00ad}'
}

// A single Macintosh Roman format-0 table is a byte-to-glyph-index map for this
// symbolic TrueType profile. It is not a Unicode map: do not use it as one.
fn cmap_bytes<'a>(face: &FontRef<'a>) -> Option<&'a [u8]> {
    let data = face.table_data(Tag::new(b"cmap"))?.as_bytes();
    let header = &[0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 12, 0, 0, 1, 6, 0, 0];
    let entries = data.strip_prefix(header)?;
    (entries.len() == 256).then_some(entries)
}

pub(super) fn simple_font(
    font: &Dictionary,
    doc: &Document,
    page: usize,
    budget: &mut Budget,
) -> Result<BTreeMap<u16, String>, Refusal> {
    let mapping = Refusal::UnreliableMapping { page };
    let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
    if !only_keys(
        font,
        &[
            b"Type",
            b"Subtype",
            b"BaseFont",
            b"FirstChar",
            b"LastChar",
            b"Widths",
            b"FontDescriptor",
            b"ToUnicode",
        ],
    ) {
        return Err(unsupported);
    }
    let first = font
        .get(b"FirstChar")
        .and_then(Object::as_i64)
        .ok()
        .and_then(|n| u8::try_from(n).ok())
        .ok_or(mapping)?;
    let last = font
        .get(b"LastChar")
        .and_then(Object::as_i64)
        .ok()
        .and_then(|n| u8::try_from(n).ok())
        .ok_or(mapping)?;
    let widths = font
        .get_deref(b"Widths", doc)
        .and_then(Object::as_array)
        .map_err(|_| mapping)?;
    if last < first || widths.len() != usize::from(last - first) + 1 {
        return Err(mapping);
    }
    let desc = font
        .get_deref(b"FontDescriptor", doc)
        .and_then(Object::as_dict)
        .map_err(|_| mapping)?;
    if !is_type(desc, b"FontDescriptor")
        || desc.get(b"Flags").and_then(Object::as_i64).ok() != Some(4)
        || !only_keys(
            desc,
            &[
                b"Type",
                b"FontName",
                b"Flags",
                b"FontBBox",
                b"ItalicAngle",
                b"Ascent",
                b"Descent",
                b"CapHeight",
                b"StemV",
                b"FontFile2",
            ],
        )
    {
        return Err(unsupported);
    }
    let stream = desc
        .get_deref(b"FontFile2", doc)
        .and_then(Object::as_stream)
        .map_err(|_| mapping)?;
    let bytes = budget.decode_with_keys(stream, doc, page, MAX_FONT_BYTES, &[b"Length1"])?;
    if !matches!(bytes.get(..4), Some([0, 1, 0, 0] | b"true"))
        || stream.dict.get(b"Length1").and_then(Object::as_i64).ok() != Some(bytes.len() as i64)
    {
        return Err(mapping);
    }
    let face = FontRef::new(&bytes).map_err(|_| mapping)?;
    if face.head().map_err(|_| mapping)?.units_per_em() != 2048
        || face.maxp().map_err(|_| mapping)?.num_glyphs() > 256
        || face
            .table_data(Tag::new(b"post"))
            .and_then(|d| d.as_bytes().get(..4))
            != Some(&[0, 3, 0, 0])
        || face.table_directory.table_records().iter().any(|r| {
            !matches!(
                &r.tag().to_be_bytes(),
                b"head"
                    | b"hhea"
                    | b"maxp"
                    | b"hmtx"
                    | b"cmap"
                    | b"fpgm"
                    | b"prep"
                    | b"cvt "
                    | b"loca"
                    | b"glyf"
                    | b"name"
                    | b"post"
                    | b"OS/2"
            )
        })
    {
        return Err(unsupported);
    }
    let tables = face.table_directory.table_records();
    if tables
        .iter()
        .map(|record| record.tag())
        .collect::<BTreeSet<_>>()
        .len()
        != tables.len()
    {
        return Err(mapping);
    }
    let entries = cmap_bytes(&face).ok_or(mapping)?;
    let program = program_signature(&face).ok_or(mapping)?;
    let refs: BTreeMap<_, _> = REFERENCE
        .lines()
        .skip_while(|line| *line != program)
        .skip(1)
        .take_while(|line| line.contains(' '))
        .filter_map(|line| {
            let (codepoint, hash) = line.split_once(' ')?;
            let ch = char::from_u32(u32::from_str_radix(codepoint, 16).ok()?)?;
            Some((ch, hash))
        })
        .collect();
    if refs.is_empty() {
        return Err(mapping);
    }
    let stream = font
        .get_deref(b"ToUnicode", doc)
        .and_then(Object::as_stream)
        .map_err(|_| mapping)?;
    let bytes = budget.decode(stream, doc, page, MAX_CMAP)?;
    if bytes.windows(7).any(|w| w == b"usecmap" || w == b"bfrange") {
        return Err(mapping);
    }
    let Encoding::UnicodeMapEncoding(unicode) = decode_cmap(bytes, doc, page)? else {
        return Err(mapping);
    };
    let mut approved = BTreeMap::new();
    let mut seen_gids = BTreeSet::new();
    for code in first..=last {
        let gid = entries[usize::from(code)];
        if gid == 0 {
            continue;
        }
        if !seen_gids.insert(gid) {
            return Err(mapping);
        }
        let text = unicode
            .get(u32::from(code), 1)
            .and_then(|value| String::from_utf16(&value).ok())
            .ok_or(mapping)?;
        let mut chars = text.chars();
        let scalar = match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => ligature_scalar(&text),
        }
        .filter(|&c| allowed(c))
        .ok_or(mapping)?;
        let (actual, advance, blank) =
            fingerprint(&face, GlyphId::new(u32::from(gid))).ok_or(mapping)?;
        let width = number(&widths[usize::from(code - first)]).ok_or(mapping)?;
        if refs.get(&scalar).copied() != Some(actual.as_str())
            || refs.iter().any(|(&other, &sig)| {
                other != scalar
                    && sig == actual
                    && !(scalar == '-' && matches!(other, '\u{2010}' | '\u{2011}'))
            })
            || blank != (scalar == ' ')
            || (width - advance * 1000.0 / 2048.0).abs() >= 1.0
        {
            return Err(mapping);
        }
        approved.insert(u16::from(code), text);
    }
    if approved.is_empty() {
        return Err(mapping);
    }
    Ok(approved)
}

#[cfg(test)]
#[test]
#[ignore = "regenerate only from independently sourced, pinned reference fonts"]
fn print_fingerprints() {
    for (variable, expected) in [
        (
            "DEJAVU_REGULAR",
            "57f73e11f51999432bf7ab22ce55b6f945d5eca1bf824404cfa9ec2e3718c84e",
        ),
        (
            "DEJAVU_BOLD",
            "a4c5bc453ca281d90ea079e596da7ae0dfeb5777497c29ec254e76d97ff6f890",
        ),
    ] {
        let data = std::fs::read(std::env::var_os(variable).unwrap()).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(&data)), expected);
        let face = FontRef::new(&data).unwrap();
        let program = program_signature(&face).unwrap();
        println!("{program}");
        for ch in (0x20..=0xfb04)
            .filter_map(char::from_u32)
            .filter(|&c| allowed(c))
        {
            if let Some((hash, _, blank)) =
                face.charmap().map(ch).and_then(|g| fingerprint(&face, g))
                && blank == (ch == ' ')
            {
                println!("{:04x} {hash}", u32::from(ch));
            }
        }
    }
}
