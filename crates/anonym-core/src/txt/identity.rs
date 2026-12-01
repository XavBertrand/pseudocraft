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

pub(super) fn same_person_spelling(a: &str, b: &str) -> bool {
    remove_accents(&person_spelling(a)) == remove_accents(&person_spelling(b))
}

#[derive(Clone, Copy)]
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

pub(super) fn surname_particle(part: &str) -> bool {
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

pub(super) struct OrganizationName<'a> {
    pub prefix: &'a str,
    pub body: &'a str,
    pub suffix: &'a str,
}

fn legal_form(token: &str) -> Option<&'static str> {
    match token
        .trim_matches(['(', ')', ','])
        .replace('.', "")
        .to_ascii_uppercase()
        .as_str()
    {
        "SA" => Some("SA"),
        "SAS" => Some("SAS"),
        "SASU" => Some("SASU"),
        "SARL" => Some("SARL"),
        "EURL" => Some("EURL"),
        _ => None,
    }
}

pub(super) fn organization_name(surface: &str) -> OrganizationName<'_> {
    let mut name = OrganizationName {
        prefix: "",
        body: surface,
        suffix: "",
    };
    if let Some(first) = name.body.split_whitespace().next()
        && first.bytes().any(|byte| byte.is_ascii_uppercase())
        && legal_form(first).is_some()
    {
        let body = name.body[first.len()..].trim_start();
        if !body.is_empty() {
            (name.prefix, name.body) = surface.split_at(surface.len() - body.len());
        }
    }
    if let Some(last) = name.body.split_whitespace().next_back()
        && legal_form(last).is_some()
    {
        let end = name.body[..name.body.len() - last.len()]
            .trim_end_matches(|c: char| c.is_whitespace() || c == ',')
            .len();
        if end != 0 {
            (name.body, name.suffix) = name.body.split_at(end);
        }
    }
    name
}

fn organization_spelling(body: &str) -> Option<String> {
    if !body.chars().all(|ch| {
        ch.is_alphanumeric()
            || ch.is_whitespace()
            || is_combining_mark(ch)
            || name_hyphen(ch)
            || matches!(ch, '.' | ',' | '&' | '\'' | '’')
    }) {
        return None;
    }
    let spaced = canonical(body).replace('&', " et ");
    let words: Vec<_> = spaced
        .split(|c: char| c.is_whitespace() || name_hyphen(c) || matches!(c, '.' | ','))
        .filter(|part| !part.is_empty())
        .collect();
    (words.len() <= 8
        && words
            .iter()
            .filter(|word| **word != "et")
            .map(|word| word.chars().count())
            .sum::<usize>()
            >= 4
        && words
            .first()
            .is_some_and(|word| word.starts_with(char::is_alphanumeric))
        && words
            .last()
            .is_some_and(|word| word.ends_with(char::is_alphanumeric)))
    .then(|| words.join(" "))
}

pub(super) fn organization_seed(surface: &str) -> bool {
    let name = organization_name(surface);
    name.body.starts_with(char::is_uppercase)
        && organization_spelling(name.body).is_some_and(|name| name.contains(' '))
}

pub(super) fn organization_owners(text: &str, seeds: &[Detection]) -> BTreeMap<String, String> {
    let mut groups = BTreeMap::<_, Vec<(&Detection, &str, OrganizationName<'_>)>>::new();
    for seed in seeds
        .iter()
        .filter(|seed| seed.category == Category::Organization)
    {
        let surface = &text[seed.span.start..seed.span.end];
        let name = organization_name(surface);
        if let Some(spelling) = organization_spelling(name.body) {
            groups
                .entry(spelling)
                .or_default()
                .push((seed, surface, name));
        }
    }
    let mut owners = BTreeMap::new();
    for (spelling, members) in groups {
        let forms: BTreeSet<_> = members
            .iter()
            .flat_map(|(_, _, name)| {
                name.prefix
                    .split_whitespace()
                    .chain(name.suffix.split_whitespace())
                    .filter_map(legal_form)
            })
            .collect();
        if forms.len() > 1
            || (forms.is_empty() && !spelling.contains(' '))
            || !members.iter().any(|(seed, _, name)| {
                seed.confidence.0 >= 0.90 && name.body.starts_with(char::is_uppercase)
            })
        {
            continue;
        }
        let representative = members
            .iter()
            .min_by_key(|(_, surface, name)| {
                (
                    canonical(name.body) != canonical(surface),
                    canonical(surface),
                )
            })
            .map(|(_, surface, _)| canonical(surface))
            .expect("nonempty spelling group");
        for (_, surface, _) in members {
            owners.insert(canonical(surface), representative.clone());
        }
    }
    owners
}

/// Match a legal suffix immediately after a named span. A complete literal form
/// supersedes an unqualified propagation candidate at that position.
pub(super) fn following_legal_form(tail: &str) -> Option<usize> {
    static SUFFIX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^[\p{Zs}\t]+\(?(?:sasu|sarl|sas|eurl|sa)\)?").unwrap());
    let matched = SUFFIX.find(tail)?;
    let next = tail[matched.end()..].chars().next();
    next.is_none_or(|ch| ch.is_whitespace() || matches!(ch, ',' | '.' | ';' | ':' | ')'))
        .then_some(matched.end())
}

pub(super) fn preceding_legal_form(before: &str) -> Option<usize> {
    let end = before.trim_end_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n'));
    let gap = before.len() - end.len();
    if end.ends_with(char::is_whitespace) {
        return None;
    }
    let token = end.split_whitespace().next_back()?;
    (gap > 0 && token.bytes().any(|byte| byte.is_ascii_uppercase()) && legal_form(token).is_some())
        .then_some(token.len() + gap)
}
