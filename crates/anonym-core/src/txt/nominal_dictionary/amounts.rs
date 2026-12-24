//! What a model proposal is worth over numbers. An identifier never starts or
//! ends inside a number and holds no decimal amount. A proposal which does and
//! covers amounts only is no detection; with anything else it is asked about
//! whole numbers. Rules are never concerned.

use super::super::{Category, Detection, DetectionReport, DetectionSource};
use crate::txt::ByteSpan;
use regex::Regex;
use std::sync::LazyLock;

fn numbered(category: Category) -> bool {
    use Category::*;
    matches!(
        category,
        PhoneNumber | Siren | Siret | Nir | Iban | CreditCard | BankAccount | SensitiveData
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
    let (mut start, mut end) = (span.start, span.end);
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
    ByteSpan { start, end }
}

fn decimal(token: &str) -> bool {
    token.split_once(',').is_some_and(|(whole, part)| {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        digits(whole) && digits(part) && part.len() <= 4
    })
}

fn holds_a_decimal(surface: &str) -> bool {
    surface
        .split(|c: char| !c.is_ascii_digit() && c != ',')
        .any(decimal)
}

/// Amounts, rates and the marks between them, nothing else.
fn amounts_only(surface: &str) -> bool {
    let tokens: Vec<&str> = surface.split_whitespace().collect();
    holds_a_decimal(surface)
        && tokens.iter().enumerate().all(|(at, token)| {
            let value = token.trim_end_matches(['%', '€']);
            let next = tokens.get(at + 1);
            matches!(*token, "%" | "€" | "|" | ";" | "-" | "+")
                || decimal(value.trim_start_matches(['+', '-']))
                // The thousands of the amount which follows, or a rate.
                || (value.len() <= 3
                    && value.bytes().all(|b| b.is_ascii_digit())
                    && next.is_some_and(|next| {
                        *next == "%" || next.bytes().take_while(u8::is_ascii_digit).count() == 3
                    }))
        })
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
        .filter(|&c| !c.is_whitespace() && !matches!(c, '.' | '-' | '(' | ')'))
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

/// `report` as this route reads it, and the model's proposals of an invalid
/// form, which the user may leave in clear.
pub(super) fn read(
    text: &str,
    report: &DetectionReport,
    independent: &[ByteSpan],
) -> (DetectionReport, Vec<ByteSpan>) {
    let mut read = report.clone();
    let mut ill_formed = Vec::new();
    for list in [&mut read.entities, &mut read.identifier_reviews] {
        list.retain_mut(|row: &mut Detection| {
            if row.source != DetectionSource::Nemo
                || !numbered(row.category)
                || independent
                    .iter()
                    .any(|s| s.start < row.span.end && row.span.start < s.end)
            {
                return true;
            }
            let whole = whole_numbers(text, row.span);
            let surface = &text[whole.start..whole.end];
            if amounts_only(surface) {
                return false;
            }
            row.span = whole;
            if !well_formed(row.category, surface) {
                ill_formed.push(whole);
            }
            true
        });
        list.sort_by_key(Detection::span);
        list.dedup_by_key(|row| row.span);
    }
    (read, ill_formed)
}
