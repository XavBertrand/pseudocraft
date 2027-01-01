//! Other spellings of an admitted key: typography (accents, œ and æ) and
//! single letter typos. A variant shares its base's pseudonym and renders it
//! with the same difference, so each spelling restores exactly.
use super::{lexicon, tokens::accent_key};
use crate::txt::surface::lexical_canonical;
use std::collections::BTreeMap;

/// Shortest base a typo may be attached to automatically.
const TYPO_MIN_LENGTH: usize = 6;

/// Whether "de" elides before this word. A real "H" is taken as mute.
fn vocalic(word: &str) -> bool {
    typographic_key(&lexical_canonical(word)).starts_with(['a', 'e', 'i', 'o', 'u', 'y', 'h'])
}

/// How well a fictitious word can stand where the real one stood, without the
/// text around it being touched: 0 for the same family of first letter, 1 for
/// the other, 2 for a word starting with "H".
pub(in crate::txt) fn elision_rank(real: &str, fictitious: &str) -> u8 {
    if typographic_key(&lexical_canonical(fictitious)).starts_with('h') {
        2
    } else {
        u8::from(vocalic(real) != vocalic(fictitious))
    }
}

/// The word to read for elisions in place of `word`: a consonant when the text
/// writes a real "H" as one, "de Hugo" and never "d'Hugo".
pub(in crate::txt) fn heard<'a>(text: &str, word: &'a str) -> &'a str {
    let lower = word.to_lowercase();
    if !lower.starts_with('h') {
        return word;
    }
    let text = text.to_lowercase();
    let mut full = false;
    for (at, _) in text.match_indices(&lower) {
        let before = &text[..at];
        if text[at + lower.len()..].starts_with(char::is_alphabetic)
            || before.ends_with(char::is_alphabetic)
        {
            continue;
        }
        if before.ends_with(['\'', '’']) {
            return word;
        }
        full |= matches!(
            before.split_whitespace().next_back(),
            Some("de" | "que" | "le" | "la")
        );
    }
    if full { "b" } else { word }
}

pub(in crate::txt) fn typographic_key(key: &str) -> String {
    accent_key(key).replace('œ', "oe").replace('æ', "ae")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Edit {
    Insert(usize, char),
    Delete(usize),
    Substitute(usize, char),
}

/// The single edit turning `from` into `to`, if their distance is one.
fn edit(from: &[char], to: &[char]) -> Option<Edit> {
    if from == to {
        return None;
    }
    let shortest = from.len().min(to.len());
    let prefix = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let suffix = from
        .iter()
        .rev()
        .zip(to.iter().rev())
        .take(shortest - prefix)
        .take_while(|(a, b)| a == b)
        .count();
    let same = prefix + suffix;
    if from.len() == to.len() && same + 1 >= from.len() {
        Some(Edit::Substitute(prefix, to[prefix]))
    } else if to.len() == from.len() + 1 && same >= from.len() {
        Some(Edit::Insert(prefix, to[prefix]))
    } else if from.len() == to.len() + 1 && same >= to.len() {
        Some(Edit::Delete(prefix))
    } else {
        None
    }
}

fn accented(word: &str) -> bool {
    accent_key(word) != word
}

fn ligatured(word: &str) -> bool {
    word.contains(['œ', 'æ', 'Œ', 'Æ'])
}

/// Whether `member` can be rendered from a pseudonym of `root`.
pub(in crate::txt) fn related(root: &str, member: &str) -> bool {
    let chars = |k: &str| typographic_key(k).chars().collect::<Vec<_>>();
    let (from, to) = (chars(root), chars(member));
    from == to || edit(&from, &to).is_some()
}

/// The pseudonym of `member` when `root` is pseudonymized as `pseudonym`:
/// the typography `member` lacks is removed, then its typo is replayed at the
/// same relative position. `None` when that yields nothing distinct.
pub(in crate::txt) fn derive(pseudonym: &str, root: &str, member: &str) -> Option<String> {
    // Typography can only be removed, never invented.
    if (accented(member) && !accented(root)) || (ligatured(member) && !ligatured(root)) {
        return None;
    }
    let mut value = pseudonym.to_owned();
    if accented(root) && !accented(member) {
        value = super::roles::strip_accents(&value);
    }
    if ligatured(root) && !ligatured(member) {
        value = value
            .replace('œ', "oe")
            .replace('Œ', "Oe")
            .replace('æ', "ae")
            .replace('Æ', "Ae");
    }
    let chars = |k: &str| typographic_key(k).chars().collect::<Vec<_>>();
    let (from, to) = (chars(root), chars(member));
    if from != to {
        let mut out: Vec<char> = value.chars().collect();
        let (length, size) = (from.len(), out.len());
        if size == 0 {
            return None;
        }
        let relative = |at: usize| (at * size + length / 2) / length;
        match edit(&from, &to)? {
            Edit::Insert(at, c) => {
                let position = relative(at).min(size);
                // A doubled letter doubles the pseudonym's letter there.
                let doubled = from.get(at) == Some(&c) || at > 0 && from[at - 1] == c;
                let letter = if doubled {
                    out[position.saturating_sub(1)]
                        .to_lowercase()
                        .next()
                        .unwrap_or(c)
                } else {
                    c
                };
                out.insert(position, letter);
            }
            Edit::Delete(at) => {
                out.remove(relative(at).min(size - 1));
            }
            Edit::Substitute(at, c) => {
                let position = relative(at).min(size - 1);
                out[position] = if out[position].is_uppercase() {
                    c.to_uppercase().next().unwrap_or(c)
                } else {
                    c
                };
            }
        }
        value = out.into_iter().collect();
    }
    (value != pseudonym).then_some(value)
}

#[derive(Debug, Default)]
pub(super) struct Families {
    /// Variant key to the key whose pseudonym it shares.
    pub automatic: BTreeMap<String, String>,
    /// `(variant, base)` pairs left for the user to attach.
    pub near: Vec<(String, String)>,
}

struct Group<'a> {
    typographic: Vec<char>,
    /// The most typographically marked spelling comes first.
    members: Vec<&'a str>,
    count: usize,
}

fn listed(key: &str) -> bool {
    lexicon::female_share(key).is_some()
        || lexicon::is_common_word(key)
        || lexicon::is_function_word(key)
}

/// `counts` holds the occurrences of every admitted key.
pub(super) fn families(counts: &BTreeMap<String, usize>) -> Families {
    let mut spellings = BTreeMap::<String, Vec<&str>>::new();
    for key in counts.keys() {
        spellings.entry(typographic_key(key)).or_default().push(key);
    }
    let mut found = Families::default();
    let mut groups: Vec<Group> = spellings
        .into_iter()
        .map(|(typographic, mut members)| {
            members.sort_by_key(|&k| {
                let marks = usize::from(ligatured(k)) * 2 + usize::from(accented(k));
                (std::cmp::Reverse(marks), std::cmp::Reverse(counts[k]), k)
            });
            Group {
                typographic: typographic.chars().collect(),
                count: members.iter().map(|&k| counts[k]).sum(),
                members,
            }
        })
        .collect();
    // Frequent spellings first, so that a base is settled before its typos.
    groups.sort_by_key(|g| (std::cmp::Reverse(g.count), g.typographic.clone()));
    for group in &groups {
        for &member in &group.members[1..] {
            found
                .automatic
                .insert(member.to_owned(), group.members[0].to_owned());
        }
    }
    let neighbours: Vec<Vec<usize>> = groups
        .iter()
        .map(|group| {
            (0..groups.len())
                .filter(|&i| edit(&groups[i].typographic, &group.typographic).is_some())
                .collect()
        })
        .collect();
    let mut attached = vec![false; groups.len()];
    for (v, variant) in groups.iter().enumerate() {
        // Only a more frequent spelling can be a base: two rare typos of one
        // name do not hide each other.
        let mut frequent = neighbours[v]
            .iter()
            .copied()
            .filter(|&i| groups[i].count > variant.count);
        let (Some(b), None) = (frequent.next(), frequent.next()) else {
            continue;
        };
        let base = &groups[b];
        let typo = !attached[b]
            && base.typographic.len() >= TYPO_MIN_LENGTH
            && base.typographic.first() == variant.typographic.first()
            && variant.count <= 2.max(base.count / 5)
            && !variant.members.iter().any(|&k| listed(k))
            && !listed(&variant.typographic.iter().collect::<String>());
        if typo {
            attached[v] = true;
            for &member in &variant.members {
                found
                    .automatic
                    .insert(member.to_owned(), base.members[0].to_owned());
            }
        }
    }
    // Groups are sorted by frequency: the later one of a pair is the variant.
    for (v, variant) in groups.iter().enumerate() {
        for &b in neighbours[v].iter().filter(|&&b| b < v) {
            if found.automatic.get(variant.members[0]).map(String::as_str)
                != Some(groups[b].members[0])
            {
                found.near.push((
                    variant.members[0].to_owned(),
                    groups[b].members[0].to_owned(),
                ));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(rows: &[(&str, usize)]) -> Families {
        families(&rows.iter().map(|&(k, n)| (k.to_owned(), n)).collect())
    }

    #[test]
    fn typography_and_rare_typos_attach_to_their_base() {
        let found = of(&[("varnel", 9), ("varnell", 1), ("varnl", 2)]);
        assert_eq!(found.automatic["varnell"], "varnel");
        assert_eq!(found.automatic["varnl"], "varnel");
        let found = of(&[("schœnberg", 1), ("schoenberg", 4)]);
        assert_eq!(found.automatic["schoenberg"], "schœnberg");
        assert!(found.near.is_empty());
    }

    #[test]
    fn a_missing_condition_leaves_a_candidate_only() {
        for rows in [
            // Both frequent.
            vec![("dupont", 5), ("dupond", 5)],
            // A listed given name.
            vec![("martin", 9), ("marin", 1)],
            // Short base, then another initial.
            vec![("varne", 9), ("varnx", 1)],
            vec![("varnel", 9), ("tarnel", 1)],
            // Equal counts name no base.
            vec![("qorvex", 1), ("qorvexx", 1)],
        ] {
            let found = of(&rows);
            assert!(found.automatic.is_empty(), "{rows:?}");
            assert_eq!(found.near.len(), 1, "{rows:?}");
        }
        // Two rare typos of one name, one edit apart from each other.
        let found = of(&[("varnel", 9), ("varnex", 1), ("varnez", 1)]);
        assert_eq!(found.automatic.len(), 2);
        // One edit away from two bases.
        let found = of(&[("varnel", 9), ("varnol", 9), ("varnil", 1)]);
        assert!(found.automatic.is_empty());
    }

    #[test]
    fn a_pseudonym_carries_the_same_difference() {
        let derived = |root, member| derive("Gérard", root, member);
        assert_eq!(derived("hervé", "herve").as_deref(), Some("Gerard"));
        assert_eq!(derived("varnel", "varnell").as_deref(), Some("Gérardd"));
        assert_eq!(derived("varnel", "varnl").as_deref(), Some("Gérad"));
        assert_eq!(derived("varnel", "varnex").as_deref(), Some("Gérarx"));
        assert_eq!(
            derive("Lebœuf", "schœnberg", "schoenberg").as_deref(),
            Some("Leboeuf")
        );
        // Nothing to remove, or typography to invent: not reversible.
        assert_eq!(derive("Martin", "hervé", "herve"), None);
        assert_eq!(derive("Martin", "herve", "hervé"), None);
    }
}
