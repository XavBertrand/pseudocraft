//! Reservoirs and emission rules shared by the component pseudonyms.
use super::{Category, Dictionary, Key, canonical};
use crate::txt::surface::lexical_canonical;

/// Surnames spelled with a ligature, so that a spelling without it can differ.
#[cfg(feature = "nominal-dictionary")]
pub(super) const LIGATURE_NAMES: &[&str] = &[
    "Lebœuf",
    "Cœuret",
    "Bœglin",
    "Belœil",
    "Mainsœur",
    "Lebœuvre",
];

/// Names borne both as given names and as surnames, for a nominal dictionary key
/// whose role the document leaves open. The historical mixed and epicene pools
/// keep serving the lexical component profiles unchanged.
#[cfg(feature = "nominal-dictionary")]
pub(super) const AMBIVALENT_NAMES: &[&str] = &[
    "Alexandre",
    "André",
    "Armand",
    "Arnaud",
    "Benoît",
    "Bernard",
    "Clément",
    "Colin",
    "Daniel",
    "David",
    "Denis",
    "François",
    "Gérard",
    "Georges",
    "Germain",
    "Gilbert",
    "Gilles",
    "Guillaume",
    "Henri",
    "Hubert",
    "Jacob",
    "Jérôme",
    "Julien",
    "Lambert",
    "Laurent",
    "Louis",
    "Lucas",
    "Martin",
    "Mathieu",
    "Maurice",
    "Michel",
    "Nicolas",
    "Noël",
    "Olivier",
    "Paul",
    "Philippe",
    "Raymond",
    "Rémy",
    "René",
    "Richard",
    "Robert",
    "Roger",
    "Simon",
    "Thomas",
    "Vincent",
];

/// The fictitious names of the names review alone, far more numerous than
/// those of the other engines, so that a long case never runs out. Built by
/// `tools/names-lexicon/build.py`; sources in `data/names/LICENSES.md`.
#[cfg(feature = "nominal-dictionary")]
pub(super) mod review {
    use std::sync::LazyLock;

    const SURNAME_LIST: &str = include_str!("../../../data/names/pseudonym_surnames.txt");
    const GIVEN_LIST: &str = include_str!("../../../data/names/pseudonym_given.tsv");

    fn given(gender: &str) -> Vec<&'static str> {
        GIVEN_LIST
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(_, tag)| *tag == gender)
            .map(|(name, _)| name)
            .collect()
    }

    pub(in crate::txt::pseudonyms) static SURNAMES: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| SURNAME_LIST.lines().collect());
    pub(in crate::txt::pseudonyms) static FEMININE: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| given("f"));
    pub(in crate::txt::pseudonyms) static MASCULINE: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| given("m"));
    pub(in crate::txt::pseudonyms) static UNISEX: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| given("u"));
}

pub(super) fn can_emit(dict: &Dictionary, key: &Key, value: &str) -> bool {
    !value.is_empty()
        && dict.reverse.iter().all(|(emitted, orig)| {
            canonical(emitted) != canonical(value)
                || (emitted != value
                    && lexical_canonical(&orig.1) == lexical_canonical(&key.1)
                    && orig.0 == Category::Person)
        })
}
pub(super) fn matches_base(rendered: &str, base: &str) -> bool {
    let literal = lexical_canonical(rendered.trim_end());
    let base = lexical_canonical(base);
    literal == base
        || literal
            .strip_prefix(&base)
            .and_then(|tail| tail.strip_prefix('-'))
            .is_some_and(|s| s.parse::<u16>().is_ok_and(|n| (1..=512).contains(&n)))
}
pub(super) fn generator_surface(surface: &str) -> bool {
    !surface.contains(['\n', '\r', '\t'])
        && surface.chars().any(|c| c.is_alphabetic())
        && surface
            .split(crate::txt::nominal_context::horizontal)
            .filter(|s| !s.is_empty())
            .all(crate::txt::identity::name_component)
}

#[cfg(all(test, feature = "nominal-dictionary"))]
mod tests {
    use super::*;
    use crate::txt::nominal_dictionary::lexicon;
    use std::collections::BTreeSet;

    /// Enough names for a long case, many of them starting with a vowel, and
    /// none a word, a town or a title.
    #[test]
    fn the_names_of_the_review_are_many_and_are_not_words() {
        use super::review::{FEMININE, MASCULINE, SURNAMES, UNISEX};
        use crate::txt::nominal_dictionary::{lexicon, listed_place};
        let vowel = |name: &&&str| "AEIOUYÉ".contains(name.chars().next().unwrap());
        for (list, names, vowels) in [
            (&*SURNAMES, 3000, 600),
            (&*FEMININE, 600, 180),
            (&*MASCULINE, 600, 180),
            (&*UNISEX, 60, 12),
        ] {
            assert!(list.len() >= names, "{}", list.len());
            assert!(list.iter().filter(vowel).count() >= vowels);
            let mut seen = BTreeSet::new();
            for name in list {
                let key = lexical_canonical(name);
                assert!(!lexicon::is_common_word(&key), "{name}");
                assert!(!lexicon::is_function_word(&key), "{name}");
                assert!(!lexicon::is_civil_title(&key), "{name}");
                assert!(!lexicon::is_particle(&key), "{name}");
                assert!(!lexicon::is_legal_stopword(&key), "{name}");
                assert!(!listed_place(name), "{name}");
                assert!(seen.insert(key), "{name}");
            }
        }
    }

    /// The surname side rests on review; the lists hold no surname register.
    #[test]
    fn ambivalent_names_are_listed_given_names_without_structural_words() {
        let mut seen = BTreeSet::new();
        for name in AMBIVALENT_NAMES {
            let key = lexical_canonical(name);
            assert!(lexicon::female_share(&key).is_some(), "{name}");
            assert!(!lexicon::is_particle(&key) && !lexicon::is_civil_title(&key));
            assert!(!lexicon::is_legal_stopword(&key), "{name}");
            assert!(seen.insert(key), "{name}");
        }
    }
}
