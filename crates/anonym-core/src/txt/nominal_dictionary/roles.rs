//! Which reservoir each key draws from, and the pseudonym base it receives.
//! A role is never a question.
use super::{
    super::ByteSpan,
    admission::Admission,
    lexicon,
    tokens::{self, key},
    variants::{derive, related, typographic_key},
};
use crate::txt::surface::lexical_canonical;
use std::collections::{BTreeMap, BTreeSet};

/// INSEE share from which a given name is treated as one gender.
const GENDER_SHARE: f32 = 0.9;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(in crate::txt) enum Gender {
    Feminine,
    Masculine,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(in crate::txt) enum Role {
    Given(Gender),
    Surname,
    /// A real tie between given name and surname; the gender is kept.
    Ambivalent(Gender),
}

/// What the written names say about a key, counted occurrence by occurrence.
#[derive(Default)]
struct Votes {
    given: u32,
    surname: u32,
}

/// A word written in capitals, two letters or more: "HENRI".
fn upper_case(word: &str) -> bool {
    let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase())
}

/// The surname positions of a written name of two words or more, by general
/// rules in this order: a word in capitals against words which are not; a word
/// outside the given names against listed ones; otherwise the last word.
fn surname_flags(text: &str, name: &[(crate::txt::ByteSpan, Vec<String>)]) -> Vec<bool> {
    let upper: Vec<bool> = name
        .iter()
        .map(|(word, _)| upper_case(&text[word.start..word.end]))
        .collect();
    if upper.iter().any(|&u| u) && upper.iter().any(|&u| !u) {
        return upper;
    }
    let listed: Vec<bool> = name
        .iter()
        .map(|(_, keys)| keys.iter().all(|k| lexicon::female_share(k).is_some()))
        .collect();
    if listed.iter().any(|&l| l) && listed.iter().any(|&l| !l) {
        return listed.iter().map(|&l| !l).collect();
    }
    (0..name.len()).map(|i| i + 1 == name.len()).collect()
}

fn votes(text: &str, admission: &Admission) -> BTreeMap<String, Votes> {
    let mut found = BTreeMap::<String, Votes>::new();
    for seed in &admission.seeds {
        // Refused words (titles, legal terms) are not part of the written name.
        let name: Vec<(crate::txt::ByteSpan, Vec<String>)> = seed
            .words
            .iter()
            .filter_map(|&word| {
                let keys: Vec<String> = std::iter::once(word)
                    .chain(tokens::parts(text, word))
                    .map(|span| key(&text[span.start..span.end]))
                    .filter(|k| admission.keys.contains_key(k))
                    .collect();
                (!keys.is_empty()).then_some((word, keys))
            })
            .collect();
        let flags = match name.len() {
            0 => continue,
            // A single word written after a civil title is the surname.
            1 if seed.source == super::seeds::SeedSource::Title => vec![true],
            1 => continue,
            _ => surname_flags(text, &name),
        };
        for ((_, keys), surname) in name.iter().zip(flags) {
            for k in keys {
                let at = found.entry(k.clone()).or_default();
                if surname {
                    at.surname += 1;
                } else {
                    at.given += 1;
                }
            }
        }
    }
    found
}

/// Gender a civil title written just before the name states, if any.
fn civility(before: &str) -> Option<Gender> {
    let word = before
        .trim_end()
        .rsplit(char::is_whitespace)
        .next()
        .map(key)?;
    match word.as_str() {
        "m." | "monsieur" => Some(Gender::Masculine),
        "mme" | "madame" | "mlle" | "mademoiselle" => Some(Gender::Feminine),
        _ => None,
    }
}

fn gender(text: &str, key: &str, occurrences: &[ByteSpan]) -> Gender {
    match lexicon::female_share(key) {
        Some(share) if share >= GENDER_SHARE => Gender::Feminine,
        Some(share) if share <= 1.0 - GENDER_SHARE => Gender::Masculine,
        _ => {
            let stated: Vec<Gender> = occurrences
                .iter()
                .filter_map(|span| civility(&text[..span.start]))
                .collect();
            match stated.first() {
                Some(&first) if stated.iter().all(|&g| g == first) => first,
                _ => Gender::Unknown,
            }
        }
    }
}

/// `occurrences` lists the written spans of each key. A key outside the given
/// names is a surname. A listed one follows the votes of its written positions;
/// it is ambivalent only on a real tie, and keeps the gender it is known to have.
pub(super) fn roles(
    text: &str,
    admission: &Admission,
    occurrences: &BTreeMap<String, Vec<ByteSpan>>,
) -> BTreeMap<String, Role> {
    let votes = votes(text, admission);
    admission
        .keys
        .keys()
        .map(|k: &String| {
            let written = occurrences.get(k).map_or(&[][..], Vec::as_slice);
            let (given, surname) = votes.get(k).map_or((0, 0), |v| (v.given, v.surname));
            let role = if lexicon::female_share(k).is_none() {
                Role::Surname
            } else if given > surname || given == surname && given == 0 {
                Role::Given(gender(text, k, written))
            } else if surname > given {
                Role::Surname
            } else {
                Role::Ambivalent(gender(text, k, written))
            };
            (k.clone(), role)
        })
        .collect()
}

/// The pseudonym base of every new key. Keys attached to a root share its base
/// and render it with their own difference. `known` holds the bases already
/// bound, `reservoir` lists the pools of a role, used in order, `start` seeds
/// the walk through them, and `free` accepts a base whose canonical form
/// collides with nothing. A variant no base can render gets its own.
pub(in crate::txt) fn bases(
    roles: &BTreeMap<String, Role>,
    attached: &BTreeMap<String, String>,
    known: &BTreeMap<String, String>,
    reservoir: impl Fn(Role) -> [&'static [&'static str]; 3],
    start: impl Fn(&str) -> usize,
    free: impl Fn(&str) -> bool,
) -> Option<BTreeMap<String, String>> {
    let mut families = BTreeMap::<&str, Vec<&String>>::new();
    for k in roles.keys() {
        let root = attached.get(k).filter(|root| related(root, k));
        let members = families.entry(root.unwrap_or(k)).or_default();
        if root.is_some() {
            members.push(k);
        }
    }
    let mut taken = BTreeSet::new();
    let mut chosen = BTreeMap::new();
    let mut alone = Vec::new();
    let open = |base: &str, taken: &BTreeSet<String>| {
        let canonical = lexical_canonical(base);
        !taken.contains(&canonical) && free(&canonical)
    };
    let walk = |key: &str, role: Role| {
        let seed = start(&typographic_key(key));
        reservoir(role).into_iter().flat_map(move |pool| {
            let from = seed % pool.len().max(1);
            (0..pool.len()).map(move |i| pool[(from + i) % pool.len()])
        })
    };
    for (root, mut members) in families {
        if let Some(base) = known.get(root) {
            for k in members.into_iter().filter(|&k| !known.contains_key(k)) {
                match derive(base, root, k).filter(|value| open(value, &taken)) {
                    Some(value) => {
                        taken.insert(lexical_canonical(&value));
                        chosen.insert(k.clone(), value);
                    }
                    None => alone.push(k),
                }
            }
            continue;
        }
        // A root bound in no document but listed as a variant only.
        let Some(&role) = roles.get(root) else {
            alone.extend(members);
            continue;
        };
        loop {
            let found = walk(root, role).find_map(|base| {
                let mut values = vec![base.to_owned()];
                for k in &members {
                    values.push(derive(base, root, k)?);
                }
                let distinct: BTreeSet<_> =
                    values.iter().map(|v| lexical_canonical(v)).collect();
                (distinct.len() == values.len() && values.iter().all(|v| open(v, &taken)))
                    .then_some(values)
            });
            match found {
                Some(values) => {
                    let keys = std::iter::once(root).chain(members.iter().map(|k| k.as_str()));
                    for (k, value) in keys.zip(values) {
                        taken.insert(lexical_canonical(&value));
                        chosen.insert(k.to_owned(), value);
                    }
                    break;
                }
                // Give up sharing for one spelling at a time.
                None => alone.push(members.pop()?),
            }
        }
    }
    for k in alone {
        let base = walk(k, roles[k]).find(|base| open(base, &taken))?;
        taken.insert(lexical_canonical(base));
        chosen.insert(k.clone(), base.to_owned());
    }
    Some(chosen)
}

/// The same name without its diacritics, case kept.
pub(super) fn strip_accents(name: &str) -> String {
    use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};
    name.nfd()
        .filter_map(|(c, _)| (!is_combining_mark(c)).then_some(c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        super::admission::{Status, admit},
        super::seeds::tests::evidence,
        *,
    };

    fn role(text: &str, seen: &[(&str, f32)], name: &str) -> Role {
        let admission = admit(text, &evidence(text, seen), &[]).unwrap();
        roles(text, &admission, &BTreeMap::new())[&key(name)]
    }

    #[test]
    fn positions_in_written_names_choose_the_reservoir() {
        let text = "Pauline Xyzor a signé. M. Zentil répond.";
        assert_eq!(role(text, &[], "Pauline"), Role::Given(Gender::Feminine));
        // Outside the given names: a surname, with or without a position.
        assert_eq!(role(text, &[], "Xyzor"), Role::Surname);
        assert_eq!(role(text, &[], "Zentil"), Role::Surname);
    }

    #[test]
    fn a_word_in_capitals_is_the_surname_whatever_its_position() {
        // "HENRI" is a listed given name, written as the surname twice.
        let text = "Pauline HENRI signe. HENRI Pauline répond. Mme Pauline conteste.";
        let admission = admit(text, &evidence(text, &[]), &[]).unwrap();
        let map = roles(text, &admission, &BTreeMap::new());
        assert_eq!(map[&key("Henri")], Role::Surname);
        assert_eq!(map[&key("Pauline")], Role::Given(Gender::Feminine));
        // Capitals everywhere say nothing: positions decide.
        let text = "PAULINE XYZOR signe.";
        assert_eq!(role(text, &[("PAULINE XYZOR", 0.9)], "Pauline"), Role::Given(Gender::Feminine));
        assert_eq!(role(text, &[("PAULINE XYZOR", 0.9)], "Xyzor"), Role::Surname);
    }

    #[test]
    fn a_word_outside_the_given_names_makes_its_neighbour_a_given_name() {
        let text = "Qorvex Martin signe. M. Martin Xyzor répond.";
        let admission = admit(text, &evidence(text, &[("Qorvex Martin", 0.9)]), &[]).unwrap();
        let map = roles(text, &admission, &BTreeMap::new());
        assert_eq!(map[&key("Qorvex")], Role::Surname);
        // Given once after an unlisted surname, and once before another: both given.
        assert_eq!(map[&key("Martin")], Role::Given(Gender::Masculine));
    }

    #[test]
    fn an_unknown_word_alone_after_a_title_or_a_particle_is_a_surname() {
        for text in ["Mme Le Xxxx signe.", "Me Xxxx plaide.", "M. Xxxx répond."] {
            assert_eq!(role(text, &[], "Xxxx"), Role::Surname, "{text}");
        }
    }

    #[test]
    fn only_a_real_tie_is_ambivalent_and_it_keeps_the_known_gender() {
        // Martin: surname after "Pauline", given before "Xyzor": a tie.
        let text = "Mme Pauline Martin et Martin Xyzor signent.";
        let admission = admit(text, &evidence(text, &[]), &[]).unwrap();
        let map = roles(text, &admission, &BTreeMap::new());
        assert_eq!(map[&key("Martin")], Role::Ambivalent(Gender::Masculine));
        // A feminine given name written in both positions stays feminine.
        let text = "Mme Rose Pauline et Pauline Gaillard signent.";
        let admission = admit(text, &evidence(text, &[]), &[]).unwrap();
        let map = roles(text, &admission, &BTreeMap::new());
        assert_eq!(map[&key("Pauline")], Role::Ambivalent(Gender::Feminine));
    }

    #[test]
    fn a_family_takes_a_base_able_to_render_every_spelling() {
        const POOL: &[&str] = &["Martin", "Gérard", "Benoît"];
        let roles: BTreeMap<_, _> = [("hervé", Role::Ambivalent(Gender::Masculine)), ("herve", Role::Ambivalent(Gender::Masculine))]
            .map(|(k, r)| (k.to_owned(), r))
            .into();
        let attached: BTreeMap<_, _> = [("herve".to_owned(), "hervé".to_owned())].into();
        let choose = |free: fn(&str) -> bool| {
            let none = BTreeMap::new();
            bases(&roles, &attached, &none, |_| [POOL, &[], &[]], |_| 0, free)
        };
        let chosen = choose(|_| true).unwrap();
        assert_eq!((&*chosen["hervé"], &*chosen["herve"]), ("Gérard", "Gerard"));
        // A collision of either spelling moves both to another base.
        let chosen = choose(|word| word != "gerard").unwrap();
        assert_eq!((&*chosen["hervé"], &*chosen["herve"]), ("Benoît", "Benoit"));
        // No base renders both: the variant gets its own, nothing blocks.
        let chosen = choose(|word| word != "gerard" && word != "benoit").unwrap();
        assert_eq!((&*chosen["hervé"], &*chosen["herve"]), ("Martin", "Gérard"));
        assert!(choose(|_| false).is_none());
    }
}
