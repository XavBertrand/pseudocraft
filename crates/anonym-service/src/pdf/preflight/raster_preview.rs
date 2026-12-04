//! Bounded raster-only admission. No text projection or publication uses this path.
use lopdf::{Dictionary, Document, LoadOptions, Object, Stream, content::Content};

use super::{
    MAX_PAGES, Refusal, check_xref, inflate, inherited, invalid, is_type, number, only_keys,
    page_dimensions,
};

const MAX_PREVIEW_DECODED: usize = 32 * 1024 * 1024;
const MAX_PREVIEW_STREAM: usize = 12 * 1024 * 1024;

// Some scanners count LF while serializing CRLF in the tiny image-paint stream.
// Keep object offsets unchanged and run the entire single-image profile afterward.
pub(super) fn repair_scan_stream_length(bytes: &mut [u8]) -> Option<()> {
    let (range, length) = bytes
        .windows(b"/Length ".len())
        .enumerate()
        .filter(|(_, key)| *key == b"/Length ")
        .find_map(|(index, key)| {
            let start = index + key.len();
            let tail = &bytes[start..];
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
                || matrix.operator != "cm"
                || paint.operator != "Do"
                || restore.operator != "Q"
            {
                return None;
            }
            let length = end.to_string();
            (length.len() == digits).then_some((start..start + digits, length))
        })?;
    bytes[range].copy_from_slice(length.as_bytes());
    Some(())
}

// Optional sanitized raster source and the validated page count.
pub(super) type RasterPreview = (Option<Vec<u8>>, usize);

pub(super) fn mixed(bytes: &[u8]) -> Result<Option<RasterPreview>, Refusal> {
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
    layout.verify(&doc)?;
    if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
        return Err(Refusal::Encrypted);
    }
    let catalog = doc.catalog().map_err(invalid)?;
    if !is_type(catalog, b"Catalog") || !only_keys(catalog, &[b"Type", b"Pages"]) {
        return Ok(None);
    }
    let root = catalog
        .get(b"Pages")
        .and_then(Object::as_reference)
        .map_err(invalid)?;
    let tree = doc.get_dictionary(root).map_err(invalid)?;
    if !is_type(tree, b"Pages")
        || !only_keys(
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
        )
    {
        return Ok(None);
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
    let mut text = false;
    let mut image = false;
    let mut link_pages = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (page, entry) in pages.iter().enumerate() {
        let id = entry.as_reference().map_err(invalid)?;
        let dict = doc.get_dictionary(id).map_err(invalid)?;
        if !seen.insert(id)
            || !is_type(dict, b"Page")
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
                    b"Group",
                    b"Annots",
                ],
            )
        {
            return Ok(None);
        }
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
        let [x0, y0, x1, y1] = page_dimensions(dict, tree, page, &mut Vec::new())?.crop;
        let w = ((x1 - x0) * (200.0 / 72.0)).ceil() + 1.0;
        let h = ((y1 - y0) * (200.0 / 72.0)).ceil() + 1.0;
        if w > 3000.0 || h > 3000.0 || w * h > 6_000_000.0 {
            return Err(Refusal::WorkLimit { page });
        }
        let resources = inherited(dict, tree, b"Resources")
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
        for stream in streams {
            let data = budget.decode_page(stream, &doc, page, false)?;
            let parsed = Content::decode_strict(&data).map_err(invalid)?;
            operations += parsed.operations.len();
            if operations > 20_000 {
                return Err(Refusal::WorkLimit { page });
            }
            for op in parsed.operations {
                match op.operator.as_str() {
                    "Tj" | "TJ" | "'" | "\"" => text = true,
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
                        image = true;
                    }
                    "BI" | "ID" | "EI" | "sh" => return Ok(None),
                    _ => {}
                }
            }
        }
    }
    if !text || !image || !bounded_streams(&doc)? {
        return Ok(None);
    }
    let count = pages.len();
    if link_pages.is_empty() {
        return Ok(Some((None, count)));
    }
    for page in link_pages {
        doc.get_dictionary_mut(page)
            .map_err(invalid)?
            .remove(b"Annots");
    }
    let mut raster_source = Vec::new();
    doc.save_to(&mut raster_source)
        .map_err(|_| Refusal::InvalidPdf)?;
    Ok(Some((Some(raster_source), count)))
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
