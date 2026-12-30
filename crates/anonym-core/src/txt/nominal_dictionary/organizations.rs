//! Organizations: a type word followed by a proper name, or a name the model
//! proposed. Only the proper name is replaced; the type word stays.
use super::{super::ByteSpan, clear, lexicon, places, tokens};
use crate::txt::surface::lexical_canonical;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

const TYPES: [&str; 26] = [
    "école",
    "collège",
    "lycée",
    "université",
    "crèche",
    "clinique",
    "hôpital",
    "cabinet",
    "étude",
    "société",
    "entreprise",
    "association",
    "club",
    "assurance",
    "mutuelle",
    "banque",
    "agence",
    "syndic",
    "ecole",
    "college",
    "foyer",
    "centre",
    "médiation",
    "régiment",
    "programme",
    "dispositif",
];
/// Legal forms are types only when written in capitals: "sa" is a possessive.
pub(super) const FORMS: [&str; 13] = [
    "SELARL", "SCP", "SELAS", "SARL", "SAS", "SA", "SCI", "EURL", "EHPAD", "CMP", "CMPP", "CHU",
    "CH",
];
const NATIONAL: [&str; 14] = [
    "caf",
    "cpam",
    "urssaf",
    "pole emploi",
    "france travail",
    "education nationale",
    "barreau",
    "securite sociale",
    "banque de france",
    "tresor public",
    "la poste",
    "assurance maladie",
    "france",
    "cpam de",
];
const PARTICLES: [&str; 9] = ["de", "des", "du", "d", "la", "le", "les", "et", "l"];

/// Whether a line opens with the label of a field: it then continues no line,
/// and what it says is no company and no town.
pub(super) fn opens_a_field(line: &str) -> bool {
    static FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?i:(?:(?:n[°º]|num[eé]ro|code)[\p{Zs}]*(?:de[\p{Zs}]+)?)?",
            r"(?:siret|siren|rcs|ape|naf|tva|iban|bic|nir|matricule|t[eé]l[eé]phone|t[eé]l\.?",
            r"|portable|fax|t[eé]l[eé]copie|courriel|e-?mail|emploi|fonction|poste|qualification",
            r"|coefficient|classification|cat[eé]gorie|[eé]chelon|niveau|statut|contrat",
            r"|convention(?:[\p{Zs}]+collective)?|nom|pr[eé]noms?|adresse|nationalit[eé]",
            r"|date(?:[\p{Zs}]+de[\p{Zs}]+naissance|[\p{Zs}]+d['’](?:embauche|entr[eé]e))?",
            r"|lieu[\p{Zs}]+de[\p{Zs}]+naissance|si[eè]ge(?:[\p{Zs}]+social)?|g[eé]rante?",
            r"|capital(?:[\p{Zs}]+social)?|salari[eé]e?|employ[eé]e?|employeur|objet|p[eé]riode",
            r"|service|r[eé]f[eé]rence|r[eé]f\.?|dossier|salaire|anciennet[eé]|horaire|dur[eé]e",
            r"|s[eé]curit[eé][\p{Zs}]+sociale|signature)",
            r"(?:[\p{Zs}]+(?:rh|du[\p{Zs}]+salari[eé]|intracommunautaire|professionnel))?)",
            r"[\p{Zs}]*(?:[:=]|n[°º]|[0-9]|\r?\n|$)",
        ))
        .expect("static field label")
    });
    FIELD.is_match(line.trim_start())
}

fn is_type(written: &str) -> bool {
    FORMS.contains(&written) || TYPES.contains(&lexical_canonical(written).as_str())
}

fn national(key: &str) -> bool {
    NATIONAL.contains(&key)
}

/// A word which may open or continue a proper name.
fn proper(written: &str) -> bool {
    let folded = lexical_canonical(written);
    tokens::upper_initial(written)
        && !lexicon::is_civil_title(&folded)
        && !lexicon::is_civil_title(&format!("{folded}."))
        && !is_type(written)
        && !clear::is_general(&folded)
}

fn gap_inside(gap: &str) -> bool {
    let trimmed = gap.trim_matches(|c| matches!(c, ' ' | '\u{a0}' | '\u{202f}'));
    places::joined(gap) || trimmed == "&"
}

/// The proper name starting at `words[from]`, or none.
fn name_from(text: &str, words: &[ByteSpan], from: usize) -> Option<ByteSpan> {
    let word = *words.get(from)?;
    let first = &text[word.start..word.end];
    // "Assurance chômage Zarvil": what the body insures is not its name.
    if lexicon::is_payslip_word(&lexical_canonical(first)) {
        let next = words.get(from + 1)?;
        let written = &text[next.start..next.end];
        return (gap_inside(&text[word.end..next.start]) && written.chars().count() > 1)
            .then(|| name_from(text, words, from + 1))
            .flatten();
    }
    // "La", "Le" may open a name; an article alone is not one.
    let article = matches!(first, "La" | "Le" | "Les");
    if !proper(first) || !article && lexicon::is_function_word(&lexical_canonical(first)) {
        return None;
    }
    let mut end = (!article).then_some(word.end);
    for at in from + 1..words.len().min(from + 6) {
        let previous = words[at - 1];
        let next = words[at];
        if !gap_inside(&text[previous.end..next.start]) {
            break;
        }
        let written = &text[next.start..next.end];
        // "N°" is the sign of a number, no word of a name.
        if text[next.end..].starts_with('°') {
            break;
        } else if proper(written) {
            end = Some(next.end);
        } else if !PARTICLES.contains(&lexical_canonical(written).as_str()) {
            break;
        }
    }
    end.map(|end| ByteSpan {
        start: word.start,
        end,
    })
}

/// Words between a type and its name: spaces, quotes or an opening mark only.
fn introduces(gap: &str) -> bool {
    !gap.is_empty()
        && gap
            .chars()
            .all(|c| matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '"' | '«' | '“'))
}

/// Between a type and its name, one line break is allowed, never a blank line.
fn reaches(gap: &str) -> bool {
    gap.matches('\n').count() <= 1 && introduces(&gap.replace("\r\n", " ").replace('\n', " "))
}

pub(super) struct Organizations {
    /// Proper names to replace, one key per organization.
    pub found: Vec<(ByteSpan, String)>,
    /// Bare common-word names: one question for every occurrence.
    pub asked: Vec<ByteSpan>,
    /// Written without capital and after no type word: possible misses.
    pub unwritten: Vec<ByteSpan>,
}

/// The name in capitals a few lowercase words after its type, as in
/// "cabinet dentaire ORVANE".
fn capitals_after(text: &str, words: &[ByteSpan], kind: usize) -> Option<ByteSpan> {
    for at in kind + 1..words.len().min(kind + 5) {
        if !introduces(&text[words[at - 1].end..words[at].start]) {
            return None;
        }
        let written = &text[words[at].start..words[at].end];
        if written.chars().any(char::is_lowercase) {
            if tokens::upper_initial(written)
                || lexicon::is_function_word(&lexical_canonical(written))
            {
                return None;
            }
            continue;
        }
        let name = name_from(text, words, at)?;
        let capitals = !text[name.start..name.end]
            .split(' ')
            .filter(|w| !PARTICLES.contains(w))
            .any(|w| w.chars().any(char::is_lowercase));
        return (at > kind + 1 && capitals).then_some(name);
    }
    None
}

/// `proposed` are the ranges the model calls organizations.
pub(super) fn find(
    text: &str,
    words: &[ByteSpan],
    proposed: &[ByteSpan],
    declared: &[ByteSpan],
) -> Organizations {
    let mut seeds = BTreeMap::<String, ByteSpan>::new();
    let mut add = |span: ByteSpan| {
        let key = places::key(&text[span.start..span.end]);
        if key.chars().count() >= 2 && !national(&key) && !places::is_country(&key) {
            seeds.entry(key).or_insert(span);
        }
    };
    for (at, word) in words.iter().enumerate() {
        if !is_type(&text[word.start..word.end]) {
            continue;
        }
        if let Some(next) = words.get(at + 1)
            && reaches(&text[word.end..next.start])
            && let Some(span) = name_from(text, words, at + 1)
            // A common word opening a line may simply open a sentence, and a
            // field label is no name.
            && !(text[word.end..next.start].contains('\n')
                && (lexicon::is_common_word(&lexical_canonical(&text[next.start..next.end]))
                    || opens_a_field(&text[next.start..])))
        {
            add(span);
        } else if let Some(span) = capitals_after(text, words, at) {
            add(span);
        }
    }
    for span in proposed {
        let from = words.partition_point(|w| w.end <= span.start);
        let inside: Vec<_> = (from..words.len())
            .take_while(|&i| words[i].start < span.end)
            .collect();
        // A row naming a type was handled above.
        if inside
            .iter()
            .any(|&i| is_type(&text[words[i].start..words[i].end]))
        {
            continue;
        }
        let Some(&first) = inside.iter().find(|&&i| {
            let written = &text[words[i].start..words[i].end];
            proper(written)
                && (!lexicon::is_common_word(&lexical_canonical(written))
                    || written.chars().all(|c| !c.is_lowercase()))
        }) else {
            continue;
        };
        if let Some(name) = name_from(text, words, first) {
            add(ByteSpan {
                start: name.start,
                end: name.end.min(span.end).max(words[first].end),
            });
        }
    }
    // What the user declared is one, whatever the word lists say.
    let declared: BTreeSet<String> = declared
        .iter()
        .filter_map(|&span| {
            text.get(span.start..span.end)
                .map(|s| (places::key(s), span))
        })
        .map(|(key, span)| {
            seeds.entry(key.clone()).or_insert(span);
            key
        })
        .collect();
    let mut result = Organizations {
        found: Vec::new(),
        asked: Vec::new(),
        unwritten: Vec::new(),
    };
    let mut taken = BTreeSet::new();
    // The longest names first, so that a shorter one cannot cut them.
    let mut keys: Vec<_> = seeds.keys().cloned().collect();
    keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
    // Only a word opening the key can open an occurrence.
    let heads: Vec<String> = words
        .iter()
        .map(|w| places::key(&text[w.start..w.end]))
        .collect();
    for key in keys {
        let count = key.split(' ').count();
        let asserted = declared.contains(&key);
        let ambiguous =
            !asserted && count == 1 && lexicon::is_common_word(&lexical_canonical(&key));
        for at in 0..words.len() {
            if heads[at].is_empty() || !key.starts_with(heads[at].as_str()) {
                continue;
            }
            let mut end = None;
            for last in at..words.len().min(at + count + 2) {
                if last > at && !gap_inside(&text[words[last - 1].end..words[last].start]) {
                    break;
                }
                if places::key(&text[words[at].start..words[last].end]) == key {
                    end = Some(words[last].end);
                    break;
                }
            }
            let Some(end) = end else { continue };
            let span = ByteSpan {
                start: words[at].start,
                end,
            };
            if taken
                .iter()
                .any(|t: &ByteSpan| t.start < span.end && span.start < t.end)
            {
                continue;
            }
            let typed = at > 0
                && is_type(&text[words[at - 1].start..words[at - 1].end])
                && reaches(&text[words[at - 1].end..span.start]);
            if !tokens::upper_initial(&text[span.start..span.end]) {
                if typed || asserted {
                    result.found.push((span, key.clone()));
                } else {
                    result.unwritten.push(span);
                }
            } else if ambiguous && !typed {
                result.asked.push(span);
            } else {
                result.found.push((span, key.clone()));
            }
            taken.insert(span);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        let mut spans = find(text, &tokens::words(text), &[], &[]).found;
        spans.sort();
        spans
            .into_iter()
            .map(|(s, _)| &text[s.start..s.end])
            .collect()
    }

    #[test]
    fn the_proper_name_after_a_type_is_found_everywhere() {
        for (text, expected) in [
            (
                "Au lycée Zarvil hier. Zarvil confirme.",
                vec!["Zarvil", "Zarvil"],
            ),
            ("La SELARL BQ-ZT écrit.", vec!["BQ-ZT"]),
            ("Son assurance VORTAL répond.", vec!["VORTAL"]),
            ("L'association Lueur Xamir agit.", vec!["Lueur Xamir"]),
            (
                "Le cabinet Durvane & Osmin plaide.",
                vec!["Durvane & Osmin"],
            ),
            (
                "Suivi au CMP Zarvil et au foyer Osmin.",
                vec!["Zarvil", "Osmin"],
            ),
            (
                "La médiation Xamir du 3e régiment Ortavel.",
                vec!["Xamir", "Ortavel"],
            ),
        ] {
            assert_eq!(found(text), expected, "{text}");
        }
    }

    #[test]
    fn ordinary_words_complements_and_national_bodies_are_not_names() {
        for text in [
            "Il entre au lycée militaire.",
            "Un collège privé voisin.",
            "Le cabinet médical ferme.",
            "Le collège de Pauline est loin.",
            "La société est en difficulté.",
            "Il dirige une société. Première difficulté.",
            "La société de transport a fermé.",
            "La CAF et la CPAM répondent. La banque de France aussi.",
            "Il a vu sa Zarvil.",
        ] {
            assert!(found(text).is_empty(), "{text}: {:?}", found(text));
        }
    }
}
