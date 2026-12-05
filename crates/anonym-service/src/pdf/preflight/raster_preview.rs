//! Bounded raster-only admission. No text projection or publication uses this path.
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, Stream, content::Content};

use super::{
    MAX_PAGES, OcrPageAdmission, OcrPageKind, Refusal, check_xref, inflate, invalid, is_type,
    number, only_keys, page_dimensions_with, validate_trailer,
};

pub(super) const MAX_PREVIEW_DECODED: usize = 128 * 1024 * 1024;
const MAX_PAGE_IMAGE_WORK: usize = 32 * 1024 * 1024;
const MAX_PAGE_IMAGE_PAINTS: usize = 32;
const MAX_PREVIEW_STREAM: usize = 12 * 1024 * 1024;

// Some scanners count LF while serializing CRLF in tiny image-paint streams.
// Collect every bounded candidate before changing bytes. The entire strict
// single-image profile is revalidated by prepare_ocr, with xref offsets intact.
pub(super) fn repair_scan_stream_length(bytes: &mut [u8]) -> Option<()> {
    const KEY: &[u8] = b"/Length ";
    const MAX_CANDIDATE_BYTES: usize = 320;
    let mut repairs = Vec::new();
    for (index, key) in bytes.windows(KEY.len()).enumerate() {
        if key != KEY {
            continue;
        }
        let start = index + KEY.len();
        let tail = &bytes[start..(start + MAX_CANDIDATE_BYTES).min(bytes.len())];
        if let Some((digits, length)) = scanner_stream_length(tail) {
            if repairs.len() == MAX_PAGES {
                return None;
            }
            repairs.push((start..start + digits, length));
        }
    }
    if repairs.is_empty() {
        return None;
    }
    for (range, length) in repairs {
        bytes[range].copy_from_slice(length.as_bytes());
    }
    Some(())
}

fn scanner_stream_length(tail: &[u8]) -> Option<(usize, String)> {
    let digits = tail.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let old = std::str::from_utf8(&tail[..digits])
        .ok()?
        .parse::<usize>()
        .ok()?;
    if old > 256 {
        return None;
    }
    let raw = tail[digits..]
        .trim_ascii_start()
        .strip_prefix(b">>")?
        .trim_ascii_start();
    let raw = raw
        .strip_prefix(b"stream\r\n")
        .or_else(|| raw.strip_prefix(b"stream\n"))?;
    let end = raw[..raw.len().min(256)]
        .windows(9)
        .position(|part| part == b"endstream")?;
    let body = &raw[..end];
    let crlf = body.windows(2).filter(|pair| *pair == b"\r\n").count();
    if end <= old || crlf > 8 || !(0..=1).contains(&old.checked_sub(end - crlf)?) {
        return None;
    }
    let parsed = Content::decode_strict(body).ok()?;
    let [save, matrix, paint, restore] = parsed.operations.as_slice() else {
        return None;
    };
    if save.operator != "q"
        || !save.operands.is_empty()
        || matrix.operator != "cm"
        || matrix.operands.len() != 6
        || !matrix.operands.iter().all(|n| number(n).is_some())
        || paint.operator != "Do"
        || !matches!(paint.operands.as_slice(), [Object::Name(_)])
        || restore.operator != "Q"
        || !restore.operands.is_empty()
    {
        return None;
    }
    let length = end.to_string();
    (digits == length.len()).then_some((digits, length))
}

pub(super) struct RasterAdmission {
    pub(super) replacement: Option<Vec<u8>>,
    pub(super) pages: Vec<OcrPageAdmission>,
}

const MAX_PAGE_TREE_DEPTH: usize = 6;
const MAX_PAGE_TREE_NODES: usize = 96;

#[derive(Default, Clone, Copy)]
struct Inherited<'a> {
    media_box: Option<&'a Object>,
    crop_box: Option<&'a Object>,
    rotate: Option<&'a Object>,
    resources: Option<&'a Object>,
}

impl<'a> Inherited<'a> {
    fn through(self, dict: &'a Dictionary) -> Self {
        Self {
            media_box: dict.get(b"MediaBox").ok().or(self.media_box),
            crop_box: dict.get(b"CropBox").ok().or(self.crop_box),
            rotate: dict.get(b"Rotate").ok().or(self.rotate),
            resources: dict.get(b"Resources").ok().or(self.resources),
        }
    }

    fn get(self, key: &[u8]) -> Option<&'a Object> {
        match key {
            b"MediaBox" => self.media_box,
            b"CropBox" => self.crop_box,
            b"Rotate" => self.rotate,
            b"Resources" => self.resources,
            _ => None,
        }
    }
}

struct RasterPage<'a> {
    id: ObjectId,
    dict: &'a Dictionary,
    inherited: Inherited<'a>,
}

struct PageTree<'a> {
    doc: &'a Document,
    seen: std::collections::BTreeSet<ObjectId>,
    pages: Vec<RasterPage<'a>>,
}

impl<'a> PageTree<'a> {
    fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            seen: std::collections::BTreeSet::new(),
            pages: Vec::new(),
        }
    }

    fn visit(
        &mut self,
        id: ObjectId,
        parent: Option<ObjectId>,
        inherited: Inherited<'a>,
        depth: usize,
    ) -> Result<(), Refusal> {
        if depth > MAX_PAGE_TREE_DEPTH || self.seen.len() >= MAX_PAGE_TREE_NODES {
            return Err(Refusal::StructureLimit);
        }
        let doc = self.doc;
        let dict = doc.get_dictionary(id).map_err(invalid)?;
        if !self.seen.insert(id)
            || match parent {
                Some(parent) => {
                    dict.get(b"Parent").and_then(Object::as_reference).ok() != Some(parent)
                }
                None => dict.has(b"Parent"),
            }
        {
            return Err(Refusal::InvalidPdf);
        }
        let unsupported = Refusal::UnsupportedProfile { page: None };
        if is_type(dict, b"Page") {
            if parent.is_none()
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
                        b"Group",
                        b"Annots",
                    ],
                )
            {
                return Err(unsupported);
            }
            if self.pages.len() >= MAX_PAGES {
                return Err(Refusal::TooManyPages);
            }
            self.pages.push(RasterPage {
                id,
                dict,
                inherited,
            });
            return Ok(());
        }
        if !is_type(dict, b"Pages")
            || !only_keys(
                dict,
                &[
                    b"Type",
                    b"Parent",
                    b"Count",
                    b"Kids",
                    b"Resources",
                    b"MediaBox",
                    b"CropBox",
                    b"Rotate",
                ],
            )
        {
            return Err(unsupported);
        }
        let kids = dict
            .get(b"Kids")
            .and_then(Object::as_array)
            .map_err(invalid)?;
        let count = dict
            .get(b"Count")
            .and_then(Object::as_i64)
            .map_err(invalid)?;
        if kids.is_empty() || count < kids.len() as i64 {
            return Err(Refusal::InvalidPdf);
        }
        if count > MAX_PAGES as i64 {
            return Err(Refusal::TooManyPages);
        }
        let first = self.pages.len();
        let inherited = inherited.through(dict);
        for kid in kids {
            self.visit(
                kid.as_reference().map_err(invalid)?,
                Some(id),
                inherited,
                depth + 1,
            )?;
        }
        if count != (self.pages.len() - first) as i64 {
            return Err(Refusal::InvalidPdf);
        }
        Ok(())
    }
}

pub(super) fn mixed(bytes: &[u8]) -> Result<Option<RasterAdmission>, Refusal> {
    let layout = check_xref(bytes)?;
    let mut doc = Document::load_mem_with_options(
        bytes.trim_ascii_end(),
        LoadOptions {
            strict: true,
            max_decompressed_size: Some(MAX_PREVIEW_STREAM),
            ..Default::default()
        },
    )
    .map_err(invalid)?;
    validate_trailer(&doc, &layout)?;
    let catalog = doc.catalog().map_err(invalid)?;
    if !is_type(catalog, b"Catalog")
        || catalog.iter().any(|(key, _)| {
            !matches!(key.as_slice(), b"Type" | b"Pages")
                && !super::passive::catalog_keys().contains(&key.as_slice())
        })
    {
        return Ok(None);
    }
    let root = catalog
        .get(b"Pages")
        .and_then(Object::as_reference)
        .map_err(invalid)?;
    let mut tree = PageTree::new(&doc);
    tree.visit(root, None, Inherited::default(), 0)?;
    let pages = tree.pages;
    if !super::passive::catalog_ok(catalog, &doc, pages.len()) {
        return Ok(None);
    }
    let mut image = false;
    let mut link_pages = Vec::new();
    let mut no_render = Vec::new();
    let mut admitted = Vec::with_capacity(pages.len());
    for (
        page,
        RasterPage {
            id,
            dict,
            inherited,
        },
    ) in pages.into_iter().enumerate()
    {
        let get = |key: &[u8]| dict.get(key).ok().or_else(|| inherited.get(key));
        if dict.has(b"Group")
            && !dict
                .get_deref(b"Group", &doc)
                .and_then(Object::as_dict)
                .is_ok_and(|group| {
                    only_keys(group, &[b"S", b"CS"])
                        && name(group, b"S") == Some(b"Transparency")
                        && name(group, b"CS") == Some(b"DeviceRGB")
                })
        {
            return Ok(None);
        }
        if dict.has(b"Annots") {
            if !links_only(dict, &doc) {
                return Ok(None);
            }
            link_pages.push(id);
        }
        let display = page_dimensions_with(get, page, &mut Vec::new())?;
        let [x0, y0, x1, y1] = display.crop;
        let w = ((x1 - x0) * (200.0 / 72.0)).ceil() + 1.0;
        let h = ((y1 - y0) * (200.0 / 72.0)).ceil() + 1.0;
        let fits_raster = w <= 3000.0 && h <= 3000.0 && w * h <= 6_000_000.0;
        let resources = get(b"Resources")
            .ok_or(Refusal::InvalidPdf)
            .and_then(|object| doc.dereference(object).map_err(invalid))?
            .1
            .as_dict()
            .map_err(invalid)?;
        if !only_keys(
            resources,
            &[
                b"Font",
                b"XObject",
                b"ProcSet",
                b"ExtGState",
                b"ColorSpace",
                b"Pattern",
                b"Shading",
                b"Properties",
            ],
        ) || [b"Pattern".as_slice(), b"Shading", b"Properties"]
            .into_iter()
            .any(|key| {
                resources.has(key)
                    && !resources
                        .get_deref(key, &doc)
                        .and_then(Object::as_dict)
                        .is_ok_and(Dictionary::is_empty)
            })
        {
            return Ok(None);
        }
        let contents = dict.get_deref(b"Contents", &doc).map_err(invalid)?;
        let streams = match contents {
            Object::Stream(stream) => vec![stream],
            Object::Array(array) if !array.is_empty() && array.len() <= 16 => array
                .iter()
                .map(|object| {
                    doc.dereference(object)
                        .and_then(|(_, item)| item.as_stream())
                        .map_err(invalid)
                })
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Ok(None),
        };
        let mut budget = super::Budget::default();
        let mut operations = 0;
        let mut page_text = false;
        let mut page_image = false;
        let mut strict_raster = true;
        let mut depth = 0usize;
        let mut paints = 0usize;
        let mut image_work = 0usize;
        for stream in streams {
            let data = budget.decode_page(stream, &doc, page, false)?;
            let parsed = Content::decode_strict(&data).map_err(invalid)?;
            operations += parsed.operations.len();
            if operations > 20_000 {
                return Err(Refusal::WorkLimit { page });
            }
            for op in parsed.operations {
                match op.operator.as_str() {
                    "Tj" | "TJ" | "'" | "\"" => {
                        page_text = true;
                        strict_raster = false;
                    }
                    "Do" => {
                        let [Object::Name(key)] = op.operands.as_slice() else {
                            return Ok(None);
                        };
                        let xobject = resources
                            .get_deref(b"XObject", &doc)
                            .and_then(Object::as_dict)
                            .and_then(|objects| objects.get_deref(key, &doc))
                            .and_then(Object::as_stream)
                            .map_err(invalid)?;
                        if name(&xobject.dict, b"Subtype") != Some(b"Image") {
                            return Ok(None);
                        }
                        page_image = true;
                        paints += 1;
                        let Some(expanded) = image_limit(xobject, &doc) else {
                            return Ok(None);
                        };
                        image_work = image_work
                            .checked_add(expanded)
                            .ok_or(Refusal::StructureLimit)?;
                        strict_raster &= direct_raster_image(&xobject.dict);
                    }
                    "q" if op.operands.is_empty() => {
                        depth += 1;
                        strict_raster &= depth <= 16;
                    }
                    "Q" if op.operands.is_empty() => {
                        strict_raster &= depth != 0;
                        depth = depth.saturating_sub(1);
                    }
                    "cm" if op.operands.len() == 6
                        && op.operands.iter().all(|n| number(n).is_some()) => {}
                    "BI" | "ID" | "EI" | "sh" => return Ok(None),
                    _ => strict_raster = false,
                }
            }
        }
        let eligible = fits_raster
            && paints <= MAX_PAGE_IMAGE_PAINTS
            && image_work <= MAX_PAGE_IMAGE_WORK
            && (page_text || page_image);
        if !eligible {
            no_render.push(id);
        }
        admitted.push(OcrPageAdmission {
            kind: match (page_text, page_image) {
                (true, false) => OcrPageKind::Native,
                (false, true) => OcrPageKind::Scanned,
                (true, true) => OcrPageKind::Mixed,
                (false, false) => OcrPageKind::Indeterminate,
            },
            crop: display.crop,
            pdf_rotation: display.rotation as u16,
            image_bounds: None,
            eligible,
        });
        image |= page_image;
        // The new image-only path is not a general rendering fallback; every
        // image-only page in it must use tightly scoped, direct image paint.
        if page_image
            && !page_text
            && (!strict_raster
                || depth != 0
                || paints != 1
                || !only_keys(resources, &[b"XObject", b"ProcSet"]))
        {
            return Ok(None);
        }
    }
    if !image || !bounded_streams(&doc)? {
        return Ok(None);
    }
    if !admitted.iter().any(|page| page.eligible) {
        return Err(Refusal::WorkLimit { page: 0 });
    }
    if link_pages.is_empty() && no_render.is_empty() {
        return Ok(Some(RasterAdmission {
            replacement: None,
            pages: admitted,
        }));
    }
    for page in link_pages {
        doc.get_dictionary_mut(page)
            .map_err(invalid)?
            .remove(b"Annots");
    }
    blank_pages(&mut doc, &no_render)?;
    let mut raster_source = Vec::new();
    doc.save_to(&mut raster_source)
        .map_err(|_| Refusal::InvalidPdf)?;
    Ok(Some(RasterAdmission {
        replacement: Some(raster_source),
        pages: admitted,
    }))
}

pub(super) fn blank_pages(doc: &mut Document, pages: &[ObjectId]) -> Result<(), Refusal> {
    if !pages.is_empty() {
        // Preserve numbering, but never let the renderer interpret a skipped
        // page. Empty resources also override those inherited from the tree.
        let empty = doc.add_object(Stream::new(Dictionary::new(), Vec::new()));
        for &page in pages {
            let dict = doc.get_dictionary_mut(page).map_err(invalid)?;
            dict.set("Contents", Object::Reference(empty));
            dict.set("Resources", Object::Dictionary(Dictionary::new()));
        }
    }
    Ok(())
}

fn direct_raster_image(dict: &Dictionary) -> bool {
    !dict.has(b"Mask")
        && !dict.has(b"ImageMask")
        && matches!(
            name(dict, b"ColorSpace"),
            Some(b"DeviceGray" | b"DeviceRGB")
        )
}

fn name<'a>(dict: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    dict.get(key).and_then(Object::as_name).ok()
}

fn links_only(page: &Dictionary, doc: &Document) -> bool {
    page.get_deref(b"Annots", doc).and_then(Object::as_array).is_ok_and(|items| {
        !items.is_empty() && items.len() <= 64 && items.iter().all(|item| {
            doc.dereference(item).and_then(|(_, object)| object.as_dict()).is_ok_and(|link| {
                only_keys(link, &[b"Type", b"Subtype", b"Rect", b"Border", b"A"])
                    && is_type(link, b"Annot") && name(link, b"Subtype") == Some(b"Link")
                    && link.get(b"Border").and_then(Object::as_array).is_ok_and(|border| matches!(border.as_slice(), [_, _, width] if number(width) == Some(0.0)))
                    && link.get_deref(b"A", doc).and_then(Object::as_dict).is_ok_and(|action| {
                        only_keys(action, &[b"Type", b"S", b"URI"]) && name(action, b"S") == Some(b"URI")
                            && action.get(b"URI").and_then(Object::as_str).is_ok_and(|uri| uri.len() <= 4096)
                    })
            })
        })
    })
}

fn bounded_streams(doc: &Document) -> Result<bool, Refusal> {
    let mut remaining = MAX_PREVIEW_DECODED;
    for object in doc.objects.values() {
        let Object::Stream(stream) = object else {
            continue;
        };
        let dict = &stream.dict;
        let image = name(dict, b"Subtype") == Some(b"Image");
        if dict.has(b"F")
            || dict.has(b"FFilter")
            || dict.has(b"FDecodeParms")
            || dict.has(b"Ref")
            || matches!(name(dict, b"Subtype"), Some(b"Form" | b"PS"))
            || name(dict, b"Type") == Some(b"EmbeddedFile")
        {
            return Ok(false);
        }
        let limit = if image {
            let Some(limit) = image_limit(stream, doc) else {
                return Ok(false);
            };
            limit
        } else {
            MAX_PREVIEW_STREAM
        };
        if image && limit > remaining {
            return Err(Refusal::StructureLimit);
        }
        let limit = limit.min(remaining);
        let exceeded = Refusal::StructureLimit;
        let used = match name(dict, b"Filter") {
            None if !dict.has(b"Filter") && stream.content.len() <= limit => stream.content.len(),
            Some(b"FlateDecode") => inflate(&stream.content, limit, exceeded)?.len(),
            Some(b"DCTDecode") if image && limit > 0 => limit,
            _ => return Ok(false),
        };
        remaining -= if image { limit } else { used };
    }
    Ok(true)
}

fn image_limit(stream: &Stream, doc: &Document) -> Option<usize> {
    let dict = &stream.dict;
    if !only_keys(
        dict,
        &[
            b"Type",
            b"Subtype",
            b"Width",
            b"Height",
            b"ColorSpace",
            b"Length",
            b"Filter",
            b"BitsPerComponent",
            b"DecodeParms",
            b"Mask",
            b"ImageMask",
        ],
    ) {
        return None;
    }
    let dimension = |key| {
        u32::try_from(dict.get(key).ok()?.as_i64().ok()?)
            .ok()
            .filter(|n| (1..=4096).contains(n))
    };
    let (w, h) = (dimension(b"Width")?, dimension(b"Height")?);
    let pixels = w * h;
    let bits = dict
        .get(b"BitsPerComponent")
        .and_then(Object::as_i64)
        .ok()?;
    if pixels > 10_000_000
        || !matches!(bits, 1 | 8)
        || dict.has(b"DecodeParms") && !predictor_ok(dict, doc, w, bits)
        || name(dict, b"Filter") == Some(b"DCTDecode")
            && crate::ocr_preview::jpeg_dimensions(&stream.content) != Some((w, h))
        || dict.has(b"Mask")
            && !dict
                .get_deref(b"Mask", doc)
                .and_then(Object::as_stream)
                .is_ok_and(|mask| {
                    name(&mask.dict, b"Subtype") == Some(b"Image")
                        && matches!(mask.dict.get(b"ImageMask"), Ok(Object::Boolean(true)))
                        && !mask.dict.has(b"Mask")
                        && mask.dict.get(b"Width").and_then(Object::as_i64).ok()
                            == Some(i64::from(w))
                        && mask.dict.get(b"Height").and_then(Object::as_i64).ok()
                            == Some(i64::from(h))
                })
    {
        return None;
    }
    let expanded = pixels as usize * 4 + h as usize;
    (expanded <= MAX_PREVIEW_STREAM).then_some(expanded)
}

fn predictor_ok(image: &Dictionary, doc: &Document, width: u32, bits: i64) -> bool {
    name(image, b"Filter") == Some(b"FlateDecode")
        && image
            .get_deref(b"DecodeParms", doc)
            .and_then(Object::as_dict)
            .is_ok_and(|params| {
                let value = |key| params.get(key).and_then(Object::as_i64).ok();
                only_keys(
                    params,
                    &[b"Predictor", b"Columns", b"Colors", b"BitsPerComponent"],
                ) && matches!(value(b"Predictor"), Some(1 | 2 | 10..=15))
                    && value(b"Columns").unwrap_or(1) == i64::from(width)
                    && matches!(value(b"Colors").unwrap_or(1), 1..=4)
                    && value(b"BitsPerComponent").unwrap_or(8) == bits
            })
}

#[cfg(test)]
mod tests {
    use lopdf::{Document, Object, Stream, dictionary, xref::XrefType};

    use crate::pdf::{self, OcrPageKind, Refusal};

    fn plain_rasters(page_widths: &[i64], dimensions: (i64, i64), image_mask: bool) -> Vec<u8> {
        let mut doc = Document::with_version("1.4");
        doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
        let root = doc.new_object_id();
        let (w, h) = dimensions;
        let mut dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "BitsPerComponent" => 8,
            "ColorSpace" => "DeviceGray", "Width" => w, "Height" => h,
        };
        if image_mask {
            dict.set("ImageMask", true);
        }
        let image = doc.add_object(Stream::new(dict, vec![111; (w * h) as usize]));
        let paint = doc.add_object(Stream::new(
            dictionary! {},
            b"q 320 0 0 320 0 0 cm /Scan Do Q".to_vec(),
        ));
        let kids: Vec<_> = page_widths
            .iter()
            .map(|&width| {
                Object::Reference(doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => root, "Contents" => paint,
                    "MediaBox" => vec![0.into(), 0.into(), width.into(), 360.into()],
                    "Resources" => dictionary! { "XObject" => dictionary! { "Scan" => image } },
                }))
            })
            .collect();
        doc.set_object(
            root,
            dictionary! {
                "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids,
            },
        );
        let catalog = doc.add_object(dictionary! {"Type" => "Catalog", "Pages" => root});
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn raster_preview_can_admit_a_large_unfiltered_scan_without_extending_production_input() {
        let bytes = plain_rasters(&[360], (1100, 1000), false);
        assert!(bytes.len() > pdf::MAX_INPUT);
        assert!(matches!(
            pdf::extract(bytes.clone()),
            Err(Refusal::InputTooLarge)
        ));
        let admission = pdf::prepare_ocr(bytes.clone()).unwrap();
        assert_eq!(admission.bytes, bytes);
        assert_eq!(admission.pages.len(), 1);
        assert!(admission.pages[0].eligible);
        assert_eq!(admission.pages[0].kind, OcrPageKind::Scanned);
    }

    #[test]
    fn oversized_page_is_explicitly_skipped_without_losing_page_number() {
        let bytes = plain_rasters(&[360, 1500, 360], (16, 16), false);
        let admission = pdf::prepare_ocr(bytes).unwrap();
        assert_eq!(admission.pages.len(), 3);
        assert!(admission.pages[0].eligible);
        assert!(!admission.pages[1].eligible);
        assert!(admission.pages[2].eligible);
        assert_eq!(admission.pages[1].crop, [0.0, 0.0, 1500.0, 360.0]);
        let sanitized = Document::load_mem(&admission.bytes).unwrap();
        let page = sanitized.get_dictionary(sanitized.get_pages()[&2]).unwrap();
        let stream = page
            .get_deref(b"Contents", &sanitized)
            .unwrap()
            .as_stream()
            .unwrap();
        assert!(stream.content.is_empty());
        assert!(
            sanitized
                .get_page_content(sanitized.get_pages()[&2])
                .iter()
                .all(u8::is_ascii_whitespace)
        );
    }

    #[test]
    fn strict_jpeg_budget_blanks_only_the_over_budget_suffix_and_checks_it() {
        let bytes = plain_rasters(&[360; 7], (8, 8), false);
        let mut doc = Document::load_mem(&bytes).unwrap();
        let image = |doc: &mut Document, shade| {
            const WIDTH: u32 = 3072;
            const HEIGHT: u32 = 2048;
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
                .encode(
                    &vec![shade; (WIDTH * HEIGHT) as usize],
                    WIDTH,
                    HEIGHT,
                    image::ColorType::L8.into(),
                )
                .unwrap();
            doc.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Image", "BitsPerComponent" => 8,
                    "ColorSpace" => "DeviceGray", "Filter" => "DCTDecode",
                    "Width" => i64::from(WIDTH), "Height" => i64::from(HEIGHT),
                },
                jpeg,
            ))
        };
        let kept_image = image(&mut doc, 210);
        let skipped_image = image(&mut doc, 240);
        let pages = doc.get_pages();
        for (page, id) in &pages {
            let resource_id = if *page <= 5 {
                kept_image
            } else {
                skipped_image
            };
            let dict = doc.get_dictionary_mut(*id).unwrap();
            dict.set(
                "Resources",
                dictionary! { "XObject" => dictionary! { "Scan" => resource_id } },
            );
        }
        let mut all = Vec::new();
        doc.save_to(&mut all).unwrap();
        assert!(matches!(
            super::super::check_ocr_evidence(&all),
            Err(Refusal::StructureLimit)
        ));
        let admission = pdf::prepare_ocr(all).unwrap();
        assert_eq!(admission.pages.len(), 7);
        assert!(admission.pages[..5].iter().all(|p| p.eligible));
        assert!(admission.pages[5..].iter().all(|p| !p.eligible));
        let sanitized = Document::load_mem(&admission.bytes).unwrap();
        let rendered = sanitized.get_pages();
        assert_eq!(rendered.len(), 7);
        assert!(sanitized.get_object(skipped_image).is_err());
        assert!(sanitized.get_object(kept_image).is_ok());
        let last = sanitized.get_dictionary(rendered[&7]).unwrap();
        assert!(
            last.get_deref(b"Contents", &sanitized)
                .unwrap()
                .as_stream()
                .unwrap()
                .content
                .is_empty()
        );
        // Quota exhaustion is not a shortcut around validating the last page.
        doc.get_dictionary_mut(pages[&7])
            .unwrap()
            .set("AA", dictionary! {});
        let mut invalid = Vec::new();
        doc.save_to(&mut invalid).unwrap();
        assert!(pdf::prepare_ocr(invalid).is_err());
    }

    #[test]
    fn nested_page_tree_checks_parent_links_counts_and_inheritance() {
        let bytes = plain_rasters(&[360], (16, 16), false);
        let mut doc = Document::load_mem(&bytes).unwrap();
        let root = doc
            .catalog()
            .unwrap()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        let page = doc.get_pages()[&1];
        let media = doc
            .get_dictionary_mut(page)
            .unwrap()
            .remove(b"MediaBox")
            .unwrap();
        let resources = doc
            .get_dictionary_mut(page)
            .unwrap()
            .remove(b"Resources")
            .unwrap();
        let branch = doc.add_object(dictionary! {
            "Type" => "Pages", "Parent" => root, "Count" => 1,
            "Kids" => vec![Object::Reference(page)], "MediaBox" => media, "Resources" => resources,
            "Rotate" => 90,
        });
        doc.get_dictionary_mut(root)
            .unwrap()
            .set("Kids", vec![Object::Reference(branch)]);
        doc.get_dictionary_mut(page)
            .unwrap()
            .set("Parent", Object::Reference(branch));
        let mut nested = Vec::new();
        doc.save_to(&mut nested).unwrap();
        let admission = pdf::prepare_ocr(nested).unwrap();
        assert_eq!(admission.pages[0].pdf_rotation, 90);
        assert!(admission.pages[0].eligible);
        doc.get_dictionary_mut(branch).unwrap().set("Count", 2);
        let mut inconsistent = Vec::new();
        doc.save_to(&mut inconsistent).unwrap();
        assert!(matches!(
            pdf::prepare_ocr(inconsistent),
            Err(Refusal::InvalidPdf)
        ));
    }

    #[test]
    fn corrects_each_scanner_length_in_a_multi_page_document_without_moving_xref() {
        let bytes = plain_rasters(&[360, 360, 360], (8, 8), false);
        let mut doc = Document::load_mem(&bytes).unwrap();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[240; 64], 8, 8, image::ColorType::L8.into())
            .unwrap();
        let image = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "BitsPerComponent" => 8,
                "ColorSpace" => "DeviceGray", "Filter" => "DCTDecode", "Width" => 8, "Height" => 8,
            },
            jpeg,
        ));
        let content = b"q\r\n320 0 0 320 0 0 cm\r\n/Scan Do\r\nQ\r\n\t";
        for page in doc.get_pages().into_values() {
            let paint = doc.add_object(Stream::new(dictionary! {}, content.to_vec()));
            let page = doc.get_dictionary_mut(page).unwrap();
            page.set("Contents", Object::Reference(paint));
            page.set(
                "Resources",
                dictionary! { "XObject" => dictionary! { "Scan" => image } },
            );
        }
        let mut malformed = Vec::new();
        doc.save_to(&mut malformed).unwrap();
        let key = format!("/Length {}", content.len());
        let positions: Vec<_> = malformed
            .windows(key.len())
            .enumerate()
            .filter_map(|(i, part)| {
                (part == key.as_bytes()
                    && malformed
                        .get(i + key.len())
                        .is_some_and(|b| !b.is_ascii_digit()))
                .then_some(i + "/Length ".len())
            })
            .collect();
        assert_eq!(positions.len(), 3);
        let old = (content.len() - 3).to_string();
        for pos in positions {
            malformed[pos..pos + old.len()].copy_from_slice(old.as_bytes());
        }
        assert!(matches!(
            pdf::extract(malformed.clone()),
            Err(Refusal::InvalidPdf)
        ));
        let admission = pdf::prepare_ocr(malformed.clone()).unwrap();
        assert_eq!(admission.bytes.len(), malformed.len());
        let xref = malformed.windows(4).position(|w| w == b"xref").unwrap();
        assert_eq!(admission.bytes[xref..], malformed[xref..]);
        assert_eq!(admission.pages.len(), 3);
        assert!(
            admission
                .pages
                .iter()
                .all(|page| page.eligible && page.image_bounds.is_some())
        );
    }

    #[test]
    fn scanner_patch_count_is_bounded_and_excess_does_not_mutate_input() {
        let stream =
            b"/Length 34>>\nstream\nq\r\n320 0 0 320 0 0 cm\r\n/Scan Do\r\nQ\r\n\t\nendstream\n";
        // Check the fixture is accepted on its own, so the bound is meaningful.
        assert!(super::repair_scan_stream_length(&mut stream.to_vec()).is_some());
        let mut repeated = stream.repeat(super::MAX_PAGES + 1);
        let original = repeated.clone();
        assert!(super::repair_scan_stream_length(&mut repeated).is_none());
        assert_eq!(repeated, original);
    }

    #[test]
    fn raster_alternative_never_admits_a_masked_image_or_an_invalid_xref() {
        assert!(pdf::prepare_ocr(plain_rasters(&[360], (16, 16), true)).is_err());
        let mut bytes = plain_rasters(&[360], (16, 16), false);
        let offset = bytes.iter().rposition(|&b| b == b's').unwrap();
        bytes[offset] = b'x';
        assert!(matches!(pdf::prepare_ocr(bytes), Err(Refusal::InvalidPdf)));
    }
}
