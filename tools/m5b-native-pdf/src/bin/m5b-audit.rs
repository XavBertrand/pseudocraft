//! Offline diagnostics only. This binary cannot admit, pseudonymize or export a PDF.
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::File,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
    sync::Arc,
};

use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, Stream, content::Content};
use pdfcraft_render::{PageRenderer, RenderConfig, text::TextFilter};
use serde::Serialize;

const MAX_FILE: usize = 8 * 1024 * 1024;
const MAX_PAGES: usize = 64;
const MAX_OBJECTS: usize = 16_384;
const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_OPERATORS: usize = 150_000;
const MAX_DEPTH: usize = 16;

#[derive(Default, Serialize)]
struct Signals {
    complete: bool,
    text_show_ops: usize,
    invisible_render_mode_ops: usize,
    image_invocations: usize,
    form_invocations: usize,
    vector_paint_ops: usize,
    unknown_ops: usize,
    annotations: bool,
    decoded_bytes: usize,
    operators: usize,
}

#[derive(Serialize, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
enum Comparison {
    Exact,
    WhitespaceOnly,
    SameCharactersDifferentOrder,
    CharactersDiffer,
}

#[derive(Serialize)]
struct Page {
    page: u32,
    all_glyphs: Option<usize>,
    filtered_glyphs: Option<usize>,
    filtered_non_whitespace_chars: Option<usize>,
    replacement_chars: Option<usize>,
    truncated: bool,
    signals: Signals,
    reference: Option<Comparison>,
    flags: Vec<&'static str>,
}

#[derive(Serialize)]
struct Audit {
    version: u32,
    page_count: usize,
    tagged: bool,
    has_acroform: bool,
    pages: Vec<Page>,
}

impl Signals {
    fn content(
        &mut self,
        doc: &Document,
        streams: &[&Stream],
        resources: Option<&Dictionary>,
        stack: &mut BTreeSet<ObjectId>,
        depth: usize,
    ) -> Result<(), ()> {
        if depth > MAX_DEPTH {
            return Err(());
        }
        let mut bytes = Vec::new();
        // Page /Contents arrays form one content stream; do not interpret each independently.
        for stream in streams {
            let room = MAX_PAGE_BYTES.checked_sub(self.decoded_bytes).ok_or(())?;
            let data = stream.get_plain_content_with_limit(room).map_err(|_| ())?;
            self.decoded_bytes += data.len().checked_add(1).ok_or(())?;
            if self.decoded_bytes > MAX_PAGE_BYTES {
                return Err(());
            }
            bytes.extend_from_slice(&data);
            bytes.push(b'\n');
        }
        let ops = Content::decode_strict(&bytes).map_err(|_| ())?.operations;
        self.operators += ops.len();
        if self.operators > MAX_OPERATORS {
            return Err(());
        }
        for op in ops {
            match op.operator.as_str() {
                "Tj" | "TJ" | "'" | "\"" => self.text_show_ops += 1,
                "Tr" => {
                    if op
                        .operands
                        .first()
                        .and_then(|v| v.as_i64().ok())
                        .is_some_and(|v| matches!(v, 3 | 7))
                    {
                        self.invisible_render_mode_ops += 1;
                    }
                }
                "BI" => self.image_invocations += 1,
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "sh" => {
                    self.vector_paint_ops += 1
                }
                "Do" => {
                    let name = op
                        .operands
                        .first()
                        .and_then(|o| o.as_name().ok())
                        .ok_or(())?;
                    let target = resources
                        .ok_or(())?
                        .get_deref(b"XObject", doc)
                        .and_then(Object::as_dict)
                        .and_then(|dict| dict.get(name))
                        .map_err(|_| ())?;
                    let (id, object) = doc.dereference(target).map_err(|_| ())?;
                    let stream = object.as_stream().map_err(|_| ())?;
                    match stream
                        .dict
                        .get(b"Subtype")
                        .and_then(Object::as_name)
                        .map_err(|_| ())?
                    {
                        b"Image" => self.image_invocations += 1,
                        b"Form" => {
                            self.form_invocations += 1;
                            let id = id.ok_or(())?;
                            if !stack.insert(id) {
                                return Err(());
                            }
                            let nested_resources = if stream.dict.has(b"Resources") {
                                Some(
                                    stream
                                        .dict
                                        .get_deref(b"Resources", doc)
                                        .and_then(Object::as_dict)
                                        .map_err(|_| ())?,
                                )
                            } else {
                                resources
                            };
                            self.content(doc, &[stream], nested_resources, stack, depth + 1)?;
                            stack.remove(&id);
                        }
                        _ => self.unknown_ops += 1,
                    }
                }
                "BDC" | "BMC" | "BT" | "BX" | "c" | "cm" | "CS" | "cs" | "d" | "d0" | "d1"
                | "DP" | "EMC" | "ET" | "EX" | "G" | "g" | "gs" | "h" | "i" | "J" | "j" | "K"
                | "k" | "l" | "m" | "M" | "MP" | "n" | "q" | "Q" | "re" | "RG" | "rg" | "ri"
                | "SC" | "sc" | "SCN" | "scn" | "Tc" | "Td" | "TD" | "Tf" | "TL" | "Tm" | "Ts"
                | "Tw" | "Tz" | "T*" | "v" | "w" | "W" | "W*" | "y" => {}
                _ => self.unknown_ops += 1,
            }
        }
        Ok(())
    }
}

fn inherited_resources(doc: &Document, mut id: ObjectId) -> Result<Option<&Dictionary>, ()> {
    for _ in 0..MAX_DEPTH {
        let dict = doc.get_dictionary(id).map_err(|_| ())?;
        if dict.has(b"Resources") {
            return dict
                .get_deref(b"Resources", doc)
                .and_then(Object::as_dict)
                .map(Some)
                .map_err(|_| ());
        }
        if !dict.has(b"Parent") {
            return Ok(None);
        }
        id = dict
            .get(b"Parent")
            .and_then(Object::as_reference)
            .map_err(|_| ())?;
    }
    Err(())
}

fn signals(doc: &Document, id: ObjectId) -> Signals {
    let mut result = Signals::default();
    let scanned = (|| {
        let dict = doc.get_dictionary(id).map_err(|_| ())?;
        result.annotations = dict.has(b"Annots");
        let streams = if dict.has(b"Contents") {
            let content = dict.get_deref(b"Contents", doc).map_err(|_| ())?;
            match content {
                Object::Stream(stream) => vec![stream],
                Object::Array(items) => items
                    .iter()
                    .map(|item| {
                        doc.dereference(item)
                            .and_then(|(_, obj)| obj.as_stream())
                            .map_err(|_| ())
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => return Err(()),
            }
        } else {
            Vec::new()
        };
        result.content(
            doc,
            &streams,
            inherited_resources(doc, id)?,
            &mut BTreeSet::new(),
            0,
        )
    })();
    result.complete = scanned.is_ok();
    result
}

fn reference_match(text: &str, expected: &str) -> Comparison {
    if text == expected {
        return Comparison::Exact;
    }
    let plain = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<Vec<_>>();
    let (mut a, mut b) = (plain(text), plain(expected));
    if a == b {
        return Comparison::WhitespaceOnly;
    }
    a.sort_unstable();
    b.sort_unstable();
    if a == b {
        Comparison::SameCharactersDifferentOrder
    } else {
        Comparison::CharactersDiffer
    }
}

fn audit(bytes: Vec<u8>, reference: Option<&str>) -> Result<Audit, &'static str> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("invalid_header");
    }
    let doc = Document::load_mem_with_options(
        &bytes,
        LoadOptions {
            strict: true,
            max_decompressed_size: Some(MAX_PAGE_BYTES),
            ..Default::default()
        },
    )
    .map_err(|_| "pdf_structure_unreadable")?;
    if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
        return Err("encrypted_pdf");
    }
    if doc.objects.len() > MAX_OBJECTS {
        return Err("object_limit");
    }
    let pages: BTreeMap<_, _> = doc.get_pages();
    if pages.is_empty() || pages.len() > MAX_PAGES {
        return Err("page_limit_or_empty_document");
    }
    let cat = doc.catalog().map_err(|_| "catalog_unreadable")?;
    let tagged = cat.has(b"StructTreeRoot");
    let has_acroform = cat.has(b"AcroForm");
    let refs: Option<Vec<_>> = reference.map(|s| {
        s.strip_suffix('\x0c')
            .unwrap_or(s)
            .split('\x0c')
            .map(|s| s.trim_end_matches(['\r', '\n']))
            .collect()
    });
    if refs.as_ref().is_some_and(|r| r.len() != pages.len()) {
        return Err("reference_page_count_mismatch");
    }
    let mut renderer = PageRenderer::new(Arc::new(bytes), RenderConfig::default());
    if renderer.page_count() != pages.len() {
        return Err("renderer_page_count_mismatch");
    }
    let mut report = Audit {
        version: 1,
        page_count: pages.len(),
        tagged,
        has_acroform,
        pages: Vec::new(),
    };
    for (index, (page, id)) in pages.into_iter().enumerate() {
        let signals = signals(&doc, id);
        let all = renderer.filtered_text(index, TextFilter::default()).ok();
        // The API groups invisible text and figure-marked text in the same filter. Treat their
        // difference as a signal, not as evidence that all remaining glyphs are truly visible.
        let filtered = renderer
            .filtered_text(
                index,
                TextFilter {
                    images: true,
                    painted: true,
                    ..TextFilter::default()
                },
            )
            .ok();
        let truncated = all.as_ref().is_some_and(|t| t.truncated)
            || filtered.as_ref().is_some_and(|t| t.truncated);
        let plain = filtered.as_ref().map(|t| t.plain_text());
        let chars = plain.as_ref().map(|t| {
            t.chars()
                .filter(|c| !c.is_whitespace() && *c != '\u{200b}')
                .count()
        });
        let replacements = plain
            .as_ref()
            .map(|t| t.chars().filter(|&c| c == '\u{fffd}').count());
        let expected = refs.as_ref().map(|r| r[index]);
        let comparison = plain
            .as_ref()
            .zip(expected)
            .map(|(text, expected)| reference_match(text, expected));
        let mut flags = Vec::new();
        if !signals.complete {
            flags.push("operator_scan_incomplete");
        }
        if signals.unknown_ops > 0 {
            flags.push("unclassified_operations");
        }
        if signals.annotations || has_acroform {
            flags.push("annotations_or_form_review");
        }
        if signals.image_invocations > 0 {
            flags.push("image_regions_unverified");
        }
        if signals.invisible_render_mode_ops > 0 {
            flags.push("invisible_text_operator");
        }
        if all
            .as_ref()
            .zip(filtered.as_ref())
            .is_some_and(|(a, b)| a.glyphs != b.glyphs)
        {
            flags.push("filter_changes_glyphs");
        }
        if filtered.is_none() || all.is_none() {
            flags.push("renderer_extraction_error");
        }
        if truncated {
            flags.push("renderer_truncated");
        }
        if replacements.is_some_and(|n| n > 0) {
            flags.push("unicode_replacements");
        }
        if chars == Some(0) {
            flags.push("no_filtered_native_text");
        }
        if chars == Some(0) && signals.vector_paint_ops > 0 {
            flags.push("vector_paint_without_native_text");
        }
        if signals.text_show_ops > 0 && chars == Some(0) {
            flags.push("text_operators_without_filtered_text");
        }
        if matches!(
            comparison,
            Some(Comparison::CharactersDiffer | Comparison::SameCharactersDifferentOrder)
        ) {
            flags.push("reference_not_matched");
        }
        report.pages.push(Page {
            page,
            all_glyphs: all.as_ref().map(|t| t.glyphs.len()),
            filtered_glyphs: filtered.as_ref().map(|t| t.glyphs.len()),
            filtered_non_whitespace_chars: chars,
            replacement_chars: replacements,
            truncated,
            signals,
            reference: comparison,
            flags,
        });
    }
    Ok(report)
}

fn read(path: &Path) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| "cannot_open_input")?
        .take((MAX_FILE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot_read_input")?;
    if bytes.len() > MAX_FILE {
        return Err("input_limit");
    }
    Ok(bytes)
}

fn run() -> Result<(), &'static str> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (file, reference) = match args.as_slice() {
        [file] => (file, None),
        [file, flag, reference] if flag == "--reference" => (file, Some(reference)),
        _ => {
            return Err("usage: m5b-audit FILE [--reference UTF8_TEXT_WITH_FORM_FEED_PAGE_BREAKS]");
        }
    };
    let reference = reference
        .map(|p| {
            let bytes = read(Path::new(p))?;
            String::from_utf8(bytes).map_err(|_| "reference_not_utf8")
        })
        .transpose()?;
    let report = audit(read(Path::new(file))?, reference.as_deref())?;
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, &report).map_err(|_| "cannot_write_report")?;
    writeln!(out).map_err(|_| "cannot_write_report")
}

fn main() -> ExitCode {
    // Do not emit underlying parser errors (which may contain input names or values).
    std::panic::set_hook(Box::new(|_| {}));
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    const NATIVE: &[u8] = include_bytes!("../../fixtures/native.pdf");
    const MIXED: &[u8] = include_bytes!("../../fixtures/mixed.pdf");
    const WRONG: &[u8] =
        include_bytes!("../../../../crates/anonym-service/tests/fixtures/incorrect.pdf");
    const HIDDEN: &[u8] =
        include_bytes!("../../../../crates/anonym-service/tests/fixtures/hidden.pdf");

    #[test]
    fn native_pages_and_reference_classes_are_reported_without_source_text() {
        let report = audit(NATIVE.to_vec(), None).unwrap();
        assert_eq!(report.page_count, 2);
        assert!(report.pages.iter().all(|p| p.signals.complete));
        assert_eq!(report.pages[1].page, 2);
        assert_eq!(report.pages[1].filtered_non_whitespace_chars, Some(12));
        assert!(audit(NATIVE.to_vec(), Some("only one page")).is_err());
        assert_eq!(reference_match("A B", "AB"), Comparison::WhitespaceOnly);
        assert_eq!(
            reference_match("BA", "AB"),
            Comparison::SameCharactersDifferentOrder
        );
        assert_eq!(reference_match("BA", "BC"), Comparison::CharactersDiffer);
        let serialized = serde_json::to_string(&report).unwrap();
        assert!(!serialized.contains("Deuxième"));
    }

    #[test]
    fn catches_image_hidden_text_and_wrong_unicode_against_gold() {
        let mixed = audit(MIXED.to_vec(), None).unwrap();
        assert_eq!(mixed.pages[0].signals.image_invocations, 1);
        assert!(mixed.pages[0].flags.contains(&"image_regions_unverified"));
        let hidden = audit(HIDDEN.to_vec(), Some("Visible")).unwrap();
        assert_eq!(hidden.pages[0].reference, Some(Comparison::Exact));
        assert!(hidden.pages[0].flags.contains(&"filter_changes_glyphs"));
        let wrong = audit(WRONG.to_vec(), Some("Élodie")).unwrap();
        assert_eq!(wrong.pages[0].reference, Some(Comparison::CharactersDiffer));
    }

    #[test]
    fn image_only_under_nested_form_and_bounded_cycle() {
        fn wrapped(cycle: bool) -> Vec<u8> {
            let mut doc = Document::load_mem(MIXED).unwrap();
            let id = doc.get_pages()[&1];
            let resources = inherited_resources(&doc, id).unwrap().unwrap().clone();
            let xobjects = resources
                .get_deref(b"XObject", &doc)
                .unwrap()
                .as_dict()
                .unwrap();
            let (name, image) = xobjects
                .iter()
                .next()
                .map(|(k, v)| (k.clone(), v.clone()))
                .unwrap();
            let first = doc.new_object_id();
            let mut nested = Dictionary::new();
            nested.set(name.clone(), image);
            nested.set("Inner", first);
            let operations = if cycle {
                b"/Inner Do".to_vec()
            } else {
                [b"/".as_slice(), &name, b" Do"].concat()
            };
            doc.set_object(
                first,
                Stream::new(
                    dictionary! {
                        "Type" => "XObject", "Subtype" => "Form",
                        "BBox" => vec![0.into(), 0.into(), 600.into(), 800.into()],
                        "Resources" => dictionary! { "XObject" => nested }
                    },
                    operations,
                ),
            );
            let stream = doc.add_object(Stream::new(Dictionary::new(), b"/Inner Do".to_vec()));
            let page = doc.get_object_mut(id).unwrap().as_dict_mut().unwrap();
            page.set("Contents", stream);
            page.set(
                "Resources",
                dictionary! { "XObject" => dictionary! { "Inner" => first } },
            );
            let mut output = Vec::new();
            doc.save_to(&mut output).unwrap();
            output
        }
        let doc = Document::load_mem(&wrapped(false)).unwrap();
        let sig = signals(&doc, doc.get_pages()[&1]);
        assert!(sig.complete);
        assert_eq!(sig.form_invocations, 1);
        assert_eq!(sig.image_invocations, 1);
        let audit = audit(wrapped(false), None).unwrap();
        assert!(audit.pages[0].flags.contains(&"no_filtered_native_text"));
        let doc = Document::load_mem(&wrapped(true)).unwrap();
        assert!(!signals(&doc, doc.get_pages()[&1]).complete);
    }
}
