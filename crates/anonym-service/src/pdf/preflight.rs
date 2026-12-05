use std::collections::{BTreeMap, BTreeSet};

use flate2::{Decompress, FlushDecompress, Status};
use lopdf::{Dictionary, Document, Encoding, LoadOptions, Object, Stream, content::Content};

use super::{MAX_INPUT, Refusal, Warning};
#[cfg(feature = "ocr-preview")]
use super::{MAX_OCR_INPUT, OcrPageAdmission, OcrPageKind, OcrSource};

mod embedded;
mod passive;
#[cfg(feature = "ocr-preview")]
mod raster_preview;
mod shape_font;
pub(super) mod shape_layout;
pub(super) mod skia;
mod standard_font;
mod structures;
use structures::Structure;

const MAX_PAGES: usize = 32;
const MAX_OBJECTS: usize = 512;
const MAX_DECODED: usize = 512 * 1024;
const MAX_TAGGED_DECODED: usize = 2 * 1024 * 1024;
const MAX_TAGGED_OPERATORS: usize = 48_000;
const MAX_STREAM: usize = 128 * 1024;
const MAX_CMAP: usize = 16 * 1024;
const MAX_OPERATORS: usize = 12_000;
const MAX_GLYPHS: usize = 64_000;
const MAX_PAGE_GLYPHS: usize = 8_000;
const MAX_COORDINATE: f32 = 4096.0;

pub(super) struct Evidence {
    pub viewport: ([f32; 4], u16),
    pub bounds: [f32; 4],
    pub glyphs: BTreeMap<String, usize>,
    pub placements: Option<skia::Placements>,
    pub runs: Option<shape_layout::Recorder>,
    pub standard_alias: bool,
    #[cfg(feature = "ocr-preview")]
    pub admission: OcrPageAdmission,
    #[cfg(feature = "ocr-preview")]
    id: lopdf::ObjectId,
}

pub(super) fn check(bytes: &[u8]) -> Result<(Vec<Evidence>, Vec<Warning>), Refusal> {
    check_mode(bytes, false)
}

#[cfg(feature = "ocr-preview")]
pub(super) fn prepare_ocr(mut bytes: Vec<u8>) -> Result<OcrSource, Refusal> {
    let source = |bytes, admission: raster_preview::RasterAdmission| OcrSource {
        bytes: admission.replacement.unwrap_or(bytes),
        pages: admission.pages,
    };
    match checked_ocr_source(&bytes) {
        Ok(admission) => Ok(source(bytes, admission)),
        Err(Refusal::InvalidPdf) => {
            raster_preview::repair_scan_stream_length(&mut bytes).ok_or(Refusal::InvalidPdf)?;
            let admission = checked_ocr_source(&bytes)?;
            Ok(source(bytes, admission))
        }
        Err(
            error @ (Refusal::UnsupportedProfile { .. }
            | Refusal::UnreliableMapping { .. }
            | Refusal::WorkLimit { .. }),
        ) => {
            let Some(admission) = raster_preview::mixed(&bytes)? else {
                return Err(error);
            };
            Ok(source(bytes, admission))
        }
        Err(error) => Err(error),
    }
}

#[cfg(feature = "ocr-preview")]
fn checked_ocr_source(bytes: &[u8]) -> Result<raster_preview::RasterAdmission, Refusal> {
    let mut doc = load_document(bytes, true)?;
    // Every page passes the strict checks, including those we will blank after
    // reaching the preview budget. Production extraction never uses this mode.
    let (pages, _) = check_document(&doc, true, true)?;
    let skip = pages
        .iter()
        .filter(|page| !page.admission.eligible)
        .map(|page| page.id)
        .collect::<Vec<_>>();
    let replacement = if skip.is_empty() {
        None
    } else {
        raster_preview::blank_pages(&mut doc, &skip)?;
        doc.prune_objects();
        let mut raster_source = Vec::new();
        doc.save_to(&mut raster_source)
            .map_err(|_| Refusal::InvalidPdf)?;
        if raster_source.len() > MAX_OCR_INPUT {
            return Err(Refusal::InputTooLarge);
        }
        Some(raster_source)
    };
    Ok(raster_preview::RasterAdmission {
        pages: pages.into_iter().map(|page| page.admission).collect(),
        replacement,
    })
}

#[cfg(feature = "ocr-preview")]
pub(super) fn check_ocr_evidence(bytes: &[u8]) -> Result<(Vec<Evidence>, Vec<Warning>), Refusal> {
    check_mode(bytes, true)
}

fn validate_trailer(doc: &Document, structure: &Structure) -> Result<(), Refusal> {
    if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
        return Err(Refusal::Encrypted);
    }
    structure.verify(doc)?;
    let unsupported = Refusal::UnsupportedProfile { page: None };
    if !only_keys(
        &doc.trailer,
        &[
            b"Size",
            b"Root",
            b"ID",
            b"Info",
            b"Type",
            b"Length",
            b"Filter",
            b"DecodeParms",
            b"W",
            b"Index",
            b"DocChecksum",
        ],
    ) || structure.cross_references.is_empty()
        && doc
            .objects
            .values()
            .any(|obj| matches!(obj, Object::Stream(stream) if is_type(&stream.dict, b"ObjStm")))
    {
        return Err(unsupported);
    }
    if doc.trailer.has(b"DocChecksum")
        && !doc
            .trailer
            .get(b"DocChecksum")
            .and_then(Object::as_name)
            .is_ok_and(|value| value.len() == 32 && value.iter().all(u8::is_ascii_hexdigit))
    {
        return Err(unsupported);
    }
    Ok(())
}

fn check_mode(bytes: &[u8], ocr: bool) -> Result<(Vec<Evidence>, Vec<Warning>), Refusal> {
    let doc = load_document(bytes, ocr)?;
    check_document(&doc, ocr, false)
}

fn load_document(bytes: &[u8], ocr: bool) -> Result<Document, Refusal> {
    #[cfg(not(feature = "ocr-preview"))]
    debug_assert!(!ocr);
    #[cfg(feature = "ocr-preview")]
    let input_limit = if ocr { MAX_OCR_INPUT } else { MAX_INPUT };
    #[cfg(not(feature = "ocr-preview"))]
    let input_limit = MAX_INPUT;
    if bytes.len() > input_limit {
        return Err(Refusal::InputTooLarge);
    }
    let original = bytes;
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
    let structure = check_xref(original)?;
    let doc = Document::load_mem_with_options(
        bytes,
        LoadOptions {
            strict: true,
            max_decompressed_size: Some(MAX_STREAM),
            ..Default::default()
        },
    )
    .map_err(|_| Refusal::InvalidPdf)?;
    validate_trailer(&doc, &structure)?;
    Ok(doc)
}

fn check_document(
    doc: &Document,
    ocr: bool,
    allow_partial_ocr: bool,
) -> Result<(Vec<Evidence>, Vec<Warning>), Refusal> {
    #[cfg(not(feature = "ocr-preview"))]
    debug_assert!(!ocr && !allow_partial_ocr);
    let unsupported = Refusal::UnsupportedProfile { page: None };
    let catalog = doc.catalog().map_err(|_| Refusal::InvalidPdf)?;
    let mut visual_catalog = catalog.clone();
    for key in passive::catalog_keys() {
        visual_catalog.remove(key);
    }
    let skia = skia::tagged_catalog(&visual_catalog, doc);
    if !(only_keys(
        &visual_catalog,
        &[
            b"Type",
            b"Pages",
            b"Lang",
            b"ViewerPreferences",
            b"OpenAction",
        ],
    ) || skia)
        || !is_type(catalog, b"Catalog")
        || catalog.has(b"ViewerPreferences")
            && !catalog
                .get_deref(b"ViewerPreferences", doc)
                .and_then(Object::as_dict)
                .is_ok_and(|prefs| {
                    only_keys(prefs, &[b"Type", b"DisplayDocTitle", b"Direction"])
                        && (!prefs.has(b"Direction")
                            || prefs.get(b"Direction").and_then(Object::as_name).ok()
                                == Some(b"L2R"))
                })
    {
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
    if !passive::catalog_ok(catalog, doc, pages.len()) {
        return Err(unsupported);
    }
    if let Ok(destination) = catalog.get(b"OpenAction") {
        // A direct XYZ destination is only the initial viewport, never an action dictionary.
        let [
            Object::Reference(page),
            Object::Name(kind),
            Object::Null,
            Object::Null,
            zoom,
        ] = destination.as_array().map_err(|_| unsupported)?.as_slice()
        else {
            return Err(unsupported);
        };
        if kind != b"XYZ"
            || number(zoom) != Some(0.0)
            || !pages
                .iter()
                .any(|entry| entry.as_reference().ok() == Some(*page))
        {
            return Err(unsupported);
        }
    }
    let mut budget = Budget {
        skia,
        ..Budget::default()
    };
    let mut seen = BTreeSet::new();
    let mut evidence = Vec::with_capacity(pages.len());
    let mut warnings = vec![Warning::VisibleTextOnly];
    // Account for expanded images across the document as well as each image’s header limits.
    #[cfg(feature = "ocr-preview")]
    let mut remaining_scan_bytes = raster_preview::MAX_PREVIEW_DECODED;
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
                    b"Tabs",
                    if skia { b"StructParents" } else { b"Tabs" },
                ],
            )
        {
            return Err(Refusal::UnsupportedProfile { page: Some(page) });
        }
        let display = page_dimensions(dict, tree, page, &mut warnings)?;
        let resources = inherited(dict, tree, b"Resources")
            .ok_or(Refusal::InvalidPdf)
            .and_then(|obj| doc.dereference(obj).map_err(invalid))
            .and_then(|(_, obj)| obj.as_dict().map_err(invalid))?;
        #[cfg(feature = "ocr-preview")]
        let (image_name, stripped, eligible) = if ocr {
            let [x0, y0, x1, y1] = display.crop;
            let w = ((x1 - x0) * (200.0 / 72.0)).ceil() + 1.0;
            let h = ((y1 - y0) * (200.0 / 72.0)).ceil() + 1.0;
            if w > 3000.0 || h > 3000.0 || w * h > 6_000_000.0 {
                return Err(Refusal::WorkLimit { page });
            }
            if resources.has(b"XObject") {
                let (name, expanded) = scan_resource(resources, doc, page)?;
                let eligible = if let Some(remaining) = remaining_scan_bytes.checked_sub(expanded) {
                    remaining_scan_bytes = remaining;
                    true
                } else if allow_partial_ocr {
                    remaining_scan_bytes = 0;
                    false
                } else {
                    return Err(Refusal::StructureLimit);
                };
                let mut stripped = resources.clone();
                stripped.remove(b"XObject");
                if !stripped.has(b"Font") {
                    stripped.set("Font", Object::Dictionary(Dictionary::new()));
                }
                (Some(name), Some(stripped), eligible)
            } else {
                (None, None, true)
            }
        } else {
            (None, None, true)
        };
        #[cfg(feature = "ocr-preview")]
        let resources = stripped.as_ref().unwrap_or(resources);
        let fonts = fonts(resources, doc, page, &mut budget)?;
        let alias = fonts.values().any(|f| f.standard_alias);
        if alias && (skia || !fonts.values().all(|f| f.standard_alias)) {
            return Err(Refusal::UnsupportedProfile { page: Some(page) });
        }
        let states = opaque_states(resources, doc, page, skia, alias)?;
        let contents = dict.get_deref(b"Contents", doc).map_err(invalid)?;
        let mut bytes = Vec::new();
        match contents {
            Object::Stream(stream) => bytes = budget.decode_page(stream, doc, page, alias)?,
            Object::Array(streams) if !streams.is_empty() && streams.len() <= 16 => {
                for stream in streams {
                    let stream = doc
                        .dereference(stream)
                        .and_then(|(_, obj)| obj.as_stream())
                        .map_err(invalid)?;
                    bytes.extend(budget.decode_page(stream, doc, page, alias)?);
                    bytes.push(b'\n');
                }
            }
            _ => return Err(Refusal::UnsupportedProfile { page: Some(page) }),
        }
        #[cfg(feature = "ocr-preview")]
        let image_bounds = if let Some(name) = image_name {
            // Accept exactly one opaque JPEG painted first with an axis-aligned
            // placement wholly on the displayed page. Content after it still
            // goes through the native preflight, not a permissive fallback.
            let mut parsed = Content::decode_strict(&bytes).map_err(invalid)?;
            let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
            let Some([q, cm, paint, restore]) = parsed.operations.get(..4) else {
                return Err(unsupported);
            };
            let [a, b, c, d, x, y] = cm.operands.as_slice() else {
                return Err(unsupported);
            };
            let [Some(a), Some(0.0), Some(0.0), Some(d), Some(x), Some(y)] =
                [a, b, c, d, x, y].map(number)
            else {
                return Err(unsupported);
            };
            let [x0, y0, x1, y1] = display.crop;
            if q.operator != "q"
                || !q.operands.is_empty()
                || cm.operator != "cm"
                || paint.operator != "Do"
                || paint.operands.as_slice() != [Object::Name(name)]
                || restore.operator != "Q"
                || !restore.operands.is_empty()
                || a <= 0.0
                || d <= 0.0
                || x < x0
                || y < y0
                || x + a > x1 + 0.01
                || y + d > y1 + 0.01
            {
                return Err(unsupported);
            }
            parsed.operations.drain(..4);
            bytes = parsed.encode().map_err(invalid)?;
            Some([x, y, x + a, y + d])
        } else {
            None
        };
        #[cfg(feature = "ocr-preview")]
        let scanned_page = image_bounds.is_some();
        #[cfg(not(feature = "ocr-preview"))]
        let scanned_page = false;
        let mut text = TextEvidence::default();
        let (bounds, placements) =
            text.read(&bytes, &fonts, &states, &display, page, &mut budget)?;
        if text.glyphs.is_empty() && !scanned_page {
            return Err(Refusal::NoNativeText { page });
        }
        evidence.push(Evidence {
            viewport: (display.crop, display.rotation as u16),
            #[cfg(feature = "ocr-preview")]
            id,
            #[cfg(feature = "ocr-preview")]
            admission: OcrPageAdmission {
                kind: match (scanned_page, text.glyphs.is_empty()) {
                    (true, true) => OcrPageKind::Scanned,
                    (true, false) => OcrPageKind::Mixed,
                    (false, false) => OcrPageKind::Native,
                    (false, true) => OcrPageKind::Indeterminate,
                },
                crop: display.crop,
                pdf_rotation: display.rotation as u16,
                image_bounds: image_bounds.filter(|_| eligible),
                eligible,
            },
            bounds,
            glyphs: text.glyphs,
            placements,
            runs: text.runs,
            standard_alias: alias,
        });
    }
    Ok((evidence, warnings))
}

#[cfg(feature = "ocr-preview")]
fn scan_resource(
    resources: &Dictionary,
    doc: &Document,
    page: usize,
) -> Result<(Vec<u8>, usize), Refusal> {
    let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
    let images = resources
        .get_deref(b"XObject", doc)
        .and_then(Object::as_dict)
        .map_err(invalid)?;
    if images.len() != 1 {
        return Err(unsupported);
    }
    let (name, entry) = images.iter().next().ok_or(unsupported)?;
    let stream = doc
        .dereference(entry)
        .and_then(|(_, obj)| obj.as_stream())
        .map_err(invalid)?;
    let d = &stream.dict;
    if !only_keys(
        d,
        &[
            b"Type",
            b"Subtype",
            b"Width",
            b"Height",
            b"ColorSpace",
            b"Length",
            b"Filter",
            b"BitsPerComponent",
        ],
    ) || !is_type(d, b"XObject")
        || d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Image")
        || d.get(b"Filter").and_then(Object::as_name).ok() != Some(b"DCTDecode")
        || !matches!(
            d.get(b"ColorSpace").and_then(Object::as_name).ok(),
            Some(b"DeviceGray" | b"DeviceRGB")
        )
        || d.get(b"BitsPerComponent").and_then(Object::as_i64).ok() != Some(8)
        || d.get_deref(b"Length", doc).and_then(Object::as_i64).ok()
            != Some(stream.content.len() as i64)
    {
        return Err(unsupported);
    }
    let natural = |key| {
        d.get(key)
            .and_then(Object::as_i64)
            .ok()
            .and_then(|n| u32::try_from(n).ok())
    };
    let (Some(w), Some(h)) = (natural(b"Width"), natural(b"Height")) else {
        return Err(unsupported);
    };
    if w == 0
        || h == 0
        || w > 4096
        || h > 4096
        || w * h > 10_000_000
        || crate::ocr_preview::jpeg_dimensions(&stream.content) != Some((w, h))
    {
        return Err(Refusal::DecodedResourceLimit { page });
    }
    Ok((name.clone(), (w as usize) * (h as usize) * 4))
}

fn invalid(_: lopdf::Error) -> Refusal {
    Refusal::InvalidPdf
}

fn check_xref(bytes: &[u8]) -> Result<Structure, Refusal> {
    let tail = bytes
        .trim_ascii_end()
        .strip_suffix(b"%%EOF")
        .ok_or(Refusal::InvalidPdf)?;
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
    if let Some(linearized) = structures::check_linearized(bytes, index, offset)? {
        return Ok(linearized);
    }
    let xref = tail.get(index..offset).ok_or(Refusal::InvalidPdf)?;
    let unsupported = Refusal::UnsupportedProfile { page: None };
    if xref.len() > 16 * 1024 {
        return Err(Refusal::StructureLimit);
    }
    if !xref.starts_with(b"xref") {
        return structures::check_stream(bytes, index, offset);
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
            return Err(Refusal::StructureLimit);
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
    Ok(Structure {
        objects: active,
        compressed: BTreeMap::new(),
        cross_references: BTreeSet::new(),
        linearized: None,
    })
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
) -> Result<DisplayBox, Refusal> {
    page_dimensions_with(|key| inherited(dict, tree, key), page, warnings)
}

fn page_dimensions_with<'a>(
    get: impl Fn(&[u8]) -> Option<&'a Object>,
    page: usize,
    warnings: &mut Vec<Warning>,
) -> Result<DisplayBox, Refusal> {
    fn bounds(value: &Object) -> Option<[f32; 4]> {
        let [a, b, c, d] = value.as_array().ok()?.as_slice() else {
            return None;
        };
        let rect = [number(a)?, number(b)?, number(c)?, number(d)?];
        (rect[0] < rect[2] && rect[1] < rect[3]).then_some(rect)
    }
    let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
    let media = get(b"MediaBox").and_then(bounds).ok_or(unsupported)?;
    let [x0, y0, x1, y1] = if let Some(crop) = get(b"CropBox") {
        let crop = bounds(crop).ok_or(unsupported)?;
        if crop[0] < media[0] || crop[1] < media[1] || crop[2] > media[2] || crop[3] > media[3] {
            return Err(unsupported);
        }
        warnings.push(Warning::CropApplied { page });
        crop
    } else {
        media
    };
    let rotation = get(b"Rotate")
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
    Ok(DisplayBox {
        crop: [x0, y0, x1, y1],
        rotation,
    })
}

struct DisplayBox {
    crop: [f32; 4],
    rotation: i64,
}

impl DisplayBox {
    fn project(&self, rect: [f32; 4]) -> [f32; 4] {
        let [a, b, c, d] = rect;
        let [x0, y0, x1, y1] = self.crop;
        match self.rotation {
            90 => [b - y0, a - x0, d - y0, c - x0],
            180 => [x1 - c, b - y0, x1 - a, d - y0],
            270 => [y1 - d, x1 - c, y1 - b, x1 - a],
            _ => [a - x0, y1 - d, c - x0, y1 - b],
        }
    }
}

fn opaque_states<'a>(
    resources: &'a Dictionary,
    doc: &'a Document,
    page: usize,
    skia: bool,
    alias: bool,
) -> Result<BTreeMap<&'a [u8], Option<f32>>, Refusal> {
    let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
    let mut names = BTreeMap::new();
    if resources.has(b"ExtGState") {
        let states = resources
            .get_deref(b"ExtGState", doc)
            .and_then(Object::as_dict)
            .map_err(invalid)?;
        for (name, state) in states.iter() {
            let state = doc
                .dereference(state)
                .and_then(|(_, obj)| obj.as_dict())
                .map_err(invalid)?;
            if !(only_keys(state, &[b"Type", b"BM", b"ca", b"CA"])
                || skia && skia::stroke_state(state)
                || alias && standard_font::normal_screen_state(state))
                || state.has(b"BM")
                    && state.get(b"BM").and_then(Object::as_name).ok() != Some(b"Normal")
                || [b"ca".as_slice(), b"CA"].iter().any(|key| {
                    state.has(key) && state.get(key).and_then(Object::as_float).ok() != Some(1.0)
                })
            {
                return Err(unsupported);
            }
            names.insert(name.as_slice(), state.get(b"LW").ok().and_then(number));
        }
    }
    Ok(names)
}

#[derive(Default)]
struct Budget {
    skia: bool,
    decoded: usize,
    operators: usize,
    glyphs: usize,
}

impl Budget {
    fn decode(
        &mut self,
        stream: &Stream,
        doc: &Document,
        page: usize,
        limit: usize,
    ) -> Result<Vec<u8>, Refusal> {
        self.decode_with_keys(stream, doc, page, limit, &[])
    }

    fn decode_page(
        &mut self,
        stream: &Stream,
        doc: &Document,
        page: usize,
        allow_eol: bool,
    ) -> Result<Vec<u8>, Refusal> {
        self.decode_with_policy(stream, doc, page, MAX_STREAM, &[], allow_eol)
    }

    fn decode_with_keys(
        &mut self,
        stream: &Stream,
        doc: &Document,
        page: usize,
        limit: usize,
        extra: &[&[u8]],
    ) -> Result<Vec<u8>, Refusal> {
        self.decode_with_policy(stream, doc, page, limit, extra, false)
    }

    fn decode_with_policy(
        &mut self,
        stream: &Stream,
        doc: &Document,
        page: usize,
        limit: usize,
        extra: &[&[u8]],
        allow_eol: bool,
    ) -> Result<Vec<u8>, Refusal> {
        if stream.dict.iter().any(|(key, _)| {
            !matches!(key.as_slice(), b"Length" | b"Filter") && !extra.contains(&key.as_slice())
        }) || stream.dict.has(b"Filter")
            && stream.dict.get(b"Filter").and_then(Object::as_name).ok() != Some(b"FlateDecode")
        {
            return Err(Refusal::UnsupportedProfile { page: Some(page) });
        }
        let total = if self.skia {
            MAX_TAGGED_DECODED
        } else {
            MAX_DECODED
        };
        let limit = limit.min(total - self.decoded);
        let exceeded = Refusal::DecodedResourceLimit { page };
        let raw = &stream.content;
        if stream
            .dict
            .get_deref(b"Length", doc)
            .and_then(Object::as_i64)
            .ok()
            != Some(raw.len() as i64)
        {
            return Err(Refusal::InvalidPdf);
        }
        let bytes = if stream.dict.has(b"Filter") {
            // The general PDF parser permits raw deflate fallback and partial output.
            // This profile requires a complete zlib stream, with its checksum.
            inflate_with_eol(raw, limit, exceeded, allow_eol)?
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

fn inflate(raw: &[u8], limit: usize, exceeded: Refusal) -> Result<Vec<u8>, Refusal> {
    inflate_with_eol(raw, limit, exceeded, false)
}

fn inflate_with_eol(
    raw: &[u8],
    limit: usize,
    exceeded: Refusal,
    allow_eol: bool,
) -> Result<Vec<u8>, Refusal> {
    let mut decoder = Decompress::new(true);
    let mut output = vec![0; limit + 1];
    let status = decoder.decompress(raw, &mut output, FlushDecompress::Finish);
    let length = decoder.total_out() as usize;
    if length > limit {
        return Err(exceeded);
    }
    let suffix = raw
        .get(decoder.total_in() as usize..)
        .ok_or(Refusal::InvalidPdf)?;
    // Some writers count the delimiter newline in /Length. Do not accept
    // concatenated zlib streams or arbitrary bytes after a valid payload.
    if status.ok() != Some(Status::StreamEnd)
        || !(suffix.is_empty() || allow_eol && matches!(suffix, b"\n" | b"\r" | b"\r\n"))
    {
        return Err(Refusal::InvalidPdf);
    }
    output.truncate(length);
    Ok(output)
}

fn decode_cmap(bytes: Vec<u8>, doc: &Document, page: usize) -> Result<Encoding<'static>, Refusal> {
    let mapping = Refusal::UnreliableMapping { page };
    let mut font = Dictionary::new();
    font.set("Type", Object::Name(b"Font".to_vec()));
    font.set("ToUnicode", Stream::new(Dictionary::new(), bytes));
    match font
        .get_font_encoding_with_limit(doc, MAX_CMAP)
        .map_err(|_| mapping)?
    {
        Encoding::UnicodeMapEncoding(map) => Ok(Encoding::UnicodeMapEncoding(map)),
        _ => Err(mapping),
    }
}

type Fonts = BTreeMap<Vec<u8>, Font>;

struct Font {
    bytes_per_code: usize,
    remapped: bool,
    standard_alias: bool,
    codes: BTreeMap<u16, String>,
}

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
    if !only_keys(resources, &[b"Font", b"ProcSet", b"ExtGState"]) {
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
        if is_type(font, b"Font")
            && font.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Type0")
        {
            fonts.insert(
                name.clone(),
                Font {
                    bytes_per_code: 2,
                    remapped: false,
                    standard_alias: false,
                    codes: embedded::cid_font(font, doc, page, budget)?,
                },
            );
            continue;
        }
        if is_type(font, b"Font")
            && font.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"TrueType")
        {
            if standard_font::claims_alias(font) {
                let codes = standard_font::supported_alias(font, doc).ok_or(mapping)?;
                fonts.insert(
                    name.clone(),
                    Font {
                        bytes_per_code: 1,
                        remapped: false,
                        standard_alias: true,
                        codes,
                    },
                );
                continue;
            }
            fonts.insert(
                name.clone(),
                Font {
                    bytes_per_code: 1,
                    remapped: true,
                    standard_alias: false,
                    codes: shape_font::simple_font(font, doc, page, budget)?,
                },
            );
            continue;
        }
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
            let bytes = budget.decode(stream, doc, page, MAX_CMAP)?;
            if bytes.windows(7).any(|w| w == b"usecmap" || w == b"bfrange") {
                return Err(mapping);
            }
            match decode_cmap(bytes, doc, page)? {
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
            valid.insert(u16::from(code), expected);
        }
        fonts.insert(
            name.clone(),
            Font {
                bytes_per_code: 1,
                remapped: false,
                standard_alias: false,
                codes: valid,
            },
        );
    }
    Ok(fonts)
}

#[derive(Default)]
struct TextEvidence {
    glyphs: BTreeMap<String, usize>,
    glyph_count: usize,
    runs: Option<shape_layout::Recorder>,
}

fn number(obj: &Object) -> Option<f32> {
    let value = obj.as_float().ok()?;
    (value.is_finite() && value.abs() <= MAX_COORDINATE).then_some(value)
}

impl TextEvidence {
    fn read(
        &mut self,
        bytes: &[u8],
        fonts: &Fonts,
        states: &BTreeMap<&[u8], Option<f32>>,
        display: &DisplayBox,
        page: usize,
        budget: &mut Budget,
    ) -> Result<([f32; 4], Option<skia::Placements>), Refusal> {
        let content = Content::decode_strict(bytes).map_err(invalid)?;
        budget.operators += content.operations.len();
        if budget.operators
            > if budget.skia {
                MAX_TAGGED_OPERATORS
            } else {
                MAX_OPERATORS
            }
        {
            return Err(Refusal::WorkLimit { page });
        }
        let unsupported = Refusal::UnsupportedProfile { page: Some(page) };
        let mut font = None;
        let mut in_text = false;
        let mut positioned = false;
        let mut transform = [1.0f32, 1.0, 0.0, 0.0];
        let mut stack = Vec::new();
        let mut bounds = display.project(display.crop);
        let mut rectangle = None;
        let mut clipping = false;
        if fonts.values().any(|f| f.remapped) {
            if budget.skia || display.rotation != 0 || !fonts.values().all(|f| f.remapped) {
                return Err(unsupported);
            }
            self.runs = Some(shape_layout::Recorder::default());
        }
        let alias = fonts.values().all(|f| f.standard_alias);
        let mut local = skia::Graphics::new(bounds);
        for op in content.operations {
            if rectangle.is_some() && !matches!(op.operator.as_str(), "W" | "W*" | "n" | "f") {
                return Err(unsupported);
            }
            if budget.skia && local.line_pending() && !matches!(op.operator.as_str(), "l" | "S") {
                return Err(unsupported);
            }
            let args = op.operands.as_slice();
            match (op.operator.as_str(), args) {
                ("BI" | "ID" | "EI", _) => return Err(Refusal::ImageContent { page }),
                ("q", []) if !in_text && stack.len() < 16 => {
                    stack.push(transform);
                    local.save();
                }
                ("Q", []) if !in_text => {
                    transform = stack.pop().ok_or(unsupported)?;
                    local.restore();
                }
                ("cm", [a, b, c, d, x, y]) if !in_text && self.runs.is_none() => {
                    let [Some(a), Some(0.0), Some(0.0), Some(d), Some(x), Some(y)] = [
                        number(a),
                        number(b),
                        number(c),
                        number(d),
                        number(x),
                        number(y),
                    ] else {
                        return Err(unsupported);
                    };
                    let [sx, sy, tx, ty] = transform;
                    transform = [sx * a, sy * d, tx + sx * x, ty + sy * y];
                    if !(0.01..=16.0).contains(&transform[0].abs())
                        || !(0.01..=16.0).contains(&transform[1].abs())
                        || transform[2..].iter().any(|n| n.abs() > 32768.0)
                    {
                        return Err(unsupported);
                    }
                }
                ("re", [x, y, w, h]) if !in_text && rectangle.is_none() => {
                    let [Some(x), Some(y), Some(w), Some(h)] =
                        [number(x), number(y), number(w), number(h)]
                    else {
                        return Err(unsupported);
                    };
                    let [sx, sy, tx, ty] = transform;
                    let (a, c) = (sx * x + tx, sx * (x + w) + tx);
                    let (b, d) = (sy * y + ty, sy * (y + h) + ty);
                    if a == c || b == d {
                        return Err(unsupported);
                    }
                    rectangle = Some(display.project([a.min(c), b.min(d), a.max(c), b.max(d)]));
                }
                ("W" | "W*", []) if rectangle.is_some() && !clipping => clipping = true,
                ("n", []) if rectangle.is_some() => {
                    let rect = rectangle.take().ok_or(unsupported)?;
                    if clipping {
                        // Require every returned glyph to lie in all declared viewport clips.
                        if budget.skia {
                            local.clip(rect);
                        } else {
                            bounds = [
                                bounds[0].max(rect[0]),
                                bounds[1].max(rect[1]),
                                bounds[2].min(rect[2]),
                                bounds[3].min(rect[3]),
                            ];
                        }
                        clipping = false;
                    }
                }
                ("w", [width])
                    if !in_text
                        && !budget.skia
                        && number(width).is_some_and(|w| (0.0..=4.0).contains(&w)) => {}
                ("gs", [Object::Name(name)]) if !in_text => {
                    if let Some(width) = states.get(name.as_slice()).ok_or(unsupported)? {
                        local.state.width = *width;
                    }
                }
                ("f", []) if budget.skia && !in_text && !clipping => {
                    let rect = rectangle.take().ok_or(unsupported)?;
                    if !local.background(rect, bounds) {
                        return Err(unsupported);
                    }
                }
                ("m" | "l", [x, y]) if budget.skia && !in_text => {
                    let point = skia::point(
                        transform,
                        display,
                        [number(x).ok_or(unsupported)?, number(y).ok_or(unsupported)?],
                    );
                    if !local.line(op.operator == "m", point) {
                        return Err(unsupported);
                    }
                }
                ("S", []) if budget.skia && !in_text => {
                    if !local.stroke(transform) {
                        return Err(unsupported);
                    }
                }
                ("BDC", [Object::Name(tag), Object::Dictionary(props)]) if budget.skia => {
                    if !local.begin_mark(tag, props) {
                        return Err(unsupported);
                    }
                }
                ("EMC", []) if budget.skia && local.end_mark() => {}
                ("rg" | "RG", [r, g, b]) if budget.skia => {
                    let color = [number(r), number(g), number(b)];
                    if !color
                        .iter()
                        .all(|n| n.is_some_and(|x| (0.0..=1.0).contains(&x)))
                    {
                        return Err(unsupported);
                    }
                    if op.operator == "rg" {
                        local.state.fill = color.map(|x| x.unwrap_or_default());
                    } else {
                        local.state.stroke_color = color.map(|x| x.unwrap_or_default());
                    }
                }
                ("g" | "G", [gray])
                    if !budget.skia && number(gray).is_some_and(|n| (0.0..=0.5).contains(&n)) => {}
                ("rg" | "RG", [r, g, b])
                    if [r, g, b]
                        .iter()
                        .all(|n| number(n).is_some_and(|n| (0.0..=0.5).contains(&n))) => {}
                ("Tc" | "Tw", [spacing])
                    if alias && in_text && number(spacing).is_some_and(|n| n.abs() <= 0.01) => {}
                ("Tr", [mode]) if in_text && number(mode) == Some(0.0) => {}
                ("BT", []) if !in_text => {
                    local.reset_text();
                    if let Some(runs) = &mut self.runs {
                        runs.begin();
                    }
                    in_text = true;
                    positioned = false;
                    font = None;
                }
                ("ET", []) if in_text => {
                    if let Some(runs) = &mut self.runs
                        && !runs.finish()
                    {
                        return Err(unsupported);
                    }
                    in_text = false;
                }
                ("Tf", [Object::Name(name), size])
                    if in_text
                        && number(size).is_some_and(|n| {
                            if alias {
                                n == 1.0
                            } else {
                                (4.0..=96.0).contains(&n)
                            }
                        }) =>
                {
                    font = Some(fonts.get(name).ok_or(Refusal::UnreliableMapping { page })?);
                }
                ("Tm", [a, b, c, d, x, y]) if in_text && self.runs.is_none() => {
                    let matrix = [number(a), number(b), number(c), number(d)];
                    if !(if alias {
                        standard_font::scaled_horizontal(matrix, display.rotation)
                    } else {
                        matches!(
                            matrix,
                            [Some(1.0), Some(0.0), Some(0.0), Some(1.0 | -1.0)]
                                | [Some(0.0), Some(1.0), Some(-1.0), Some(0.0)]
                                | [Some(-1.0), Some(0.0), Some(0.0), Some(-1.0)]
                                | [Some(0.0), Some(-1.0), Some(1.0), Some(0.0)]
                        )
                    }) || number(x).is_none()
                        || number(y).is_none()
                    {
                        return Err(unsupported);
                    }
                    if budget.skia && !local.text_matrix(matrix, number(x), number(y)) {
                        return Err(unsupported);
                    }
                    positioned = true;
                }
                ("Td" | "TD", [x, y])
                    if in_text
                        && number(x).is_some()
                        && number(y).is_some()
                        && (!alias || positioned) =>
                {
                    if let Some(runs) = &mut self.runs
                        && (op.operator != "Td"
                            || !runs.position(skia::point(
                                transform,
                                display,
                                [number(x).ok_or(unsupported)?, number(y).ok_or(unsupported)?],
                            )))
                    {
                        return Err(unsupported);
                    }
                    if budget.skia
                        && (op.operator != "Td" || !local.translate(number(x), number(y)))
                    {
                        return Err(unsupported);
                    }
                    positioned = true
                }
                ("T*", []) if !budget.skia && self.runs.is_none() && in_text && positioned => {}
                ("TL", [n])
                    if !budget.skia
                        && in_text
                        && number(n).is_some_and(|n| (0.0..=128.0).contains(&n)) => {}
                ("Tj", [Object::String(bytes, _)]) if in_text && positioned => {
                    let font = font.ok_or(unsupported)?;
                    if budget.skia {
                        let [a, b] = bytes.as_slice() else {
                            return Err(unsupported);
                        };
                        let glyph = font
                            .codes
                            .get(&u16::from_be_bytes([*a, *b]))
                            .ok_or(Refusal::UnreliableMapping { page })?;
                        if !local.glyph(glyph, transform, display) {
                            return Err(unsupported);
                        }
                    }
                    self.add(bytes, font, page, budget)?;
                }
                ("TJ", [Object::Array(parts)]) if !budget.skia && in_text && positioned => {
                    let font = font.ok_or(unsupported)?;
                    for part in parts {
                        match part {
                            Object::String(bytes, _) => self.add(bytes, font, page, budget)?,
                            _ if number(part)
                                .is_some_and(|n| n.abs() <= if alias { 40.0 } else { 2000.0 }) => {}
                            _ => return Err(unsupported),
                        }
                    }
                }
                _ => return Err(unsupported),
            }
        }
        if in_text || !stack.is_empty() || rectangle.is_some() {
            return Err(Refusal::InvalidPdf);
        }
        if budget.skia && !local.finished() {
            return Err(unsupported);
        }
        Ok((bounds, budget.skia.then_some(local.placements)))
    }

    fn add(
        &mut self,
        bytes: &[u8],
        font: &Font,
        page: usize,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        if !bytes.len().is_multiple_of(font.bytes_per_code) {
            return Err(Refusal::UnreliableMapping { page });
        }
        let count = bytes.len() / font.bytes_per_code;
        self.glyph_count += count;
        budget.glyphs += count;
        if self.glyph_count > MAX_PAGE_GLYPHS || budget.glyphs > MAX_GLYPHS {
            return Err(Refusal::WorkLimit { page });
        }
        for bytes in bytes.chunks_exact(font.bytes_per_code) {
            let code = match bytes {
                [single] => u16::from(*single),
                [high, low] => u16::from_be_bytes([*high, *low]),
                _ => unreachable!("checked code width"),
            };
            let text = font
                .codes
                .get(&code)
                .ok_or(Refusal::UnreliableMapping { page })?;
            if let Some(runs) = &mut self.runs {
                runs.glyph(text);
            }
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

#[cfg(test)]
#[test]
#[ignore = "local producer smoke test; requires separately obtained PDF fixtures"]
fn local_linearized_pdf_stages() {
    let dir = std::env::var_os("PSEUDOCRAFT_ADOBE_FIXTURES").unwrap();
    for filename in [
        "pdfPropertiesInput.pdf",
        "autotagPDFInput.pdf",
        "sampleInvoice.pdf",
    ] {
        let path = std::path::PathBuf::from(&dir).join(filename);
        let input = std::fs::read(path).unwrap();
        let declared = check_xref(&input).map(|s| {
            let doc = Document::load_mem_with_options(
                input.trim_ascii_end(),
                LoadOptions {
                    strict: true,
                    max_decompressed_size: Some(MAX_STREAM),
                    ..LoadOptions::default()
                },
            )
            .unwrap();
            (s.linearized.is_some(), s.verify(&doc), doc.objects.len())
        });
        let result = check(&input).map(|(pages, _)| pages.len());
        println!("{filename}: structure={declared:?}, import={result:?}");
        assert!(matches!(declared, Ok((true, Ok(()), _))));
        assert_eq!(result, Err(Refusal::UnsupportedProfile { page: None }));
    }
}
