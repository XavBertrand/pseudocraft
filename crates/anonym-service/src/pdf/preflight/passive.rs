//! Small, inert catalog additions. Original metadata is never part of a projection.
use lopdf::{Dictionary, Document, Object};

use super::{is_type, only_keys};

pub(super) fn catalog_keys() -> [&'static [u8]; 4] {
    [b"Metadata", b"PageLabels", b"PageLayout", b"Version"]
}

pub(super) fn catalog_ok(catalog: &Dictionary, doc: &Document, pages: usize) -> bool {
    // PDF 1.4 introduced a catalogue version that may raise the header
    // version. Keep this profiled declaration direct and bounded: it may
    // only select (or restate) 1.4, never downgrade a later header.
    if catalog.has(b"Version")
        && (!matches!(doc.version.as_bytes(), [b'1', b'.', b'0'..=b'4'])
            || catalog.get(b"Version").and_then(Object::as_name).ok() != Some(b"1.4"))
    {
        return false;
    }
    if catalog.has(b"Metadata") {
        let Ok(stream) = catalog
            .get_deref(b"Metadata", doc)
            .and_then(Object::as_stream)
        else {
            return false;
        };
        // Do not decode, parse, copy, or log XML. Keep its stream bounded
        // and reject any unsupported mechanism (including external streams).
        if !is_type(&stream.dict, b"Metadata")
            || stream.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"XML")
            || !only_keys(&stream.dict, &[b"Type", b"Subtype", b"Length"])
            || stream.content.len() > 64 * 1024
            || stream.dict.get(b"Length").and_then(Object::as_i64).ok()
                != Some(stream.content.len() as i64)
        {
            return false;
        }
    }
    if catalog.has(b"PageLayout")
        && !catalog
            .get(b"PageLayout")
            .and_then(Object::as_name)
            .is_ok_and(|value| {
                matches!(
                    value,
                    b"SinglePage"
                        | b"OneColumn"
                        | b"TwoColumnLeft"
                        | b"TwoColumnRight"
                        | b"TwoPageLeft"
                        | b"TwoPageRight"
                )
            })
    {
        return false;
    }
    if catalog.has(b"PageLabels") {
        let Ok(tree) = catalog
            .get_deref(b"PageLabels", doc)
            .and_then(Object::as_dict)
        else {
            return false;
        };
        let Ok(nums) = tree.get_deref(b"Nums", doc).and_then(Object::as_array) else {
            return false;
        };
        if !only_keys(tree, &[b"Nums"])
            || nums.is_empty()
            || nums.len() > pages * 2
            || nums.len() % 2 != 0
        {
            return false;
        }
        let mut previous = None;
        for pair in nums.chunks_exact(2) {
            let Some(page) = pair[0].as_i64().ok().and_then(|i| usize::try_from(i).ok()) else {
                return false;
            };
            let Ok(dict) = doc.dereference(&pair[1]).and_then(|(_, o)| o.as_dict()) else {
                return false;
            };
            if page >= pages
                || previous.is_some_and(|p| page <= p)
                || previous.is_none() && page != 0
                || !only_keys(dict, &[b"Type", b"S", b"P", b"St"])
                || dict.has(b"Type") && !is_type(dict, b"PageLabel")
                || dict.has(b"S")
                    && !dict
                        .get(b"S")
                        .and_then(Object::as_name)
                        .is_ok_and(|s| matches!(s, b"D" | b"R" | b"r" | b"A" | b"a"))
                || dict.has(b"P")
                    && !dict
                        .get(b"P")
                        .and_then(Object::as_str)
                        .is_ok_and(|s| s.len() <= 128)
                || dict.has(b"St")
                    && !dict
                        .get(b"St")
                        .and_then(Object::as_i64)
                        .is_ok_and(|n| (1..=100_000).contains(&n))
            {
                return false;
            }
            previous = Some(page);
        }
    }
    true
}
