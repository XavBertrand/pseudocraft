//! Reflow and logical extraction for PDFs written by the approved export path.

use crate::PdfOutputError as Error;
use pdfcraft_cos::{Dict, Document, Object, SaveOptions, Stream, write_full};
use pdfcraft_fonts::embedding;
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
};
use std::{collections::BTreeMap, fmt::Write, ops::Range};
use unicode_bidi::{BidiClass, bidi_class};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

const PAGE_WIDTH: f64 = 595.28;
const PAGE_HEIGHT: f64 = 841.89;
const MARGIN: f64 = 48.0;
const FONT_SIZE: f64 = 11.0;
const LINE_HEIGHT: f64 = 15.0;
const LINES_PER_PAGE: usize = ((PAGE_HEIGHT - 2.0 * MARGIN) / LINE_HEIGHT) as usize;
const TEXT_LIMIT: usize = 512 * 1024;
pub(crate) const PDF_LIMIT: usize = 4 * 1024 * 1024;
const PAGE_LIMIT: usize = 512;
const GLYPH_LIMIT: usize = 4096;
const FONT_RESOURCE: &str = "PCFull0";
const FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/DejaVuSans.ttf");

/// Protected byte ranges describe the actual keys emitted by the producing dictionary.
pub(crate) fn generate(text: &str, protected: &[Range<usize>]) -> Result<Vec<u8>, Error> {
    generate_with_font(text, protected, FONT_BYTES)
}

fn generate_with_font(
    text: &str,
    protected: &[Range<usize>],
    font_bytes: &[u8],
) -> Result<Vec<u8>, Error> {
    if text.is_empty() || text.len() > TEXT_LIMIT {
        return Err(Error::LayoutLimit);
    }
    embedding::validate(font_bytes).map_err(|_| Error::FontUnavailable)?;
    let font = FontRef::new(font_bytes).map_err(|_| Error::FontUnavailable)?;
    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    let advances = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let charmap = font.charmap();
    let mut mappings = Vec::new();
    let mut graphemes = BTreeMap::new();
    for grapheme in text.graphemes(true).filter(|g| *g != "\n") {
        if graphemes.contains_key(grapheme) {
            continue;
        }
        // Render canonically composed French accents while mapping back to the exact input.
        // A tab uses the advance of an em space while ToUnicode preserves U+0009.
        let visible = if grapheme == "\t" {
            "\u{2003}"
        } else {
            grapheme
        };
        let mut composed = visible.nfc();
        let c = composed.next().ok_or(Error::UnsupportedText)?;
        if composed.next().is_some()
            || c.is_control()
            || c == '\u{fffd}'
            || matches!(
                bidi_class(c),
                BidiClass::R
                    | BidiClass::AL
                    | BidiClass::AN
                    | BidiClass::BN
                    | BidiClass::B
                    | BidiClass::S
                    | BidiClass::NSM
                    | BidiClass::LRE
                    | BidiClass::LRO
                    | BidiClass::LRI
                    | BidiClass::RLE
                    | BidiClass::RLO
                    | BidiClass::RLI
                    | BidiClass::FSI
                    | BidiClass::PDI
                    | BidiClass::PDF
            )
        {
            return Err(Error::UnsupportedText);
        }
        let gid = charmap.map(c).ok_or(Error::UnsupportedText)?;
        let advance = advances.advance_width(gid).ok_or(Error::UnsupportedText)?;
        let width = f64::from(advance) * FONT_SIZE / f64::from(metrics.units_per_em);
        if gid.to_u32() == 0 || !(0.0 < width && width <= FONT_SIZE * 4.0) {
            return Err(Error::UnsupportedText);
        }
        if mappings.len() == GLYPH_LIMIT {
            return Err(Error::LayoutLimit);
        }
        mappings.push((grapheme.to_owned(), gid.to_u32().into()));
        graphemes.insert(grapheme, (mappings.len(), width));
    }

    let lines = layout(text, protected, &graphemes)?;
    let mut doc = Document::new_empty();
    let page_tree = doc
        .root()
        .and_then(|root| doc.get(root).as_dict().and_then(|d| d.reference(b"Pages")))
        .ok_or(Error::Serialization)?;
    let mut fonts = Dict::new();
    let resource =
        embedding::embed_mapping(&mut doc, &mut fonts, font_bytes, "DejaVuSans", &mappings)
            .map_err(|_| Error::FontUnavailable)?;
    if resource != FONT_RESOURCE {
        return Err(Error::Serialization);
    }
    let mut resources = Dict::new();
    resources.set(b"Font".to_vec(), Object::Dict(fonts));
    let mut kids = Vec::new();
    for lines in lines.chunks(LINES_PER_PAGE) {
        let mut content = format!("BT /{resource} {FONT_SIZE} Tf {LINE_HEIGHT} TL\n");
        for (row, line) in lines.iter().enumerate() {
            let y = PAGE_HEIGHT - MARGIN - FONT_SIZE - row as f64 * LINE_HEIGHT;
            let _ = write!(content, "1 0 0 1 {MARGIN} {y:.2} Tm <");
            for grapheme in line.text.graphemes(true) {
                let _ = write!(content, "{:04X}", graphemes[grapheme].0);
            }
            content.push_str("> Tj\n");
            if line.hard_break {
                content.push_str("T*\n");
            }
        }
        content.push_str("ET\n");
        let stream = doc.add(Object::Stream(Stream::flate(
            Dict::new(),
            content.as_bytes(),
        )));
        let mut page = Dict::new();
        page.set(b"Type".to_vec(), Object::name("Page"));
        page.set(b"Parent".to_vec(), Object::Ref(page_tree));
        page.set(
            b"MediaBox".to_vec(),
            Object::Array(vec![
                0.into(),
                0.into(),
                Object::Real(PAGE_WIDTH),
                Object::Real(PAGE_HEIGHT),
            ]),
        );
        page.set(b"Resources".to_vec(), Object::Dict(resources.clone()));
        page.set(b"Contents".to_vec(), Object::Ref(stream));
        kids.push(Object::Ref(doc.add(page)));
    }
    doc.update_dict(page_tree, |d| {
        d.set(b"Count".to_vec(), Object::Int(kids.len() as i64));
        d.set(b"Kids".to_vec(), Object::Array(kids));
    })
    .map_err(|_| Error::Serialization)?;

    // Full save from an empty document. A fixed entropy input makes the fresh file ID
    // a function of the emitted objects, reproducible with the same text and layout.
    doc.require_full_save_with_new_id();
    let bytes = write_full(
        &doc,
        &SaveOptions {
            object_streams: false,
            id_entropy: Some([0; 16]),
            ..Default::default()
        },
    )
    .map_err(|_| Error::Serialization)?;
    if bytes.len() > PDF_LIMIT {
        return Err(Error::LayoutLimit);
    }
    Ok(bytes)
}

struct Line<'a> {
    text: &'a str,
    hard_break: bool,
}

fn layout<'a>(
    text: &'a str,
    protected: &[Range<usize>],
    graphemes: &BTreeMap<&str, (usize, f64)>,
) -> Result<Vec<Line<'a>>, Error> {
    const WIDTH: f64 = PAGE_WIDTH - 2.0 * MARGIN - 1.0; // allow for glyph side bearings
    let mut lines = Vec::new();
    let mut offset = 0;
    let mut keys = protected.iter().peekable();
    for paragraph in text.split_inclusive('\n') {
        let body = paragraph.strip_suffix('\n').unwrap_or(paragraph);
        let mut units = body.grapheme_indices(true).peekable();
        let mut start = 0;
        let mut used = 0.0;
        let mut last_break = None;
        while let Some(&(index, grapheme)) = units.peek() {
            let absolute = offset + index;
            if keys.peek().is_some_and(|key| key.end <= absolute) {
                keys.next();
            }
            let key = keys.peek().filter(|key| key.start <= absolute);
            if key.is_some_and(|key| key.start == absolute && index > start) {
                last_break = Some((index, used));
            }
            let width = graphemes[grapheme].1;
            if used + width > WIDTH {
                let (end, prefix_width) = last_break.take().unwrap_or((index, used));
                lines.push(Line {
                    text: &body[start..end],
                    hard_break: false,
                });
                start = end;
                used -= prefix_width;
                if lines.len() >= PAGE_LIMIT * LINES_PER_PAGE {
                    return Err(Error::LayoutLimit);
                }
                continue;
            }
            units.next();
            used += width;
            let end = index + grapheme.len();
            if matches!(grapheme, " " | "\t") && key.is_none_or(|key| offset + end >= key.end) {
                last_break = Some((end, used));
            }
        }
        lines.push(Line {
            text: &body[start..],
            hard_break: body.len() != paragraph.len(),
        });
        offset += paragraph.len();
        if lines.len() > PAGE_LIMIT * LINES_PER_PAGE {
            return Err(Error::LayoutLimit);
        }
    }
    Ok(lines)
}

/// Read the writer's logical text from serialized PDF operators and ToUnicode maps.
/// The caller supplies only this writer's own bytes or a digest-verified published artifact.
pub(crate) fn extract_generated(bytes: &[u8]) -> Result<String, Error> {
    if bytes.len() > PDF_LIMIT {
        return Err(Error::LayoutLimit);
    }
    extract(bytes).map_err(|_| Error::TextIntegrity)
}

fn extract(bytes: &[u8]) -> lopdf::Result<String> {
    use lopdf::{Document, Encoding, Error, content::Content};
    let invalid = || Error::Syntax("unexpected generated PDF text structure".into());
    let doc = Document::load_mem(bytes)?;
    let pages = doc.get_pages();
    if pages.is_empty() || pages.len() > PAGE_LIMIT {
        return Err(invalid());
    }
    let mut text = String::new();
    for page in pages.into_values() {
        let fonts = doc.get_page_fonts(page)?;
        let font = fonts.get(FONT_RESOURCE.as_bytes()).ok_or_else(invalid)?;
        let encoding = font.get_font_encoding_with_limit(&doc, PDF_LIMIT)?;
        if !matches!(encoding, Encoding::UnicodeMapEncoding(_)) {
            return Err(invalid());
        }
        let stream = Content::decode(&doc.get_page_content_with_limit(page, PDF_LIMIT)?)?;
        let [begin, select, leading, lines @ .., end] = stream.operations.as_slice() else {
            return Err(invalid());
        };
        if begin.operator != "BT"
            || select.operator != "Tf"
            || leading.operator != "TL"
            || end.operator != "ET"
            || select.operands.first().ok_or_else(invalid)?.as_name()? != FONT_RESOURCE.as_bytes()
        {
            return Err(invalid());
        }
        let mut remaining = lines;
        let mut count = 0;
        while let [position, show, rest @ ..] = remaining {
            if position.operator != "Tm" || show.operator != "Tj" {
                return Err(invalid());
            }
            let [operand] = show.operands.as_slice() else {
                return Err(invalid());
            };
            let decoded = Document::decode_text(&encoding, operand.as_str()?)?;
            if decoded.contains(['\n', '\r', '\u{fffd}']) {
                return Err(invalid());
            }
            text.push_str(&decoded);
            remaining = rest;
            if let Some((line_break, rest)) = remaining.split_first()
                && line_break.operator == "T*"
            {
                text.push('\n');
                remaining = rest;
            }
            count += 1;
            if text.len() > TEXT_LIMIT || count > LINES_PER_PAGE {
                return Err(invalid());
            }
        }
        if !remaining.is_empty() || count == 0 {
            return Err(invalid());
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    const FRENCH: &str = "    « Mme Éva d’Orléans-Lœuvre » — honoraires : 2\u{202f}345,67\u{a0}€\n\n\tCafe\u{301}, cœur, ﬁ et ﬂ. L'accord n° 12…\n";

    fn long_document() -> String {
        (1..=700)
            .map(|article| {
                format!(
                    "Article {article}. La société Érable-Lœuvre règle 2\u{202f}345,67\u{a0}€ à l’échéance prévue.\n\n"
                )
            })
            .collect()
    }

    #[test]
    fn searchable_a4_preserves_french_and_logical_whitespace() {
        let bytes = generate(FRENCH, &[]).unwrap();
        assert_eq!(extract_generated(&bytes).unwrap(), FRENCH);
        let doc = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(doc.get_pages().len(), 1);
        assert!(doc.trailer.get(b"Info").is_err());
        let page = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
        assert!(page.get(b"Annots").is_err());
        let box_ = page.get(b"MediaBox").unwrap().as_array().unwrap();
        assert!((box_[2].as_float().unwrap() - PAGE_WIDTH as f32).abs() < 0.01);
        assert!((box_[3].as_float().unwrap() - PAGE_HEIGHT as f32).abs() < 0.01);
        let reader_text = doc.extract_text(&[1]).unwrap();
        assert!(reader_text.contains("Éva d’Orléans-Lœuvre"));
        assert!(reader_text.contains("Cafe\u{301}, cœur, ﬁ et ﬂ."));
        assert!(reader_text.contains("2\u{202f}345,67\u{a0}€"));
    }

    #[test]
    fn wraps_at_grapheme_boundaries_and_keeps_keys_that_fit_together() {
        let key = "Éva de Lœuvre-Martin";
        let prefix = format!("{} ", "W".repeat(45));
        let oversized = "e\u{301}".repeat(450);
        let text = format!("{prefix}{key} signe.\n{oversized} final");
        let bytes = generate(
            &text,
            &[
                prefix.len()..prefix.len() + key.len(),
                text.find(&oversized).unwrap()..text.len() - " final".len(),
            ],
        )
        .unwrap();
        let doc = lopdf::Document::load_mem(&bytes).unwrap();
        let page = doc.get_pages()[&1];
        let font = doc.get_page_fonts(page).unwrap();
        let encoding = font[FONT_RESOURCE.as_bytes()]
            .get_font_encoding(&doc)
            .unwrap();
        let content = lopdf::content::Content::decode(&doc.get_page_content(page)).unwrap();
        let lines: Vec<_> = content
            .operations
            .iter()
            .filter(|op| op.operator == "Tj")
            .map(|op| {
                lopdf::Document::decode_text(&encoding, op.operands[0].as_str().unwrap()).unwrap()
            })
            .collect();
        assert_eq!(lines[0], prefix);
        assert_eq!(lines[1], format!("{key} signe."));
        assert!(lines.len() > 5);
        assert!(lines[2..].iter().all(|l| !l.starts_with('\u{301}')));
        assert_eq!(extract_generated(&bytes).unwrap(), text);
    }

    #[test]
    fn paginates_long_document_and_same_input_produces_identical_bytes() {
        let text = long_document();
        let bytes = generate(&text, &[]).unwrap();
        let doc = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(doc.get_pages().len(), 29);
        assert_eq!(extract_generated(&bytes).unwrap(), text);
        assert_eq!(generate(&text, &[]).unwrap(), bytes);
        // A single logical line also continues across a page boundary.
        let unbroken = "É".repeat(6_000);
        let bytes = generate(&unbroken, &[]).unwrap();
        assert!(lopdf::Document::load_mem(&bytes).unwrap().get_pages().len() > 1);
        assert_eq!(extract_generated(&bytes).unwrap(), unbroken);
    }

    #[test]
    fn missing_font_unsupported_unicode_and_layout_limits_fail_closed() {
        assert_eq!(
            generate_with_font("Éva", &[], &[]),
            Err(Error::FontUnavailable)
        );
        assert_eq!(generate("Éva 🫥", &[]), Err(Error::UnsupportedText));
        assert_eq!(generate("Éva\u{0c}", &[]), Err(Error::UnsupportedText));
        assert_eq!(
            generate(&"\n".repeat(PAGE_LIMIT * LINES_PER_PAGE + 1), &[]),
            Err(Error::LayoutLimit)
        );
        assert_eq!(
            generate(&"a".repeat(TEXT_LIMIT + 1), &[]),
            Err(Error::LayoutLimit)
        );
        assert_eq!(extract_generated(b"%PDF-1.7\n"), Err(Error::TextIntegrity));
    }

    #[test]
    #[ignore = "opt-in synthetic measurements and cross-platform byte comparison"]
    fn measure_fresh_pdf() {
        for (name, text) in [("single", FRENCH.to_owned()), ("long", long_document())] {
            let start = std::time::Instant::now();
            let bytes = generate(&text, &[]).unwrap();
            let written = start.elapsed();
            assert_eq!(extract_generated(&bytes).unwrap(), text);
            let verified = start.elapsed() - written;
            println!(
                "{name} {} UTF-8 bytes, {} PDF bytes, write {written:?}, extract {verified:?}, SHA-256 {:x}",
                text.len(),
                bytes.len(),
                Sha256::digest(&bytes),
            );
            if let Some(directory) = std::env::var_os("PSEUDOCRAFT_PDF_TEST_OUTPUT") {
                std::fs::write(
                    std::path::Path::new(&directory).join(format!("{name}.pdf")),
                    bytes,
                )
                .unwrap();
            }
        }
        println!("peak process RSS / working set: {} KiB", peak_kib());
    }

    #[cfg(target_os = "linux")]
    fn peak_kib() -> usize {
        let mut stats = std::mem::MaybeUninit::<libc::rusage>::uninit();
        assert_eq!(
            unsafe { libc::getrusage(libc::RUSAGE_SELF, stats.as_mut_ptr()) },
            0
        );
        unsafe { stats.assume_init() }.ru_maxrss as usize
    }

    #[cfg(windows)]
    fn peak_kib() -> usize {
        use windows_sys::Win32::System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::GetCurrentProcess,
        };
        let mut stats = PROCESS_MEMORY_COUNTERS::default();
        stats.cb = std::mem::size_of_val(&stats) as u32;
        assert_ne!(
            unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut stats, stats.cb) },
            0
        );
        stats.PeakWorkingSetSize / 1024
    }
}
