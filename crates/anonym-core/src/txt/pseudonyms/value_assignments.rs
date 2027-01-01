//! Reversible pseudonyms of the values which are not names. Every writing of a
//! key shares one fictitious base and keeps its own case and separators.
use super::{
    Category, Dictionary, Key, TxtError, canonical, fold_name,
    pools::{can_emit, review::SURNAMES},
    random, style,
};
use crate::txt::Origin;
use crate::txt::nominal_dictionary::{elision_rank, heard};
use crate::txt::surface::lexical_canonical;
use crate::txt::{
    ByteSpan,
    date::ParsedDate,
    nominal_dictionary::{NominalStaging, ValueKind, accented, listed_place, way_end},
};
use std::collections::BTreeMap;
use time::{Date, Duration, Month};

const PLACE_HEADS: &[&str] = &[
    "Val", "Mont", "Roc", "Bel", "Clair", "Font", "Grand", "Haut", "Bois", "Pré", "Aigue", "Combe",
    "Puy",
];
const PLACE_TAILS: &[&str] = &[
    "brume", "fauve", "lune", "rive", "ormel", "serein", "givre", "ardoise", "louvel", "cerisaie",
    "bruyant", "vermeil", "doré",
];
const STREET_NAMES: &[&str] = &[
    "Aulnes",
    "Brumes",
    "Cèdres",
    "Dunes",
    "Érables",
    "Fougères",
    "Genêts",
    "Hêtres",
    "Iris",
    "Jardins",
    "Lierres",
    "Mésanges",
    "Noyers",
    "Ormes",
    "Peupliers",
    "Saules",
    "Tilleuls",
];
const ORGANIZATION_NAMES: &[&str] = &[
    "Alvéane",
    "Borvélis",
    "Cyrvenne",
    "Dorvance",
    "Elvorine",
    "Falmyre",
    "Gavrielle",
    "Hestaval",
    "Ivrande",
    "Jorvelle",
    "Kerbrune",
    "Lysandre",
    "Morvane",
    "Nervalis",
    "Ombreval",
    "Pervenche",
    "Quérial",
    "Rovélane",
    "Sylvarène",
    "Tervigne",
];
/// Heads for a place whose real name takes an elision: "d'Albi".
const VOWEL_PLACE_HEADS: &[&str] = &["Aigue", "Aube", "Orme", "Étang", "Ambre", "Iris", "Orée"];
/// Codes which name no French department.
const DEPARTMENT_CODES: &[&str] = &["96", "99", "00", "979", "980", "989", "990", "995"];
const SIGLE_LETTERS: &[u8] = b"BCDFGKLMNPRSTVXZ";

fn pick(list: &[&'static str], number: u64) -> &'static str {
    list[(number % list.len() as u64) as usize]
}

/// The separators of `surface`, between its letter and digit runs.
fn separator(surface: &str) -> Option<&str> {
    let start = surface.find(|c: char| !c.is_alphanumeric())?;
    let rest = &surface[start..];
    let end = rest.find(char::is_alphanumeric)?;
    (start > 0).then(|| &rest[..end])
}

/// The fictitious words shared by every writing of one key.
fn base(kind: ValueKind, surface: &str, number: u64) -> String {
    match kind {
        ValueKind::Place | ValueKind::Department => format!(
            "{} {}",
            pick(
                // A consonant keeps the draws it had before.
                if elision_rank(surface, "Aube") == 0 {
                    VOWEL_PLACE_HEADS
                } else {
                    PLACE_HEADS
                },
                number
            ),
            pick(PLACE_TAILS, number >> 8)
        ),
        ValueKind::Street => pick(STREET_NAMES, number).to_owned(),
        ValueKind::AddressAlias => format!("{}-Fictif", pick(STREET_NAMES, number)),
        ValueKind::PersonAlias => pick(&SURNAMES, number).to_owned(),
        ValueKind::Organization => format!(
            "{} {}",
            pick(ORGANIZATION_NAMES, number),
            pick(ORGANIZATION_NAMES, number >> 8)
        ),
        ValueKind::DepartmentCode => pick(DEPARTMENT_CODES, number).to_owned(),
        // No real postcode starts with 00.
        ValueKind::PostalCode => format!("00{:03}", number % 1000),
        ValueKind::Cedex | ValueKind::AddressLine => super::neutral_label(surface, number),
        ValueKind::CaseId | ValueKind::BirthDate | ValueKind::Date => number.to_string(),
    }
}

/// A place keeps "Saint" and the writing of its separators.
fn place(surface: &str, base: &str) -> String {
    let (head, tail) = base.split_once(' ').unwrap_or((base, ""));
    let gap = separator(surface);
    let first: String = surface.chars().take_while(|c| c.is_alphabetic()).collect();
    if matches!(
        first.to_lowercase().as_str(),
        "saint" | "sainte" | "st" | "ste"
    ) {
        let gap = gap.unwrap_or("-");
        return format!("{first}{gap}{}", style(surface, &format!("{head}{tail}")));
    }
    let value = match gap {
        Some(gap) => format!("{head}{gap}{}", capital(tail)),
        None => format!("{head}{tail}"),
    };
    style(surface, &value)
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn sigle(surface: &str) -> bool {
    let mut parts = surface
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty());
    parts.clone().next().is_some()
        && parts.all(|p| p.chars().count() <= 4 && p.chars().all(|c| !c.is_lowercase()))
}

fn organization(surface: &str, base: &str, number: u64) -> String {
    if sigle(surface) {
        let mut index = 0u32;
        return surface
            .chars()
            .map(|c| {
                if !c.is_alphabetic() {
                    return c;
                }
                index += 5;
                let at = number.rotate_right(index % 64) as usize % SIGLE_LETTERS.len();
                char::from(SIGLE_LETTERS[at])
            })
            .collect();
    }
    let (first, second) = base.split_once(' ').unwrap_or((base, ""));
    let value = match separator(surface) {
        Some(gap) => format!("{first}{gap}{second}"),
        None => first.to_owned(),
    };
    style(surface, &value)
}

/// The number changes with the surface's own, the way word stays.
fn street(surface: &str, base: &str, number: u64) -> Result<String, TxtError> {
    let digits = surface.len()
        - surface
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    let way = way_end(surface).ok_or(TxtError::InvalidPseudonymSurface)?;
    let end = way;
    let mut lead = surface[..end].to_owned();
    if digits > 0 {
        let original: u64 = surface[..digits].parse().unwrap_or(0);
        let mut value = 1 + number % 97;
        if value == original {
            value += 1;
        }
        lead.replace_range(..digits, &value.to_string());
    }
    // A line break before the name stays where it is.
    let rest = &surface[end..];
    let blank = &rest[..rest.len() - rest.trim_start().len()];
    let blank = if blank.contains('\n') { blank } else { " " };
    Ok(format!(
        "{lead}{blank}{}",
        style(rest, &format!("des {base}"))
    ))
}

/// Digits derived from the key alone, so every separator keeps the same number.
fn case_number(seed: &[u8; 32], surface: &str, key: &str) -> String {
    let mut index = 0u32;
    let mut numbered = false;
    surface
        .chars()
        .map(|c| {
            // A leading letter names the kind of reference; letters after
            // the number belong to it.
            if !(c.is_ascii_digit() || numbered && c.is_ascii_alphabetic()) {
                return c;
            }
            let draw = random(seed, Category::CaseId, key, index);
            index += 1;
            if c.is_ascii_digit() {
                numbered = true;
                return char::from(b'0' + (draw % 10) as u8);
            }
            let letter = char::from(SIGLE_LETTERS[(draw % SIGLE_LETTERS.len() as u64) as usize]);
            if c.is_ascii_lowercase() {
                letter.to_ascii_lowercase()
            } else {
                letter
            }
        })
        .collect()
}

/// Same year, another day, written as the original is.
fn birth_date(surface: &str, key: &str, number: u64) -> Result<String, TxtError> {
    let mut fields = key.splitn(3, '-').map(|f| f.parse::<i32>().ok());
    let mut next = || {
        fields
            .next()
            .flatten()
            .ok_or(TxtError::IntegrityAt(Origin::BirthDate))
    };
    let (year, month, day) = (next()?, next()?, next()?);
    let month = u8::try_from(month)
        .ok()
        .and_then(|m| Month::try_from(m).ok())
        .ok_or(TxtError::IntegrityAt(Origin::BirthDate))?;
    let date = u8::try_from(day)
        .ok()
        .and_then(|d| Date::from_calendar_date(year, month, d).ok())
        .ok_or(TxtError::IntegrityAt(Origin::BirthDate))?;
    let first = Date::from_calendar_date(year, Month::January, 1)
        .map_err(|_| TxtError::IntegrityAt(Origin::BirthDate))?;
    let length = u64::from(time::util::days_in_year(year));
    let mut shifted = first + Duration::days((number % length) as i64);
    // Within the month, the real day, or a day ending with its figure, would
    // hold the real date: "13 mars 1981" holds "3 mars 1981". Forty-one days
    // later is always another month.
    if shifted.month() == month && (shifted == date || day < 10 && shifted.day() % 10 == day as u8)
    {
        shifted = first + Duration::days(((number + 41) % length) as i64);
    }
    if let Some(parsed) = ParsedDate::parse(surface) {
        return Ok(parsed.render(shifted, style));
    }
    let accented = accented(surface);
    if let Some(parsed) = ParsedDate::parse(&accented) {
        // Written without accents, as the original is.
        return Ok(parsed
            .render(shifted, style)
            .replace('é', "e")
            .replace('û', "u")
            .replace('É', "E")
            .replace('Û', "U"));
    }
    // An abbreviated month keeps its short form.
    let months = super::super::nominal_dictionary::MONTH_ABBREVIATIONS;
    let word = surface
        .split(|c: char| !c.is_alphabetic())
        .find(|w| w.chars().count() > 1 && !matches!(*w, "er"));
    if let Some(word) = word {
        let new = months[usize::from(u8::from(shifted.month())) - 1];
        let day = surface.len()
            - surface
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .len();
        let month_at = surface
            .find(word)
            .ok_or(TxtError::IntegrityAt(Origin::BirthDate))?;
        let rest = &surface[month_at + word.len()..];
        return Ok(format!(
            "{:0width$}{}{new}{}",
            shifted.day(),
            &surface[day..month_at],
            rest.strip_prefix('.').unwrap_or(rest),
            width = day
        ));
    }
    // A two-digit year keeps its writing.
    let mut runs = surface
        .split(|c: char| !c.is_ascii_digit())
        .filter(|r| !r.is_empty());
    let (d, m) = (
        runs.next().ok_or(TxtError::InvalidPseudonymSurface)?,
        runs.next().ok_or(TxtError::InvalidPseudonymSurface)?,
    );
    let after_day = d.len();
    let month_at = surface[after_day..]
        .find(m)
        .ok_or(TxtError::IntegrityAt(Origin::BirthDate))?
        + after_day;
    Ok(format!(
        "{:0dw$}{}{:0mw$}{}",
        shifted.day(),
        &surface[after_day..month_at],
        u8::from(shifted.month()),
        &surface[month_at + m.len()..],
        dw = d.len(),
        mw = m.len()
    ))
}

/// The surname standing for words the user says are a person. It is bound as
/// a name's is, so a later review which reads them as a name keeps it.
fn surname(
    seed: &[u8; 32],
    dict: &mut Dictionary,
    surface: &str,
    unaccented: &str,
) -> Option<String> {
    let key = lexical_canonical(surface);
    let dict_key: Key = (Category::Person, surface.to_owned());
    let known = dict.lexical_bases.get(&key).cloned();
    let real = fold_name(surface);
    for attempt in 0..512u32 {
        let number = random(seed, Category::Person, &key, attempt);
        let base = known
            .clone()
            .unwrap_or_else(|| pick(&SURNAMES, number).to_owned());
        let mut value = style(surface, &base);
        if known.is_some() && attempt > 0 {
            value = format!("{value}-{attempt}");
        }
        let folded = fold_name(&value);
        let taken = known.is_none() && {
            let base = canonical(&base);
            base == key
                || dict.reserved_names.contains(&base)
                || dict.person_surnames.contains(&base)
                || dict.lexical_bases.values().any(|v| canonical(v) == base)
                || real
                    .split(|c: char| !c.is_alphabetic())
                    .any(|w| w.len() > 2 && folded.contains(w))
        };
        if !taken
            && !super::holds(&value, surface)
            && !unaccented.contains(&folded)
            && can_emit(dict, &dict_key, &value)
        {
            dict.lexical_bases.entry(key).or_insert(base);
            dict.forward.insert(dict_key.clone(), value.clone());
            dict.reverse.insert(value.clone(), dict_key);
            return Some(value);
        }
    }
    None
}

pub(super) fn assign(
    seed: &[u8; 32],
    dict: &mut Dictionary,
    text: &str,
    original: &str,
    plan: &NominalStaging,
) -> Result<BTreeMap<ByteSpan, String>, TxtError> {
    let mut emitted = BTreeMap::new();
    // Fictitious values are compared without case nor accents.
    let unaccented = fold_name(original);
    for slot in &plan.values {
        let surface = slot.span.slice(text)?;
        let category = slot.kind.category();
        let dict_key: Key = (category, surface.to_owned());
        if let Some(known) = dict
            .values
            .get(&dict_key)
            .or_else(|| dict.forward.get(&dict_key))
        {
            emitted.insert(slot.span, known.clone());
            continue;
        }
        if slot.kind == ValueKind::PersonAlias
            && let Some(value) = surname(seed, dict, surface, &unaccented)
        {
            emitted.insert(slot.span, value);
            continue;
        }
        // Each writing of a neutral mask has its own, to restore as written.
        // No surname is free: the label, as for any value.
        let kind = match slot.kind {
            ValueKind::PersonAlias => ValueKind::AddressLine,
            kind => kind,
        };
        let owner = match kind {
            ValueKind::Cedex | ValueKind::AddressLine => format!("{:?}:{surface}", kind),
            _ => format!("{:?}:{}", kind, slot.key),
        };
        let mut chosen = None;
        let sounded = heard(original, surface);
        for attempt in 0..512u32 {
            let number = random(seed, category, &owner, attempt);
            let fixed = dict.value_bases.get(&owner).cloned();
            // A label is chosen on the written word itself.
            let read = match kind {
                ValueKind::Cedex | ValueKind::AddressLine => surface,
                _ => sounded,
            };
            let words = fixed.clone().unwrap_or_else(|| base(kind, read, number));
            // A new name keeps the elisions written before the real one, as
            // long as the lists can: the other family beats a failure.
            if fixed.is_none()
                && matches!(
                    kind,
                    ValueKind::Place | ValueKind::Department | ValueKind::Organization
                )
                && elision_rank(sounded, &words) > (attempt / 256) as u8
            {
                continue;
            }
            let shared = random(seed, category, &owner, 0);
            // A fictitious name never repeats a word of the real one.
            if fixed.is_none()
                && matches!(
                    kind,
                    ValueKind::Street | ValueKind::Organization | ValueKind::AddressAlias
                )
            {
                let real = fold_name(surface);
                if words.split(' ').any(|w| real.contains(&fold_name(w))) {
                    continue;
                }
            }
            let mut candidate = match kind {
                ValueKind::Place | ValueKind::Department => {
                    if fixed.is_none() && listed_place(&words.replace(' ', "")) {
                        continue;
                    }
                    place(surface, &words)
                }
                ValueKind::Street => street(surface, &words, shared)?,
                ValueKind::Organization => organization(surface, &words, shared),
                ValueKind::AddressAlias => style(surface, &words),
                ValueKind::PersonAlias => unreachable!("bound as a name is"),
                ValueKind::DepartmentCode
                | ValueKind::PostalCode
                | ValueKind::Cedex
                | ValueKind::AddressLine => words.clone(),
                ValueKind::CaseId => case_number(seed, surface, &words),
                ValueKind::BirthDate | ValueKind::Date => birth_date(
                    surface,
                    &slot.key,
                    words
                        .parse()
                        .map_err(|_| TxtError::IntegrityAt(Origin::BirthDate))?,
                )?,
            };
            // Two writings which render alike still restore apart.
            if fixed.is_some() && attempt > 0 {
                candidate = format!("{candidate} {}", attempt + 1);
            }
            let folded = fold_name(&candidate);
            if folded != fold_name(surface)
                && !super::holds(&candidate, surface)
                && !unaccented.contains(&folded)
                && !dict.reverse.contains_key(&candidate)
            {
                chosen = Some((candidate, words));
                break;
            }
        }
        // A writing too short for another of its shape ("M", "4") is written
        // everywhere else in the document: it takes the label.
        let (candidate, words) = match chosen {
            Some((candidate, words)) => (candidate, Some(words)),
            None => (0..512u32)
                .map(|attempt| {
                    super::neutral_label(surface, random(seed, category, &owner, attempt))
                })
                .find(|label| {
                    !super::holds(label, surface)
                        && !unaccented.contains(&fold_name(label))
                        && !dict.reverse.contains_key(label)
                })
                .map(|label| (label, None))
                .ok_or(TxtError::PseudonymExhausted)?,
        };
        if let Some(words) = words {
            dict.value_bases.entry(owner).or_insert(words);
        }
        dict.values.insert(dict_key.clone(), candidate.clone());
        dict.reverse.insert(candidate.clone(), dict_key);
        emitted.insert(slot.span, candidate);
    }
    Ok(emitted)
}

#[cfg(test)]
mod accent_tests {
    use super::*;
    use crate::txt::pseudonyms::{canonical, fold_name};

    fn value(seed: u16, surface: &str, kind: ValueKind, original: &str) -> String {
        let mut bytes = [0; 32];
        bytes[..2].copy_from_slice(&seed.to_le_bytes());
        let span = ByteSpan {
            start: 0,
            end: surface.len(),
        };
        let plan = NominalStaging {
            confirmed: Vec::new(),
            newer: false,
            slots: Vec::new(),
            roles: BTreeMap::new(),
            attached: BTreeMap::new(),
            residual: BTreeMap::new(),
            decisions: Vec::new(),
            values: vec![crate::txt::nominal_dictionary::ValueSlot {
                span,
                kind,
                key: fold_name(surface),
            }],
            asked: Vec::new(),
            initials: BTreeMap::new(),
        };
        let mut emitted = assign(
            &bytes,
            &mut Dictionary::default(),
            surface,
            &canonical(original),
            &plan,
        )
        .unwrap();
        emitted.remove(&span).unwrap()
    }

    /// The words of a fictitious value which carry an accent.
    fn accented_words(value: &str) -> Vec<String> {
        value
            .split(|c: char| !c.is_alphabetic())
            .filter(|word| word.chars().count() > 3 && fold_name(word) != word.to_lowercase())
            .map(str::to_owned)
            .collect()
    }

    /// "3 mars 1981" never becomes "13 mars 1981", whatever the draw and
    /// however the same day is written later.
    #[test]
    fn a_fictitious_date_never_contains_the_real_one() {
        for (key, writings) in [
            ("1981-3-3", ["3 mars 1981", "3/3/1981", "3.3.81"]),
            ("1950-5-1", ["1 mai 1950", "1/5/1950", "1-5-50"]),
            ("1977-1-2", ["2 janvier 1977", "2/1/1977", "2 janv. 1977"]),
        ] {
            for number in 0..800 {
                for surface in writings {
                    let value = birth_date(surface, key, number).unwrap();
                    assert!(!value.contains(surface), "{surface} -> {value}");
                }
            }
        }
    }

    #[test]
    fn a_fictitious_value_is_compared_without_accents() {
        for (kind, surface) in [
            (ValueKind::Place, "Xanville"),
            (ValueKind::Street, "rue Xanou"),
            (ValueKind::Organization, "association Xanou"),
        ] {
            let mut tried = 0;
            for seed in 0..256 {
                let neutral = value(seed, surface, kind, surface);
                if accented_words(&neutral).is_empty() {
                    continue;
                }
                tried += 1;
                // The document holds the unaccented form of the whole value.
                let plain = fold_name(&neutral);
                let original = format!("{surface}, puis {plain}.");
                let other = value(seed, surface, kind, &original);
                assert!(
                    !fold_name(&original).contains(&fold_name(&other)),
                    "{plain} -> {other}"
                );
            }
            assert!(tried > 0, "no accented value for {kind:?}");
        }
    }

    #[test]
    fn a_fictitious_value_never_repeats_an_unaccented_word_of_the_real_one() {
        for (kind, head) in [
            (ValueKind::Street, "rue"),
            (ValueKind::Organization, "association"),
        ] {
            let mut tried = 0;
            for seed in 0..256 {
                let neutral = value(seed, &format!("{head} Xanou"), kind, "");
                for word in accented_words(&neutral) {
                    tried += 1;
                    let surface = format!("{head} {}", fold_name(&word));
                    let other = value(seed, &surface, kind, &surface);
                    assert!(
                        !fold_name(&other).contains(&fold_name(&word)),
                        "{surface} -> {other}"
                    );
                }
            }
            assert!(tried > 0, "no accented value for {kind:?}");
        }
    }
}
