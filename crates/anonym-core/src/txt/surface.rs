use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization_alignments::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn canonical(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.graphemes(true).flat_map(fold_grapheme).collect()
}

pub(super) fn fold_grapheme(part: &str) -> impl Iterator<Item = char> + '_ {
    part.nfc()
        .map(|(c, _)| if c == '’' { '\'' } else { c })
        .flat_map(char::to_lowercase)
}

/// Canonicalization used by the lexical snapshot, including readers that
/// do not enable lexical detection. Never remove accent marks.
pub(super) fn lexical_canonical(surface:&str)->String{
    surface.graphemes(true).flat_map(lexical_fold_grapheme).collect()
}

pub(super) fn lexical_fold_grapheme(part:&str)->impl Iterator<Item=char>+'_ {
    fold_grapheme(part).map(|c| if name_hyphen(c) { '-' }
        else if super::nominal_context::horizontal(c) { ' ' } else { c })
}

pub(super) fn word(c: char) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w$").unwrap());
    WORD.is_match(c.encode_utf8(&mut [0; 4]))
}

pub(super) fn name_hyphen(ch: char) -> bool {
    matches!(ch, '-' | '\u{2010}' | '\u{2011}')
}

pub(super) fn boundary(text: &str, start: usize, end: usize, compound: bool) -> bool {
    let connected = |c| word(c) || (compound && (name_hyphen(c) || matches!(c, '’' | '\'')));
    !text[..start].chars().next_back().is_some_and(connected)
        && !text[end..].chars().next().is_some_and(connected)
}

// A hyphen between word characters joins a compound. A standalone dash and French
// elision apostrophes remain usable punctuation around an exact pseudonym.
pub(super) fn restoration_boundary(text: &str, start: usize, end: usize) -> bool {
    if !boundary(text, start, end, false) {
        return false;
    }
    let joined = |edge: Option<char>, neighbor: Option<char>| {
        edge.is_some_and(name_hyphen) && neighbor.is_some_and(word)
    };
    let mut prefix = text[..start].chars().rev();
    let mut suffix = text[end..].chars();
    !joined(prefix.next(), prefix.next()) && !joined(suffix.next(), suffix.next())
}
