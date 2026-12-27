//! Puts real values back into a DOCX, in place: only the texts concerned are
//! spliced, every other byte of each part is kept.
//!
//! The search is the caller's. Nothing is logged, written or kept here.

mod scan;

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use craft_zip::{Archive, Compression, Limits as ZipLimits, Writer};

use self::scan::{Atom, Scan, Writing, percent_decoded, scan};
use crate::{DocxError, MAX_ENTRIES, MAX_EXPANDED_BYTES, package};

/// `original` belongs at `range` of the text searched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub range: Range<usize>,
    pub original: String,
    /// Other values it may stand for, for the user to choose from.
    pub others: Vec<String>,
}

/// What the caller's search finds in one text.
#[derive(Debug, Default)]
pub struct Search {
    /// To restore, apart from each other.
    pub places: Vec<Place>,
    /// To remove.
    pub removed: Vec<Range<usize>>,
    /// Only restored when the user takes them.
    pub doubtful: Vec<Place>,
}

/// A writing the user decides on.
#[derive(Debug, PartialEq, Eq)]
pub struct Doubt {
    /// Stable for the same file and search: pass it back to take it.
    pub id: usize,
    /// What stands around the writing, to show it in its sentence.
    pub before: String,
    pub written: String,
    pub after: String,
    /// The values it may stand for, never empty; none is preferred.
    pub choices: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, PartialOrd, Ord)]
pub enum Untreated {
    Image,
    /// The small picture of the first page, kept beside the document.
    Thumbnail,
    EmbeddedObject,
    ChartWorkbook,
    /// A part not rewritten which holds a replacement.
    UnreadPart,
    /// The signature no longer matches the document.
    Signature,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Restoration {
    /// The very input when nothing was restored.
    pub bytes: Vec<u8>,
    /// Each value restored, with how many times.
    pub values: Vec<(String, u32)>,
    /// Paragraphs and other texts changed.
    pub passages: u32,
    pub doubts: Vec<Doubt>,
    /// Replacements still written in the result, listed in no doubt.
    pub remaining: u32,
    /// Changes left out because two views of a tracked paragraph disagree.
    pub conflicts: u32,
    pub untreated: Vec<(Untreated, u32)>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum RestoreError {
    Document(DocxError),
    /// The written file is not exactly the expected one: nothing is returned.
    Check,
}

impl From<DocxError> for RestoreError {
    fn from(error: DocxError) -> Self {
        Self::Document(error)
    }
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Document(error) => error.fmt(f),
            Self::Check => f.write_str("le document rétabli n'a pas pu être vérifié"),
        }
    }
}

impl std::error::Error for RestoreError {}

/// A change to one atom: `range` of its text becomes `value`.
type Change = (Range<usize>, String);

/// A change to a stream, in the offsets of its joined text.
#[derive(Clone)]
struct Edit {
    range: Range<usize>,
    value: String,
    restores: Option<String>,
}

struct Pass<'a> {
    find: &'a dyn Fn(&str) -> Search,
    accepted: &'a BTreeMap<usize, usize>,
    doubts: Vec<Doubt>,
    values: BTreeMap<String, u32>,
    passages: u32,
    /// Where each doubt of the current part is written, so that the two views
    /// of a tracked paragraph ask it once.
    asked: BTreeMap<(usize, usize, String), Option<String>>,
    remaining: u32,
    conflicts: u32,
}

fn joined(part: &Scan, stream: usize) -> String {
    part.streams.get(stream).map_or_else(String::new, |s| {
        s.atoms
            .iter()
            .filter_map(|&a| part.atoms.get(a))
            .map(|a| a.text.as_str())
            .collect()
    })
}

/// What stands around a writing, on each side.
fn context(text: &str, range: &Range<usize>) -> (String, String) {
    let before = text.get(..range.start).unwrap_or_default();
    let from = before.char_indices().rev().nth(39).map_or(0, |(at, _)| at);
    let after = text.get(range.end..).unwrap_or_default();
    let to = after
        .char_indices()
        .nth(40)
        .map_or(after.len(), |(at, _)| at);
    (
        before.get(from..).unwrap_or_default().to_owned(),
        after.get(..to).unwrap_or_default().to_owned(),
    )
}

fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

fn lines(value: &str) -> Vec<&str> {
    value.lines().collect()
}

impl Pass<'_> {
    /// The value the user chose for this doubt, if any.
    fn doubt(&mut self, text: &str, place: &Place) -> Option<String> {
        let id = self.doubts.len();
        let mut choices = vec![place.original.clone()];
        choices.extend(place.others.iter().cloned());
        let (before, after) = context(text, &place.range);
        let chosen = self
            .accepted
            .get(&id)
            .and_then(|&choice| choices.get(choice).cloned());
        self.doubts.push(Doubt {
            id,
            before,
            written: text.get(place.range.clone()).unwrap_or_default().to_owned(),
            after,
            choices,
        });
        chosen
    }

    fn doubt_once(
        &mut self,
        part: &Scan,
        stream: usize,
        text: &str,
        place: &Place,
    ) -> Option<String> {
        let mut at = 0;
        let written_at = part.streams.get(stream).and_then(|s| {
            s.atoms.iter().find_map(|&a| {
                let from = at;
                at += part.atoms.get(a)?.text.len();
                (place.range.start < at).then(|| (a, place.range.start - from))
            })
        });
        let Some((atom, offset)) = written_at else {
            return self.doubt(text, place);
        };
        let written = text.get(place.range.clone()).unwrap_or_default().to_owned();
        if let Some(taken) = self.asked.get(&(atom, offset, written.clone())) {
            return taken.clone();
        }
        let taken = self.doubt(text, place);
        self.asked.insert((atom, offset, written), taken.clone());
        taken
    }

    /// The edits of each stream of a part.
    fn edits(&mut self, part: &Scan) -> Vec<Vec<Edit>> {
        self.asked.clear();
        let mut edits: Vec<Vec<Edit>> = vec![Vec::new(); part.streams.len()];
        // Over paragraphs first: what is restored or asked over several is
        // not asked again line by line.
        let covered = self.over_paragraphs(part, &mut edits);
        for (stream, edits) in edits.iter_mut().enumerate() {
            let text = joined(part, stream);
            if text.is_empty() {
                continue;
            }
            let restored = |range: &Range<usize>| {
                covered
                    .iter()
                    .any(|(s, c, taken)| *s == stream && *taken && overlap(c, range))
            };
            let told = |range: &Range<usize>| {
                covered
                    .iter()
                    .any(|(s, c, _)| *s == stream && overlap(c, range))
            };
            let search = (self.find)(&text);
            edits.extend(
                search
                    .places
                    .into_iter()
                    .filter(|p| !restored(&p.range))
                    .map(|p| Edit {
                        range: p.range,
                        restores: Some(p.original.clone()),
                        value: p.original,
                    }),
            );
            edits.extend(
                search
                    .removed
                    .into_iter()
                    .filter(|range| !restored(range))
                    .map(|range| Edit {
                        range,
                        value: String::new(),
                        restores: None,
                    }),
            );
            for place in search.doubtful {
                if told(&place.range) {
                    continue;
                }
                if let Some(value) = self.doubt_once(part, stream, &text, &place) {
                    edits.retain(|e| !overlap(&e.range, &place.range));
                    edits.push(Edit {
                        range: place.range,
                        restores: Some(value.clone()),
                        value,
                    });
                }
            }
        }
        for edits in &mut edits {
            edits.sort_by_key(|e| e.range.start);
        }
        edits
    }

    /// A replacement of several lines written one line per paragraph.
    /// Returns the ranges of each stream it restored or asked about.
    fn over_paragraphs(
        &mut self,
        part: &Scan,
        edits: &mut [Vec<Edit>],
    ) -> Vec<(usize, Range<usize>, bool)> {
        let mut covered = Vec::new();
        let mut shown: Vec<(u32, u32, usize)> = part
            .streams
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.paragraph.map(|(c, p)| (c, p, i)))
            .collect();
        shown.sort_unstable();
        for run in shown.chunk_by(|a, b| a.0 == b.0 && a.1 + 1 == b.1) {
            // A blank paragraph between two lines does not part them.
            let run: Vec<_> = run
                .iter()
                .filter(|&&(_, _, stream)| !joined(part, stream).trim().is_empty())
                .collect();
            if run.len() < 2 {
                continue;
            }
            let mut text = String::new();
            let mut bounds = Vec::new();
            for &(_, _, stream) in run {
                if !bounds.is_empty() {
                    text.push('\n');
                }
                let start = text.len();
                text.push_str(&joined(part, stream));
                bounds.push((start..text.len(), stream));
            }
            let search = (self.find)(&text);
            let found = search
                .places
                .into_iter()
                .map(|p| (p, true))
                .chain(search.doubtful.into_iter().map(|p| (p, false)));
            for (mut place, sure) in found {
                let spanned: Vec<_> = bounds
                    .iter()
                    .filter(|(b, _)| overlap(b, &place.range))
                    .cloned()
                    .collect();
                if spanned.len() < 2 {
                    continue;
                }
                let written = text.get(place.range.clone()).unwrap_or_default();
                let height = lines(written).len();
                let matched =
                    |value: &str| height == spanned.len() && lines(value).len() == spanned.len();
                // Each line fills its paragraph.
                let filled = matched(&place.original)
                    && spanned.iter().all(|(b, _)| {
                        let inside = b.start.max(place.range.start)..b.end.min(place.range.end);
                        let before = text.get(b.start..inside.start).unwrap_or_default();
                        let after = text.get(inside.end..b.end).unwrap_or_default();
                        before.trim().is_empty() && after.trim().is_empty()
                    });
                // Only what is not sure is asked.
                if !(sure && filled) {
                    let Some(chosen) = self.doubt(&text, &place) else {
                        for (b, stream) in &spanned {
                            let range = b.start.max(place.range.start) - b.start
                                ..b.end.min(place.range.end) - b.start;
                            covered.push((*stream, range, false));
                        }
                        continue;
                    };
                    place.original = chosen;
                }
                let matched = matched(&place.original);
                let originals = lines(&place.original);
                for (at, (b, stream)) in spanned.into_iter().enumerate() {
                    let range = b.start.max(place.range.start) - b.start
                        ..b.end.min(place.range.end) - b.start;
                    let value = if matched {
                        originals.get(at).copied().unwrap_or_default().to_owned()
                    } else if at == 0 {
                        place.original.clone()
                    } else {
                        String::new()
                    };
                    let Some(edits) = edits.get_mut(stream) else {
                        continue;
                    };
                    covered.push((stream, range.clone(), true));
                    edits.retain(|e| !overlap(&e.range, &range));
                    edits.push(Edit {
                        range,
                        value,
                        // Counted once for the whole value.
                        restores: (at == 0).then(|| place.original.clone()),
                    });
                }
            }
        }
        covered
    }

    /// Searches the text as it will be written: a replacement still there,
    /// outside what was put in and listed in no doubt, is counted.
    fn left(&mut self, part: &Scan, changes: &BTreeMap<usize, Vec<Change>>) {
        let listed: BTreeSet<&str> = self
            .doubts
            .iter()
            .flat_map(|d| d.written.split('\n'))
            .collect();
        let mut counted = BTreeSet::new();
        for stream in &part.streams {
            let mut text = String::new();
            let mut put = Vec::new();
            let mut starts = Vec::new();
            for &index in &stream.atoms {
                let Some(atom) = part.atoms.get(index) else {
                    continue;
                };
                starts.push((text.len(), index));
                let Some(changes) = changes.get(&index) else {
                    text.push_str(&atom.text);
                    continue;
                };
                let mut ordered: Vec<&Change> = changes.iter().collect();
                ordered.sort_by_key(|c| c.0.start);
                let mut at = 0;
                for (range, value) in ordered {
                    text.push_str(atom.text.get(at..range.start).unwrap_or_default());
                    put.push(text.len()..text.len() + value.len());
                    text.push_str(value);
                    at = range.end;
                }
                text.push_str(atom.text.get(at..).unwrap_or_default());
            }
            if text.is_empty() {
                continue;
            }
            let search = (self.find)(&text);
            for place in search.places.into_iter().chain(search.doubtful) {
                let written = text.get(place.range.clone()).unwrap_or_default();
                if put.iter().any(|p| overlap(p, &place.range)) || listed.contains(written) {
                    continue;
                }
                // Once, whichever views of a tracked paragraph hold it.
                let at = starts.iter().rev().find(|s| s.0 <= place.range.start);
                if let Some(&(from, atom)) = at {
                    counted.insert((atom, place.range.start - from));
                }
            }
        }
        self.remaining += u32::try_from(counted.len()).unwrap_or(u32::MAX);
    }

    /// The changes each atom takes: the value goes where the first character
    /// replaced stood, and takes its formatting.
    fn changes(&mut self, part: &Scan, edits: &[Vec<Edit>]) -> BTreeMap<usize, Vec<Change>> {
        let mut changes = BTreeMap::<usize, Vec<Change>>::new();
        for (stream, edits) in part.streams.iter().zip(edits) {
            let mut changed = false;
            for edit in edits {
                let mut at = 0;
                let mut value = Some(edit.value.as_str());
                let mut wanted = Vec::new();
                for &index in &stream.atoms {
                    let Some(atom) = part.atoms.get(index) else {
                        continue;
                    };
                    let from = at;
                    at += atom.text.len();
                    if !overlap(&(from..at), &edit.range) {
                        continue;
                    }
                    let range = edit.range.start.saturating_sub(from)
                        ..(edit.range.end - from).min(atom.text.len());
                    let value = match atom.writing {
                        Writing::Element => String::new(),
                        _ => value.take().unwrap_or_default().to_owned(),
                    };
                    wanted.push((index, (range, value)));
                }
                // The same atom seen by two views is changed once.
                let clashes = |(index, change): &(usize, Change)| {
                    changes.get(index).is_some_and(|known| {
                        known
                            .iter()
                            .any(|k| k != change && overlap(&k.0, &change.0))
                    })
                };
                if wanted.iter().any(clashes) {
                    self.conflicts += u32::from(edit.restores.is_some());
                    continue;
                }
                let mut new = false;
                for (index, change) in wanted {
                    let known = changes.entry(index).or_default();
                    if !known.contains(&change) {
                        known.push(change);
                        new = true;
                    }
                }
                if new {
                    changed = true;
                    if let Some(original) = &edit.restores {
                        *self.values.entry(original.clone()).or_default() += 1;
                    }
                }
            }
            if changed {
                self.passages += 1;
            }
        }
        changes
    }
}

/// The new text of an atom, as its element can hold it.
fn rewritten(atom: &Atom, changes: &[Change]) -> String {
    let mut ordered: Vec<&Change> = changes.iter().collect();
    ordered.sort_by_key(|c| c.0.start);
    let (mut text, mut at) = (String::new(), 0);
    for (range, value) in ordered {
        text.push_str(atom.text.get(at..range.start).unwrap_or_default());
        text.push_str(&value.replace("\r\n", "\n"));
        at = range.end;
    }
    text.push_str(atom.text.get(at..).unwrap_or_default());
    if atom.writing == Writing::Line {
        text = text.replace('\n', " ");
    }
    text
}

fn percent_encoded(value: &str) -> String {
    let mut encoded = String::new();
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~@+:".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// The bytes to splice for one atom.
fn splices(
    xml: &[u8],
    atom: &Atom,
    changes: &[Change],
    splices: &mut Vec<(Range<usize>, Vec<u8>)>,
) {
    if atom.writing == Writing::Element {
        splices.push((atom.range.clone(), Vec::new()));
        return;
    }
    let raw = |range: &Range<usize>| {
        std::str::from_utf8(xml.get(range.clone()).unwrap_or_default()).unwrap_or_default()
    };
    if atom.writing == Writing::Target {
        // Only the parts replaced are encoded again.
        let written = craft_xml::unescape(raw(&atom.range));
        let (_, from) = percent_decoded(&written);
        let mut ordered: Vec<&Change> = changes.iter().collect();
        ordered.sort_by_key(|c| c.0.start);
        let (mut target, mut at) = (String::new(), 0);
        for (range, value) in ordered {
            let (Some(&start), Some(&end)) = (from.get(range.start), from.get(range.end)) else {
                continue;
            };
            target.push_str(written.get(at..start).unwrap_or_default());
            target.push_str(&percent_encoded(value));
            at = end;
        }
        target.push_str(written.get(at..).unwrap_or_default());
        splices.push((atom.range.clone(), craft_xml::esc(&target).into_bytes()));
        return;
    }
    let text = rewritten(atom, changes);
    if text == atom.text {
        return;
    }
    if atom.writing == Writing::Attribute {
        let value = craft_xml::esc(&text).replace('\n', "&#10;");
        splices.push((atom.range.clone(), value.into_bytes()));
        return;
    }
    let tag = raw(&atom.tag);
    let name = tag
        .get(1..)
        .and_then(|t| t.split([' ', '>', '\t', '\r', '\n']).next())
        .unwrap_or_default();
    let prefix = name
        .split_once(':')
        .map_or_else(String::new, |(prefix, _)| format!("{prefix}:"));
    let spaced = |value: &str| {
        value.starts_with(char::is_whitespace) || value.ends_with(char::is_whitespace)
    };
    let mut body = craft_xml::esc(&text);
    let preserved = tag.contains("xml:space");
    let mut preserve = !preserved && spaced(&text) && atom.writing != Writing::Plain;
    match atom.writing {
        Writing::Word if body.contains(['\n', '\t']) => {
            let close = format!("</{name}>");
            let open = format!("<{name} xml:space=\"preserve\">");
            body = body
                .replace('\n', &format!("{close}<{prefix}br/>{open}"))
                .replace('\t', &format!("{close}<{prefix}tab/>{open}"));
            preserve = !preserved;
        }
        Writing::Drawing if body.contains('\n') => {
            let properties = atom.properties.as_ref().map_or("", raw);
            body = body.replace(
                '\n',
                &format!("</{prefix}t></{prefix}r><{prefix}br/><{prefix}r>{properties}<{prefix}t>"),
            );
        }
        _ => {}
    }
    if preserve && atom.writing != Writing::Drawing {
        let close = atom.tag.end.saturating_sub(1);
        splices.push((close..close, b" xml:space=\"preserve\"".to_vec()));
    }
    splices.push((atom.range.clone(), body.into_bytes()));
}

fn spliced(xml: &[u8], mut splices: Vec<(Range<usize>, Vec<u8>)>) -> Result<Vec<u8>, RestoreError> {
    splices.sort_by_key(|s| (s.0.start, s.0.end));
    let (mut out, mut at) = (Vec::with_capacity(xml.len()), 0);
    for (range, bytes) in splices {
        out.extend_from_slice(xml.get(at..range.start).ok_or(RestoreError::Check)?);
        out.extend(bytes);
        at = range.end;
    }
    out.extend_from_slice(xml.get(at..).ok_or(RestoreError::Check)?);
    Ok(out)
}

/// The XML of a part without its byte order mark, when it is UTF-8.
fn body(data: &[u8]) -> Option<&[u8]> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    std::str::from_utf8(data).ok().map(str::as_bytes)
}

/// Reads the result again: each text is the expected one, the rest unmoved.
fn check(
    part: &Scan,
    changes: &BTreeMap<usize, Vec<Change>>,
    written: &[u8],
    leaves: bool,
) -> Result<(), RestoreError> {
    let again = scan(written, leaves).map_err(|_| RestoreError::Check)?;
    if again.skeleton != part.skeleton || again.streams.len() != part.streams.len() {
        return Err(RestoreError::Check);
    }
    for (index, stream) in part.streams.iter().enumerate() {
        let expected: String = stream
            .atoms
            .iter()
            .filter_map(|&a| Some((a, part.atoms.get(a)?)))
            .map(|(a, atom)| match changes.get(&a) {
                Some(_) if atom.writing == Writing::Element => String::new(),
                Some(changes) => rewritten(atom, changes),
                None => atom.text.clone(),
            })
            .collect();
        if joined(&again, index) != expected {
            return Err(RestoreError::Check);
        }
    }
    Ok(())
}

fn untreated(package: &package::Package) -> BTreeMap<Untreated, u32> {
    let mut found = BTreeMap::new();
    for name in package.binary.iter().chain(package.xml.keys()) {
        let lower = name.to_ascii_lowercase();
        let kind = if lower.starts_with("_xmlsignatures/") {
            Untreated::Signature
        } else if lower.starts_with("docprops/thumbnail") {
            Untreated::Thumbnail
        } else if lower.contains("/embeddings/") && lower.ends_with(".xlsx") {
            Untreated::ChartWorkbook
        } else if lower.contains("/embeddings/") || lower.contains("afchunk") {
            Untreated::EmbeddedObject
        } else if [
            ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".tif", ".tiff", ".emf", ".wmf", ".svg",
        ]
        .iter()
        .any(|e| lower.ends_with(e))
        {
            Untreated::Image
        } else {
            continue;
        };
        *found.entry(kind).or_default() += 1;
    }
    found
}

/// Restores a DOCX with the caller's search, taking the doubts `accepted`.
pub fn restore(
    bytes: &[u8],
    find: &dyn Fn(&str) -> Search,
    accepted: &BTreeMap<usize, usize>,
) -> Result<Restoration, RestoreError> {
    // The limits and refusals of the reader; unknown content is left alone.
    let package = package::open(bytes)?;
    let limits = ZipLimits {
        max_entries: MAX_ENTRIES,
        max_total_bytes: MAX_EXPANDED_BYTES,
    };
    let damaged = |_| RestoreError::Document(DocxError::Damaged);
    let mut archive = Archive::open(bytes, limits).map_err(damaged)?;
    let mut pass = Pass {
        find,
        accepted,
        doubts: Vec::new(),
        values: BTreeMap::new(),
        passages: 0,
        asked: BTreeMap::new(),
        remaining: 0,
        conflicts: 0,
    };
    let mut untreated = untreated(&package);
    let mut writer = Writer::new();
    let mut changed = false;
    let mut index = 0;
    while let Some(name) = archive.entry_name(index).map_err(damaged)? {
        if name.ends_with('/') {
            writer
                .add_directory(&name)
                .map_err(|_| RestoreError::Check)?;
            index += 1;
            continue;
        }
        let compression = if archive.is_stored(&name) == Some(true) {
            Compression::Stored
        } else {
            Compression::Deflated
        };
        let mut data = archive
            .read_index(index, MAX_EXPANDED_BYTES)
            .map_err(damaged)?
            .ok_or(RestoreError::Document(DocxError::Damaged))?;
        index += 1;
        if package.xml.contains_key(&name) && name != "[Content_Types].xml" {
            let properties = name.starts_with("docProps/");
            let rewritten = properties || name.starts_with("word/") || name.ends_with(".rels");
            match body(&data) {
                Some(xml) if rewritten => {
                    let part = scan(xml, properties)?;
                    let edits = pass.edits(&part);
                    let changes = pass.changes(&part, &edits);
                    pass.left(&part, &changes);
                    let mut bytes = Vec::new();
                    for (&atom, changes) in &changes {
                        if let Some(atom) = part.atoms.get(atom) {
                            splices(xml, atom, changes, &mut bytes);
                        }
                    }
                    if !bytes.is_empty() {
                        let mut written = spliced(xml, bytes)?;
                        check(&part, &changes, &written, properties)?;
                        if xml.len() != data.len() {
                            written.splice(0..0, *b"\xef\xbb\xbf");
                        }
                        data = written;
                        changed = true;
                    }
                }
                xml => {
                    let holds = match xml {
                        Some(xml) => {
                            let part = scan(xml, true)?;
                            (0..part.streams.len())
                                .any(|s| !find(&joined(&part, s)).places.is_empty())
                        }
                        // UTF-16: read by the parser, not rewritten.
                        None => package
                            .xml
                            .get(&name)
                            .is_some_and(|root| !find(&root.deep_text()).places.is_empty()),
                    };
                    if holds {
                        *untreated.entry(Untreated::UnreadPart).or_default() += 1;
                    }
                }
            }
        }
        writer
            .add(&name, &data, compression)
            .map_err(|_| RestoreError::Check)?;
    }
    let bytes = if changed {
        let written = writer.finish().map_err(|_| RestoreError::Check)?;
        package::open(&written).map_err(|_| RestoreError::Check)?;
        written
    } else {
        bytes.to_vec()
    };
    Ok(Restoration {
        bytes,
        values: pass.values.into_iter().collect(),
        passages: pass.passages,
        doubts: pass.doubts,
        remaining: pass.remaining,
        conflicts: pass.conflicts,
        untreated: untreated.into_iter().collect(),
    })
}
