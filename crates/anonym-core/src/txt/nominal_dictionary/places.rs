//! Official place names. The list confirms what a context or the model
//! proposed; it never finds a place on its own.
use super::{super::ByteSpan, lexicon, tokens};
use crate::txt::surface::lexical_canonical;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

const COMMUNES: &str = include_str!("../../../data/places/communes.txt");
const DEPARTMENTS: &str = include_str!("../../../data/places/departments.tsv");
const REGIONS: &str = include_str!("../../../data/places/regions.txt");
const COUNTRIES: &str = include_str!("../../../data/places/countries.txt");

/// One key per name: case, accents, hyphens, spaces, apostrophes and the
/// Saint abbreviations do not make another place or organization.
pub(super) fn key(surface: &str) -> String {
    tokens::accent_key(&lexical_canonical(surface))
        .split(|c: char| !c.is_alphanumeric() && c != '&')
        .filter(|part| !part.is_empty())
        .map(|part| match part {
            "st" => "saint",
            "ste" => "sainte",
            "&" => "et",
            _ => part,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Copy, Default)]
pub(super) struct Known {
    pub commune: bool,
    pub department: bool,
    pub region: bool,
}

static PLACES: LazyLock<HashMap<String, Known>> = LazyLock::new(|| {
    let mut places = HashMap::<String, Known>::new();
    for name in COMMUNES.lines() {
        places.entry(key(name)).or_default().commune = true;
    }
    for name in DEPARTMENTS.lines().filter_map(|l| l.split_once('\t')) {
        places.entry(key(name.1)).or_default().department = true;
    }
    for name in REGIONS.lines() {
        places.entry(key(name)).or_default().region = true;
    }
    places
});
static COUNTRY: LazyLock<HashSet<String>> = LazyLock::new(|| COUNTRIES.lines().map(key).collect());

pub(super) fn known(key: &str) -> Option<Known> {
    PLACES.get(key).copied()
}
pub(super) fn is_country(key: &str) -> bool {
    COUNTRY.contains(key)
}

const PARTICLES: [&str; 12] = [
    "sur", "sous", "les", "lès", "la", "le", "de", "des", "du", "en", "aux", "d",
];

/// Whether two words may belong to one written name. A full stop only belongs
/// to the abbreviation "St.".
pub(super) fn together(text: &str, previous: ByteSpan, next: usize) -> bool {
    let gap = &text[previous.end..next];
    let abbreviated = matches!(
        lexical_canonical(&text[previous.start..previous.end]).as_str(),
        "st" | "ste"
    );
    // "Lot & Garonne", even cut by one line break.
    let ampersand = gap.trim() == "&" && gap.matches('\n').count() <= 1;
    // A hyphen which ends a line carries the word on.
    let hyphenated = gap
        .strip_prefix(crate::txt::surface::name_hyphen)
        .is_some_and(tokens::single_break);
    ampersand || hyphenated || joined(gap.strip_prefix('.').filter(|_| abbreviated).unwrap_or(gap))
}

pub(super) fn joined(inner: &str) -> bool {
    !inner.is_empty()
        && inner.chars().all(|c| {
            matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\'' | '’')
                || crate::txt::surface::name_hyphen(c)
        })
}

/// `together`, or the same name carried over one line break. Only for names
/// the lists confirm.
pub(super) fn carried(text: &str, previous: ByteSpan, next: usize) -> bool {
    together(text, previous, next) || tokens::single_break(&text[previous.end..next])
}

/// Where the name `word` belongs to begins when an elided "L'" opens it:
/// "L'Aigle", "L'ISLE-ADAM". The words read the article apart. With a small
/// "l" before an ordinary word, "à l'Hôpital" stays the building.
pub(super) fn opening(text: &str, word: ByteSpan) -> Option<usize> {
    if !tokens::upper_initial(&text[word.start..]) {
        return None;
    }
    let mut back = text[..word.start].char_indices().rev();
    if !matches!(back.next()?.1, '\'' | '’') {
        return None;
    }
    let (at, article) = back.next()?;
    if !matches!(article, 'l' | 'L') || back.next().is_some_and(|(_, c)| c.is_alphanumeric()) {
        return None;
    }
    let ordinary = lexicon::is_common_word(&lexical_canonical(&text[word.start..word.end]));
    (article == 'L' || !ordinary).then_some(at)
}

/// The word a name written at `offset` begins with, its article aside.
pub(super) fn word_at(text: &str, words: &[ByteSpan], offset: usize) -> Option<usize> {
    let at = words.partition_point(|w| w.start < offset);
    words
        .get(at)
        .filter(|&&w| w.start == offset || opening(text, w) == Some(offset))
        .map(|_| at)
}

/// The longest listed name starting at `words[from]`, which must be capitalized.
pub(super) fn listed_at(text: &str, words: &[ByteSpan], from: usize) -> Option<(ByteSpan, usize)> {
    let word = *words.get(from)?;
    if !tokens::upper_initial(&text[word.start..]) {
        return None;
    }
    let listed_from = |start: usize| {
        let mut best = None;
        for last in from..words.len().min(from + 9) {
            if last > from && !carried(text, words[last - 1], words[last].start) {
                break;
            }
            let span = ByteSpan {
                start,
                end: words[last].end,
            };
            if known(&key(&text[span.start..span.end])).is_some() {
                best = Some((span, last + 1));
            }
        }
        best
    };
    opening(text, word)
        .and_then(listed_from)
        .or_else(|| listed_from(word.start))
}

/// A name the context announces, listed or not: capitalized words and the
/// particles between them.
pub(super) fn written_at(text: &str, words: &[ByteSpan], from: usize) -> Option<ByteSpan> {
    let listed = listed_at(text, words, from).map(|(span, _)| span);
    let mut end = None;
    for (at, word) in words.iter().enumerate().skip(from).take(7) {
        if at > from && !together(text, words[at - 1], word.start) {
            break;
        }
        let surface = &text[word.start..word.end];
        let folded = lexical_canonical(surface);
        if tokens::upper_initial(surface) && folded != "cedex" && !lexicon::is_civil_title(&folded)
        {
            end = Some(word.end);
        } else if at == from || !PARTICLES.contains(&folded.as_str()) {
            break;
        }
    }
    // With its capital the article is part of an unlisted name too.
    let article = opening(text, words[from]).filter(|&at| text[at..].starts_with('L'));
    let run = end.map(|end| ByteSpan {
        start: article
            .or_else(|| listed.map(|span| span.start))
            .unwrap_or(words[from].start),
        end,
    });
    match (listed, run) {
        (Some(a), Some(b)) => Some(if b.end > a.end { b } else { a }),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_ignores_case_accents_separators_and_saint_abbreviations() {
        assert_eq!(key("ST-ÉTIENNE"), key("Saint Etienne"));
        assert_eq!(key("Ste Foy"), key("Sainte-Foy"));
        assert!(known(&key("Saint-Étienne")).is_some_and(|k| k.commune));
        assert!(known(&key("Finistère")).is_some_and(|k| k.department));
        assert!(known(&key("Bretagne")).is_some_and(|k| k.region));
        assert!(is_country(&key("France")) && !is_country(&key("Nantes")));
    }

    #[test]
    fn lists_are_complete_enough_and_small() {
        assert!(COMMUNES.lines().count() > 30_000);
        assert_eq!(DEPARTMENTS.lines().count(), 101);
        assert!(COMMUNES.len() < 600_000);
    }
}
