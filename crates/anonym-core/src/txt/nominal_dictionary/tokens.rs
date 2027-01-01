//! Words and dictionary keys. A key is the lexical canonical form (NFC, case
//! insensitive, accents kept); hyphen compounds stay one word with parts.
use super::{super::ByteSpan, lexicon};
use crate::txt::PAGE_NOTES;
use crate::txt::{
    nominal_context::horizontal,
    surface::{lexical_canonical, name_hyphen},
};
use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};
use unicode_segmentation::UnicodeSegmentation;

/// An apostrophe after one of these ends an elision, not a name.
const ELISIONS: [&str; 10] = [
    "c", "d", "j", "l", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu", "presqu",
];

pub(super) fn key(surface: &str) -> String {
    lexical_canonical(surface)
}

/// Only used to share a pseudonym base between accent variants of a key.
pub(super) fn accent_key(key: &str) -> String {
    key.nfd()
        .filter_map(|(c, _)| (!is_combining_mark(c)).then_some(c))
        .collect()
}

pub(super) fn apostrophe(c: char) -> bool {
    matches!(c, '\'' | '’')
}

pub(super) fn is_elision(prefix: &str) -> bool {
    ELISIONS.contains(&key(prefix).as_str())
}

pub(super) fn upper_initial(surface: &str) -> bool {
    surface.chars().next().is_some_and(char::is_uppercase)
}

/// Maximal runs of letters and digits, joined by inner hyphens and by inner
/// apostrophes that are not elisions. The words of a page note are no words of
/// the document: nothing about names ever reads them.
pub(super) fn words(text: &str) -> Vec<ByteSpan> {
    let letter = |g: &str| g.chars().next().is_some_and(char::is_alphanumeric);
    let graphemes: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
    let mut words = Vec::new();
    let mut start = None;
    for (i, &(offset, g)) in graphemes.iter().enumerate() {
        if letter(g) {
            start.get_or_insert(offset);
            continue;
        }
        let Some(from) = start else { continue };
        let inner = graphemes.get(i + 1).is_some_and(|&(_, next)| letter(next));
        let joins = g
            .chars()
            .next()
            .is_some_and(|c| name_hyphen(c) || (apostrophe(c) && !is_elision(&text[from..offset])));
        if inner && joins {
            continue;
        }
        // The elided article or preposition itself is not a word of interest.
        if !(g.chars().next().is_some_and(apostrophe) && is_elision(&text[from..offset])) {
            words.push(ByteSpan {
                start: from,
                end: offset,
            });
        }
        start = None;
    }
    if let Some(from) = start {
        words.push(ByteSpan {
            start: from,
            end: text.len(),
        });
    }
    let notes: Vec<_> = PAGE_NOTES
        .iter()
        .flat_map(|note| text.match_indices(note))
        .map(|(at, note)| at..at + note.len())
        .collect();
    if !notes.is_empty() {
        words.retain(|word| !notes.iter().any(|note| note.contains(&word.start)));
    }
    words
}

/// Hyphen parts of a compound word; empty for a simple word.
pub(super) fn parts(text: &str, word: ByteSpan) -> Vec<ByteSpan> {
    let surface = &text[word.start..word.end];
    if !surface.chars().any(name_hyphen) {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut from = word.start;
    for (offset, c) in surface.char_indices().filter(|&(_, c)| name_hyphen(c)) {
        parts.push(ByteSpan {
            start: from,
            end: word.start + offset,
        });
        from = word.start + offset + c.len_utf8();
    }
    parts.push(ByteSpan {
        start: from,
        end: word.end,
    });
    parts.retain(|part| part.start < part.end);
    parts
}

pub(super) fn only_horizontal(gap: &str) -> bool {
    !gap.is_empty() && gap.chars().all(horizontal)
}

/// Exactly one line break, with or without spaces around it: never a blank line.
pub(super) fn single_break(gap: &str) -> bool {
    gap.split_once('\n').is_some_and(|(before, after)| {
        let before = before.strip_suffix('\r').unwrap_or(before);
        before
            .chars()
            .chain(after.chars())
            .all(|c| horizontal(c) || c == '\t')
    })
}

/// The separator between two words of one written name: horizontal space,
/// optionally followed by an elided particle.
pub(super) fn name_gap(gap: &str) -> bool {
    only_horizontal(without_elision(gap))
}

/// `gap` without the elided particle which ends it.
pub(super) fn without_elision(gap: &str) -> &str {
    gap.strip_suffix(apostrophe)
        .and_then(|g| g.strip_suffix(['d', 'D']))
        .unwrap_or(gap)
}

/// End of the civil title starting at `word`, its abbreviation dot included.
pub(super) fn title_end(text: &str, word: ByteSpan) -> Option<usize> {
    let surface = &text[word.start..word.end];
    let title = key(surface);
    let dotted = text[word.end..].starts_with('.');
    // "me" is also a pronoun.
    if title == "me" && !upper_initial(surface) {
        return None;
    }
    if dotted && lexicon::is_civil_title(&format!("{title}.")) {
        return Some(word.end + 1);
    }
    lexicon::is_civil_title(&title).then_some(word.end + usize::from(dotted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surfaces(text: &str) -> Vec<&str> {
        words(text).iter().map(|w| &text[w.start..w.end]).collect()
    }

    #[test]
    fn elisions_stay_out_and_compounds_stay_whole() {
        assert_eq!(
            surfaces("Lettre d'Hervé, qu’Anne-Lise N'Diaye lira."),
            ["Lettre", "Hervé", "Anne-Lise", "N'Diaye", "lira"]
        );
        let text = "Anne-Lise";
        let parts: Vec<_> = parts(text, words(text)[0])
            .iter()
            .map(|p| &text[p.start..p.end])
            .collect();
        assert_eq!(parts, ["Anne", "Lise"]);
    }

    #[test]
    fn keys_keep_accents_and_the_accent_key_drops_them() {
        assert_eq!(key("HERVE\u{301}"), "hervé");
        assert_eq!(accent_key(&key("Hervé")), key("HERVE"));
        assert_ne!(key("Hervé"), key("Herve"));
    }

    #[test]
    fn civil_titles_include_their_dot_and_me_needs_a_capital() {
        let end = |text| title_end(text, words(text)[0]);
        assert_eq!(end("M. Xyzor"), Some(2));
        assert_eq!(end("Me Xyzor"), Some(2));
        assert_eq!(end("me dire"), None);
        assert_eq!(end("M Xyzor"), None);
        assert_eq!(end("Dr. Xyzor"), Some(3));
    }
}
