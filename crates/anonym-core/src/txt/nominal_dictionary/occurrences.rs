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
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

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
    /// Initials written before or after the name, inside `span`.
    pub initials: Option<ByteSpan>,
}

/// Initials right before a name: "C. ", "É.", "J.-P. ", "J-P ".
static BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?:(?:\p{Lu}\p{M}*\.[\p{Zs}]?-?[\p{Zs}]?)*\p{Lu}\p{M}*\.[\p{Zs}]?",
        r"|\p{Lu}\p{M}*\.?-\p{Lu}\p{M}*\.?[\p{Zs}])$",
    ))
    .expect("fixed pattern")
});
/// Initials right after a name, "Vautrin C.", unless a capitalized word
/// follows: the letter then belongs to what comes next.
static AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\p{Zs}](?P<i>\p{Lu}\p{M}*\.(?:-\p{Lu}\p{M}*\.)*)").expect("fixed pattern")
});

/// The initials of the name at `span`. "M." alone is a civil title, never one.
fn initials(text: &str, span: ByteSpan) -> Option<ByteSpan> {
    let glued = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '@' | '_' | '/');
    let mut floor = span.start.saturating_sub(32);
    while !text.is_char_boundary(floor) {
        floor += 1;
    }
    if let Some(found) = BEFORE.find(&text[floor..span.start]) {
        let mut start = floor + found.start();
        if !text[..start].chars().next_back().is_some_and(glued) {
            // "M. C. Vautrin": the title stays outside.
            let title = |at: usize| {
                text[at..span.start]
                    .strip_prefix("M.")
                    .is_some_and(|rest| !rest.starts_with('-'))
            };
            if title(start) {
                start += 2;
                start += text[start..].len() - text[start..].trim_start().len();
            }
            let written = &text[start..span.start];
            // "S.A." is a company form.
            if !written.is_empty() && !written.starts_with("S.A.") {
                return Some(ByteSpan {
                    start,
                    end: span.start,
                });
            }
        }
    }
    let found = AFTER.captures(&text[span.end..])?;
    let written = found.name("i").expect("initials");
    let rest =
        text[span.end + written.end()..].trim_start_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    let next = rest.chars().next();
    (written.as_str() != "M." && !next.is_some_and(|c| c.is_alphanumeric() && !c.is_lowercase()))
        .then(|| ByteSpan {
            start: span.end + written.start(),
            end: span.end + written.end(),
        })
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

/// The names a hyphen cut at a line end, one occurrence each.
pub(in crate::txt) fn add_cut(
    text: &str,
    occurrences: &mut Vec<Occurrence>,
    cut: &[(ByteSpan, Vec<(ByteSpan, String)>)],
    keys: &BTreeMap<String, Status>,
    protected: &[ByteSpan],
) {
    let free = |s: ByteSpan| !protected.iter().any(|p| p.start < s.end && s.start < p.end);
    for (span, parts) in cut {
        // The user may have said that this is no name.
        if !free(*span) || !parts.iter().all(|(_, key)| keys.contains_key(key)) {
            continue;
        }
        let initials = initials(text, *span).filter(|&i| {
            free(i)
                && !occurrences
                    .iter()
                    .any(|o| o.span.start < i.end && i.start < o.span.end)
        });
        occurrences.push(Occurrence {
            span: initials.map_or(*span, |i| ByteSpan {
                start: span.start.min(i.start),
                end: span.end.max(i.end),
            }),
            parts: parts
                .iter()
                .map(|(span, key)| Part {
                    span: *span,
                    key: key.clone(),
                })
                .collect(),
            proven_compound: false,
            initials,
        });
    }
    occurrences.sort_by_key(|o| o.span);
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
            let floor = occurrences.last().map_or(0, |o| o.span.end);
            let initials = initials(text, span).filter(|i| {
                i.start >= floor && !protected.iter().any(|p| p.start < i.end && i.start < p.end)
            });
            occurrences.push(Occurrence {
                span: initials.map_or(span, |i| ByteSpan {
                    start: span.start.min(i.start),
                    end: span.end.max(i.end),
                }),
                parts,
                proven_compound,
                initials,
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
