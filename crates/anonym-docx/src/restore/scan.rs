//! The texts of one XML part and where each one is written.

use std::ops::Range;

use craft_xml::{Event, Options};

use crate::{
    DocxError,
    package::CANONICAL,
    reader::{run_separator, unseen},
};

/// Stands for what is shown between two texts and is no text: it parts words,
/// and no replacement holds it.
const BARRIER: &str = "\u{fffc}";

/// How a text is written back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Writing {
    /// `w:t`, `w:delText`: a break closes the text and opens another.
    Word,
    /// `a:t`: a break closes the run and opens another one like it.
    Drawing,
    /// A field code or an equation, which holds no break.
    Line,
    /// Any other element text.
    Plain,
    Attribute,
    /// The percent-encoded target of an external link.
    Target,
    /// A tab or a break: removed or kept, never rewritten.
    Element,
    /// A picture, a note mark, a symbol, an equation: never touched.
    Barrier,
}

pub(super) struct Atom {
    pub text: String,
    pub writing: Writing,
    /// The element text, the attribute value or the whole element.
    pub range: Range<usize>,
    /// The start tag of a text element.
    pub tag: Range<usize>,
    /// The properties of a DrawingML run.
    pub properties: Option<Range<usize>>,
}

/// Atoms which are read as one text: a paragraph, an attribute, a value.
pub(super) struct Stream {
    pub atoms: Vec<usize>,
    /// Container and place in it, for the text a paragraph shows.
    pub paragraph: Option<(u32, u32)>,
}

#[derive(Default)]
pub(super) struct Scan {
    pub atoms: Vec<Atom>,
    pub streams: Vec<Stream>,
    /// What an edit may not change: every element but texts, breaks and runs.
    pub skeleton: Vec<(String, Vec<(String, String)>)>,
}

#[derive(Default)]
struct Paragraph {
    shown: Vec<usize>,
    /// As before the tracked changes, when there are any.
    before: Vec<usize>,
    tracked: bool,
    fields: Vec<Vec<usize>>,
    at: (u32, u32),
}

struct Frame {
    name: String,
    tag: Range<usize>,
    id: u32,
    children: u32,
}

struct Open {
    text: String,
    tag: Range<usize>,
    writing: Writing,
}

/// The value ranges of the attributes written in a start tag.
fn attributes(tag: &[u8]) -> Vec<(&[u8], Range<usize>)> {
    let mut found = Vec::new();
    let space = |b: &u8| b.is_ascii_whitespace();
    let mut at = tag.iter().position(space).unwrap_or(tag.len());
    loop {
        let rest = tag.get(at..).unwrap_or_default();
        let Some(start) = rest
            .iter()
            .position(|b| !space(b) && *b != b'/' && *b != b'>')
        else {
            return found;
        };
        let start = at + start;
        let Some(equal) = tag
            .get(start..)
            .and_then(|r| r.iter().position(|&b| b == b'='))
        else {
            return found;
        };
        let name = tag
            .get(start..start + equal)
            .unwrap_or_default()
            .trim_ascii();
        let after = start + equal + 1;
        let Some(open) = tag
            .get(after..)
            .and_then(|r| r.iter().position(|&b| b == b'"' || b == b'\''))
        else {
            return found;
        };
        let value = after + open + 1;
        let quote = tag.get(after + open).copied();
        let Some(length) = tag
            .get(value..)
            .and_then(|r| r.iter().position(|&b| Some(b) == quote))
        else {
            return found;
        };
        found.push((name, value..value + length));
        at = value + length + 1;
    }
}

fn local(name: &[u8]) -> &[u8] {
    name.rsplit(|&b| b == b':').next().unwrap_or(name)
}

/// Whether the attribute `name` of `element` is read by a person.
fn read_attribute(element: &str, name: &[u8]) -> bool {
    match name {
        b"author" => true,
        b"tooltip" => true,
        b"instr" => element == "w:fldSimple",
        b"descr" | b"title" | b"alt" => true,
        b"string" => element == "v:textpath",
        _ => false,
    }
}

/// `%XX` undone, with where each byte of the result was written.
pub(super) fn percent_decoded(raw: &str) -> (String, Vec<usize>) {
    let bytes = raw.as_bytes();
    let (mut decoded, mut from, mut at) = (Vec::new(), Vec::new(), 0);
    while at < bytes.len() {
        let hex = (bytes.get(at) == Some(&b'%'))
            .then(|| raw.get(at + 1..at + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        from.push(at);
        match hex {
            Some(byte) => {
                decoded.push(byte);
                at += 3;
            }
            None => {
                decoded.push(bytes.get(at).copied().unwrap_or_default());
                at += 1;
            }
        }
    }
    from.push(at);
    match String::from_utf8(decoded) {
        Ok(text) => (text, from),
        // Not UTF-8 once decoded: read as written.
        Err(_) => (raw.to_owned(), (0..=raw.len()).collect()),
    }
}

/// What is read in `part`, a UTF-8 XML document. With `leaves`, every text of
/// an element without child elements is one, as in document properties.
pub(super) fn scan(xml: &[u8], leaves: bool) -> Result<Scan, DocxError> {
    let mut found = Scan::default();
    let mut events = Options::canonical(&CANONICAL).strict().events(xml);
    let mut frames: Vec<Frame> = Vec::new();
    let mut paragraphs: Vec<Paragraph> = Vec::new();
    let mut open: Option<Open> = None;
    let mut properties: Option<Range<usize>> = None;
    let (mut removed, mut inserted, mut skipped, mut next) = (0u32, 0u32, 0u32, 1u32);
    while let Some(event) = events.next().map_err(|_| DocxError::Malformed)? {
        let span = events.span();
        match event {
            Event::Start { name, attrs } => {
                let transparent = matches!(
                    name.as_str(),
                    "w:bookmarkStart"
                        | "w:bookmarkEnd"
                        | "w:proofErr"
                        | "w:commentRangeStart"
                        | "w:commentRangeEnd"
                );
                let (container, position) = match frames.last_mut() {
                    Some(parent) => {
                        if !transparent {
                            parent.children += 1;
                        }
                        (parent.id, parent.children)
                    }
                    None => (0, 0),
                };
                // A separator taken out with a replacement is checked by the
                // text of its stream, not here.
                let structural = run_separator(&name).is_none()
                    && !matches!(
                        name.as_str(),
                        "w:t" | "w:delText" | "w:instrText" | "a:t" | "a:r" | "a:rPr"
                    );
                if name == "a:rPr" {
                    skipped += 1;
                }
                if structural && skipped == 0 {
                    let kept = attrs
                        .iter()
                        .filter(|(key, _)| {
                            let key = local(key.as_bytes());
                            key != b"space" && !read_attribute(&name, key) && key != b"Target"
                        })
                        .cloned()
                        .collect();
                    found.skeleton.push((name.clone(), kept));
                }
                let raw = xml.get(span.clone()).unwrap_or_default();
                let external = name == "Relationship"
                    && attrs
                        .iter()
                        .any(|(k, v)| k == "TargetMode" && v == "External");
                for (key, value) in attributes(raw) {
                    let target = external && key == b"Target";
                    if !target && !read_attribute(&name, local(key)) {
                        continue;
                    }
                    let range = span.start + value.start..span.start + value.end;
                    let written = xml.get(range.clone()).unwrap_or_default();
                    let written = std::str::from_utf8(written).map_err(|_| DocxError::Malformed)?;
                    let mut text = craft_xml::unescape(written);
                    let writing = if target {
                        text = percent_decoded(&text).0;
                        Writing::Target
                    } else {
                        Writing::Attribute
                    };
                    found.streams.push(Stream {
                        atoms: vec![found.atoms.len()],
                        paragraph: None,
                    });
                    found.atoms.push(Atom {
                        text,
                        writing,
                        range,
                        tag: span.clone(),
                        properties: None,
                    });
                }
                match name.as_str() {
                    "w:p" | "a:p" => paragraphs.push(Paragraph {
                        at: (container, position),
                        ..Paragraph::default()
                    }),
                    "w:del" | "w:moveFrom" => removed += 1,
                    "w:ins" | "w:moveTo" => inserted += 1,
                    "a:r" => properties = None,
                    "a:rPr" => properties = Some(span.clone()),
                    "w:fldChar" => {
                        if let Some(p) = paragraphs.last_mut() {
                            p.fields.push(Vec::new());
                        }
                    }
                    _ => {}
                }
                if matches!(name.as_str(), "w:del" | "w:ins" | "w:moveFrom" | "w:moveTo")
                    && let Some(p) = paragraphs.last_mut()
                {
                    p.tracked = true;
                }
                let writing = match name.as_str() {
                    "w:t" | "w:delText" => Some(Writing::Word),
                    "a:t" => Some(Writing::Drawing),
                    "w:instrText" | "w:delInstrText" | "m:t" => Some(Writing::Line),
                    "c:v" => Some(Writing::Plain),
                    _ => leaves.then_some(Writing::Plain),
                };
                open = writing.map(|writing| Open {
                    text: String::new(),
                    tag: span.clone(),
                    writing,
                });
                frames.push(Frame {
                    name,
                    tag: span,
                    id: next,
                    children: 0,
                });
                next += 1;
            }
            Event::Text(text) | Event::CData(text) => {
                if let Some(open) = open.as_mut() {
                    open.text.push_str(&text);
                }
            }
            Event::End { .. } => {
                let Some(frame) = frames.pop() else {
                    return Err(DocxError::Malformed);
                };
                let name = frame.name.as_str();
                // A tab of the paragraph properties is a tab stop, not a tab.
                let parent = frames.last().map(|f| f.name.as_str());
                let in_run = matches!(parent, Some("w:r" | "a:p"));
                let separator = run_separator(name).filter(|_| in_run);
                let barrier = matches!(name, "m:oMath" | "m:oMathPara")
                    || parent == Some("w:r") && !unseen(name) && separator.is_none();
                let element = |text: &str, writing| Atom {
                    text: text.to_owned(),
                    writing,
                    range: frame.tag.start..span.end,
                    tag: frame.tag.clone(),
                    properties: None,
                };
                let atom = match (separator, open.take()) {
                    (Some(text), _) => Some(element(text, Writing::Element)),
                    _ if barrier => Some(element(BARRIER, Writing::Barrier)),
                    // `<w:t/>` holds nothing and cannot be written into.
                    (_, Some(open)) if open.tag == frame.tag && span != frame.tag => Some(Atom {
                        text: open.text,
                        writing: open.writing,
                        range: frame.tag.end..span.start,
                        tag: open.tag,
                        properties: properties.clone(),
                    }),
                    _ => None,
                };
                if let Some(atom) = atom {
                    let index = found.atoms.len();
                    let paragraph = paragraphs
                        .last_mut()
                        .filter(|_| atom.writing != Writing::Plain || !matches!(name, "c:v"));
                    match paragraph {
                        Some(p) if atom.writing != Writing::Plain => {
                            if matches!(name, "w:instrText" | "w:delInstrText") {
                                if p.fields.is_empty() {
                                    p.fields.push(Vec::new());
                                }
                                if let Some(field) = p.fields.last_mut() {
                                    field.push(index);
                                }
                            } else {
                                if removed == 0 && name != "w:delText" {
                                    p.shown.push(index);
                                }
                                if inserted == 0 {
                                    p.before.push(index);
                                }
                            }
                        }
                        _ => found.streams.push(Stream {
                            atoms: vec![index],
                            paragraph: None,
                        }),
                    }
                    found.atoms.push(atom);
                }
                match name {
                    "w:p" | "a:p" => {
                        if let Some(p) = paragraphs.pop() {
                            found.streams.push(Stream {
                                atoms: p.shown,
                                paragraph: Some(p.at),
                            });
                            if p.tracked {
                                found.streams.push(Stream {
                                    atoms: p.before,
                                    paragraph: None,
                                });
                            }
                            found.streams.extend(
                                p.fields.into_iter().filter(|f| !f.is_empty()).map(|atoms| {
                                    Stream {
                                        atoms,
                                        paragraph: None,
                                    }
                                }),
                            );
                        }
                    }
                    "w:del" | "w:moveFrom" => removed = removed.saturating_sub(1),
                    "w:ins" | "w:moveTo" => inserted = inserted.saturating_sub(1),
                    "a:rPr" => {
                        skipped = skipped.saturating_sub(1);
                        if let Some(range) = properties.as_mut() {
                            range.end = span.end;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(found)
}
