//! A response written as Markdown: a replacement is also read with backslash
//! escapes added, as entities, with its break written `<br>` or `\`, and the
//! backticks our copy puts around it leave with it. Nothing is stored: the
//! forms are computed when pasted text is restored.

#[cfg(test)]
#[path = "markdown_forms_tests.rs"]
mod tests;

use super::{
    AhoCorasick, DeanonymizeResult, DeanonymizeSegment, Dictionary, Found, Reflowed,
    found_reflowed, push_literal, reflow,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// Written by the copy before a line which would otherwise open a code block.
const NOTHING: &str = "&#8203;";

/// A text with its Markdown writing undone, and where each of its bytes is
/// written.
pub(super) struct View {
    pub(super) text: String,
    from: Vec<usize>,
    to: Vec<usize>,
}

impl View {
    pub(super) fn new(input: &str) -> Self {
        let mut view = View {
            text: String::with_capacity(input.len()),
            from: Vec::with_capacity(input.len()),
            to: Vec::with_capacity(input.len()),
        };
        let mut at = 0;
        while let Some(first) = input[at..].chars().next() {
            let rest = &input[at..];
            let mut buffer = [0; 4];
            let (written, read): (usize, &str) = if let Some(next) = rest.strip_prefix('\\') {
                match next.chars().next() {
                    Some('\n') => (2, "\n"),
                    Some('\r') if next.starts_with("\r\n") => (3, "\r\n"),
                    Some(c) if c.is_ascii_punctuation() => (2, c.encode_utf8(&mut buffer)),
                    _ => (1, "\\"),
                }
            } else if let Some(tag) = ["<br>", "<br/>", "<br />"]
                .into_iter()
                .find(|tag| rest.starts_with(tag))
            {
                (tag.len(), "\n")
            } else if let Some((length, c)) = entity(rest) {
                // A zero width space only keeps a line from opening a block.
                let read = if c == '\u{200b}' {
                    ""
                } else {
                    c.encode_utf8(&mut buffer)
                };
                (length, read)
            } else {
                (first.len_utf8(), first.encode_utf8(&mut buffer))
            };
            view.text.push_str(read);
            view.from.resize(view.text.len(), at);
            view.to.resize(view.text.len(), at + written);
            at += written;
        }
        view
    }

    pub(super) fn source(&self, found: Range<usize>) -> Range<usize> {
        self.from[found.start]..self.to[found.end - 1]
    }
}

/// The character an entity at the start of `text` stands for, and its length.
fn entity(text: &str) -> Option<(usize, char)> {
    let body = text.strip_prefix('&')?;
    let end = body.bytes().take(10).position(|b| b == b';')?;
    let name = &body[..end];
    let value = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)?
        }
    };
    Some((end + 2, value))
}

/// The unescaped forms which stand for one original only, and are no real value
/// of the case.
fn forms(dictionary: &Dictionary) -> BTreeMap<String, Found<'static>> {
    let plain = |value: &str| View::new(value).text;
    let real: BTreeSet<String> = dictionary
        .reverse
        .values()
        .chain(dictionary.forward.keys())
        .chain(dictionary.values.keys())
        .flat_map(|(_, original)| [original.clone(), plain(original)])
        .collect();
    let mut found = BTreeMap::<String, Option<Found<'static>>>::new();
    let mut add = |form: &str, category, original: std::borrow::Cow<'_, str>| {
        let form = plain(form);
        if form.is_empty() || real.contains(&form) {
            return;
        }
        let known = found.entry(form.clone()).or_insert_with(|| {
            Some(Found {
                start: 0,
                end: 0,
                pseudonym: form,
                category,
                original: original.clone().into_owned().into(),
            })
        });
        if known.as_ref().is_some_and(|k| *k.original != *original) {
            *known = None;
        }
    };
    for (pseudonym, (category, original)) in &dictionary.reverse {
        add(pseudonym, *category, original.as_str().into());
    }
    for (form, joined) in reflow::forms(dictionary) {
        add(&form, joined.category, joined.original.into());
    }
    found
        .into_iter()
        .filter_map(|(form, found)| Some((form, found?)))
        .collect()
}

/// Whether our copy may have written this replacement as code: escaping would
/// alter it, or it would be linked.
fn wrappable(written: &str) -> bool {
    let digits = written.bytes().take_while(u8::is_ascii_digit).count();
    let numbered = digits > 0
        && matches!(written.as_bytes().get(digits), Some(b'.' | b')'))
        && written[digits + 1..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace);
    numbered
        || written.contains([
            '\\', '`', '*', '_', '[', ']', '#', '|', '~', '$', '&', '<', '>',
        ])
        || written.starts_with(['-', '+', '=', ':', ' ', '\t'])
        || written.ends_with([' ', '\t'])
        || linkable(written)
}

fn linkable(word: &str) -> bool {
    (word.contains('@') && word.len() > 1)
        || ["://", "www.", "mailto:", "xmpp:"]
            .iter()
            .any(|mark| word.contains(mark))
}

/// The inline code spans: the whole of each, and its content.
fn code_spans(input: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let bytes = input.as_bytes();
    let run = |at: usize| bytes[at..].iter().take_while(|&&b| b == b'`').count();
    let mut spans = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => {
                let length = run(at);
                let body = at + length;
                let mut next = body;
                let mut close = None;
                while next < bytes.len() {
                    if bytes[next..].starts_with(b"\n\n") || bytes[next..].starts_with(b"\n\r\n") {
                        break;
                    }
                    let found = run(next);
                    if found == length {
                        close = Some(next);
                        break;
                    }
                    next += found.max(1);
                }
                at = match close {
                    Some(close) => {
                        spans.push((at..close + length, body..close));
                        close + length
                    }
                    None => body,
                };
            }
            _ => at += 1,
        }
    }
    spans
}

/// The fences and paddings the copy added around replacements.
fn added_by_the_copy(input: &str, found: &[Found<'_>]) -> Vec<Range<usize>> {
    let mut cuts = Vec::new();
    for (whole, mut content) in code_spans(input) {
        let value = &input[content.clone()];
        if value.starts_with(' ') && value.ends_with(' ') && value.chars().any(|c| c != ' ') {
            content = content.start + 1..content.end - 1;
        }
        let inside: Vec<&Found<'_>> = found
            .iter()
            .filter(|f| content.start <= f.start && f.end <= content.end)
            .collect();
        if inside.is_empty() {
            continue;
        }
        let value = &input[content.clone()];
        let mut outside = String::new();
        let mut at = content.start;
        for f in &inside {
            outside.push_str(&input[at..f.start]);
            at = f.end;
        }
        outside.push_str(&input[at..content.end]);
        let longest = value.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        // The copy takes the shortest fence its content allows.
        let fence = input[whole.start..]
            .bytes()
            .take_while(|&b| b == b'`')
            .count();
        let fenced = fence == longest + 1;
        let ours = fenced
            && (outside.is_empty() && inside.iter().all(|f| wrappable(&input[f.start..f.end]))
                || !outside.contains(char::is_whitespace) && linkable(value));
        if ours {
            let start = whole.start
                - if input[..whole.start].ends_with(NOTHING) {
                    NOTHING.len()
                } else {
                    0
                };
            cuts.push(start..content.start);
            cuts.push(content.end..whole.end);
        }
    }
    cuts
}

/// The unescaped forms of a dictionary, compiled once for every text read.
pub(super) struct Unescaped {
    forms: Vec<Found<'static>>,
    matcher: Option<AhoCorasick>,
}

impl Unescaped {
    pub(super) fn new(dictionary: &Dictionary) -> Self {
        let (names, forms): (Vec<String>, Vec<Found<'static>>) =
            forms(dictionary).into_iter().unzip();
        // A dictionary too large to search this way keeps the other readings.
        let matcher = super::matcher(&names).ok();
        Self { forms, matcher }
    }
}

/// Longest first at each place, among the replacements written exactly, those
/// read on one line and those read once the Markdown writing is undone; then
/// what our copy added around them.
pub(super) fn found_markdown<'a>(
    input: &str,
    dictionary: &'a Dictionary,
    matcher: Option<&AhoCorasick>,
    reflowed: &Reflowed,
    unescaped: &Unescaped,
) -> (Vec<Found<'a>>, Vec<Range<usize>>) {
    let mut found = found_reflowed(input, dictionary, matcher, reflowed);
    if let Some(searched) = &unescaped.matcher {
        let view = View::new(input);
        let written = |at: usize| {
            let form = &unescaped.forms[at];
            (form.pseudonym.as_str(), &*form.original)
        };
        // What starts inside a replacement already read is not looked at.
        let taken: Vec<_> = found.iter().map(|f| f.start..f.end).collect();
        let inside = |range: &Range<usize>| {
            let start = view.source(range.clone()).start;
            taken.iter().any(|t| t.start < start && start < t.end)
        };
        for (range, at) in super::occurrences(&view.text, searched, written, inside) {
            let place = view.source(range);
            let form = &unescaped.forms[at];
            found.push(Found {
                start: place.start,
                end: place.end,
                pseudonym: form.pseudonym.clone(),
                category: form.category,
                original: form.original.clone(),
            });
        }
    }
    // Stable: at the same place and length the exact reading stays first.
    found.sort_by_key(|f| (f.start, std::cmp::Reverse(f.end)));
    let mut cursor = 0;
    found.retain(|f| {
        let free = f.start >= cursor;
        if free {
            cursor = f.end;
        }
        free
    });
    let cuts = added_by_the_copy(input, &found);
    (found, cuts)
}

pub(super) fn restore_markdown(
    input: &str,
    dictionary: &Dictionary,
    matcher: Option<&AhoCorasick>,
) -> DeanonymizeResult {
    let (found, cuts) = found_markdown(
        input,
        dictionary,
        matcher,
        &Reflowed::new(dictionary),
        &Unescaped::new(dictionary),
    );
    assemble_without(input, found, &cuts)
}

/// As `assemble`, leaving out the cuts, which never overlap a replacement.
fn assemble_without(
    input: &str,
    found: Vec<Found<'_>>,
    cuts: &[Range<usize>],
) -> DeanonymizeResult {
    let mut segments = Vec::new();
    let mut cursor = 0;
    let restored_count = found.len();
    let literal = |segments: &mut Vec<DeanonymizeSegment>, from: usize, to: usize| {
        let mut at = from;
        for cut in cuts.iter().filter(|cut| from <= cut.start && cut.end <= to) {
            push_literal(segments, &input[at..cut.start]);
            at = cut.end;
        }
        push_literal(segments, &input[at..to]);
    };
    for found in found {
        literal(&mut segments, cursor, found.start);
        cursor = found.end;
        segments.push(DeanonymizeSegment {
            text: found.original.into_owned(),
            is_restored: true,
            original_pseudonym: Some(found.pseudonym),
            category: Some(found.category),
        });
    }
    literal(&mut segments, cursor, input.len());
    DeanonymizeResult {
        plain_text: segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect(),
        segments,
        restored_count,
    }
}
