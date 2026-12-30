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
use super::{lexicon, places};
use crate::txt::pseudonyms::generator_accepts;
use crate::txt::{case_memory::CaseMemory, rules, surface::name_hyphen};
use regex::Regex;
use std::sync::LazyLock;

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

/// The words of the headings of a document of the courts.
const HEADING: [&str; 20] = [
    "conclusions",
    "pour",
    "contre",
    "et",
    "motifs",
    "par",
    "ces",
    "les",
    "faits",
    "discussion",
    "dispositif",
    "procédure",
    "rappel",
    "des",
    "bordereau",
    "de",
    "pièces",
    "en",
    "présence",
    "demandes",
];

/// "CONCLUSIONS", "PAR CES MOTIFS": a line of its own, which neither an address
/// nor a firm runs into.
fn heading(line: &str) -> bool {
    let line = line.trim().trim_end_matches([':', ' ']);
    line.starts_with(char::is_uppercase)
        && line
            .split_whitespace()
            .all(|w| HEADING.contains(&w.to_lowercase().as_str()))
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
            // Nor is a field's label or a heading: a blank line, which nothing
            // crosses, is written before it.
            if join == Join::Words
                && (super::organizations::opens_a_field(after)
                    || heading(line)
                    || heading(after.lines().next().unwrap_or_default()))
            {
                view.copy(source, copied, at + 1);
                view.text.push('\n');
                view.from.push(at);
                copied = at + 1;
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

/// A line, or its first cell, which has the form of what goes on an address:
/// a postcode and its town, a way, a complement or a country.
fn address_line(line: &str) -> bool {
    static FORM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:[0-9]{2}[\p{Zs}]?[0-9]{3}[\p{Zs}]+\p{Lu}[^0-9]*(?:(?i:cedex)[\p{Zs}]*[0-9]*)?$",
            r"|(?i:(?:[0-9]+[\p{Zs}]*(?:bis|ter|quater)?[\p{Zs}]*,?[\p{Zs}]*)?",
            r"(?:rue|avenue|boulevard|impasse|all[eé]e|chemin|route|place|quai|passage|cours)\b",
            r"|(?:b[âa]timent|b[âa]t\.|immeuble|r[ée]sidence|lieu[- ]dit|za|zi|zac|zone|parc|escalier",
            r"|appartement|apt\.?|entr[ée]e|[ée]tage|chez|cedex)\b|(?:bp|cs|tsa)[\p{Zs}]*[0-9]))",
            // A CEDEX, a country before the postcode, a department after.
            r"|^\p{Lu}[^:]{0,40}?\b(?i:cedex)\b[\p{Zs}]*[0-9]{0,3}$",
            r"|^(?:[A-Z]{1,2}[\p{Zs}]?-|(?:F|B|L|BE|CH|FR|LU|MC)[\p{Zs}])[\p{Zs}]?[0-9]{4,5}[\p{Zs}]+\p{Lu}[^0-9:]*$",
            r"|^\p{Lu}[^0-9:]{0,40}\((?:[0-9]{2,3}|2[AB])\)$",
        ))
        .expect("static address line")
    });
    FORM.is_match(line) || places::is_country(&places::key(line))
}

/// The start of a line, which is what may go on an address: up to its first
/// comma or the end of its first sentence, without its final punctuation.
/// What follows stays as it is.
fn head(line: &str) -> &str {
    static END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r",|(\p{L}+)\.[\p{Zs}]+\p{Lu}").expect("static sentence end"));
    let end = END
        .captures_iter(line)
        .find_map(|found| match found.get(1) {
            None => Some(found.get(0).expect("match").start()),
            // A short word before a period is an abbreviation.
            Some(word) => (word.as_str().chars().count() > 3).then_some(word.end()),
        });
    line[..end.unwrap_or(line.len())]
        .trim_end_matches(['.', ';'])
        .trim_end()
}

/// Whether a line under a street may name a place: it opens with a capital and
/// is short, and nothing shows it is something else (a label, a month, an
/// amount, a date, a number, a sentence, a heading). A district number, a
/// country or a department may go with the name.
fn may_name_a_place(line: &str) -> bool {
    static OTHER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[:€%!?]|[0-9][.,/][0-9]|[0-9]{3}").expect("static other line")
    });
    static AROUND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^[0-9]{1,2}[\p{Zs}]+",
            // A district, "15", "1er" or "15EME".
            r"|[\p{Zs}]*(?:[-–—][\p{Zs}]*)?\b[0-9]{1,2}(?i:er|ème|eme|e)?$",
            r"|[\p{Zs}]*\(\p{Lu}[\p{L}'’\p{Zs}-]*\)$",
        ))
        .expect("static district")
    });
    if OTHER.is_match(line) {
        return false;
    }
    let mut name = AROUND.replace_all(line, "").into_owned();
    if let Some((before, after)) = name.rsplit_once([' ', '-'])
        && places::is_country(&places::key(after))
    {
        name = before.trim_end_matches([' ', '-', '–', '—']).to_owned();
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    // A long name holds a word which places one locality by another.
    let placed = words
        .iter()
        .any(|word| ["sur", "sous", "les", "en", "aux"].contains(&places::key(word).as_str()));
    // A word in lowercase which no place name holds makes it a phrase.
    let phrase = words.iter().any(|word| {
        let key = places::key(word);
        word.starts_with(char::is_lowercase)
            && !lexicon::is_particle(&key)
            && !["sur", "sous", "les", "en", "aux", "et", "environs"].contains(&key.as_str())
    });
    (1..=if placed { 8 } else { 5 }).contains(&words.len())
        && !phrase
        && name.starts_with(char::is_uppercase)
        && !words
            .iter()
            .any(|word| standard_policy::labels_a_document(word))
        && (places::known(&places::key(&name)).is_some()
            || words.iter().any(|word| {
                word.starts_with(char::is_uppercase) && standard_policy::own_word(word)
            }))
}

/// The capitalized words which open a sentence, when one of them is a proper
/// word or they name a known commune: "Montclair et exerçant …".
fn leading_place(line: &str) -> Option<&str> {
    let capital = |word: &str| word.starts_with(char::is_uppercase);
    let mut words = line.split(' ').peekable();
    let mut end = 0;
    let mut at = 0;
    let mut run = Vec::new();
    while let Some(word) = words.next() {
        let particle = lexicon::is_particle(&places::key(word))
            && words.peek().is_some_and(|next| capital(next));
        if !(capital(word) || particle && !run.is_empty()) {
            break;
        }
        run.push(word);
        at += word.len();
        if capital(word) {
            end = at;
        }
        at += 1;
    }
    let name = &line[..end];
    // A sentence goes on after them, in lowercase.
    let goes_on = line[end..].trim_start().starts_with(char::is_lowercase);
    // A person announced by a title is for the names to read.
    let titled = run
        .first()
        .is_some_and(|word| lexicon::is_civil_title(&places::key(word)));
    let proper = run.iter().any(|word| {
        word.split('-')
            .any(|part| capital(word) && standard_policy::own_word(part))
    });
    let commune = name.len() > 2 && places::known(&places::key(name)).is_some_and(|k| k.commune);
    (goes_on
        && !titled
        && !run
            .iter()
            .any(|word| standard_policy::labels_a_document(word))
        && (proper || commune))
        .then_some(name)
}

/// A line which opens with a postcode and its town.
fn postcode_line(line: &str) -> bool {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:(?:[A-Z]{1,2}[\p{Zs}]?-|(?:F|B|L|BE|CH|FR|LU|MC)[\p{Zs}])[\p{Zs}]?[0-9]{4,5}",
            r"|[0-9]{2}[\p{Zs}]?[0-9]{3})[\p{Zs}]+\p{Lu}",
        ))
        .expect("static postcode line")
    });
    CODE.is_match(line)
}

/// A label, an amount or a date, which is no part of an address even between a
/// street and a postcode.
fn a_field(line: &str) -> bool {
    static FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"[:€]|[0-9][.,][0-9]{2}\b|[0-9]{1,2}[/.][0-9]{1,2}[/.][0-9]{2,4}",
            r"|(?i)\b(?:janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre",
            r"|novembre|décembre)[\p{Zs}]+[0-9]{4}",
        ))
        .expect("static field")
    });
    FIELD.is_match(line)
}

/// What follows the line a street ends on: the lines which go on the address,
/// and one which may name a place with nothing to say so.
fn after_street(source: &str, street: ByteSpan) -> (Vec<ByteSpan>, Option<ByteSpan>) {
    static CELL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\t|\||[\p{Zs}]{2,}").expect("static cell"));
    let cell = |start: usize| {
        let line = source[start..].split('\n').next().unwrap_or_default();
        let indent = line.len() - line.trim_start().len();
        let written = &line[indent..];
        let written = &written[..CELL.find(written).map_or(written.len(), |c| c.start())];
        let written = written.trim_end();
        let span = ByteSpan {
            start: start + indent,
            end: start + indent + written.len(),
        };
        (!written.is_empty()).then_some((span, written))
    };
    let next_line = |from: usize| source[from..].find('\n').map(|at| from + at + 1);
    let mut hidden = Vec::new();
    let mut doubt = None;
    let mut at = next_line(street.end);
    while let Some(start) = at {
        let Some((span, written)) = cell(start) else {
            break;
        };
        at = next_line(start);
        let opening = head(written);
        let start_of_line = ByteSpan {
            start: span.start,
            end: span.start + opening.len(),
        };
        if address_line(opening) {
            hidden.push(start_of_line);
            continue;
        }
        // Between a street and a postcode, a line is part of the address.
        let mut below = at;
        let mut between = false;
        for _ in 0..2 {
            let Some((_, next)) = below.and_then(cell) else {
                break;
            };
            if postcode_line(next) {
                between = true;
                break;
            }
            if a_field(next) {
                break;
            }
            below = below.and_then(next_line);
        }
        if between && !a_field(written) {
            hidden.push(span);
            continue;
        }
        if doubt.is_some() {
            break;
        }
        if may_name_a_place(opening) {
            // A country may still follow the town.
            doubt = Some(start_of_line);
            continue;
        }
        // A town may open a sentence under a street which ends its line,
        // unless a postcode has already named it.
        let named = hidden
            .iter()
            .any(|line: &ByteSpan| postcode_line(&source[line.start..line.end]));
        let ends_line = source[street.end..].split('\n').next().is_some_and(|rest| {
            rest.trim_matches(|c: char| c.is_whitespace() || c == ',')
                .is_empty()
        });
        doubt = leading_place(opening)
            .filter(|_| ends_line && !named)
            .map(|name| ByteSpan {
                start: span.start,
                end: span.start + name.len(),
            });
        break;
    }
    (hidden, doubt)
}

/// Whether a street is cut by the break which ends `line`.
fn cut_street(line: &str) -> bool {
    line.split_whitespace().next_back().is_some_and(|last| {
        matches!(
            places::key(last).as_str(),
            "rue"
                | "avenue"
                | "boulevard"
                | "impasse"
                | "allee"
                | "chemin"
                | "route"
                | "place"
                | "quai"
                | "passage"
                | "cours"
                | "de"
                | "du"
                | "des"
                | "la"
                | "le"
                | "les"
                | "d"
        ) || line.ends_with(name_hyphen)
    })
}

#[derive(Default)]
pub(super) struct Hidden {
    /// Whole identifiers across their break, each to replace as its kind.
    pub whole: Vec<Detection>,
    /// What else was cut, one piece per line, to mask.
    pub pieces: Vec<ByteSpan>,
    /// Lines which may go on an address, to ask about.
    pub asked: Vec<ByteSpan>,
    /// Pieces of address lines which are no street and no postcode: hidden,
    /// and the user may leave them.
    pub lines: Vec<ByteSpan>,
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
    // Of a second reading only: see `second_reading`.
    passages: &[ByteSpan],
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
        // What was deliberately left in clear stays so. Words which only name
        // nobody were not: a line of an address still hides them.
        .chain(
            policy
                .kept
                .iter()
                .filter(|k| k.1 != super::clear::ClearReason::OrdinaryWords)
                .map(|k| k.0),
        )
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
    // A street takes the following lines only where they have the form of an
    // address: the words of the next line do not go on its name.
    let mut following = Vec::new();
    let mut asked = Vec::new();
    for span in &mut spans {
        let Some(written) = source.get(span.start..span.end) else {
            continue;
        };
        let mut lines = written.split_inclusive('\n');
        let first = lines.next().unwrap_or_default();
        let line = first.trim_end();
        if line.len() < written.len() && standard_policy::way_end(line).is_some() {
            // A name cut by the break takes the next line, no further.
            let second = lines.next().unwrap_or_default().trim_end();
            span.end = span.start
                + if cut_street(line) && !second.is_empty() {
                    first.len() + second.len()
                } else {
                    line.len()
                };
        }
    }
    let mut loose: Vec<ByteSpan> = Vec::new();
    let streets = policy
        .slots
        .iter()
        .filter(|s| s.kind == standard_policy::ValueKind::Street)
        .map(|s| s.span);
    for street in streets {
        let (lines, doubt) = after_street(source, street);
        loose.extend(lines.iter().filter(|line| {
            let written = &source[line.start..line.end];
            !postcode_line(written) && standard_policy::way_end(written).is_none()
        }));
        following.extend(lines);
        // Of a line already replaced in part, what is left is asked.
        if let Some(doubt) = doubt {
            asked.extend(
                standard_policy::around(source, doubt, &covered)
                    .into_iter()
                    .filter(|left| source[left.start..left.end].contains(char::is_alphabetic)),
            );
        }
    }
    // Two streets above one town ask for the same line.
    asked.sort_unstable();
    asked.dedup();
    spans.extend(following);
    // Over passages, a value which runs from one into the next is none: a
    // paragraph does not end a line.
    let within = |span: ByteSpan| {
        passages.is_empty()
            || passages
                .iter()
                .any(|p| p.start <= span.start && span.end <= p.end)
    };
    spans.retain(|&s| within(s));
    spans.retain(|s| {
        !asked
            .iter()
            .any(|d: &ByteSpan| d.start < s.end && s.start < d.end)
    });
    let mut pieces = Vec::new();
    let mut lines = Vec::new();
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
                if loose
                    .iter()
                    .any(|l| l.start <= left.start && left.end <= l.end)
                {
                    lines.push(left);
                } else {
                    pieces.push(left);
                }
                covered.push(left);
                covered.sort_unstable();
            }
        }
    }
    pieces.sort_unstable();
    lines.sort_unstable();
    Hidden {
        lines,
        whole,
        pieces,
        asked,
    }
}

fn at(row: &Detection, span: ByteSpan) -> Detection {
    Detection {
        span,
        ..row.clone()
    }
}
