use crate::{Document, Mention, Span};

/// Independent document cues; a code is not learned from detector outputs.
pub(crate) struct LegalContext<'a> {
    exhibit_codes: std::collections::BTreeSet<&'a str>,
}

impl<'a> LegalContext<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let exhibit_codes = text
            .lines()
            .filter_map(|line| {
                let (prefix, token) = line.trim().rsplit_once(char::is_whitespace)?;
                let prefix = prefix.trim_end().to_lowercase();
                (matches!(prefix.as_str(), "pièce" | "pièce n°" | "pièce nº")
                    && exhibit_code(token))
                .then_some(token)
            })
            .collect();
        Self { exhibit_codes }
    }

    pub(crate) fn is_exhibit_reference(&self, doc: &Document, span: Span) -> bool {
        let Ok(value) = doc.slice(span) else {
            return false;
        };
        if !self.exhibit_codes.contains(value) {
            return false;
        }
        let left = &doc.text()[..span.start];
        if !left.ends_with([' ', '\t', '\u{a0}', '\u{202f}'])
            || doc.text()[span.end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/'))
        {
            return false;
        }
        let Some(line) = left.rsplit('\n').next() else {
            return false;
        };
        let prefix: Vec<_> = line
            .split_whitespace()
            .rev()
            .take(3)
            .map(str::to_lowercase)
            .collect();
        // “Repère” or “cote” alone is too weak. The same code must be
        // declared as an exhibit in this text, without lexical propagation.
        matches!(
            prefix.first().map(String::as_str),
            Some("repère" | "cote" | "pièce")
        ) || matches!(prefix.as_slice(), [number, piece, ..]
                if matches!(number.as_str(), "n°" | "nº") && piece == "pièce")
    }
}

fn exhibit_code(value: &str) -> bool {
    let Some((series, number)) = value.split_once('-') else {
        return false;
    };
    (1..=4).contains(&series.len())
        && series.bytes().all(|c| c.is_ascii_uppercase())
        && (1..=4).contains(&number.len())
        && number.bytes().all(|c| c.is_ascii_digit())
}

pub(crate) fn possible_exhibit_category(mention: &Mention) -> bool {
    matches!(
        mention.categories.as_slice(),
        [category] if category == "sensitive_account_id" || category == "account_id"
    )
}

/// Recognize a self-contained heading like "Pièce AB-123". A generic
/// "repère", a phrase about an identity document, or prose in which the code
/// has another possible meaning does not establish a public exhibit number.
pub(crate) fn exhibit_heading(doc: &Document, mention: &Mention) -> bool {
    if !possible_exhibit_category(mention) {
        return false;
    }
    let Span { start, end } = mention.span;
    let prefix = doc.text()[..start]
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let suffix = doc.text()[end..].split('\n').next().unwrap_or_default();
    if !matches!(prefix.as_str(), "pièce" | "pièce n°" | "pièce nº") || !suffix.trim().is_empty()
    {
        return false;
    }
    let Ok(value) = doc.slice(mention.span) else {
        return false;
    };
    exhibit_code(value)
}

/// A short code explicitly designated as a department is not a postcode.
pub(crate) fn explicit_department_code(doc: &Document, mention: &Mention) -> bool {
    if !matches!(
        mention.categories.as_slice(),
        [category] if category == "postcode" || category == "postal_code"
            || category == "state" || category == "state_or_region"
    ) {
        return false;
    }
    let Span { start, end } = mention.span;
    let Some(prefix) = doc.text().get(..start) else {
        return false;
    };
    // Require the label on the same line and separated from the code.
    if !prefix.ends_with([' ', '\t', '\u{a0}', '\u{202f}']) {
        return false;
    }
    let label = prefix
        .rsplit('\n')
        .next()
        .and_then(|line| line.split_whitespace().next_back());
    if label.is_none_or(|word| word.to_lowercase() != "département") {
        return false;
    }
    if doc.text()[end..]
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '\u{200c}' | '\u{200d}'))
    {
        return false;
    }
    doc.slice(mention.span).is_ok_and(|code| {
        matches!(code, "2A" | "2B") || (code.len() == 2 && code.bytes().all(|c| c.is_ascii_digit()))
    })
}

/// Recover a single upper-case initial attached to an already admitted surname.
/// No lexical search or cross-occurrence identity inference is involved.
pub(crate) fn initial_before_surname(doc: &Document, surname: Span) -> Option<Span> {
    let value = doc.slice(surname).ok()?;
    // Require a coherent surname surface, without spaces, digits or trailing
    // punctuation. Accents, hyphens and internal apostrophes are legitimate.
    if !value.starts_with(char::is_uppercase)
        || !value.ends_with(char::is_alphabetic)
        || !value
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
    {
        return None;
    }
    let left = doc.text().get(..surname.start)?;
    let trimmed = left.trim_end_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    if trimmed.len() == left.len() {
        return None;
    }
    let after_initial = trimmed.strip_suffix('.')?;
    let (initial, ch) = after_initial.char_indices().next_back()?;
    if !ch.is_uppercase()
        || after_initial[..initial]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '\'' | '’'))
    {
        return None;
    }
    // The part being added must be exactly an initial, not a French civil title.
    if ch == 'M' {
        return None;
    }
    doc.span(initial, surname.end).ok()
}

/// A syntactically complete folio index is not a date merely because it
/// contains a slash. Require an explicit label and a plausible n/total.
pub(crate) fn explicit_folio_index(doc: &Document, mention: &Mention) -> bool {
    if !matches!(mention.categories.as_slice(), [c] if c == "date") {
        return false;
    }
    let Span { start, end } = mention.span;
    let left = &doc.text()[..start];
    if !left.ends_with([' ', '\t', '\u{a0}', '\u{202f}'])
        || left
            .rsplit('\n')
            .next()
            .and_then(|line| line.split_whitespace().next_back())
            .is_none_or(|word| !word.eq_ignore_ascii_case("folio"))
    {
        return false;
    }
    if doc.text()[end..].chars().next().is_some_and(|c| {
        c.is_alphanumeric() || matches!(c, '/' | '-' | '_' | '\u{200c}' | '\u{200d}')
    }) {
        return false;
    }
    let Some((number, total)) = doc.slice(mention.span).ok().and_then(|s| s.split_once('/')) else {
        return false;
    };
    let parse = |s: &str| {
        (s.len() <= 5 && s.bytes().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    matches!((parse(number), parse(total)), (Some(n), Some(t)) if 0 < n && n <= t)
}

/// Honor only the exact, published, independent e-mail recognition result.
/// A neural label, an alternative, or an overlapping span is not equivalent.
pub(crate) fn published_email_rule(
    mention: &Mention,
    native: &[crate::NativeEvidence<'_>],
) -> bool {
    matches!(mention.categories.as_slice(), [c] if c == "email")
        && mention.native_evidence.iter().any(|&i| {
            let row = &native[i];
            row.observation.span == mention.span
                && row.observation.source == crate::Source::Rule
                && row.observation.label.as_deref() == Some("email")
                && row.effective_label.as_deref() == Some("email")
                && row.source_instance.as_deref() == Some("nemo-anonymizer.email.v1")
                && row.admission == "fallback_protected"
                && row.arbitration == "published"
        })
}

/// Two competing boundaries for an inverted printed addressee. A geographic
/// reading of the first token is kept separately; the geometry step changes no category.
pub(crate) fn inverted_addressee(doc: &Document, left: Span, right: Span) -> Option<Span> {
    let source = doc.text();
    let gap = source.get(left.end..right.start)?;
    if gap.is_empty()
        || !gap
            .chars()
            .all(|c| matches!(c, ' ' | '\t' | '\u{a0}' | '\u{202f}'))
    {
        return None;
    }
    let surname = doc.slice(left).ok()?;
    let given = doc.slice(right).ok()?;
    if surname.split('-').count() < 2
        || !surname
            .split('-')
            .all(|part| !part.is_empty() && part.chars().all(char::is_uppercase))
        || !given.starts_with(char::is_uppercase)
        || !given.chars().skip(1).all(char::is_lowercase)
        || given.chars().count() < 2
    {
        return None;
    }
    let context = source.get(..left.start)?.rsplit('\n').next()?;
    let words: Vec<_> = context
        .split_whitespace()
        .rev()
        .take(2)
        .map(str::to_lowercase)
        .collect();
    if !matches!(words.as_slice(), [to, verb]
        if to == "à" && matches!(verb.as_str(), "transmis" | "transmise" | "remis" | "remise" |
            "adressé" | "adressée" | "notifié" | "notifiée"))
    {
        return None;
    }
    doc.span(left.start, right.end).ok()
}

/// Reclassify only an exactly bounded numeric card number backed by the pinned
/// independent card rule and a checksum. The source rule can be suppressed by
/// overlap; this uses it as corroboration, not as a second mention.
pub(crate) fn corroborated_payment_card(
    doc: &Document,
    mention: &Mention,
    native: &[crate::NativeEvidence<'_>],
) -> bool {
    if !matches!(mention.categories.as_slice(), [c] if c == "card_number") {
        return false;
    }
    let Ok(value) = doc.slice(mention.span) else {
        return false;
    };
    let mut digits = Vec::new();
    for byte in value.bytes() {
        if byte.is_ascii_digit() {
            digits.push(byte - b'0');
        } else if !matches!(byte, b' ' | b'-') {
            return false;
        }
    }
    if !(13..=19).contains(&digits.len()) || digits.iter().all(|n| *n == 0) {
        return false;
    }
    let sum: u32 = digits
        .into_iter()
        .rev()
        .enumerate()
        .map(|(i, n)| {
            let n = u32::from(n);
            if i % 2 == 0 {
                n
            } else {
                (n * 2) / 10 + (n * 2) % 10
            }
        })
        .sum();
    sum.is_multiple_of(10)
        && mention.native_evidence.iter().any(|&i| {
            let row = &native[i];
            row.observation.span == mention.span
                && row.observation.source == crate::Source::Rule
                && row.observation.label.as_deref() == Some("credit_debit_card")
                && row.effective_label.as_deref() == Some("credit_debit_card")
                && row.source_instance.as_deref() == Some("nemo-anonymizer.credit-debit-card.v1")
                && row.admission == "fallback_protected"
                && matches!(
                    row.arbitration.as_str(),
                    "published" | "suppressed_by_overlap"
                )
        })
}

/// Positive nominative syntax: a civil title followed by a plausible name.
/// An isolated title, role phrase, or joint clause is not a name. The title
/// itself is syntax and does not become part of the name's byte span.
pub(crate) fn titled_nominative(doc: &Document, span: Span) -> Option<Span> {
    let source = doc.slice(span).ok()?;
    let boundary = source.find([' ', '\t', '\u{a0}', '\u{202f}'])?;
    if !matches!(
        source[..boundary].to_lowercase().as_str(),
        "m." | "mme"
            | "mme."
            | "mlle"
            | "mlle."
            | "monsieur"
            | "madame"
            | "mademoiselle"
            | "me"
            | "me."
            | "maître"
    ) {
        return None;
    }
    let rest = source[boundary..].trim_start_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    if rest.contains(['\n', '\r']) {
        return None;
    }
    let tokens: Vec<_> = rest.split_whitespace().collect();
    if !(1..=5).contains(&tokens.len())
        || !tokens
            .first()
            .is_some_and(|p| p.starts_with(char::is_uppercase))
        || !tokens
            .last()
            .is_some_and(|p| p.starts_with(char::is_uppercase) && p.chars().count() > 1)
    {
        return None;
    }
    for token in tokens {
        if matches!(
            token,
            "de" | "du" | "des" | "d'" | "d’" | "le" | "la" | "van" | "von"
        ) {
            continue;
        }
        let base = token.strip_suffix('.').unwrap_or(token);
        let initial = base.len() < token.len() && base.chars().count() == 1;
        if !base.starts_with(char::is_uppercase)
            || (!initial && base != token)
            || !base
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
        {
            return None;
        }
    }
    doc.span(span.end - rest.len(), span.end).ok()
}

/// Positive textual proof for a raw proposal: an explicit signature cue or
/// a strictly parsed civil title, plus a multi-part nominative shape.
/// The raw score is never consulted and a textual cue alone does not search.
pub(crate) fn nominal_document_corroboration(doc: &Document, span: Span) -> Option<Span> {
    let source = doc.slice(span).ok()?;
    if source.contains(['\n', '\r']) {
        return None;
    }
    let titled = titled_nominative(doc, span);
    let known = titled.unwrap_or(span);
    let label = doc.slice(known).ok()?;
    let tokens: Vec<_> = label.split_whitespace().collect();
    let mut significant = 0;
    for token in &tokens {
        if matches!(*token, "de" | "du" | "des" | "d'" | "d’" | "van" | "von") {
            continue;
        }
        let base = token.strip_suffix('.').unwrap_or(token);
        if !base.starts_with(char::is_uppercase)
            || !base
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
            || (base != *token && base.chars().count() != 1)
        {
            return None;
        }
        significant += 1;
    }
    if !(2..=4).contains(&significant)
        || !tokens
            .last()
            .is_some_and(|last| last.chars().count() > 2 && !last.ends_with('.'))
    {
        return None;
    }
    if titled.is_some() {
        return Some(known);
    }
    let context = doc.text().get(..span.start)?.rsplit('\n').next()?;
    let words: Vec<_> = context
        .split_whitespace()
        .rev()
        .take(2)
        .map(str::to_lowercase)
        .collect();
    let positive = matches!(words.as_slice(), [detail, role]
        if (role == "signature" && matches!(detail.as_str(), "de" | "réduite" | "abrégée" | "manuscrite"))
            || (detail == "par" && matches!(role.as_str(), "signé" | "signée")));
    positive.then_some(known)
}
