use std::collections::{BTreeMap, BTreeSet};

use hayro_syntax::{
    object::{Array, Dict, MaybeRef, Name, Number, Object, Stream},
    reader::{Reader, ReaderExt},
};
use lopdf::{ObjectId, xref::XrefEntry};

use super::{MAX_OBJECTS, MAX_PAGES, Refusal, fields, inflate, unsigned};

const UNSUPPORTED: Refusal = Refusal::UnsupportedProfile { page: None };
const LIMIT: Refusal = Refusal::StructureLimit;
const MAX_CONTAINER: usize = 128 * 1024;
const MAX_TOTAL: usize = 256 * 1024;
const MAX_SECTION: usize = 16 * 1024;
const MAX_LINEAR_OBJECTS: usize = 1024;

pub(super) struct Structure {
    pub objects: BTreeSet<ObjectId>,
    pub compressed: BTreeMap<u32, (u32, u16)>,
    pub cross_references: BTreeSet<ObjectId>,
    pub linearized: Option<Linearized>,
}

pub(super) struct Linearized {
    page_count: usize,
    first_page: u32,
    start: usize,
    root: ObjectId,
    entries: BTreeMap<u32, Entry>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    Free,
    Normal { offset: u32, generation: u16 },
    Compressed { container: u32, index: u16 },
}

struct Section<'a> {
    id: Option<ObjectId>,
    dict: Dict<'a>,
    size: usize,
    entries: BTreeMap<u32, Entry>,
    consumed: usize,
    decoded_bytes: usize,
    table_first_entry: Option<usize>,
}

pub(super) fn check_stream(bytes: &[u8], offset: usize, end: usize) -> Result<Structure, Refusal> {
    let section = stream_section(&bytes[offset..end], MAX_OBJECTS, false)?;
    let id = section.id.ok_or(Refusal::InvalidPdf)?;
    if !bytes[offset + section.consumed..end]
        .trim_ascii()
        .is_empty()
    {
        return Err(Refusal::InvalidPdf);
    }
    if section.entries.get(&id.0)
        != Some(&Entry::Normal {
            offset: offset as u32,
            generation: id.1,
        })
    {
        return Err(Refusal::InvalidPdf);
    }
    build_structure(
        bytes,
        end,
        offset,
        &section.entries,
        BTreeSet::from([id]),
        section.decoded_bytes,
        false,
    )
}

fn stream_section(
    bytes: &[u8],
    max_objects: usize,
    linearized: bool,
) -> Result<Section<'_>, Refusal> {
    let ParsedStream {
        id: xref_id,
        dict: xref,
        raw,
        consumed,
    } = read_stream_extent(bytes)?;
    if xref.contains_key(b"Encrypt") {
        return Err(Refusal::Encrypted);
    }
    const KEYS: &[&[u8]] = &[
        b"Type",
        b"Size",
        b"ID",
        b"Root",
        b"Info",
        b"W",
        b"Index",
        b"Length",
        b"Filter",
        b"DecodeParms",
        b"Prev",
    ];
    if !has_type(&xref, b"XRef")
        || !has_only_keys(&xref, KEYS)
        || !linearized && xref.contains_key(b"Prev")
    {
        return Err(UNSUPPORTED);
    }
    let size = integer(&xref, b"Size")?;
    if size == 0 || size > max_objects {
        return Err(LIMIT);
    }
    let widths = integers(&xref, b"W", 3)?;
    let [kind_width, offset_width, generation_width] = widths.as_slice() else {
        return Err(Refusal::InvalidPdf);
    };
    if *kind_width > 1 || !(1..=4).contains(offset_width) || *generation_width > 2 {
        return Err(UNSUPPORTED);
    }
    let width: usize = widths.iter().sum();
    let indexes = if xref.contains_key(b"Index") {
        integers(&xref, b"Index", 2 * max_objects)?
    } else {
        vec![0, size]
    };
    let mut ids = Vec::new();
    let mut previous_end = 0;
    for pair in indexes.chunks(2) {
        let [first, count] = pair else {
            return Err(Refusal::InvalidPdf);
        };
        let end = first.checked_add(*count).ok_or(LIMIT)?;
        if *first < previous_end || end > size || *count == 0 {
            return Err(Refusal::InvalidPdf);
        }
        ids.extend(*first..end);
        previous_end = end;
    }
    let predictor = xref.contains_key(b"DecodeParms");
    if predictor {
        let parms = xref.get::<Dict<'_>>(b"DecodeParms").ok_or(UNSUPPORTED)?;
        if !has_only_keys(&parms, &[b"Predictor", b"Columns"])
            || integer(&parms, b"Predictor")? != 12
            || integer(&parms, b"Columns")? != width
            || !is_name(&xref, b"Filter", b"FlateDecode")
        {
            return Err(UNSUPPORTED);
        }
    }
    let stride = width + usize::from(predictor);
    let decoded = decode(&xref, raw.as_ref(), ids.len() * stride)?;
    if decoded.len() != ids.len() * stride {
        return Err(Refusal::InvalidPdf);
    }

    let mut entries = BTreeMap::new();
    let mut prior = vec![0u8; width];
    for (number, row) in ids.into_iter().zip(decoded.chunks_exact(stride)) {
        if predictor {
            if row[0] != 2 {
                return Err(UNSUPPORTED);
            }
            for (prev, &delta) in prior.iter_mut().zip(&row[1..]) {
                *prev = prev.wrapping_add(delta);
            }
        } else {
            prior.copy_from_slice(row);
        }
        let kind = if *kind_width == 0 { 1 } else { prior[0] };
        let split = kind_width + offset_width;
        let value = big_endian(&prior[*kind_width..split]);
        let generation = big_endian(&prior[split..]) as u16;
        let entry = match kind {
            0 => Entry::Free,
            1 if number != 0 => Entry::Normal {
                offset: value,
                generation,
            },
            2 if number != 0 && value != 0 => Entry::Compressed {
                container: value,
                index: generation,
            },
            _ => return Err(Refusal::InvalidPdf),
        };
        entries.insert(number as u32, entry);
    }
    Ok(Section {
        id: Some(xref_id),
        dict: xref,
        size,
        entries,
        consumed,
        decoded_bytes: decoded.len(),
        table_first_entry: None,
    })
}

fn build_structure(
    bytes: &[u8],
    end: usize,
    last_xref: usize,
    entries: &BTreeMap<u32, Entry>,
    cross_references: BTreeSet<ObjectId>,
    decoded_bytes: usize,
    linearized: bool,
) -> Result<Structure, Refusal> {
    let mut objects = BTreeSet::new();
    let mut offsets = BTreeMap::new();
    let mut used_offsets = BTreeSet::new();
    let mut compressed = BTreeMap::new();
    for (&number, &entry) in entries {
        match entry {
            Entry::Free => {}
            Entry::Normal { offset, generation } => {
                let offset = offset as usize;
                let id = (number, generation);
                if offset > last_xref
                    || !used_offsets.insert(offset)
                    || header(bytes.get(offset..end).ok_or(Refusal::InvalidPdf)?)?.0 != id
                {
                    return Err(Refusal::InvalidPdf);
                }
                offsets.insert(number, offset);
                objects.insert(id);
            }
            Entry::Compressed { container, index } => {
                compressed.insert(number, (container, index));
                objects.insert((number, 0));
            }
        }
    }

    let mut containers = BTreeMap::<_, BTreeMap<_, _>>::new();
    for (&number, &(container, index)) in &compressed {
        if containers
            .entry(container)
            .or_default()
            .insert(usize::from(index), number)
            .is_some()
        {
            return Err(Refusal::InvalidPdf);
        }
    }
    let ends: BTreeSet<_> = offsets.values().copied().collect();
    let container_ids: BTreeSet<_> = containers.keys().copied().collect();
    let mut extensions = BTreeMap::new();
    let mut total = decoded_bytes;
    for (container, members) in containers {
        let start = *offsets.get(&container).ok_or(Refusal::InvalidPdf)?;
        let end = *ends.range(start + 1..).next().ok_or(Refusal::InvalidPdf)?;
        let ParsedStream { id, dict, raw, .. } = read_stream_extent(&bytes[start..end])?;
        if id != (container, 0)
            || !has_type(&dict, b"ObjStm")
            || !has_only_keys(
                &dict,
                &[b"Type", b"Length", b"Filter", b"N", b"First", b"Extends"],
            )
            || !linearized && dict.contains_key(b"Extends")
        {
            return Err(UNSUPPORTED);
        }
        if dict.contains_key(b"Extends") {
            let target = dict.get_ref(b"Extends").ok_or(Refusal::InvalidPdf)?;
            let target_id = u32::try_from(target.obj_number).map_err(|_| Refusal::InvalidPdf)?;
            if target.gen_number != 0 || !container_ids.contains(&target_id) {
                return Err(Refusal::InvalidPdf);
            }
            extensions.insert(container, target_id);
        }
        let count = integer(&dict, b"N")?;
        let first = integer(&dict, b"First")?;
        if count == 0 || count != members.len() {
            return Err(UNSUPPORTED);
        }
        let data = decode(&dict, raw.as_ref(), MAX_CONTAINER.min(MAX_TOTAL - total))?;
        total += data.len();
        let directory = data.get(..first).ok_or(Refusal::InvalidPdf)?;
        let mut entries = directory
            .split(|b| b.is_ascii_whitespace())
            .filter(|entry| !entry.is_empty());
        let mut prior = None;
        for index in 0..count {
            let number = unsigned(entries.next().ok_or(Refusal::InvalidPdf)?)?;
            let position = unsigned(entries.next().ok_or(Refusal::InvalidPdf)?)? as usize;
            if members.get(&index) != Some(&number)
                || position >= data.len() - first
                || prior.is_some_and(|prior| position <= prior)
            {
                return Err(Refusal::InvalidPdf);
            }
            prior = Some(position);
        }
        if entries.next().is_some() {
            return Err(Refusal::InvalidPdf);
        }
    }
    let mut verified_extensions = BTreeSet::new();
    for &source in extensions.keys() {
        let mut cursor = source;
        let mut path = BTreeSet::new();
        while let Some(&next) = extensions.get(&cursor) {
            if verified_extensions.contains(&cursor) {
                break;
            }
            if !path.insert(cursor) {
                return Err(Refusal::InvalidPdf);
            }
            cursor = next;
        }
        verified_extensions.extend(path);
    }
    Ok(Structure {
        objects,
        compressed,
        cross_references,
        linearized: None,
    })
}

impl Structure {
    pub(super) fn verify(&self, doc: &lopdf::Document) -> Result<(), Refusal> {
        let mut required = self.objects.clone();
        for &id in &self.cross_references {
            // lopdf can retain the cross-reference object as a regular stream.
            if !doc.objects.contains_key(&id) {
                required.remove(&id);
            }
        }
        if !required.iter().copied().eq(doc.objects.keys().copied()) {
            return Err(Refusal::InvalidPdf);
        }
        for (&number, entry) in &doc.reference_table.entries {
            if let XrefEntry::Compressed { container, index } = entry
                && self.compressed.get(&number) != Some(&(*container, *index))
            {
                return Err(Refusal::InvalidPdf);
            }
        }
        if self.compressed.iter().any(|(number, expected)| {
            !matches!(doc.reference_table.get(*number), Some(XrefEntry::Compressed { container, index }) if (*container, *index) == *expected)
        }) {
            return Err(Refusal::InvalidPdf);
        }
        if let Some(linear) = &self.linearized {
            linear.verify(doc)?;
        }
        Ok(())
    }
}

fn header(bytes: &[u8]) -> Result<(ObjectId, &[u8]), Refusal> {
    let mut parts = bytes.splitn(4, |b| b.is_ascii_whitespace());
    let object = unsigned(parts.next().ok_or(Refusal::InvalidPdf)?)?;
    let generation = u16::try_from(unsigned(parts.next().ok_or(Refusal::InvalidPdf)?)?)
        .map_err(|_| Refusal::InvalidPdf)?;
    if parts.next() != Some(b"obj") {
        return Err(Refusal::InvalidPdf);
    }
    Ok((
        (object, generation),
        parts.next().ok_or(Refusal::InvalidPdf)?.trim_ascii_start(),
    ))
}

struct ParsedStream<'a> {
    id: ObjectId,
    dict: Dict<'a>,
    raw: std::borrow::Cow<'a, [u8]>,
    consumed: usize,
}

fn read_stream_extent(bytes: &[u8]) -> Result<ParsedStream<'_>, Refusal> {
    let (id, body) = header(bytes)?;
    let mut reader = Reader::new(body);
    let stream = reader
        .read_without_context::<Stream<'_>>()
        .ok_or(Refusal::InvalidPdf)?;
    let dict = stream.dict().clone();
    let raw = stream.raw_data();
    let tail = body
        .get(reader.offset()..)
        .ok_or(Refusal::InvalidPdf)?
        .trim_ascii_start();
    let rest = tail.strip_prefix(b"endobj").ok_or(Refusal::InvalidPdf)?;
    if integer(&dict, b"Length")? != raw.len() || !rest.first().is_none_or(u8::is_ascii_whitespace)
    {
        return Err(Refusal::InvalidPdf);
    }
    Ok(ParsedStream {
        id,
        dict,
        raw,
        consumed: bytes.len() - rest.len(),
    })
}

fn decode(dict: &Dict<'_>, raw: &[u8], limit: usize) -> Result<Vec<u8>, Refusal> {
    if !dict.contains_key(b"Filter") {
        if raw.len() > limit {
            return Err(LIMIT);
        }
        Ok(raw.to_vec())
    } else if is_name(dict, b"Filter", b"FlateDecode") {
        inflate(raw, limit, LIMIT)
    } else {
        Err(UNSUPPORTED)
    }
}

fn is_name(dict: &Dict<'_>, key: &[u8], value: &[u8]) -> bool {
    dict.get::<Name<'_>>(key)
        .is_some_and(|name| name.as_ref() == value)
}

fn has_type(dict: &Dict<'_>, name: &[u8]) -> bool {
    is_name(dict, b"Type", name)
}

fn has_only_keys(dict: &Dict<'_>, allowed: &[&[u8]]) -> bool {
    let Some(body) = dict
        .data()
        .trim_ascii()
        .strip_prefix(b"<<")
        .and_then(|b| b.strip_suffix(b">>"))
    else {
        return false;
    };
    let mut r = Reader::new(body);
    let mut keys = BTreeSet::new();
    loop {
        r.skip_white_spaces_and_comments();
        if r.offset() == body.len() {
            return true;
        }
        let Some(key) = r.read_without_context::<Name<'_>>() else {
            return false;
        };
        if !allowed.contains(&key.as_ref()) || !keys.insert(key.as_ref().to_vec()) {
            return false;
        }
        r.skip_white_spaces_and_comments();
        if r.read_without_context::<MaybeRef<Object<'_>>>().is_none() {
            return false;
        }
    }
}

fn integer(dict: &Dict<'_>, key: &[u8]) -> Result<usize, Refusal> {
    let number = dict.get::<Number>(key).ok_or(Refusal::InvalidPdf)?;
    let value = number.as_i64();
    if number.as_f64() != value as f64 {
        return Err(Refusal::InvalidPdf);
    }
    usize::try_from(value).map_err(|_| Refusal::InvalidPdf)
}

fn integers(dict: &Dict<'_>, key: &[u8], limit: usize) -> Result<Vec<usize>, Refusal> {
    let array = dict.get::<Array<'_>>(key).ok_or(Refusal::InvalidPdf)?;
    let data = array.data().trim_ascii();
    let data = data.strip_prefix(b"[").unwrap_or(data);
    let data = data.strip_suffix(b"]").unwrap_or(data);
    let numbers = data
        .split(|b| b.is_ascii_whitespace())
        .filter(|entry| !entry.is_empty());
    let values = numbers
        .take(limit + 1)
        .map(|token| unsigned(token).map(|value| value as usize))
        .collect::<Result<Vec<_>, _>>()?;
    if values.len() > limit {
        return Err(LIMIT);
    }
    Ok(values)
}

fn big_endian(data: &[u8]) -> u32 {
    data.iter()
        .fold(0, |value, &byte| (value << 8) | u32::from(byte))
}

/// Check the two disjoint cross-reference sections of a linearized PDF.
/// This is intentionally not an incremental-update or hybrid-index reader.
pub(super) fn check_linearized(
    bytes: &[u8],
    first_xref: usize,
    final_marker: usize,
) -> Result<Option<Structure>, Refusal> {
    let bad = Refusal::InvalidPdf;
    if first_xref > 4096 {
        return Ok(None);
    }
    let Some(prefix) = bytes.get(..first_xref) else {
        return Err(bad);
    };
    let mut comments = Reader::new(prefix);
    comments.skip_white_spaces_and_comments();
    let declaration_at = comments.offset();
    let Ok((declaration_id, body)) = header(&prefix[declaration_at..]) else {
        return Ok(None);
    };
    let mut reader = Reader::new(body);
    let Some(dict) = reader.read_without_context::<Dict<'_>>() else {
        return Ok(None);
    };
    if !dict.contains_key(b"Linearized") {
        return Ok(None);
    }
    if !has_only_keys(
        &dict,
        &[b"Linearized", b"L", b"H", b"O", b"E", b"N", b"T", b"P"],
    ) || integer(&dict, b"Linearized")? != 1
        || dict.contains_key(b"P") && integer(&dict, b"P")? != 0
        || integer(&dict, b"L")? != bytes.len()
        || body[reader.offset()..].trim_ascii() != b"endobj"
    {
        return Err(bad);
    }

    let page_count = integer(&dict, b"N")?;
    if !(1..=MAX_PAGES).contains(&page_count) {
        return Err(Refusal::TooManyPages);
    }
    let first_page_end = integer(&dict, b"E")?;
    let first_page = u32::try_from(integer(&dict, b"O")?).map_err(|_| bad)?;
    let table_hint = integer(&dict, b"T")?;
    let hints = integers(&dict, b"H", 2)?;
    let [hint_at, hint_len] = hints.as_slice() else {
        return Err(UNSUPPORTED);
    };
    if *hint_len == 0
        || first_xref >= *hint_at
        || hint_at
            .checked_add(*hint_len)
            .is_none_or(|end| end > first_page_end)
        || first_page_end > final_marker
    {
        return Err(bad);
    }

    let first_end = first_xref
        .checked_add(MAX_SECTION)
        .ok_or(LIMIT)?
        .min(*hint_at);
    let first_data = bytes.get(first_xref..first_end).ok_or(bad)?;
    let first = section(first_data)?;
    let forward = integer(&first.dict, b"Prev")?;
    if forward <= first_xref || forward < first_page_end || forward >= final_marker {
        return Err(bad);
    }
    if final_marker - forward > MAX_SECTION {
        return Err(LIMIT);
    }
    let main_data = &bytes[forward..final_marker];
    let main = section(main_data)?;
    if main.id.is_some() != first.id.is_some() || main.dict.contains_key(b"Prev") {
        return Err(UNSUPPORTED);
    }
    if !main_data[main.consumed..].trim_ascii().is_empty() {
        return Err(bad);
    }
    let expected_hint = forward + main.table_first_entry.unwrap_or(0);
    if table_hint != expected_hint
        && !(table_hint.checked_add(1) == Some(expected_hint)
            && bytes
                .get(table_hint)
                .is_some_and(|b| matches!(b, b'\r' | b'\n')))
    {
        return Err(bad);
    }
    let first_suffix = first_data[first.consumed..].trim_ascii_start();
    if let Some(stub) = first_suffix.strip_prefix(b"startxref") {
        let stub = stub
            .trim_ascii_start()
            .strip_prefix(b"0")
            .ok_or(bad)?
            .trim_ascii_start();
        if !stub.starts_with(b"%%EOF") {
            return Err(bad);
        }
    } else if first.id.is_none() {
        return Err(bad);
    }

    let root = first.dict.get_ref(b"Root").ok_or(bad)?;
    for key in [b"Root".as_slice(), b"Info"] {
        if main.dict.contains_key(key)
            && (main.dict.get_ref(key).is_none()
                || main.dict.get_ref(key) != first.dict.get_ref(key))
        {
            return Err(bad);
        }
    }
    if main.dict.contains_key(b"ID")
        && main.dict.get::<Array<'_>>(b"ID").map(|arr| arr.data())
            != first.dict.get::<Array<'_>>(b"ID").map(|arr| arr.data())
    {
        return Err(bad);
    }

    if main.size >= first.size
        || !main.entries.keys().copied().eq(0..main.size as u32)
        || !first
            .entries
            .keys()
            .copied()
            .eq(main.size as u32..first.size as u32)
        || main.entries.get(&0) != Some(&Entry::Free)
        || first.entries.values().any(|e| *e == Entry::Free)
        || main
            .entries
            .iter()
            .any(|(&n, e)| n != 0 && *e == Entry::Free)
    {
        return Err(bad);
    }

    let mut cross_references = BTreeSet::new();
    for (at, s) in [(first_xref, &first), (forward, &main)] {
        if let Some(id) = s.id {
            if s.entries.get(&id.0)
                != Some(&Entry::Normal {
                    offset: at as u32,
                    generation: id.1,
                })
            {
                return Err(bad);
            }
            cross_references.insert(id);
        }
    }
    if first.entries.get(&declaration_id.0)
        != Some(&Entry::Normal {
            offset: declaration_at as u32,
            generation: declaration_id.1,
        })
        || !first.entries.contains_key(&first_page)
        || !first
            .entries
            .values()
            .any(|e| matches!(e, Entry::Normal { offset, .. } if *offset as usize == *hint_at))
    {
        return Err(bad);
    }

    let root_number = u32::try_from(root.obj_number).map_err(|_| bad)?;
    let root_generation = u16::try_from(root.gen_number).map_err(|_| bad)?;
    if !matches!(first.entries.get(&root_number), Some(Entry::Normal { generation, .. }) if *generation == root_generation)
    {
        return Err(bad);
    }
    // Outside their own xref objects, no normal entry can point inside the
    // file header, declaration, first xref, or terminal xref.
    for (&number, entry) in first.entries.iter().chain(&main.entries) {
        if let Entry::Normal { offset, generation } = *entry
            && number != declaration_id.0
            && !cross_references.contains(&(number, generation))
            && !(first_xref + first.consumed..forward).contains(&(offset as usize))
        {
            return Err(bad);
        }
    }

    let mut entries = main.entries;
    entries.extend(first.entries);
    let mut structure = build_structure(
        bytes,
        final_marker,
        forward,
        &entries,
        cross_references,
        first.decoded_bytes + main.decoded_bytes,
        true,
    )?;
    structure.linearized = Some(Linearized {
        page_count,
        first_page,
        start: first_xref,
        root: (root_number, root_generation),
        entries,
    });
    Ok(Some(structure))
}

fn section(bytes: &[u8]) -> Result<Section<'_>, Refusal> {
    if bytes.starts_with(b"xref") {
        table_section(bytes)
    } else {
        stream_section(bytes, MAX_LINEAR_OBJECTS, true)
    }
}

fn table_section(bytes: &[u8]) -> Result<Section<'_>, Refusal> {
    let bad = Refusal::InvalidPdf;
    let trailer_at = bytes.windows(7).position(|w| w == b"trailer").ok_or(bad)?;
    let body = bytes.get(4..trailer_at).ok_or(bad)?;
    let dict_bytes = bytes[trailer_at + 7..].trim_ascii_start();
    let mut reader = Reader::new(dict_bytes);
    let dict = reader.read_without_context::<Dict<'_>>().ok_or(bad)?;
    if dict.contains_key(b"Encrypt") {
        return Err(Refusal::Encrypted);
    }
    if !has_only_keys(&dict, &[b"Size", b"Root", b"ID", b"Info", b"Prev"]) {
        return Err(UNSUPPORTED);
    }
    let size = integer(&dict, b"Size")?;
    if !(1..=MAX_LINEAR_OBJECTS).contains(&size) {
        return Err(LIMIT);
    }
    let mut lines = body
        .split(|b| matches!(b, b'\r' | b'\n'))
        .map(<[u8]>::trim_ascii)
        .filter(|s| !s.is_empty());
    let mut entries = BTreeMap::new();
    let mut first_entry = None;
    while let Some(header) = lines.next() {
        let fields_here = fields(header);
        let [first, count] = fields_here.as_slice() else {
            return Err(bad);
        };
        let first = unsigned(first)?;
        let count = unsigned(count)?;
        let end = first.checked_add(count).ok_or(LIMIT)?;
        if end as usize > size || count == 0 {
            return Err(bad);
        }
        for number in first..end {
            let line = lines.next().ok_or(bad)?;
            first_entry.get_or_insert(line.as_ptr() as usize - bytes.as_ptr() as usize);
            let tokens = fields(line);
            let [offset, generation, flag] = tokens.as_slice() else {
                return Err(bad);
            };
            let offset = unsigned(offset)?;
            let generation = u16::try_from(unsigned(generation)?).map_err(|_| bad)?;
            let entry = match *flag {
                b"f" => Entry::Free,
                b"n" if number != 0 => Entry::Normal { offset, generation },
                _ => return Err(bad),
            };
            if entries.insert(number, entry).is_some() {
                return Err(bad);
            }
        }
    }
    if entries.is_empty() {
        return Err(bad);
    }
    Ok(Section {
        id: None,
        size,
        dict,
        entries,
        decoded_bytes: body.len(),
        consumed: bytes.len() - dict_bytes.len() + reader.offset(),
        table_first_entry: first_entry,
    })
}

impl Linearized {
    fn verify(&self, doc: &lopdf::Document) -> Result<(), Refusal> {
        let bad = Refusal::InvalidPdf;
        if doc.xref_start != self.start
            || doc.reference_table.size as usize != self.entries.len()
            || doc
                .trailer
                .get(b"Root")
                .and_then(lopdf::Object::as_reference)
                .ok()
                != Some(self.root)
        {
            return Err(bad);
        }
        let pages = doc.get_pages();
        if pages.len() != self.page_count
            || pages
                .first_key_value()
                .is_none_or(|(_, id)| id.0 != self.first_page)
        {
            return Err(bad);
        }
        for (&number, &expected) in &self.entries {
            let actual = doc.reference_table.get(number);
            let matches = match (expected, actual) {
                (Entry::Free, None | Some(XrefEntry::Free | XrefEntry::UnusableFree)) => true,
                (
                    Entry::Normal { offset, generation },
                    Some(XrefEntry::Normal {
                        offset: o,
                        generation: g,
                    }),
                ) => (offset, generation) == (*o, *g),
                (
                    Entry::Compressed { container, index },
                    Some(XrefEntry::Compressed {
                        container: c,
                        index: i,
                    }),
                ) => (container, index) == (*c, *i),
                _ => false,
            };
            if !matches {
                return Err(bad);
            }
        }
        if doc
            .reference_table
            .entries
            .keys()
            .any(|id| !self.entries.contains_key(id))
        {
            return Err(bad);
        }
        Ok(())
    }
}
