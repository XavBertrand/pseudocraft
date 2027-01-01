//! What a model proposal is worth over numbers. An identifier never starts or
//! ends inside a number and holds no decimal amount. A proposal which does and
//! covers amounts only is no detection; with anything else it is asked about
//! whole numbers. Rules are never concerned.

use super::super::{Category, Detection, DetectionReport, DetectionSource};
use crate::txt::ByteSpan;
use regex::Regex;
use std::sync::LazyLock;

/// The minus sign, and the dashes an OCR writes for it.
fn dash(c: char) -> bool {
    matches!(c, '-' | '‐' | '‑' | '–' | '—' | '−')
}

fn numbered(category: Category) -> bool {
    use Category::*;
    matches!(
        category,
        PhoneNumber
            | Siren
            | Siret
            | Nir
            | Iban
            | CreditCard
            | BankAccount
            | SensitiveData
            | Address
            | EmployeeId
    )
}

/// A digit, or the mark of a decimal between digits. Five digits after a comma
/// are another number, a postal code for one.
fn in_number(text: &[u8], at: usize) -> bool {
    let digit = |i: usize| text.get(i).is_some_and(u8::is_ascii_digit);
    digit(at)
        || (matches!(text.get(at), Some(b',' | b'.'))
            && at > 0
            && digit(at - 1)
            && digit(at + 1)
            && (at + 1..at + 6).any(|i| !digit(i)))
}

/// `span` widened to the whole numbers it touches, thousands included.
fn whole_numbers(text: &str, span: ByteSpan) -> ByteSpan {
    static BEFORE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^\d,.])(\d{1,3}(?:[  ]\d{3})*[  ])$").expect("pattern")
    });
    static HEAD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d{3}(?:[  ]\d{3})*,\d").expect("pattern"));
    static AFTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:[  ]\d{3})+,\d{1,4}").expect("pattern"));
    static TAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|[^\d,.])\d{1,3}(?:[  ]\d{3})*$").expect("pattern"));
    let bytes = text.as_bytes();
    // A proposal which stops in a space is read without it.
    let own = &text[span.start..span.end];
    let mut start = span.start + own.len() - own.trim_start().len();
    let mut end = span.start + own.trim_end().len();
    while start > 0 && in_number(bytes, start) && in_number(bytes, start - 1) {
        start -= 1;
    }
    while end < bytes.len() && in_number(bytes, end - 1) && in_number(bytes, end) {
        end += 1;
    }
    if HEAD.is_match(&text[start..])
        && let Some(found) = BEFORE.captures(&text[..start])
    {
        start = found.get(1).map_or(start, |m| m.start());
    }
    if TAIL.is_match(&text[..end])
        && let Some(found) = AFTER.find(&text[end..])
    {
        end += found.end();
    }
    ByteSpan {
        start: start.min(span.start),
        end: end.max(span.end),
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Thousands marked with a point, groups of three after the first.
fn pointed(whole: &str) -> bool {
    let mut groups = whole.split('.');
    groups
        .next()
        .is_some_and(|first| digits(first) && first.len() <= 3)
        && groups.all(|group| group.len() == 3 && digits(group))
}

/// A decimal amount or rate, its thousands marked or not.
fn decimal(token: &str) -> bool {
    token.split_once(',').is_some_and(|(whole, part)| {
        (digits(whole) || pointed(whole)) && digits(part) && part.len() <= 4
    })
}

fn holds_a_decimal(surface: &str) -> bool {
    surface
        .split(|c: char| !c.is_ascii_digit() && c != ',')
        .any(decimal)
}

/// A token as an amount is written, without what follows it.
fn written(token: &str) -> &str {
    let value = token.trim_end_matches(['%', '€']);
    // A minus is also written after the amount.
    value
        .strip_suffix(dash)
        .filter(|v| decimal(v))
        .unwrap_or(value)
        .trim_start_matches(|c| c == '+' || dash(c))
}

/// A number with one point and no comma, an amount or a rate beside a decimal.
fn single_point(value: &str) -> bool {
    value.matches('.').count() == 1 && pointed(value)
}

fn mark(token: &str) -> bool {
    matches!(token, "%" | "€" | "|" | ";" | "+")
        || token.chars().count() == 1 && token.chars().all(dash)
}

/// Whether the tokens of one line, from a group of thousands on, end with their
/// amount there, two groups at most before it.
fn thousands(tokens: &[&str]) -> bool {
    let group = |token: &str| token.len() == 3 && digits(token);
    let last = |token: &&str| {
        let value = written(token);
        decimal(value) && value.split([',', '.']).next().is_some_and(group)
    };
    tokens
        .first()
        .map(|t| written(t))
        .is_some_and(|t| t.len() <= 3 && digits(t))
        && (tokens.get(1).is_some_and(last)
            || (tokens.get(1).is_some_and(|t| group(t)) && tokens.get(2).is_some_and(last)))
}

/// Amounts, rates and the marks between them, nothing else.
fn amounts_only(surface: &str) -> bool {
    holds_a_decimal(surface)
        && !holds_an_identifier(surface)
        && surface.lines().all(|line| {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            tokens.iter().enumerate().all(|(at, token)| {
                let value = written(token);
                mark(token)
                    || decimal(value)
                    || single_point(value)
                    || thousands(&tokens[at..])
                    // A rate.
                    || (value.len() <= 3 && digits(value) && tokens.get(at + 1) == Some(&"%"))
            })
        })
}

/// Whether a line of `surface`, or what is left of it without its amounts,
/// reads as an identifier. A question too many is better than a number shown.
fn holds_an_identifier(surface: &str) -> bool {
    use Category::*;
    let reads = |part: &str| {
        let tokens: Vec<&str> = part.split_whitespace().filter(|t| !mark(t)).collect();
        // Numbers with one point each are the amounts themselves.
        !tokens.iter().all(|t| single_point(written(t))) && {
            let part = tokens.join(" ");
            [Siren, Siret, PhoneNumber, Nir, Iban, CreditCard]
                .into_iter()
                .any(|category| well_formed(category, &part))
        }
    };
    let without_amounts = |part: &str| {
        part.split_whitespace()
            .filter(|t| !decimal(written(t)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    reads(&without_amounts(surface))
        || surface
            .lines()
            .any(|line| reads(line) || reads(&without_amounts(line)))
}

/// Whether `surface` has the form of its category.
fn well_formed(category: Category, surface: &str) -> bool {
    use Category::*;
    static PHONE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:0\d{9}|\+\d{8,15}|00\d{8,15})$").expect("pattern"));
    static NIR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d{5}[\dAB]{2}\d{6}(?:\d{2})?$").expect("pattern"));
    static IBAN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z]{2}\d{2}[A-Za-z0-9]{10,30}$").expect("pattern"));
    let value: String = surface
        .chars()
        .filter(|&c| !c.is_whitespace() && !dash(c) && !matches!(c, '.' | '(' | ')'))
        .collect();
    let digits = |count: std::ops::RangeInclusive<usize>| {
        count.contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
    };
    match category {
        PhoneNumber => PHONE.is_match(&value),
        Siren => digits(9..=9),
        Siret => digits(14..=14),
        Nir => NIR.is_match(&value),
        Iban => IBAN.is_match(&value),
        CreditCard => digits(13..=19),
        BankAccount => {
            (8..=34).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric())
        }
        // What the model named and no generator reads: only an amount in it
        // shows that it is no identifier.
        SensitiveData => !holds_a_decimal(surface),
        _ => true,
    }
}

struct Row {
    detection: Detection,
    /// Whether it goes back to the identifier questions.
    asked: bool,
    /// What a model proposal covers once its numbers are whole, with each
    /// category which proposed some of it and the numbers it was proposed on.
    proposal: Option<(ByteSpan, Vec<(Category, ByteSpan)>)>,
}

fn overlap(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

/// Proposals apart from each other which meet in one number once it is whole
/// are one row, under a category which reads its own part as valid if any
/// does. `rows` are ordered and do not overlap.
fn merge(text: &str, rows: &mut Vec<Row>) {
    rows.dedup_by(|later, first| {
        let (Some((union, parts)), Some((covered, others))) =
            (&mut first.proposal, &later.proposal)
        else {
            return false;
        };
        if !overlap(*union, *covered) {
            return false;
        }
        union.end = union.end.max(covered.end);
        let valid =
            |&(category, at): &(Category, ByteSpan)| well_formed(category, &text[at.start..at.end]);
        if !parts.iter().any(valid) && others.iter().any(valid) {
            first.detection.category = later.detection.category;
        }
        parts.extend(others);
        first.asked &= later.asked;
        first.detection.span.end = later.detection.span.end;
        true
    });
}

/// Each proposal widened to its whole numbers, never over another row.
fn widen(text: &str, rows: &mut [Row]) {
    let mut end = 0;
    for at in 0..rows.len() {
        let own = rows[at].detection.span;
        if let Some((whole, _)) = rows[at].proposal {
            let next = rows
                .get(at + 1)
                .map_or(text.len(), |r| r.detection.span.start);
            let mut span = ByteSpan {
                start: whole.start.max(end.min(own.start)),
                end: whole.end.min(next.max(own.end)),
            };
            // A cut may fall in the spaces between thousands.
            let added = &text[span.start..own.start];
            span.start += added.len() - added.trim_start().len();
            let added = &text[own.end..span.end];
            span.end -= added.len() - added.trim_end().len();
            rows[at].detection.span = span;
        }
        end = rows[at].detection.span.end;
    }
}

/// `report` as this route reads it, and the model's proposals of an invalid
/// form, which the user may leave in clear.
pub(super) fn read(
    text: &str,
    report: &DetectionReport,
    independent: &[ByteSpan],
) -> (DetectionReport, Vec<ByteSpan>) {
    let mut rows = Vec::new();
    for (list, asked) in [
        (&report.entities, false),
        (&report.identifier_reviews, true),
    ] {
        for row in list {
            let proposed = row.source == DetectionSource::Nemo
                && numbered(row.category)
                && !independent.iter().any(|&s| overlap(s, row.span));
            let whole = proposed.then(|| whole_numbers(text, row.span));
            if whole.is_some_and(|w| amounts_only(&text[w.start..w.end])) {
                continue;
            }
            rows.push(Row {
                detection: row.clone(),
                asked,
                proposal: whole.map(|w| (w, vec![(row.category, w)])),
            });
        }
    }
    rows.sort_by_key(|row| (row.detection.span, row.asked));
    merge(text, &mut rows);
    widen(text, &mut rows);
    let mut read = report.clone();
    read.entities.clear();
    read.identifier_reviews.clear();
    let mut ill_formed = Vec::new();
    for row in rows {
        let span = row.detection.span;
        // Nothing is left in clear which any proposal reads as valid.
        if let Some((_, parts)) = row.proposal
            && !parts.iter().any(|&(category, at)| {
                [at, span]
                    .iter()
                    .any(|s| well_formed(category, &text[s.start..s.end]))
            })
        {
            ill_formed.push(span);
        }
        if row.asked {
            read.identifier_reviews.push(row.detection);
        } else {
            read.entities.push(row.detection);
        }
    }
    read.entities.dedup_by_key(|row| row.span);
    read.identifier_reviews.dedup_by_key(|row| row.span);
    (read, ill_formed)
}
