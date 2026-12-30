#[cfg(feature = "nominal-dictionary")]
use crate::txt::Origin;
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
pub(super) fn lexical_canonical(surface: &str) -> String {
    surface
        .graphemes(true)
        .flat_map(lexical_fold_grapheme)
        .collect()
}

pub(super) fn lexical_fold_grapheme(part: &str) -> impl Iterator<Item = char> + '_ {
    fold_grapheme(part).map(|c| {
        if name_hyphen(c) {
            '-'
        } else if super::nominal_context::horizontal(c) {
            ' '
        } else {
            c
        }
    })
}

/// One Unicode-aware multi-pattern pass over lexically folded text. A hit can
/// only start and end at a whole source grapheme; `accept` applies the caller's
/// boundaries. Two different accent sequences are never equated.
#[cfg(feature = "nominal-dictionary")]
pub(super) fn multi_hits(
    text: &str,
    patterns: &[&str],
    accept: impl Fn(super::ByteSpan) -> bool,
) -> Result<Vec<(super::ByteSpan, usize)>, super::TxtError> {
    use super::{ByteSpan, TxtError};
    if patterns.is_empty() {
        return Ok(vec![]);
    }
    let mut folded = String::new();
    let mut alignment = Vec::new();
    for (offset, g) in text.grapheme_indices(true) {
        alignment.push((folded.len(), offset));
        folded.extend(lexical_fold_grapheme(g));
    }
    alignment.push((folded.len(), text.len()));
    let source = |at| {
        alignment
            .binary_search_by_key(&at, |&(f, _)| f)
            .ok()
            .map(|idx| alignment[idx].1)
    };
    let dict = aho_corasick::AhoCorasick::new(patterns)
        .map_err(|_| TxtError::IntegrityAt(Origin::Matcher))?;
    let mut hits = Vec::new();
    for found in dict.find_overlapping_iter(&folded) {
        if let (Some(start), Some(end)) = (source(found.start()), source(found.end())) {
            let span = ByteSpan { start, end };
            if accept(span) {
                hits.push((span, found.pattern().as_usize()));
            }
        }
        // Never silently truncate a plan or expose a partial result. The
        // linear envelope covers the repository's existing document limits
        // while rejecting pathological pattern explosions.
        if hits.len() > text.len() {
            return Err(TxtError::IntegrityAt(Origin::MatchCount));
        }
    }
    hits.sort_unstable_by_key(|(span, k)| (span.start, std::cmp::Reverse(span.end), *k));
    Ok(hits)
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

/// A writing without the line breaks which cut it: a hyphen before a lowercase
/// letter only cut the word, one before a capital belongs to the name.
#[cfg(feature = "nominal-dictionary")]
pub(super) fn unbroken(surface: &str) -> std::borrow::Cow<'_, str> {
    static CUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(\p{Pd}|\u{AD})[\s&&[^\r\n]]*\r?\n\s*(\p{L})").expect("fixed pattern")
    });
    CUT.replace_all(surface, |found: &regex::Captures<'_>| {
        if found[2].chars().all(char::is_lowercase) {
            found[2].to_owned()
        } else {
            format!("{}{}", &found[1], &found[2])
        }
    })
}
