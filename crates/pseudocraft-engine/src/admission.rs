use crate::{Document, Mention, Span};

/// Recognize a self-contained heading like "Pièce AB-123". A generic
/// "repère", a phrase about an identity document, or prose in which the code
/// has another possible meaning does not establish a public exhibit number.
pub(crate) fn exhibit_heading(doc: &Document, mention: &Mention) -> bool {
    if !matches!(
        mention.categories.as_slice(),
        [category] if category == "sensitive_account_id" || category == "account_id"
    ) {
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
    let Some((series, number)) = value.split_once('-') else {
        return false;
    };
    (1..=4).contains(&series.len())
        && series.bytes().all(|c| c.is_ascii_uppercase())
        && (1..=4).contains(&number.len())
        && number.bytes().all(|c| c.is_ascii_digit())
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
