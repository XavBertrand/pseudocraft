//! Values a line break cuts: organizations, addresses, phones, account and
//! case numbers, identifiers. The rules read the text once more with its
//! single breaks undone. An identifier they only find then, cut and covered by
//! nothing else, is replaced as one value of its kind; anything else is hidden
//! line by line, by neutral masks. A blank line is never crossed.

use super::{
    super::{ByteSpan, Category, Detection, DetectionReport},
    decisions::Choices,
    occurrences::Occurrence,
    standard_policy,
};
use crate::txt::pseudonyms::generator_accepts;
use crate::txt::{case_memory::CaseMemory, rules, surface::name_hyphen};

/// How two lines are put back together.
#[derive(Clone, Copy, PartialEq)]
enum Join {
    /// As words: a space, or nothing after a hyphen.
    Words,
    /// As the two parts of one number or address, with nothing between.
    Glued,
    /// The same, the hyphen having only marked the cut.
    Unhyphened,
}

/// The text with its single line breaks undone.
struct View {
    text: String,
    /// The source byte each byte of `text` comes from.
    from: Vec<usize>,
}

/// Whether a line opens with its own label, as "Note : …" does.
fn labelled(line: &str) -> bool {
    let head = line.trim_start_matches(|c: char| {
        c.is_alphabetic() || matches!(c, ' ' | '\u{a0}' | '’' | '\'')
    });
    line.starts_with(char::is_uppercase) && head.starts_with(':') && line.len() - head.len() <= 30
}

impl View {
    fn new(source: &str, join: Join) -> Option<Self> {
        let mut view = View {
            text: String::with_capacity(source.len()),
            from: Vec::with_capacity(source.len()),
        };
        let mut copied = 0;
        for (at, _) in source.match_indices('\n') {
            let before = source[..at].trim_end();
            let line = &source[source[..at].rfind('\n').map_or(0, |n| n + 1)..at];
            let after = source[at + 1..].trim_start_matches([' ', '\t', '\u{a0}', '\u{202f}']);
            // A blank line is never crossed. Between words, a finished
            // sentence, a heading, a list or a table row also ends a line.
            let blank =
                line.trim().is_empty() || after.is_empty() || after.starts_with(['\r', '\n']);
            // With no space between, letters on both sides are two words, and
            // a capitalized word opens another line: neither "adresse" nor
            // "Docteure" runs into an e-mail address.
            let mut first = after.chars();
            let other = join != Join::Words
                && first.next().is_some_and(|c| {
                    c.is_alphabetic() && before.ends_with(char::is_alphabetic)
                        || c.is_uppercase() && first.next().is_some_and(char::is_lowercase)
                });
            if blank
                || other
                || join == Join::Words
                    && (line.trim_start().starts_with('#')
                        || before.ends_with(['.', '!', '?', ';', '|'])
                        || after.starts_with(['#', '|', '•', '*'])
                        || after.starts_with("- ")
                        || labelled(after))
            {
                continue;
            }
            let end = before.len();
            let start = source.len() - after.len();
            view.copy(source, copied, end);
            let mut tail = before.chars().rev();
            let cut = tail.next().is_some_and(name_hyphen)
                && tail.next().is_some_and(char::is_alphanumeric);
            if join == Join::Unhyphened && cut {
                view.text.pop();
                view.from.pop();
            }
            if join == Join::Words && !cut {
                view.text.push(' ');
                view.from.push(end);
            }
            copied = start;
        }
        if copied == 0 {
            return None;
        }
        view.copy(source, copied, source.len());
        Some(view)
    }

    fn whole(source: &str) -> Self {
        View {
            text: source.to_owned(),
            from: (0..source.len()).collect(),
        }
    }

    fn copy(&mut self, source: &str, start: usize, end: usize) {
        self.text.push_str(&source[start..end]);
        self.from.extend(start..end);
    }

    /// Where a source range lies in the view.
    fn map(&self, span: ByteSpan) -> ByteSpan {
        ByteSpan {
            start: self.from.partition_point(|&o| o < span.start),
            end: self.from.partition_point(|&o| o < span.end),
        }
    }

    /// The source range a view range was read from.
    fn source(&self, span: ByteSpan) -> Option<ByteSpan> {
        (span.start < span.end).then(|| ByteSpan {
            start: self.from[span.start],
            end: self.from[span.end - 1] + 1,
        })
    }
}

/// How far before a value the words which announce it are written.
const ANNOUNCED: usize = 80;

/// Whether a line break cuts `span`, or parts it from what announces it.
fn broken(source: &str, span: ByteSpan) -> bool {
    let from = span.start.saturating_sub(ANNOUNCED);
    source
        .as_bytes()
        .get(from..span.end)
        .is_some_and(|near| near.contains(&b'\n'))
}

/// A digit or the sign of an address: what an identifier holds.
fn numbered(c: char) -> bool {
    c.is_ascii_digit() || c == '@'
}

/// What the identifier rules find in `text`.
fn identifiers(text: &str) -> Vec<Detection> {
    let iban = rules::iban_amount_boundaries(text);
    let (verified, suspicious) = iban
        .as_ref()
        .map(|iban| rules::account_identifiers(text, iban))
        .unwrap_or_default();
    rules::detections_observed(text, None)
        .into_iter()
        .chain(verified)
        .chain(suspicious)
        .filter(|d| d.category != Category::Person)
        .collect()
}

/// Whether a cut value of this kind can be replaced as one. Names, places,
/// organizations, addresses, dates and case numbers have their own rules.
fn replaceable(category: Category, written: &str) -> bool {
    use Category::*;
    !matches!(
        category,
        Person | Organization | Location | Address | Date | CaseId | SensitiveData
    ) && generator_accepts(category, written)
}

#[derive(Default)]
pub(super) struct Hidden {
    /// Whole identifiers across their break, each to replace as its kind.
    pub whole: Vec<Detection>,
    /// What else was cut, one piece per line, to mask.
    pub pieces: Vec<ByteSpan>,
}

/// Every value only found once the breaks are undone: cut by one, or announced
/// on the line above. `decided` and `policy` hold what was made of the source.
pub(super) fn hidden(
    memory: &CaseMemory,
    source: &str,
    decided: &DetectionReport,
    policy: &standard_policy::Policy,
    names: &[Occurrence],
    choices: &Choices,
) -> Hidden {
    // Without a line to join as words, the text is its own view.
    let view = View::new(source, Join::Words).unwrap_or_else(|| View::whole(source));
    let rows = identifiers(&view.text);
    let found: Vec<ByteSpan> = rows.iter().map(|d| d.span).collect();
    let name_spans: Vec<ByteSpan> = names.iter().map(|o| view.map(o.span)).collect();
    // As in the main pass, what the names route reads itself does not block it,
    // nor does a name: an address takes its own words.
    let mut blocked: Vec<ByteSpan> = rows
        .iter()
        .filter(|d| {
            !matches!(
                d.category,
                Category::Address
                    | Category::Date
                    | Category::CaseId
                    | Category::Organization
                    | Category::Location
            )
        })
        .map(|d| d.span)
        .collect();
    blocked.sort_unstable();
    let read = standard_policy::read_across(memory, &view.text, &blocked, &name_spans, choices);
    let mut identified: Vec<Detection> = rows
        .iter()
        .filter_map(|d| Some(at(d, view.source(d.span)?)))
        .collect();
    let mut spans: Vec<ByteSpan> = found
        .into_iter()
        .chain(read)
        .filter_map(|span| view.source(span))
        // Far from any break, a line was already read as it is.
        .filter(|&span| broken(source, span))
        .collect();
    // A number or an address cut inside: only identifiers are read that way,
    // and only what the cut itself held.
    for join in [Join::Glued, Join::Unhyphened] {
        let Some(glued) = View::new(source, join) else {
            continue;
        };
        let rows = identifiers(&glued.text);
        identified.extend(
            rows.iter()
                .filter(|d| glued.text[d.span.start..d.span.end].contains(numbered))
                .filter_map(|d| Some(at(d, glued.source(d.span)?))),
        );
        spans.extend(
            rows.iter()
                .filter(|d| {
                    !matches!(
                        d.category,
                        Category::Address | Category::Organization | Category::Location
                    ) && glued.text[d.span.start..d.span.end].contains(numbered)
                })
                .filter_map(|d| glued.source(d.span))
                .filter(|s| source.get(s.start..s.end).is_some_and(|w| w.contains('\n'))),
        );
    }
    let mut covered: Vec<ByteSpan> = decided
        .entities
        .iter()
        .chain(&decided.identifier_reviews)
        .map(|d| d.span)
        .chain(policy.slots.iter().map(|s| s.span))
        .chain(names.iter().flat_map(|o| &o.parts).map(|p| p.span))
        // What was deliberately left in clear stays so.
        .chain(policy.kept.iter().map(|k| k.0))
        .collect();
    covered.sort_unstable();
    // The longest reading first: a part of it is then already covered.
    identified.sort_by_key(|d| (std::cmp::Reverse(d.span.end - d.span.start), d.span.start));
    let mut whole: Vec<Detection> = Vec::new();
    for row in identified {
        let free = !covered
            .iter()
            .any(|c| c.start < row.span.end && row.span.start < c.end);
        if let Some(written) = source.get(row.span.start..row.span.end)
            && written.contains('\n')
            && free
            && replaceable(row.category, written)
        {
            covered.push(row.span);
            whole.push(row);
        }
    }
    covered.sort_unstable();
    let mut pieces = Vec::new();
    for span in spans {
        let Some(written) = source.get(span.start..span.end) else {
            continue;
        };
        let mut at = span.start;
        for line in written.split_inclusive('\n') {
            let piece = ByteSpan {
                start: at,
                end: at + line.trim_end_matches(['\r', '\n']).len(),
            };
            at += line.len();
            for left in standard_policy::around(source, piece, &covered) {
                pieces.push(left);
                covered.push(left);
                covered.sort_unstable();
            }
        }
    }
    pieces.sort_unstable();
    Hidden { whole, pieces }
}

fn at(row: &Detection, span: ByteSpan) -> Detection {
    Detection {
        span,
        ..row.clone()
    }
}
