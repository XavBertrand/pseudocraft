use super::{
    Category, Detection,
    pseudonyms::explicit_person_gender,
    surface::{canonical, name_hyphen},
};
use regex::Regex;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};

pub(super) fn remove_accents(value: &str) -> String {
    value
        .nfd()
        .map(|(ch, _)| ch)
        .filter(|&ch| !is_combining_mark(ch))
        .collect()
}

fn person_spelling(value: &str) -> String {
    canonical(value)
        .split(|c: char| c.is_whitespace() || name_hyphen(c))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" '", "'")
        .replace("' ", "'")
}

pub(super) struct PersonName<'a> {
    pub given: &'a str,
    pub surname: &'a str,
    middle: &'a str,
}

pub(super) fn person_name(value: &str) -> Option<PersonName<'_>> {
    let parts: Vec<_> = value.split_whitespace().collect();
    if !(2..=6).contains(&parts.len())
        || surname_particle(parts[0])
        || parts.iter().any(|part| {
            !part.chars().any(char::is_alphabetic)
                || !part.chars().all(|ch| {
                    ch.is_alphabetic()
                        || is_combining_mark(ch)
                        || name_hyphen(ch)
                        || matches!(ch, '\'' | '’')
                })
        })
    {
        return None;
    }
    let from = parts
        .iter()
        .enumerate()
        .skip(1)
        .take(parts.len() - 2)
        .find(|(_, part)| surname_particle(part))
        .map_or(parts.len() - 1, |(index, _)| index);
    let surname = parts[..from]
        .iter()
        .fold(value, |rest, part| rest[part.len()..].trim_start());
    let surname_start = value.len() - surname.len();
    Some(PersonName {
        given: parts[0],
        surname,
        middle: value[parts[0].len()..surname_start].trim(),
    })
}

fn surname_particle(part: &str) -> bool {
    let folded = canonical(part);
    matches!(
        folded.as_str(),
        "de" | "du" | "des" | "le" | "la" | "les" | "ben" | "el" | "van" | "von"
    ) || folded.starts_with("d'")
}

pub(super) fn person_owners(text: &str, seeds: &[Detection]) -> BTreeMap<String, String> {
    static SAME_PERSON: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^[\p{Zs}\t]*[(,][\p{Zs}\t]*(?:aussi|également)[\p{Zs}\t]+(?:appelée?|nommée?)[\p{Zs}\t]+$").unwrap()
    });
    let mut groups = BTreeMap::<String, Vec<(&Detection, &str, String)>>::new();
    for seed in seeds
        .iter()
        .filter(|seed| seed.category == Category::Person)
    {
        let span = seed.span;
        let surface = &text[span.start..span.end];
        if person_name(surface).is_some() {
            let spelling = person_spelling(surface);
            groups
                .entry(remove_accents(&spelling))
                .or_default()
                .push((seed, surface, spelling));
        }
    }

    let mut owners = BTreeMap::new();
    for (folded, members) in groups {
        if !members.iter().any(|(seed, surface, _)| {
            seed.confidence.0 >= 0.90 && surface.starts_with(char::is_uppercase)
        }) {
            continue;
        }
        let accented: BTreeSet<_> = members
            .iter()
            .map(|(_, _, spelling)| spelling)
            .filter(|spelling| spelling.as_str() != folded)
            .collect();
        let genders: BTreeSet<_> = members
            .iter()
            .filter_map(|(seed, surface, _)| explicit_person_gender(text, seed.span.start, surface))
            .collect();

        // Distinct accent-bearing forms or incompatible titles remove the
        // evidence for treating every member of this group as one owner.
        if accented.len() > 1 || genders.len() > 1 {
            continue;
        }
        let Some((_, representative, _)) = members.iter().min_by_key(|(_, surface, spelling)| {
            (
                *spelling == folded,
                Reverse(surface.chars().filter(|&ch| name_hyphen(ch)).count()),
                canonical(surface),
            )
        }) else {
            continue;
        };
        let owner = canonical(representative);
        for (_, surface, _) in members {
            owners.insert(canonical(surface), owner.clone());
        }
    }

    let anchor = |name: &PersonName<'_>| {
        (
            remove_accents(&person_spelling(name.given)),
            remove_accents(&person_spelling(name.surname)),
        )
    };
    let mut claims = BTreeMap::<_, BTreeSet<String>>::new();
    for seed in seeds
        .iter()
        .filter(|seed| seed.category == Category::Person)
    {
        let surface = &text[seed.span.start..seed.span.end];
        if let Some(name) = person_name(surface) {
            let key = canonical(surface);
            claims
                .entry(anchor(&name))
                .or_default()
                .insert(owners.get(&key).cloned().unwrap_or(key));
        }
    }
    let mut middle_links = BTreeMap::new();
    for pair in seeds.windows(2) {
        let [left, right] = pair else { unreachable!() };
        if left.category != Category::Person
            || right.category != Category::Person
            || left.confidence.0.max(right.confidence.0) < 0.90
            || !SAME_PERSON.is_match(&text[left.span.end..right.span.start])
        {
            continue;
        }
        let first = &text[left.span.start..left.span.end];
        let second = &text[right.span.start..right.span.end];
        let (Some(a), Some(b)) = (person_name(first), person_name(second)) else {
            continue;
        };
        let key = anchor(&a);
        let titles = (
            explicit_person_gender(text, left.span.start, first),
            explicit_person_gender(text, right.span.start, second),
        );
        if key != anchor(&b)
            || claims[&key].len() != 2
            || matches!(titles, (Some(a), Some(b)) if a != b)
        {
            continue;
        }
        let (long, short) = match (
            a.middle.split_whitespace().count(),
            b.middle.split_whitespace().count(),
        ) {
            (1, 0) => (first, second),
            (0, 1) => (second, first),
            _ => continue,
        };
        let long = canonical(long);
        let short = canonical(short);
        let long = owners.get(&long).cloned().unwrap_or(long);
        let short = owners.get(&short).cloned().unwrap_or(short);
        middle_links.insert(long, short);
    }
    for owner in owners.values_mut() {
        if let Some(short) = middle_links.get(owner) {
            *owner = short.clone();
        }
    }
    owners.extend(middle_links);
    owners
}
