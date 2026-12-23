//! Every occurrence of the admitted keys. A hyphen compound is one occurrence:
//! a pseudonym glued to a hyphen could not be restored.
use super::{
    super::ByteSpan,
    admission::Status,
    lexicon,
    tokens::{self, apostrophe, key, upper_initial},
};
use crate::txt::{
    TxtError,
    surface::{multi_hits, name_hyphen, word},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::txt) struct Part {
    pub span: ByteSpan,
    pub key: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::txt) struct Occurrence {
    /// The whole written word or compound.
    pub span: ByteSpan,
    /// Its replaced name parts, in order. Other bytes of `span` are kept.
    pub parts: Vec<Part>,
    /// The compound itself is admitted without a question.
    pub proven_compound: bool,
}

/// `true` unless a letter, digit or non-elision apostrophe glues the left side.
fn open_left(text: &str, start: usize) -> bool {
    let before = &text[..start];
    match before.chars().next_back() {
        None => true,
        Some(c) if apostrophe(c) => {
            let head = &before[..before.len() - c.len_utf8()];
            let from = head
                .char_indices()
                .rev()
                .take_while(|&(_, c)| c.is_alphabetic())
                .last()
                .map_or(head.len(), |(at, _)| at);
            from == head.len() || tokens::is_elision(&head[from..])
        }
        Some(c) => !word(c),
    }
}

/// Grows a hit to the hyphen compound it belongs to.
fn compound(text: &str, hit: ByteSpan) -> ByteSpan {
    let letter = |c: char| word(c) && c != '_';
    let mut start = hit.start;
    loop {
        let mut before = text[..start].chars().rev();
        let Some(hyphen) = before.next().filter(|&c| name_hyphen(c)) else {
            break;
        };
        let head = &text[..start - hyphen.len_utf8()];
        let from = head.trim_end_matches(letter).len();
        if from == head.len() {
            break;
        }
        start = from;
    }
    let mut end = hit.end;
    loop {
        let mut after = text[end..].chars();
        let Some(hyphen) = after.next().filter(|&c| name_hyphen(c)) else {
            break;
        };
        let tail = &text[end + hyphen.len_utf8()..];
        let length = tail.len() - tail.trim_start_matches(letter).len();
        if length == 0 {
            break;
        }
        end += hyphen.len_utf8() + length;
    }
    ByteSpan { start, end }
}

/// `protected` holds the non-nominal detections: they always win.
pub(in crate::txt) fn find(
    text: &str,
    keys: &BTreeMap<String, Status>,
    protected: &[ByteSpan],
) -> Result<Vec<Occurrence>, TxtError> {
    let patterns: Vec<&str> = keys
        .keys()
        .map(String::as_str)
        .filter(|k| !k.chars().any(name_hyphen))
        .collect();
    let hits = multi_hits(text, &patterns, |span| {
        !text[span.end..].chars().next().is_some_and(word) && open_left(text, span.start)
    })?;
    let extents: BTreeSet<ByteSpan> = hits.iter().map(|&(hit, _)| compound(text, hit)).collect();
    let mut occurrences: Vec<Occurrence> = Vec::new();
    for span in extents {
        if !open_left(text, span.start)
            || text[span.end..].chars().next().is_some_and(word)
            || protected
                .iter()
                .any(|p| p.start < span.end && span.start < p.end)
            || occurrences.last().is_some_and(|o| span.start < o.span.end)
        {
            continue;
        }
        let whole = &text[span.start..span.end];
        let written = tokens::parts(text, span);
        let proven_compound = !written.is_empty()
            && matches!(
                keys.get(&key(whole)),
                Some(Status::Auto | Status::AutoHomograph)
            );
        let written = if written.is_empty() {
            vec![span]
        } else {
            written
        };
        let parts: Vec<Part> = written
            .into_iter()
            .filter_map(|part| {
                let surface = &text[part.start..part.end];
                let key = key(surface);
                // A lowercase common word stays ordinary prose.
                (keys.contains_key(&key)
                    && (upper_initial(surface) || !lexicon::is_common_word(&key)))
                .then_some(Part { span: part, key })
            })
            .collect();
        if !parts.is_empty() {
            occurrences.push(Occurrence {
                span,
                parts,
                proven_compound,
            });
        }
    }
    Ok(occurrences)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &[&str]) -> BTreeMap<String, Status> {
        names.iter().map(|n| (key(n), Status::Auto)).collect()
    }

    fn found<'a>(text: &'a str, keys: &BTreeMap<String, Status>) -> Vec<(&'a str, Vec<&'a str>)> {
        let surface = |s: ByteSpan| &text[s.start..s.end];
        find(text, keys, &[])
            .unwrap()
            .iter()
            .map(|o| {
                let parts = o.parts.iter().map(|p| surface(p.span)).collect();
                (surface(o.span), parts)
            })
            .collect()
    }

    #[test]
    fn case_and_elision_keep_the_elision_outside() {
        let text = "d'Hervé, qu’HERVÉ, jusqu'hervé, Hervé's ; O'Hervé et Hervéx non.";
        let surfaces: Vec<_> = found(text, &keys(&["Hervé"]))
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(surfaces, ["Hervé", "HERVÉ", "hervé", "Hervé"]);
    }

    #[test]
    fn a_compound_is_one_occurrence_with_its_admitted_parts() {
        let text = "Zyra-Qorvex, Zyra-Zentil et Saint-Zyra.";
        assert_eq!(
            found(text, &keys(&["Zyra", "Qorvex"])),
            [
                ("Zyra-Qorvex", vec!["Zyra", "Qorvex"]),
                ("Zyra-Zentil", vec!["Zyra"]),
                ("Saint-Zyra", vec!["Zyra"]),
            ]
        );
    }

    #[test]
    fn a_lowercase_common_word_stays_and_protections_win() {
        let text = "Rose a une rose. xyzor@example.invalid puis xyzor.";
        let mail = "xyzor@example.invalid";
        let at = text.find(mail).unwrap();
        let protected = [ByteSpan {
            start: at,
            end: at + mail.len(),
        }];
        let occurrences = find(text, &keys(&["Rose", "Xyzor"]), &protected).unwrap();
        assert_eq!(
            occurrences
                .iter()
                .map(|o| &text[o.span.start..o.span.end])
                .collect::<Vec<_>>(),
            ["Rose", "xyzor"]
        );
    }

    #[test]
    fn decomposed_source_matches_without_equating_accents() {
        let text = "Herve\u{301} et Herve.";
        assert_eq!(found(text, &keys(&["Hervé"])).len(), 1);
        assert_eq!(found(text, &keys(&["Hervé", "Herve"])).len(), 2);
    }
}
