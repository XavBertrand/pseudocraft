//! Once the user has hidden a word, its plural is asked about: "apicultures"
//! after "apiculture". Never for a person, and never replaced without an answer.
use super::{
    super::{ByteSpan, surface::name_hyphen, surface::word},
    decisions::{Applied, Recategory},
    report::{Computed, review_row},
};
use std::collections::BTreeSet;

/// The words of a text, a hyphen compound being one.
fn words(text: &str) -> impl Iterator<Item = ByteSpan> {
    let base = text.as_ptr() as usize;
    text.split(|c: char| !(word(c) || name_hyphen(c)))
        .filter(|w| !w.is_empty())
        .map(move |w| {
            let start = w.as_ptr() as usize - base;
            ByteSpan {
                start,
                end: start + w.len(),
            }
        })
}

/// The plurals of what was hidden, where it is one word of four letters or more.
fn sought(text: &str, applied: &Applied) -> BTreeSet<String> {
    let said = applied
        .recategorized
        .iter()
        .filter(|(_, category)| *category != Recategory::Person)
        .map(|(span, _)| span)
        .chain(&applied.passages)
        .chain(&applied.values.places)
        .chain(&applied.values.organizations);
    said.filter_map(|span| {
        let written = text.get(span.start..span.end)?;
        // An article or an elision is not the word.
        let mut found = words(written)
            .map(|w| &written[w.start..w.end])
            .filter(|w| w.chars().count() > 1);
        let (only, None) = (found.next()?, found.next()) else {
            return None;
        };
        (only.chars().filter(|c| c.is_alphabetic()).count() >= 4).then(|| only.to_lowercase())
    })
    .flat_map(|one| [format!("{one}s"), format!("{one}x")])
    .collect()
}

pub(super) fn ask(text: &str, computed: &mut Computed, applied: &Applied) {
    let sought = sought(text, applied);
    if sought.is_empty() {
        return;
    }
    let overlap = |a: ByteSpan, b: ByteSpan| a.start < b.end && b.start < a.end;
    for span in words(text) {
        if !sought.contains(&text[span.start..span.end].to_lowercase()) {
            continue;
        }
        // Replaced or asked already, or left in clear by the user.
        let settled = computed
            .occurrences
            .iter()
            .map(|o| o.span)
            .chain(computed.policy.slots.iter().map(|s| s.span))
            .chain(computed.policy.masked.iter().copied())
            .chain(computed.standard.entities.iter().map(|d| d.span))
            .chain(computed.standard.identifier_reviews.iter().map(|d| d.span))
            .chain(computed.confirmed.iter().copied())
            .chain(computed.policy.user_kept.iter().map(|k| k.0))
            .chain(applied.left.iter().copied())
            .any(|other| overlap(other, span));
        if settled {
            continue;
        }
        computed.policy.kept.retain(|k| !overlap(k.0, span));
        computed.candidates.retain(|c| !overlap(c.span, span));
        computed.policy.uncertified.push(span);
        let standard = &mut computed.standard;
        standard.keepable_remainders.insert(span);
        standard.identifier_reviews.push(review_row(span));
        standard.identifier_reviews.sort_by_key(|d| d.span);
    }
}
