//! Embedded word lists, see `data/names/LICENSES.md`. Every key is expected in
//! NFC lowercase.
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

const GIVEN_NAMES: &str = include_str!("../../../data/names/given_names.tsv");
const COMMON_WORDS: &str = include_str!("../../../data/names/common_words.txt");
const FUNCTION_WORDS: &str = include_str!("../../../data/names/function_words.txt");
const CIVIL_TITLES: &str = include_str!("../../../data/names/civil_titles.txt");
const PARTICLES: &str = include_str!("../../../data/names/particles.txt");
const LEGAL_STOPLIST: &str = include_str!("../../../data/names/legal_stoplist.txt");

fn set(data: &'static str) -> HashSet<&'static str> {
    data.lines().filter(|line| !line.is_empty()).collect()
}

/// Share of female bearers. A malformed row is dropped, which the tests refuse.
static GIVEN: LazyLock<HashMap<&str, f32>> = LazyLock::new(|| {
    GIVEN_NAMES
        .lines()
        .filter_map(|line| {
            let (name, share) = line.split_once('\t')?;
            Some((name, share.parse().ok()?))
        })
        .collect()
});
static COMMON: LazyLock<HashSet<&str>> = LazyLock::new(|| set(COMMON_WORDS));
static FUNCTION: LazyLock<HashSet<&str>> = LazyLock::new(|| set(FUNCTION_WORDS));
static TITLES: LazyLock<HashSet<&str>> = LazyLock::new(|| set(CIVIL_TITLES));
static PARTICLE: LazyLock<HashSet<&str>> = LazyLock::new(|| set(PARTICLES));
static STOPLIST: LazyLock<HashSet<&str>> = LazyLock::new(|| set(LEGAL_STOPLIST));

/// `None` when the key is not a listed given name.
pub fn female_share(key: &str) -> Option<f32> {
    GIVEN.get(key).copied()
}
pub fn is_common_word(key: &str) -> bool {
    COMMON.contains(key)
}
/// A common word, also when its first letter lost the accent a capital often
/// goes without: "Echanges".
pub fn is_common_word_as_written(key: &str) -> bool {
    is_common_word(key)
        || key
            .strip_prefix('e')
            .is_some_and(|rest| is_common_word(&format!("é{rest}")))
}
/// A closed grammatical class word: never a given name or a surname here.
pub fn is_function_word(key: &str) -> bool {
    FUNCTION.contains(key)
}
pub fn is_civil_title(key: &str) -> bool {
    TITLES.contains(key)
}
pub fn is_hagiographic(key: &str) -> bool {
    matches!(key, "saint" | "sainte" | "st" | "ste")
}

pub fn is_particle(key: &str) -> bool {
    PARTICLE.contains(key)
}
pub fn is_legal_stopword(key: &str) -> bool {
    STOPLIST.contains(key)
}
/// The common, grammatical and legal words as capitals write them, without
/// their accents.
pub fn folded_words() -> std::collections::BTreeSet<String> {
    COMMON
        .iter()
        .chain(FUNCTION.iter())
        .chain(STOPLIST.iter())
        .map(|word| super::places::key(word))
        .collect()
}

/// The words of a payslip, which are written with or without their accents:
/// a name only when a title, a first name or a field says so.
pub fn is_payslip_word(key: &str) -> bool {
    const WORDS: [&str; 26] = [
        "accident",
        "allegement",
        "allocations",
        "chomage",
        "complementaire",
        "contribution",
        "cotisation",
        "cotisations",
        "deces",
        "deplafonnee",
        "exoneration",
        "famille",
        "familiales",
        "invalidite",
        "maladie",
        "mutuelle",
        "plafonnee",
        "prevoyance",
        "retraite",
        "sante",
        "securite",
        "sociale",
        "tranche",
        "versement",
        "vieillesse",
        "exonerations",
    ];
    let folded: String = key
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'ô' => 'o',
            'î' | 'ï' => 'i',
            c => c,
        })
        .collect();
    WORDS.contains(&folded.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_normalization_alignments::UnicodeNormalization;

    #[test]
    fn lists_are_sorted_unique_composed_and_lowercase() {
        let given: Vec<&str> = GIVEN_NAMES
            .lines()
            .map(|line| line.split_once('\t').expect("name and share").0)
            .collect();
        for keys in [
            given,
            COMMON_WORDS.lines().collect(),
            FUNCTION_WORDS.lines().collect(),
            CIVIL_TITLES.lines().collect(),
            PARTICLES.lines().collect(),
            LEGAL_STOPLIST.lines().collect(),
        ] {
            assert!(!keys.is_empty());
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
            for key in keys {
                assert_eq!(key.nfc().map(|(c, _)| c).collect::<String>(), key);
                assert_eq!(key.to_lowercase(), key);
                assert_eq!(key.trim(), key);
            }
        }
    }

    #[test]
    fn given_names_carry_a_share_and_never_a_title_or_particle() {
        assert_eq!(GIVEN.len(), GIVEN_NAMES.lines().count());
        assert!(GIVEN.values().all(|share| (0.0..=1.0).contains(share)));
        for key in CIVIL_TITLES.lines().chain(PARTICLES.lines()) {
            assert_eq!(female_share(key), None, "{key}");
        }
    }

    #[test]
    fn a_word_can_be_both_common_and_a_given_name() {
        assert!(is_common_word("pierre") && female_share("pierre").is_some());
        assert!(!is_common_word("Pierre"), "callers fold their keys");
        assert!(is_civil_title("maître") && is_particle("de") && is_legal_stopword("cour"));
    }

    #[test]
    fn data_stays_under_two_megabytes() {
        let total = [
            GIVEN_NAMES,
            COMMON_WORDS,
            CIVIL_TITLES,
            PARTICLES,
            LEGAL_STOPLIST,
        ]
        .iter()
        .map(|data| data.len())
        .sum::<usize>();
        assert!(total < 2_000_000);
    }
}
