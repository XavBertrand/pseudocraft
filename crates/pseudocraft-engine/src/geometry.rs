use crate::{Document, Mention, Span, mandates::intersects};

/// A full postal value may be tokenized as street, postcode, and locality.
/// Corroboration is the joint form, in source order, with two bounded
/// connectors. Keep the component readings; propose the whole value too.
pub(crate) fn postal_values(doc: &Document, mentions: &mut Vec<Mention>) {
    fn has(m: &Mention, labels: &[&str]) -> bool {
        matches!(m.categories.as_slice(), [c] if labels.contains(&c.as_str()))
    }
    let h = [' ', '\t', '\u{a0}', '\u{202f}'];
    let mut sorted: Vec<_> = mentions.iter().collect();
    sorted.sort_by_key(|m| m.span);
    let joined = sorted
        .windows(3)
        .filter_map(|s| {
            let [a, b, c] = s else { return None };
            if !has(a, &["address", "street_address"])
                || !has(b, &["postal_code", "postcode"])
                || !has(c, &["city", "location"])
                || a.span.end > b.span.start
                || b.span.end > c.span.start
            {
                return None;
            }
            let addr = doc.slice(a.span).ok()?;
            let code = doc.slice(b.span).ok()?;
            let place = doc.slice(c.span).ok()?;
            let from = doc.text().get(a.span.end..b.span.start)?;
            let to = doc.text().get(b.span.end..c.span.start)?;
            if !addr.starts_with(|c: char| c.is_ascii_digit())
                || addr.contains(['\n', '\r', ';', '|'])
                || !addr.chars().any(char::is_alphabetic)
                || code.len() != 5
                || !code.bytes().all(|c| c.is_ascii_digit())
                || !place.chars().any(char::is_alphabetic)
                || !place
                    .chars()
                    .all(|c| c.is_alphabetic() || h.contains(&c) || matches!(c, '-' | '\'' | '’'))
                || from.is_empty()
                || to.is_empty()
                || from.chars().count() > 5
                || to.chars().count() > 4
                || !(from.chars().all(|c| h.contains(&c))
                    || from
                        .trim_start_matches(h)
                        .strip_prefix(',')
                        .is_some_and(|s| s.chars().all(|c| h.contains(&c))))
                || !to.chars().all(|c| h.contains(&c))
            {
                return None;
            }
            let span = doc.span(a.span.start, c.span.end).ok()?;
            if sorted.iter().any(|m| {
                intersects(m.span, span) && !s.iter().any(|member| std::ptr::eq(*member, *m))
            }) {
                return None;
            }
            let mut m = (*a).clone();
            m.span = span;
            m.categories = vec!["address".into()];
            m.composed_value = Some([a.span, b.span, c.span]);
            m.evidence
                .extend(b.evidence.iter().chain(&c.evidence).copied());
            Some(m)
        })
        .collect::<Vec<_>>();
    mentions.extend(joined);
}

pub(crate) fn abbreviated_referent(doc: &Document, span: Span) -> bool {
    doc.slice(span).is_ok_and(|s| {
        s.split_whitespace().all(|word| {
            word.strip_suffix('.').is_some_and(|initial| {
                initial.chars().count() == 1 && initial.starts_with(char::is_uppercase)
            })
        })
    })
}
