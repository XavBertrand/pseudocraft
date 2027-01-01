//! Which reservoir each key draws from, and the pseudonym base it receives.
//! A role is never a question.
use super::{
    super::ByteSpan,
    admission::{Admission, title_key},
    lexicon,
    tokens::{self, key},
    variants::{derive, elision_rank, heard, related, typographic_key},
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

/// A capitalized particle which reads with the surname after it. It stays in
/// the text; only the surname is replaced, by one that reads with it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(in crate::txt) enum Particle {
    Le,
    La,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(in crate::txt) enum Role {
    Given(Gender),
    Surname,
    /// A surname mostly written right after a capitalized particle.
    Bound(Particle),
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

/// The votes of each key and the word spans of the written names of two words
/// or more: an occurrence outside all of them stands alone.
fn votes(text: &str, admission: &Admission) -> (BTreeMap<String, Votes>, Vec<ByteSpan>) {
    let mut found = BTreeMap::<String, Votes>::new();
    let mut multiword = Vec::new();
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
            _ => {
                multiword.extend(name.iter().map(|(word, _)| *word));
                surname_flags(text, &name)
            }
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
    (found, multiword)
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

/// A tie between given name and surname. A listed name of known gender written
/// mostly alone is a given name: occurrences alone with no civil title just
/// before it count for it, those right after a civil title ("Madame Xxxx")
/// count against it. Anything else stays ambivalent.
fn tie(text: &str, key_: &str, written: &[ByteSpan], multiword: &[ByteSpan]) -> Role {
    let known = lexicon::female_share(key_)
        .is_some_and(|share| share >= GENDER_SHARE || share <= 1.0 - GENDER_SHARE);
    let (mut bare, mut alone) = (0usize, 0usize);
    for span in written {
        if multiword
            .iter()
            .any(|w| w.start <= span.start && span.end <= w.end)
        {
            continue;
        }
        alone += 1;
        let before = text[..span.start].trim_end();
        let titled = before.len() < span.start
            && before
                .rsplit(char::is_whitespace)
                .next()
                .is_some_and(|word| title_key(&key(word)));
        bare += usize::from(!titled);
    }
    let gender = gender(text, key_, written);
    if known && bare * 2 > alone {
        Role::Given(gender)
    } else {
        Role::Ambivalent(gender)
    }
}

/// The capitalized particle written right before most occurrences, if any.
/// A lowercase "le" or "la" is an article and never counts.
fn bound(text: &str, written: &[ByteSpan]) -> Option<Particle> {
    let (mut le, mut la) = (0usize, 0usize);
    for span in written {
        let before = text[..span.start].trim_end_matches([' ', '\u{a0}', '\t']);
        // Only whitespace separates them: no hyphen, apostrophe or line break.
        if before.len() == text[..span.start].len() {
            continue;
        }
        let word_start = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_alphabetic())
            .last()
            .map_or(before.len(), |(i, _)| i);
        let word = &before[word_start..];
        if !word.chars().next().is_some_and(char::is_uppercase) {
            continue;
        }
        match key(word).as_str() {
            "le" => le += 1,
            "la" => la += 1,
            _ => {}
        }
    }
    let half = written.len();
    if le * 2 > half {
        Some(Particle::Le)
    } else if la * 2 > half {
        Some(Particle::La)
    } else {
        None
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
    let (votes, multiword) = votes(text, admission);
    admission
        .keys
        .keys()
        .map(|k: &String| {
            let written = occurrences.get(k).map_or(&[][..], Vec::as_slice);
            let (given, surname) = votes.get(k).map_or((0, 0), |v| (v.given, v.surname));
            let role = if lexicon::female_share(k).is_none() {
                bound(text, written).map_or(Role::Surname, Role::Bound)
            } else if given > surname || given == surname && given == 0 {
                Role::Given(gender(text, k, written))
            } else if surname > given {
                bound(text, written).map_or(Role::Surname, Role::Bound)
            } else {
                tie(text, k, written, &multiword)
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
/// Where a name stands among the candidates for `key`: by the elisions it
/// keeps, a given name in "M" last as its initial would read "Monsieur".
fn order(key: &str, name: &str, given: bool) -> u8 {
    if given && name.starts_with('M') {
        2
    } else {
        elision_rank(key, name)
    }
}

pub(in crate::txt) fn bases(
    text: &str,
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
    // Names which keep the elisions of the text come first, from both pools of
    // the role; the ligatured surnames stay the last resort.
    let turned = |pool: &'static [&'static str], seed: usize| {
        let from = seed % pool.len().max(1);
        (0..pool.len()).map(move |i| pool[(from + i) % pool.len()])
    };
    let walk = |key: &str, role: Role| {
        let seed = start(&typographic_key(key));
        let [pool, fallback, last] = reservoir(role);
        let key = heard(text, key).to_owned();
        // A given name in "M" comes last too: its initial would read "Monsieur".
        let given = matches!(role, Role::Given(_));
        (0..3)
            .flat_map(move |rank| {
                let key = key.clone();
                turned(pool, seed)
                    .chain(turned(fallback, seed))
                    .filter(move |name| order(&key, name, given) == rank)
            })
            .chain(turned(last, seed))
    };
    // Once every simple name of a role is taken, two of them make one more.
    let composed = |key: &str, role: Role| {
        let seed = start(&typographic_key(key));
        let [pool, fallback, _] = reservoir(role);
        let parts = if fallback.is_empty() { pool } else { fallback };
        walk(key, role).flat_map(move |first| {
            turned(parts, seed)
                .filter(move |second| *second != first)
                .map(move |second| format!("{first}-{second}"))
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
                let distinct: BTreeSet<_> = values.iter().map(|v| lexical_canonical(v)).collect();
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
                // Give up sharing for one spelling at a time, then the simple
                // names altogether.
                None => match members.pop() {
                    Some(member) => alone.push(member),
                    None => {
                        alone.extend(roles.get_key_value(root).map(|(k, _)| k));
                        break;
                    }
                },
            }
        }
    }
    for k in alone {
        let base = walk(k, roles[k])
            .map(str::to_owned)
            .chain(composed(k, roles[k]))
            .find(|base| open(base, &taken))?;
        taken.insert(lexical_canonical(&base));
        chosen.insert(k.clone(), base);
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
    use super::{super::admission::admit, super::seeds::tests::evidence, *};

    fn role(text: &str, seen: &[(&str, f32)], name: &str) -> Role {
        let admission = admit(text, &evidence(text, seen), &[]).unwrap();
        // The written spans of the word, as the occurrence finder reports them.
        let (lower, word) = (text.to_lowercase(), name.to_lowercase());
        assert_eq!(lower.len(), text.len());
        let spans: Vec<ByteSpan> = lower
            .match_indices(&word)
            .map(|(start, found)| ByteSpan {
                start,
                end: start + found.len(),
            })
            .collect();
        let written = BTreeMap::from([(key(name), spans)]);
        roles(text, &admission, &written)[&key(name)]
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
        assert_eq!(
            role(text, &[("PAULINE XYZOR", 0.9)], "Pauline"),
            Role::Given(Gender::Feminine)
        );
        assert_eq!(
            role(text, &[("PAULINE XYZOR", 0.9)], "Xyzor"),
            Role::Surname
        );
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
        for text in ["Me Xxxx plaide.", "M. Xxxx répond.", "M. le Xxxx répond."] {
            assert_eq!(role(text, &[], "Xxxx"), Role::Surname, "{text}");
        }
        // After a capitalized particle it is still a surname, drawn from a bound pool.
        assert_eq!(
            role("Mme Le Xxxx signe.", &[], "Xxxx"),
            Role::Bound(Particle::Le)
        );
    }

    #[test]
    fn a_surname_mostly_written_after_a_capitalized_particle_is_bound_to_it() {
        for text in [
            "Mme Le Xxxx signe.",
            "Mme LE XXXX signe.",
            "Mme Le Xxxx signe. Mme Le Xxxx répond. M. Xxxx.",
        ] {
            assert_eq!(role(text, &[], "Xxxx"), Role::Bound(Particle::Le), "{text}");
        }
        assert_eq!(
            role("Mme La Xxxx signe.", &[], "Xxxx"),
            Role::Bound(Particle::La)
        );
        // Half is not a majority.
        assert_eq!(
            role("Mme Le Xxxx signe. M. Xxxx répond.", &[], "Xxxx"),
            Role::Surname
        );
        // Not a majority: the plain reservoir.
        assert_eq!(
            role("Mme Le Xxxx signe. M. Xxxx et Mme Xxxx.", &[], "Xxxx"),
            Role::Surname
        );
        // An article is never a particle: lowercase, or not right before the name.
        for text in [
            "M. le Xxxx signe.",
            "Mme Xxxx signe. Le juge Xxxx statue.",
            "Le\nXxxx a signé. M. Xxxx.",
        ] {
            assert_eq!(role(text, &[], "Xxxx"), Role::Surname, "{text}");
        }
        assert_eq!(
            role("Le juge Xxxx statue.", &[("Xxxx", 0.9)], "Xxxx"),
            Role::Surname
        );
    }

    #[test]
    fn a_tie_goes_to_the_given_name_of_a_known_gender_written_mostly_alone() {
        // One position each way, then two bare occurrences alone.
        let text =
            "Mme Rose Pauline et Pauline Gaillard signent. Pauline répond. Pauline conteste.";
        let (admission, written) = {
            let admission = admit(text, &evidence(text, &[]), &[]).unwrap();
            let spans: Vec<ByteSpan> = text
                .match_indices("Pauline")
                .map(|(start, found)| ByteSpan {
                    start,
                    end: start + found.len(),
                })
                .collect();
            (admission, BTreeMap::from([(key("Pauline"), spans)]))
        };
        let map = roles(text, &admission, &written);
        assert_eq!(map[&key("Pauline")], Role::Given(Gender::Feminine));
        // The same tie, with the lone occurrences written right after "Madame".
        let text = "Mme Rose Pauline et Pauline Zentil et Pauline Qorvex et Pauline Xyzor signent. Madame Pauline répond. Madame Pauline conteste.";
        assert_eq!(
            role(text, &[], "Pauline"),
            Role::Ambivalent(Gender::Feminine)
        );
        // No tie: nothing changes, however many bare occurrences stand alone.
        let text =
            "Mme Rose Pauline et Mme Jeanne Pauline signent. Pauline répond. Pauline conteste.";
        assert_eq!(role(text, &[], "Pauline"), Role::Surname);
        // A name of unknown gender never takes this path.
        let text =
            "Mme Rose Camille et Camille Gaillard signent. Camille répond. Camille conteste.";
        assert!(matches!(
            role(text, &[], "Camille"),
            Role::Ambivalent(_) | Role::Given(_)
        ));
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
        let roles: BTreeMap<_, _> = [
            ("hervé", Role::Ambivalent(Gender::Masculine)),
            ("herve", Role::Ambivalent(Gender::Masculine)),
        ]
        .map(|(k, r)| (k.to_owned(), r))
        .into();
        let attached: BTreeMap<_, _> = [("herve".to_owned(), "hervé".to_owned())].into();
        let choose = |free: fn(&str) -> bool| {
            let none = BTreeMap::new();
            bases(
                "",
                &roles,
                &attached,
                &none,
                |_| [POOL, &[], &[]],
                |_| 0,
                free,
            )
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

    #[test]
    fn a_spent_reservoir_composes_names_before_it_gives_up() {
        const POOL: &[&str] = &["Arnal", "Brion", "Cazal"];
        let keys = [
            "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf",
        ];
        let roles: BTreeMap<_, _> = keys.map(|k| (k.to_owned(), Role::Surname)).into();
        let chosen = bases(
            "",
            &roles,
            &BTreeMap::new(),
            &BTreeMap::new(),
            |_| [POOL, &[], &[]],
            |_| 1,
            |_| true,
        )
        .unwrap();
        let distinct: BTreeSet<_> = chosen.values().collect();
        assert_eq!(distinct.len(), keys.len(), "{chosen:?}");
        let simple = chosen.values().filter(|v| !v.contains('-')).count();
        assert_eq!(simple, POOL.len(), "{chosen:?}");
        for value in chosen.values().filter(|v| v.contains('-')) {
            let (first, second) = value.split_once('-').unwrap();
            assert!(first != second && POOL.contains(&first) && POOL.contains(&second));
        }
    }
}
