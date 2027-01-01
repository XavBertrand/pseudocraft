use super::{
    ByteSpan, Category, Detection,
    pseudonyms::{GivenNameGender, explicit_person_gender},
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

pub(super) fn person_spelling(value: &str) -> String {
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
    pub middle: &'a str,
}

pub(super) fn name_component(part: &str) -> bool {
    part.chars().any(char::is_alphabetic)
        && part.chars().all(|ch| {
            ch.is_alphabetic()
                || is_combining_mark(ch)
                || name_hyphen(ch)
                || matches!(ch, '\'' | '’')
        })
}

pub(super) fn person_name(value: &str) -> Option<PersonName<'_>> {
    let parts: Vec<_> = value.split_whitespace().collect();
    if !(2..=6).contains(&parts.len())
        || surname_particle(parts[0])
        || parts.iter().any(|part| !name_component(part))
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

/// Exact surname geometry for review hypotheses, never a proof of ownership.
/// An untyped multiword surface needs a leading surname particle; a native
/// last_name label may also corroborate multiple capitalized components.
pub(super) fn bounded_surname_shape(value: &str, typed: bool) -> bool {
    if value.trim() != value
        || value
            .chars()
            .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\u{00a0}' | '\u{202f}'))
    {
        return false;
    }
    let parts: Vec<_> = value.split_whitespace().collect();
    if !(1..=4).contains(&parts.len()) || (parts.len() > 1 && !typed && !surname_particle(parts[0]))
    {
        return false;
    }
    let proper = |part: &str| {
        let lexical = part
            .strip_prefix("d'")
            .or_else(|| part.strip_prefix("d’"))
            .unwrap_or(part);
        lexical.starts_with(char::is_uppercase)
            && lexical.ends_with(|c: char| c.is_alphabetic() || is_combining_mark(c))
            && lexical.chars().filter(|c| c.is_alphabetic()).count() >= 2
            && name_component(part)
    };
    proper(parts[parts.len() - 1])
        && parts[..parts.len() - 1]
            .iter()
            .all(|part| name_component(part) && (surname_particle(part) || proper(part)))
}

pub(super) fn person_title_end(surface: &str) -> Option<usize> {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:mme\.?|m\.|mr\.?|monsieur|madame|mademoiselle|mlle\.?|me|maître|dr\.?|docteur|docteure)[\p{Zs}\t]+").unwrap()
    });
    TITLE.find(surface).map(|prefix| prefix.end())
}

/// The titles which the historical detection strips from a person span. A title
/// outside this list stays inside the span, and is therefore masked with it.
pub(super) fn historical_person_title_end(surface: &str) -> Option<usize> {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:mme\.?|m\.|monsieur|madame|mlle\.?|me|maître|dr\.?|docteur|docteure)[\p{Zs}\t]+").unwrap()
    });
    TITLE.find(surface).map(|prefix| prefix.end())
}

pub(super) fn surname_particle(part: &str) -> bool {
    let folded = canonical(part);
    matches!(
        folded.as_str(),
        "de" | "du" | "des" | "le" | "la" | "les" | "ben" | "el" | "van" | "von"
    ) || folded.starts_with("d'")
}

/// Complete names with an identical assignment key can still denote
/// different people. Distinct explicit adjacent civil titles are a reason
/// to abstain, not to manufacture one new owner per title.
pub(super) fn incompatible_full_names(text: &str, items: &[Detection]) -> BTreeSet<ByteSpan> {
    let mut groups = BTreeMap::<_, (BTreeSet<GivenNameGender>, Vec<ByteSpan>)>::new();
    for item in items
        .iter()
        .filter(|item| item.category == Category::Person)
    {
        let Ok(value) = item.span.slice(text) else {
            continue;
        };
        if person_name(value).is_some() {
            let group = groups.entry(canonical(value)).or_default();
            group
                .0
                .extend(explicit_person_gender(text, item.span.start, value));
            group.1.push(item.span);
        }
    }
    groups
        .into_values()
        .filter(|(titles, _)| titles.len() > 1)
        .flat_map(|(_, spans)| spans)
        .collect()
}

pub(super) fn person_owners(
    text: &str,
    seeds: &[Detection],
    lists: &AliasLists,
) -> BTreeMap<String, String> {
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

    let coordinated: BTreeSet<_> = seeds
        .windows(2)
        .filter_map(|pair| {
            let [left, right] = pair else { unreachable!() };
            if left.category != Category::Person
                || right.category != Category::Person
                || !matches!(
                    canonical(text[left.span.end..right.span.start].trim()).as_str(),
                    "et" | "ou" | "&"
                )
            {
                return None;
            }
            let mut keys =
                [left, right].map(|seed| canonical(&text[seed.span.start..seed.span.end]));
            keys.sort();
            Some(keys)
        })
        .collect();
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
        if accented.len() > 1
            || genders.len() > 1
            || coordinated.iter().any(|[a, b]| {
                a != b
                    && remove_accents(&person_spelling(a)) == folded
                    && remove_accents(&person_spelling(b)) == folded
            })
        {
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
    let mut pairs: Vec<_> = seeds
        .windows(2)
        .filter(|pair| SAME_PERSON.is_match(&text[pair[0].span.end..pair[1].span.start]))
        .map(|pair| (&pair[0], &pair[1]))
        .collect();
    for list in &lists.0 {
        let start = seeds.partition_point(|seed| seed.span.start < list.start);
        let entries: Vec<_> = seeds[start..]
            .iter()
            .take_while(|seed| seed.span.end <= list.end)
            .filter(|seed| seed.category == Category::Person && list_entry(text, seed.span))
            .collect();
        for (index, left) in entries.iter().enumerate() {
            pairs.extend(entries[index + 1..].iter().map(|right| (*left, *right)));
        }
    }
    let mut middle_links = BTreeMap::new();
    for (left, right) in pairs {
        if left.category != Category::Person
            || right.category != Category::Person
            || left.confidence.0.max(right.confidence.0) < 0.90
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
        let (long, short) = match (a.middle.is_empty(), b.middle.is_empty()) {
            (false, true) => (first, second),
            (true, false) => (second, first),
            _ => continue,
        };
        let long = canonical(long);
        let short = canonical(short);
        let long = owners.get(&long).cloned().unwrap_or(long);
        let short = owners.get(&short).cloned().unwrap_or(short);
        let separately_named = coordinated.iter().any(|[a, b]| {
            let a = owners.get(a).unwrap_or(a);
            let b = owners.get(b).unwrap_or(b);
            (a == &long && b == &short) || (a == &short && b == &long)
        });
        if !separately_named {
            middle_links.insert(long, short);
        }
    }
    for owner in owners.values_mut() {
        if let Some(short) = middle_links.get(owner) {
            *owner = short.clone();
        }
    }
    owners.extend(middle_links);
    owners
}

/// Independent evidence from explicit titles beside strong full-name mentions.
#[derive(Default)]
pub(super) struct PersonCues {
    medical_mentions: BTreeSet<usize>,
    genders: BTreeSet<GivenNameGender>,
}

impl PersonCues {
    pub fn record(&mut self, text: &str, start: usize, surface: &str) {
        if medical_title(text, start) {
            self.medical_mentions.insert(start);
        }
        self.genders.extend(civil_gender_at(text, start, surface));
    }

    pub fn corroborates_medical_title(&self, before: usize) -> bool {
        // Require a recent independent mention, not merely a matching roster
        // entry or a medical title on the short occurrence being resolved.
        self.medical_mentions
            .range(..before)
            .next_back()
            .is_some_and(|&start| before - start <= 4096)
    }

    pub fn civil_title_matches(&self, text: &str, start: usize, surface: &str) -> Option<bool> {
        (self.genders.len() == 1)
            .then(|| {
                civil_gender_at(text, start, surface).map(|gender| self.genders.contains(&gender))
            })
            .flatten()
    }

    pub fn contradicts(&self, text: &str, start: usize, surface: &str) -> bool {
        civil_gender_at(text, start, surface)
            .is_some_and(|gender| self.genders.iter().any(|observed| *observed != gender))
    }
}

pub(super) fn spelled_medical_title(text: &str, start: usize) -> bool {
    matches!(title_before(text, start).as_str(), "docteur" | "docteure")
}

fn medical_title(text: &str, start: usize) -> bool {
    matches!(
        title_before(text, start).as_str(),
        "dr" | "dr." | "docteur" | "docteure"
    )
}

fn title_before(text: &str, start: usize) -> String {
    let before = &text[..start];
    let end = before.trim_end_matches(|c: char| {
        c.is_whitespace() && !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}')
    });
    if end.len() == before.len() {
        return String::new();
    }
    canonical(
        end.rsplit(|c: char| !c.is_alphabetic() && c != '.')
            .next()
            .unwrap_or(""),
    )
}

// The generic identity parser also supports tab-separated text. A tab in
// a verified PDF projection can delimit a different cell; it is not evidence
// for pruning a candidate under the new title corroboration policy.
fn civil_gender_at(text: &str, start: usize, surface: &str) -> Option<GivenNameGender> {
    (!title_before(text, start).is_empty())
        .then(|| explicit_person_gender(text, start, surface))
        .flatten()
}

/// Contiguous entries under a heading that explicitly introduces aliases.
pub(super) struct AliasLists(Vec<super::ByteSpan>);

impl AliasLists {
    pub fn find(text: &str) -> Self {
        static HEADER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?im)^[^\r\n:]{0,80}\b(?:formes|variantes|appellations)\b[^\r\n:]{0,80}\bdésign(?:er|e|ent|ant)\b[^\r\n:]{1,80}:[\p{Zs}\t]*\r?$").unwrap()
        });
        let mut lists = Vec::new();
        for header in HEADER.find_iter(text) {
            let mut start = header.end() + 1;
            if start >= text.len() {
                continue;
            }
            let mut lines = text[start..].split_inclusive('\n').peekable();
            if let Some(line) = lines.next_if(|line| line.trim().is_empty()) {
                start += line.len();
            }
            let width: usize = lines
                .take(32)
                .take_while(|line| {
                    !line.trim().is_empty() && line.trim().chars().take(101).count() <= 100
                })
                .map(str::len)
                .sum();
            if width > 0
                && lists
                    .last()
                    .is_none_or(|list: &super::ByteSpan| list.end <= start)
            {
                lists.push(super::ByteSpan {
                    start,
                    end: start + width,
                });
            }
        }
        Self(lists)
    }

    pub fn entry(&self, text: &str, span: super::ByteSpan) -> Option<usize> {
        let index = self.0.partition_point(|list| list.end <= span.start);
        self.0
            .get(index)
            .filter(|list| {
                list.start <= span.start && span.end <= list.end && list_entry(text, span)
            })
            .map(|_| index)
    }
}

fn list_entry(text: &str, span: super::ByteSpan) -> bool {
    let before = text[..span.start].rsplit('\n').next().unwrap().trim();
    let before = canonical(before);
    let after = text[span.end..].split('\n').next().unwrap().trim();
    matches!(
        before.as_str(),
        "" | "-" | "*" | "•" | "mme" | "madame" | "m." | "monsieur" | "me" | "maître" | "dr."
    ) && matches!(after, "" | "," | ";")
        && !text[span.start..span.end].contains(['\r', '\n'])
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

impl OrganizationName<'_> {
    pub fn legal_forms(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.prefix
            .split_whitespace()
            .chain(self.suffix.split_whitespace())
            .filter_map(legal_form)
    }

    pub fn has_uppercase_legal_form(&self) -> bool {
        self.prefix
            .chars()
            .chain(self.suffix.chars())
            .any(char::is_uppercase)
            && !self
                .prefix
                .chars()
                .chain(self.suffix.chars())
                .any(char::is_lowercase)
    }
}

pub(super) fn organization_spelling(body: &str) -> Option<String> {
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
        && organization_spelling(name.body).is_some_and(|body| {
            body.contains(' ') || !name.prefix.is_empty() || !name.suffix.is_empty()
        })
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
            .flat_map(|(_, _, name)| name.legal_forms())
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
