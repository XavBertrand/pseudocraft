use std::collections::{BTreeMap, BTreeSet};

use hayro_syntax::{
    object::{Array, Dict, Name, Number, Stream},
    reader::{Reader, ReaderExt},
};
use lopdf::{ObjectId, xref::XrefEntry};

use super::{MAX_OBJECTS, Refusal, inflate, unsigned};

const UNSUPPORTED: Refusal = Refusal::UnsupportedProfile { page: None };
const LIMIT: Refusal = Refusal::StructureLimit;
const MAX_CONTAINER: usize = 128 * 1024;
const MAX_TOTAL: usize = 256 * 1024;

pub(super) struct Structure {
    pub objects: BTreeSet<ObjectId>,
    pub compressed: BTreeMap<u32, (u32, u16)>,
    pub cross_reference: Option<ObjectId>,
}

pub(super) fn check_stream(bytes: &[u8], offset: usize, end: usize) -> Result<Structure, Refusal> {
    let (xref_id, xref, raw) = read_stream(&bytes[offset..end])?;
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
    ];
    if !has_type(&xref, b"XRef") || !has_only_keys(&xref, KEYS) {
        return Err(UNSUPPORTED);
    }
    let size = integer(&xref, b"Size")?;
    if size == 0 || size > MAX_OBJECTS {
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
        integers(&xref, b"Index", 2 * MAX_OBJECTS)?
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

    let mut objects = BTreeSet::new();
    let mut offsets = BTreeMap::new();
    let mut compressed = BTreeMap::new();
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
        let number = number as u32;
        match kind {
            0 => {}
            1 if number != 0 && value as usize <= offset => {
                let id = (number, generation);
                if header(&bytes[value as usize..end])?.0 != id
                    || offsets.insert(number, value as usize).is_some()
                {
                    return Err(Refusal::InvalidPdf);
                }
                objects.insert(id);
            }
            2 if number != 0 && value != 0 => {
                compressed.insert(number, (value, generation));
                objects.insert((number, 0));
            }
            _ => return Err(Refusal::InvalidPdf),
        }
    }
    if offsets.get(&xref_id.0) != Some(&offset) || !objects.contains(&xref_id) {
        return Err(Refusal::InvalidPdf);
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
    let mut total = decoded.len();
    for (container, members) in containers {
        let start = *offsets.get(&container).ok_or(Refusal::InvalidPdf)?;
        let end = *ends.range(start + 1..).next().ok_or(Refusal::InvalidPdf)?;
        let (id, dict, raw) = read_stream(&bytes[start..end])?;
        if id != (container, 0)
            || !has_type(&dict, b"ObjStm")
            || !has_only_keys(&dict, &[b"Type", b"Length", b"Filter", b"N", b"First"])
        {
            return Err(UNSUPPORTED);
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
    Ok(Structure {
        objects,
        compressed,
        cross_reference: Some(xref_id),
    })
}

impl Structure {
    pub(super) fn verify(&self, doc: &lopdf::Document) -> Result<(), Refusal> {
        let mut required = self.objects.clone();
        if let Some(id) = self.cross_reference {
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

fn read_stream(bytes: &[u8]) -> Result<(ObjectId, Dict<'_>, std::borrow::Cow<'_, [u8]>), Refusal> {
    let (id, bytes) = header(bytes)?;
    let mut reader = Reader::new(bytes);
    let stream = reader
        .read_without_context::<Stream<'_>>()
        .ok_or(Refusal::InvalidPdf)?;
    let dict = stream.dict().clone();
    let raw = stream.raw_data();
    if integer(&dict, b"Length")? != raw.len()
        || !bytes
            .get(reader.offset()..)
            .is_some_and(|rest| rest.trim_ascii_start().starts_with(b"endobj"))
    {
        return Err(Refusal::InvalidPdf);
    }
    Ok((id, dict, raw))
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
    let mut keys = BTreeSet::new();
    dict.keys()
        .all(|key| allowed.contains(&key.as_ref()) && keys.insert(key.as_ref().to_vec()))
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
