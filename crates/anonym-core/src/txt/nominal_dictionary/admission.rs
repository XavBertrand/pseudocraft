//! Which seeded keys become dictionary entries, which need one question, and
//! which capitalized words are only reported.
use super::{
    super::ByteSpan,
    lexicon, occurrences,
    seeds::{self, Seed, SeedSource},
    tokens::{self, key, upper_initial},
};
use crate::inference::nominal_evidence::NominalEvidence;
use crate::txt::{TxtError, identity::name_component, surface::name_hyphen};
use std::collections::{BTreeMap, BTreeSet};

const ADJACENCY_ROUNDS: usize = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(in crate::txt) enum Status {
    /// Replaced everywhere, lowercase included.
    Auto,
    /// A common word proven to be a name here: capitalized occurrences only.
    AutoHomograph,
    /// A common word only the model proposes: one question, pending by default.
    Ask,
}

#[derive(Debug)]
pub(super) struct Admission {
    pub keys: BTreeMap<String, Status>,
    /// Model-proposed keys refused by the lists.
    pub filtered: BTreeSet<String>,
    pub seeds: Vec<Seed>,
    /// Capitalized words outside every list and seed, shown as possible misses.
    pub candidates: Vec<ByteSpan>,
}

/// The first of `spans` that can be added as a name: every key it would create
/// is written somewhere the search replaces. A lowercase common word is prose,
/// so adding it would leave a key without any occurrence.
pub fn addable_occurrence(text: &str, spans: &[ByteSpan]) -> Result<Option<ByteSpan>, TxtError> {
    let words = tokens::words(text);
    for &span in spans {
        let seed = match seeds::added(text, &words, span) {
            Ok(seed) => seed,
            Err(TxtError::InvalidSpan) => continue,
            Err(error) => return Err(error),
        };
        let (keys, _) = classify(text, &[seed], &BTreeSet::new());
        let found = occurrences::find(text, &keys, &[])?;
        let written = |key: &String| found.iter().any(|o| o.parts.iter().any(|p| p.key == *key));
        if !keys.is_empty()
            && keys
                .keys()
                .filter(|k| !k.chars().any(name_hyphen))
                .all(written)
        {
            return Ok(Some(span));
        }
    }
    Ok(None)
}

/// A word and, for a hyphen compound, each of its parts.
fn entries(text: &str, word: ByteSpan) -> impl Iterator<Item = ByteSpan> {
    std::iter::once(word).chain(tokens::parts(text, word))
}

fn word_key(text: &str, word: ByteSpan) -> String {
    key(&text[word.start..word.end])
}

/// A title, also when the list only holds its dotted abbreviation.
pub(super) fn title_key(key: &str) -> bool {
    lexicon::is_civil_title(key) || lexicon::is_civil_title(&format!("{key}."))
}

pub(super) fn refused(key: &str) -> bool {
    title_key(key)
        || lexicon::is_particle(key)
        || lexicon::is_legal_stopword(key)
        || lexicon::is_function_word(key)
        || key.chars().filter(|c| c.is_alphabetic()).count() < 2
        || !name_component(key)
}

/// A pronoun elided before an ordinary word, as in "n'est". A name may begin
/// the same way, as "N'Diaye": only a lowercase word after the apostrophe
/// shows a pronoun.
fn elided_pronoun(written: &str) -> bool {
    let Some((pronoun, next)) = written.split_once(tokens::apostrophe) else {
        return false;
    };
    matches!(tokens::key(pronoun).as_str(), "m" | "n" | "s" | "t")
        && next.starts_with(char::is_lowercase)
        && (lexicon::is_function_word(&tokens::key(next))
            || lexicon::is_common_word(&tokens::key(next)))
}

/// "Saint" is a name of its own only after a title, with no other capitalized
/// word following: "M. Saint". Elsewhere it is part of a composed name, of a
/// town or of an address.
pub(super) fn titled_alone(text: &str, key: &str) -> bool {
    let words = tokens::words(text);
    words.windows(2).any(|pair| {
        let (title, word) = (pair[0], pair[1]);
        let surface = &text[word.start..word.end];
        if tokens::key(surface) != key || !upper_initial(surface) {
            return false;
        }
        let titled = tokens::title_end(text, title).is_some_and(|end| {
            end <= word.start && tokens::only_horizontal(&text[end..word.start])
        });
        let mut after = &text[word.end..];
        if key.len() < 4 {
            after = after.strip_prefix('.').unwrap_or(after);
        }
        let next = after.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
        titled && !next.starts_with(char::is_uppercase)
    })
}

fn classify(
    text: &str,
    seeds: &[Seed],
    written: &BTreeSet<String>,
) -> (BTreeMap<String, Status>, BTreeSet<String>) {
    // (deterministic, model proposed, added by the user)
    let mut proposed = BTreeMap::<String, (bool, bool, bool)>::new();
    for seed in seeds {
        for &word in &seed.words {
            for entry in entries(text, word) {
                if seed.source != SeedSource::Added && elided_pronoun(&text[entry.start..entry.end])
                {
                    continue;
                }
                let (proven, modelled, added) = proposed.entry(word_key(text, entry)).or_default();
                *added |= seed.source == SeedSource::Added;
                *proven |= seed.deterministic();
                *modelled |= seed.source == SeedSource::Model;
            }
        }
    }
    let mut keys = BTreeMap::new();
    let mut filtered = BTreeSet::new();
    for (key, (proven, modelled, added)) in proposed {
        // The user may add a listed legal word, never a title or particle.
        let barred = if added {
            title_key(&key) || lexicon::is_particle(&key) || !name_component(&key)
        } else {
            if lexicon::is_hagiographic(&key) {
                !titled_alone(text, &key)
            } else {
                refused(&key)
                    || !written.contains(&key)
                    || !proven && lexicon::is_payslip_word(&key)
            }
        };
        if barred {
            if modelled {
                filtered.insert(key);
            }
            continue;
        }
        let status = match (lexicon::is_common_word_as_written(&key), proven || added) {
            (false, _) => Status::Auto,
            // The user's own addition answers the question it would raise.
            (true, true) => Status::AutoHomograph,
            (true, false) => Status::Ask,
        };
        keys.insert(key, status);
    }
    (keys, filtered)
}

/// New names written right against an admitted one.
fn adjacent(text: &str, words: &[ByteSpan], keys: &BTreeMap<String, Status>) -> Vec<Seed> {
    let capital = |i: usize| upper_initial(&text[words[i].start..words[i].end]);
    let known = |i: usize| {
        capital(i)
            && entries(text, words[i]).any(|entry| {
                matches!(
                    keys.get(&word_key(text, entry)),
                    Some(Status::Auto | Status::AutoHomograph)
                )
            })
    };
    let fresh = |i: usize| {
        let key = word_key(text, words[i]);
        capital(i)
            && !known(i)
            && !keys.contains_key(&key)
            && !refused(&key)
            && !lexicon::is_common_word(&key)
            && tokens::title_end(text, words[i]).is_none()
    };
    let touching =
        |left: usize| tokens::only_horizontal(&text[words[left].end..words[left + 1].start]);
    let mut seeds = Vec::new();
    let mut i = 0;
    while i < words.len() {
        // The maximal written chain of admitted and new names.
        let mut end = i;
        let (mut anchored, mut new) = (false, false);
        while end < words.len() && (end == i || touching(end - 1)) && (known(end) || fresh(end)) {
            anchored |= known(end);
            new |= fresh(end);
            end += 1;
        }
        if anchored && new {
            seeds.push(Seed {
                words: words[i..end].to_vec(),
                source: SeedSource::Adjacent,
            });
        }
        i = end.max(i + 1);
    }
    seeds
}

pub(super) fn sentence_initial(text: &str, at: usize) -> bool {
    text[..at]
        .trim_end_matches(|c: char| {
            (c.is_whitespace() && c != '\n') || matches!(c, '"' | '«' | '(' | '-' | '•')
        })
        .chars()
        .next_back()
        .is_none_or(|c| matches!(c, '.' | '!' | '?' | ':' | '\n' | '\t'))
}

/// "Gaspard Juge": a surname which is also an office, right after a given name
/// the model reads as a person's. Only that writing is masked: elsewhere the
/// word is still the office.
pub(super) fn office_surnames(text: &str, seeds: &[Seed]) -> Vec<ByteSpan> {
    let model = seeds.iter().filter(|s| s.source == SeedSource::Model);
    model
        .flat_map(|seed| seed.words.windows(2))
        .filter(|pair| {
            let (given, office) = (pair[0], pair[1]);
            let written = &text[office.start..office.end];
            upper_initial(written)
                && super::clear::is_office(written)
                && seeds::given_name(text, given)
                && tokens::name_gap(&text[given.end..office.start])
        })
        .map(|pair| pair[1])
        .collect()
}

/// `added` lists the source ranges the user declared to be names.
pub(super) fn admit(
    text: &str,
    evidence: &NominalEvidence,
    added: &[ByteSpan],
) -> Result<Admission, TxtError> {
    let words = tokens::words(text);
    let written: BTreeSet<String> = words
        .iter()
        .flat_map(|&word| entries(text, word))
        .filter(|entry| upper_initial(&text[entry.start..entry.end]))
        .map(|entry| word_key(text, entry))
        .collect();
    let mut seeds = seeds::model(text, &words, evidence)?;
    seeds.extend(seeds::deterministic(text, &words));
    for &span in added {
        seeds.push(seeds::added(text, &words, span)?);
    }
    let (mut keys, mut filtered) = classify(text, &seeds, &written);
    for _ in 0..ADJACENCY_ROUNDS {
        let found = adjacent(text, &words, &keys);
        if found.is_empty() {
            break;
        }
        seeds.extend(found);
        (keys, filtered) = classify(text, &seeds, &written);
    }
    let candidates = words
        .iter()
        .copied()
        .filter(|&word| {
            let surface = &text[word.start..word.end];
            let key = key(surface);
            upper_initial(surface)
                && !sentence_initial(text, word.start)
                && !refused(&key)
                && !lexicon::is_common_word(&key)
                && !lexicon::is_payslip_word(&key)
                && !super::clear::is_body(surface)
                && !super::report::establishments::is_unit_acronym(text, word.start, surface)
                && entries(text, word).all(|e| !keys.contains_key(&word_key(text, e)))
        })
        .collect();
    Ok(Admission {
        keys,
        filtered,
        seeds,
        candidates,
    })
}

#[cfg(test)]
mod tests {
    use super::{super::seeds::tests::evidence, *};

    fn status(admission: &Admission, surface: &str) -> Option<Status> {
        admission.keys.get(&key(surface)).copied()
    }

    #[test]
    fn a_common_word_is_replaced_only_with_proof_and_asked_otherwise() {
        let text = "Mme Rose est là. La rose fane. Elle voit Pierre.";
        let seen = evidence(text, &[("Rose", 0.9), ("Pierre", 0.9)]);
        let admission = admit(text, &seen, &[]).unwrap();
        assert_eq!(status(&admission, "Rose"), Some(Status::AutoHomograph));
        assert_eq!(status(&admission, "Pierre"), Some(Status::Ask));
    }

    #[test]
    fn titles_particles_and_legal_words_never_become_keys() {
        let text = "Monsieur DE Xyzor saisit la Cour. De plus, le Conseil cite la Pièce du père.";
        let seen = evidence(
            text,
            &[
                ("Monsieur DE Xyzor", 0.9),
                ("Cour", 0.9),
                ("Conseil", 0.9),
                ("De plus", 0.9),
                ("père", 0.9),
            ],
        );
        let admission = admit(text, &seen, &[]).unwrap();
        assert_eq!(admission.keys.keys().collect::<Vec<_>>(), [&key("Xyzor")]);
        assert!(admission.filtered.contains("cour"));
        assert!(admission.filtered.contains("père"));
        assert!(!admission.keys.contains_key("de"));
    }

    #[test]
    fn adjacency_adds_the_neighbour_of_an_admitted_name() {
        let text = "Vu par Pauline Xyzor. Puis XYZOR Qorvex signe, avec Zentil.";
        let seen = evidence(text, &[("Pauline", 0.9)]);
        let admission = admit(text, &seen, &[]).unwrap();
        for name in ["Pauline", "Xyzor", "Qorvex"] {
            assert_eq!(status(&admission, name), Some(Status::Auto), "{name}");
        }
        assert_eq!(status(&admission, "Zentil"), None);
        assert_eq!(
            admission
                .candidates
                .iter()
                .map(|s| &text[s.start..s.end])
                .collect::<Vec<_>>(),
            ["Zentil"]
        );
    }

    #[test]
    fn a_compound_proposes_itself_and_its_parts() {
        let text = "Mme Zyra-Qorvex écrit.";
        let admission = admit(text, &NominalEvidence::default(), &[]).unwrap();
        for name in ["Zyra-Qorvex", "Zyra", "Qorvex"] {
            assert_eq!(status(&admission, name), Some(Status::Auto), "{name}");
        }
    }
}
