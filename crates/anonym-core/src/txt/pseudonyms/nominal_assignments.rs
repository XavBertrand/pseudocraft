//! Reversible component pseudonyms of the nominal dictionary. One written
//! occurrence, compound included, maps to one emitted value.
use super::{
    Category, Dictionary, Key, TxtError, canonical, fold_name, holds,
    pools::{
        AMBIVALENT_NAMES, LIGATURE_NAMES, can_emit, generator_surface, matches_base,
        review::{FEMININE, MASCULINE, SURNAMES, UNISEX},
    },
    random, style,
};
use crate::txt::Origin;
use crate::txt::nominal_dictionary::lexicon::is_particle;
use crate::txt::{
    ByteSpan,
    nominal_context::horizontal,
    nominal_dictionary::{
        Gender, NominalStaging, Particle, Role, bases, derive, related, typographic_key,
    },
    surface::{lexical_canonical, name_hyphen, unbroken},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

/// Surnames written after "Le": Le Goff, Le Bihan, Le Gall… Neither these nor
/// those written after "La" are words or towns: a dictionary holds them alone.
const LE_NAMES: &[&str] = &[
    "Goff", "Bihan", "Gall", "Floch", "Guen", "Moal", "Meur", "Gouil", "Henaff", "Quéré", "Dantec",
    "Flohic", "Guellec", "Tallec", "Saout", "Rouzic",
];

/// Surnames written after "La": La Morandière, La Chesnaye…
const LA_NAMES: &[&str] = &[
    "Morandière",
    "Villardière",
    "Morinière",
    "Chesnaye",
    "Jousselinière",
    "Tremblaye",
    "Boulaye",
    "Fresnaye",
    "Rivaudière",
    "Poitevinière",
    "Mettrie",
    "Ménardière",
];

/// The pool of a role, its fallback when spent, then ligatured surnames, only
/// reached by a family which needs one.
fn reservoir(role: Role) -> [&'static [&'static str]; 3] {
    let fallback: &[&str] = match role {
        Role::Ambivalent(_) | Role::Bound(_) => &SURNAMES,
        _ => &[],
    };
    let pool = match role {
        Role::Given(Gender::Feminine) => &FEMININE,
        Role::Given(Gender::Masculine) => &MASCULINE,
        Role::Given(Gender::Unknown) => &UNISEX,
        Role::Surname => &SURNAMES,
        // Names which read with the particle written before them; the normal
        // surname pool follows once these are spent.
        Role::Bound(Particle::Le) => LE_NAMES,
        Role::Bound(Particle::La) => LA_NAMES,
        // A tie keeps the gender the list knows: never a name of the other one.
        Role::Ambivalent(Gender::Feminine) => &FEMININE,
        Role::Ambivalent(Gender::Masculine) => AMBIVALENT_NAMES,
        Role::Ambivalent(Gender::Unknown) => &UNISEX,
    };
    [pool, fallback, LIGATURE_NAMES]
}

/// A name glued to a number, as "BLANC-0042": the digits are copied, only
/// the name changes, and the writing stays one entry of the dictionary.
fn numbered_name(surface: &str) -> bool {
    let words: Vec<_> = surface
        .split(name_hyphen)
        .filter(|segment| !segment.contains(char::is_numeric))
        .collect();
    !words.is_empty() && words.iter().all(|word| generator_surface(word))
}

/// Bases already bound in this session, parts of bound compounds included.
fn known(dict: &Dictionary) -> BTreeMap<String, String> {
    let mut known = BTreeMap::new();
    for (key, base) in &dict.lexical_bases {
        let keys: Vec<_> = key.split(name_hyphen).collect();
        let values: Vec<_> = base.split(name_hyphen).collect();
        if keys.len() > 1 && keys.len() == values.len() {
            for (key, value) in keys.into_iter().zip(values) {
                // A half another name received since is not lent twice.
                let held = dict
                    .lexical_bases
                    .iter()
                    .any(|(other, base)| other != key && canonical(base) == canonical(value));
                if lexical_canonical(value) != key && !held {
                    known.entry(key.to_owned()).or_insert(value.to_owned());
                }
            }
        }
    }
    known.extend(dict.lexical_bases.clone());
    known
}

fn allocate(
    seed: &[u8; 32],
    dict: &Dictionary,
    original: &str,
    plan: &NominalStaging,
) -> Result<BTreeMap<String, String>, TxtError> {
    let mut used: BTreeSet<String> = dict.reverse.keys().map(|s| canonical(s)).collect();
    used.extend(dict.reserved_names.iter().cloned());
    used.extend(dict.person_surnames.iter().cloned());
    used.extend(dict.lexical_bases.values().map(|s| canonical(s)));
    let mut chosen = known(dict);
    used.extend(chosen.values().map(|base| canonical(base)));
    // Every real name the case already holds, word by word.
    let real: BTreeSet<String> = dict
        .forward
        .keys()
        .filter(|(category, _)| *category == Category::Person)
        .map(|(_, original)| original.as_str())
        .chain(dict.lexical_bases.keys().map(String::as_str))
        .flat_map(|original| original.split(|c: char| !c.is_alphabetic()))
        .filter(|word| word.chars().count() > 1)
        .map(fold_name)
        .collect();
    let needed: BTreeSet<&String> = plan
        .slots
        .iter()
        .flat_map(|(_, parts)| parts.iter().map(|(_, key)| key))
        .collect();
    let free =
        |word: &str, used: &BTreeSet<String>| !original.contains(word) && !used.contains(word);
    // A base key without an occurrence of its own still anchors its variants.
    let mut wanted = BTreeSet::new();
    for &key in &needed {
        wanted.insert(key);
        wanted.extend(plan.attached.get(key));
    }
    let mut roles = BTreeMap::new();
    for key in wanted {
        if chosen.contains_key(key) && !plan.attached.values().any(|root| root == key) {
            continue;
        }
        // A spelling met after another of the session keeps its pseudonym.
        let sibling = chosen
            .iter()
            .filter(|(k, _)| *k != key && typographic_key(k) == typographic_key(key))
            .find_map(|(k, base)| derive(base, k, key))
            .filter(|base| !chosen.contains_key(key) && free(&canonical(base), &used));
        if let Some(base) = sibling {
            used.insert(canonical(&base));
            chosen.insert(key.clone(), base);
        } else if let Some(role) = plan.roles.get(key) {
            roles.insert(key.clone(), *role);
        } else {
            return Err(TxtError::IntegrityAt(Origin::NameRole));
        }
    }
    let start = |key: &str| random(seed, Category::Person, key, 0) as usize;
    // No new name may hold a real one: "Bert" never becomes "Berthelot".
    let readable: BTreeSet<String> = real
        .iter()
        .cloned()
        .chain(
            needed
                .iter()
                .flat_map(|key| key.split(|c: char| !c.is_alphabetic()))
                .filter(|word| !is_particle(word))
                .map(fold_name),
        )
        .collect();
    // A new name is also refused when only case or accents tell it apart from
    // the original. Saved names and their written variants keep the exact check.
    let unaccented = fold_name(original);
    let new = bases(
        original,
        &roles,
        &plan.attached,
        &chosen,
        reservoir,
        start,
        |word| {
            let folded = fold_name(word);
            // Neither half of a composed name may be a word of the document.
            free(word, &used)
                && std::iter::once(folded.as_str())
                    .chain(folded.split(name_hyphen))
                    .all(|part| !unaccented.contains(part) && !real.contains(part))
                && !readable.iter().any(|name| holds(word, name))
        },
    )
    .ok_or(TxtError::PseudonymExhausted)?;
    used.extend(new.values().map(|s| canonical(s)));
    for (key, value) in new {
        chosen.entry(key).or_insert(value);
    }
    // A user may attach unrelated names: they share a numbered base.
    for (variant, base) in &plan.attached {
        if !needed.contains(variant)
            || related(base, variant)
            || dict.lexical_bases.contains_key(variant)
        {
            continue;
        }
        let base = chosen
            .get(base)
            .ok_or(TxtError::IntegrityAt(Origin::AttachmentBase))?;
        let value = (2..=512)
            .map(|i| format!("{base}-{i}"))
            .find(|value| free(&canonical(value), &used))
            .ok_or(TxtError::PseudonymExhausted)?;
        used.insert(canonical(&value));
        chosen.insert(variant.clone(), value);
    }
    Ok(chosen)
}

/// The names of the parts of one writing. A composed name the case already
/// holds keeps its own halves, whatever a half met alone has received since:
/// "Saint" left in "Saint-Clair" stays there.
fn held<'a>(
    text: &str,
    parts: &[(ByteSpan, String)],
    dict: &Dictionary,
    chosen: &'a BTreeMap<String, String>,
) -> Result<Cow<'a, BTreeMap<String, String>>, TxtError> {
    let mut names = Cow::Borrowed(chosen);
    let mut from = 0;
    while from < parts.len() {
        let mut to = from + 1;
        while to < parts.len() {
            let gap = text
                .get(parts[to - 1].0.end..parts[to].0.start)
                .ok_or(TxtError::InvalidSpan)?;
            let mut gap = gap.chars();
            if !(gap.next().is_some_and(name_hyphen) && gap.next().is_none()) {
                break;
            }
            to += 1;
        }
        let run = &parts[from..to];
        from = to;
        let written = ByteSpan {
            start: run[0].0.start,
            end: run[run.len() - 1].0.end,
        };
        let key = lexical_canonical(written.slice(text)?);
        let Some(base) = dict.lexical_bases.get(&key).filter(|_| run.len() > 1) else {
            continue;
        };
        let halves: Vec<_> = base.split(name_hyphen).collect();
        if halves.len() == run.len() {
            for ((_, part), half) in run.iter().zip(halves) {
                names.to_mut().insert(part.clone(), half.to_owned());
            }
        }
    }
    Ok(names)
}

/// `occurrence` with every part replaced by `render(part, base)`.
fn assemble(
    text: &str,
    occurrence: ByteSpan,
    parts: &[(ByteSpan, String)],
    chosen: &BTreeMap<String, String>,
    render: impl Fn(&str, &str) -> String,
) -> Result<String, TxtError> {
    let mut value = String::new();
    let mut at = occurrence.start;
    for (span, key) in parts {
        let base = chosen
            .get(key)
            .ok_or(TxtError::IntegrityAt(Origin::NamePart))?;
        value.push_str(text.get(at..span.start).ok_or(TxtError::InvalidSpan)?);
        value.push_str(&render(span.slice(text)?, base));
        at = span.end;
    }
    value.push_str(text.get(at..occurrence.end).ok_or(TxtError::InvalidSpan)?);
    Ok(value)
}

/// `assemble` for the writing without its line breaks.
fn whole(
    text: &str,
    occurrence: ByteSpan,
    parts: &[(ByteSpan, String)],
    chosen: &BTreeMap<String, String>,
    render: impl Fn(&str, &str) -> String,
) -> Result<String, TxtError> {
    let value = assemble(text, occurrence, parts, chosen, |part, base| {
        render(&unbroken(part), base)
    })?;
    Ok(unbroken(&value).into_owned())
}

/// The replacement of a name cut inside a word: the replacement of the whole
/// name, cut the same way, so that it restores this writing and no other. The
/// place nearest the original one which is free.
fn cut(
    dict: &mut Dictionary,
    written: &str,
    value: &str,
    used: &BTreeSet<String>,
    unaccented: &str,
) -> Result<String, TxtError> {
    let dict_key: Key = (Category::Person, written.to_owned());
    if let Some(value) = dict.forward.get(&dict_key) {
        if dict.reverse.get(value) != Some(&dict_key) {
            return Err(TxtError::IdentityConflict);
        }
        return Ok(value.clone());
    }
    let start = written.find(['\r', '\n']).ok_or(TxtError::InvalidSpan)?;
    let head = written[..start].trim_end();
    let tail = written[start..].trim_start();
    // The hyphen and the white space around the break, as written.
    let hyphen = head.chars().next_back().ok_or(TxtError::InvalidSpan)?;
    let gap = &written[head.len() - hyphen.len_utf8()..written.len() - tail.len()];
    let before = head.chars().count() - 1;
    // A capital after the break: the hyphen is the name's own, and the break
    // goes after the replacement's.
    let compound = tail.starts_with(char::is_uppercase);
    let kept = if compound {
        &gap[hyphen.len_utf8()..]
    } else {
        gap
    };
    // A short replacement has few places: numbers then keep writings apart.
    for number in 1..=64 {
        let value = match number {
            1 => value.to_owned(),
            _ => format!("{value}-{number}"),
        };
        let mut places: Vec<usize> = if compound {
            value
                .chars()
                .enumerate()
                .filter(|&(_, c)| name_hyphen(c))
                .map(|(at, _)| at + 1)
                .collect()
        } else {
            (1..value.chars().count()).collect()
        };
        places.sort_by_key(|&at| (at.abs_diff(before), at));
        for at in places {
            let split = value.char_indices().nth(at).map_or(value.len(), |c| c.0);
            let candidate = format!("{}{kept}{}", &value[..split], &value[split..]);
            if can_emit(dict, &dict_key, &candidate)
                && !used.contains(&canonical(&candidate))
                && !unaccented.contains(&fold_name(&candidate))
            {
                dict.forward.insert(dict_key.clone(), candidate.clone());
                dict.reverse.insert(candidate.clone(), dict_key);
                return Ok(candidate);
            }
        }
    }
    Err(TxtError::PseudonymExhausted)
}

/// `base` with the break of `original`, at the nearest place.
fn recut(original: &str, base: &str) -> String {
    let start = original.find(['\r', '\n']).unwrap_or(original.len());
    let head = original[..start].trim_end();
    let tail = original[start..].trim_start();
    let Some(hyphen) = head.chars().next_back() else {
        return base.to_owned();
    };
    let gap = &original[head.len() - hyphen.len_utf8()..original.len() - tail.len()];
    let at = (head.chars().count() - 1).clamp(1, base.chars().count().max(2) - 1);
    let split = base.char_indices().nth(at).map_or(base.len(), |c| c.0);
    format!("{}{gap}{}", &base[..split], &base[split..])
}

/// What `assign` would choose as bases, without binding anything.
pub(super) fn preview(
    seed: &[u8; 32],
    dict: &Dictionary,
    original: &str,
    plan: &NominalStaging,
) -> Result<BTreeMap<String, String>, TxtError> {
    allocate(seed, dict, original, plan)
}

pub(super) fn assign(
    seed: &[u8; 32],
    dict: &mut Dictionary,
    text: &str,
    original: &str,
    plan: &NominalStaging,
) -> Result<BTreeMap<ByteSpan, String>, TxtError> {
    let chosen = allocate(seed, dict, original, plan)?;
    let mut used: BTreeSet<String> = dict.reverse.keys().map(|s| canonical(s)).collect();
    used.extend(dict.reserved_names.iter().cloned());
    used.extend(dict.person_surnames.iter().cloned());
    let mut emitted = BTreeMap::new();
    let unaccented = fold_name(original);
    for (span, parts) in &plan.slots {
        if plan.initials.contains_key(&span.start) {
            continue;
        }
        let written = span.slice(text)?;
        // A writing cut at a line end follows the whole name, which an answer
        // pasted back writes: both are entries of the dictionary.
        let surface = unbroken(written);
        let surface = surface.as_ref();
        if !generator_surface(surface) && !numbered_name(surface) {
            return Err(TxtError::InvalidPseudonymSurface);
        }
        let dict_key: Key = (Category::Person, surface.to_owned());
        let key = lexical_canonical(surface);
        if dict.has_alias_owner(Category::Person, surface)
            || dict
                .names
                .contains_key(&(Category::Person, canonical(surface)))
            || (!dict.lexical_bases.contains_key(&key) && dict.forward.contains_key(&dict_key))
        {
            return Err(TxtError::IdentityConflict);
        }
        let names = held(text, parts, dict, &chosen)?;
        let base = whole(text, *span, parts, &names, |_, base| base.to_owned())?;
        dict.lexical_bases
            .entry(key.clone())
            .or_insert_with(|| base.clone());
        let bases: BTreeSet<String> = dict
            .lexical_bases
            .iter()
            .filter(|(k, _)| **k != key)
            .map(|(_, v)| canonical(v))
            .collect();
        if bases.contains(&canonical(&base)) {
            return Err(TxtError::IdentityConflict);
        }
        let rendered = whole(text, *span, parts, &names, style)?;
        let value = if let Some(value) = dict.forward.get(&dict_key) {
            if dict.reverse.get(value) != Some(&dict_key) || !matches_base(value, &base) {
                return Err(TxtError::IdentityConflict);
            }
            value.clone()
        } else {
            let value = std::iter::once(rendered.clone())
                .chain((1..=512).map(|i| format!("{rendered}-{i}")))
                .find(|value| {
                    let k = canonical(value);
                    can_emit(dict, &dict_key, value)
                        && !unaccented.contains(&fold_name(&k))
                        && (!used.contains(&k) || canonical(&base) == k)
                        && !bases.contains(&k)
                })
                .ok_or(TxtError::PseudonymExhausted)?;
            used.insert(canonical(&value));
            dict.forward.insert(dict_key.clone(), value.clone());
            dict.reverse.insert(value.clone(), dict_key);
            value
        };
        let value = if surface == written {
            value
        } else {
            cut(dict, written, &value, &used, &unaccented)?
        };
        used.insert(canonical(&value));
        emitted.insert(*span, value);
    }
    for (span, parts) in &plan.slots {
        let Some(&initials) = plan.initials.get(&span.start) else {
            continue;
        };
        let value = abbreviated(
            seed,
            dict,
            text,
            plan,
            &chosen,
            *span,
            parts,
            initials,
            &used,
            &unaccented,
        )?;
        used.insert(canonical(&value));
        emitted.insert(*span, value);
    }
    Ok(emitted)
}

/// Letters a replacement initial is drawn from when the given name is unknown:
/// vowel for vowel and consonant for consonant. No "M", read as "Monsieur".
const VOWEL_INITIALS: &str = "AEIO";
const CONSONANT_INITIALS: &str = "BCDFGJKLNPRSTV";

fn initial_letters(written: &str) -> Vec<(usize, char)> {
    written
        .char_indices()
        .filter(|(_, c)| c.is_alphabetic())
        .collect()
}

/// The initials already emitted for this very abbreviation, however spaced.
fn earlier(dict: &Dictionary, letters: &str, family: &[&str]) -> Option<Vec<char>> {
    dict.forward
        .iter()
        .find_map(|((category, original), value)| {
            let shape = |written: &str| {
                let (mut initials, mut names) = (Vec::new(), Vec::new());
                for word in written.split(|c: char| !c.is_alphanumeric()) {
                    match word.chars().count() {
                        0 => {}
                        1 => initials.extend(word.chars()),
                        _ => names.push(lexical_canonical(word)),
                    }
                }
                (initials, names)
            };
            let (old, names) = shape(original);
            (*category == Category::Person
                && fold_name(&old.iter().collect::<String>()) == fold_name(letters)
                && names.iter().map(String::as_str).eq(family.iter().copied()))
            .then(|| shape(value).0)
            .filter(|new| new.len() == old.len())
        })
}

/// "C. Vautrin" is a correspondence of its own: the initial of the replacement
/// given name, and the replacement surname.
#[allow(clippy::too_many_arguments)]
fn abbreviated(
    seed: &[u8; 32],
    dict: &mut Dictionary,
    text: &str,
    plan: &NominalStaging,
    chosen: &BTreeMap<String, String>,
    span: ByteSpan,
    parts: &[(ByteSpan, String)],
    initials: ByteSpan,
    used: &BTreeSet<String>,
    unaccented: &str,
) -> Result<String, TxtError> {
    let surface = span.slice(text)?;
    let dict_key: Key = (Category::Person, surface.to_owned());
    if let Some(value) = dict.forward.get(&dict_key) {
        if dict.reverse.get(value) != Some(&dict_key) {
            return Err(TxtError::IdentityConflict);
        }
        return Ok(value.clone());
    }
    let written = initials.slice(text)?;
    let places = initial_letters(written);
    let letters: String = places.iter().map(|&(_, c)| c).collect();
    let family: Vec<&str> = parts.iter().map(|(_, key)| key.as_str()).collect();
    // The given names written in full beside this surname, whose initials are
    // those letters.
    let mut known = BTreeSet::new();
    for pair in plan.slots.windows(2) {
        for (given, name) in [(&pair[0], &pair[1]), (&pair[1], &pair[0])] {
            let gap = text
                .get(pair[0].0.end..pair[1].0.start)
                .is_some_and(|gap| !gap.is_empty() && gap.chars().all(horizontal));
            // The surname may be written alone here and compound in full.
            let same = family.iter().all(|key| name.1.iter().any(|p| p.1 == *key));
            if !gap || !same || given.1.len() != places.len() {
                continue;
            }
            let mut new = Vec::new();
            for ((_, key), &(_, letter)) in given.1.iter().zip(&places) {
                let first = |word: &str| word.chars().next();
                let fits = first(key)
                    .is_some_and(|c| fold_name(&c.to_string()) == fold_name(&letter.to_string()));
                let base = chosen.get(key).and_then(|base| first(base));
                new.extend(base.filter(|_| fits).and_then(|c| c.to_uppercase().next()));
            }
            if new.len() == places.len() {
                known.insert(new);
            }
        }
    }
    let known = match known.len() {
        1 => known.pop_first(),
        _ => earlier(dict, &letters, &family),
    }
    // "M. Robert" is how "Monsieur Robert" is written: a given name bound to
    // an "M" lends no initial, or two originals would share one writing.
    .filter(|new| new.first() != Some(&'M'));
    let owner = format!("initial:{}:{}", fold_name(&letters), family.join(" "));
    for attempt in 0..512u32 {
        let new: Vec<char> = match (&known, attempt) {
            (Some(known), 0) => known.clone(),
            _ => places
                .iter()
                .enumerate()
                .map(|(at, &(_, real))| {
                    let real = fold_name(&real.to_string());
                    let pool = if "aeiouy".contains(&real) {
                        VOWEL_INITIALS
                    } else {
                        CONSONANT_INITIALS
                    };
                    let pool: Vec<char> = pool
                        .chars()
                        .filter(|c| c.to_lowercase().to_string() != real)
                        .collect();
                    let draw = random(seed, Category::Person, &owner, attempt * 8 + at as u32);
                    pool[draw as usize % pool.len()]
                })
                .collect(),
        };
        let mut all = parts.to_vec();
        let mut bases = chosen.clone();
        for (at, (&(offset, real), new)) in places.iter().zip(new).enumerate() {
            let start = initials.start + offset;
            // A key no written name can have.
            let key = format!("\0{at}");
            all.push((
                ByteSpan {
                    start,
                    end: start + real.len_utf8(),
                },
                key.clone(),
            ));
            bases.insert(key, new.to_string());
        }
        all.sort_by_key(|p| p.0);
        let mut value = assemble(text, span, &all, &bases, |original, base| {
            match original.chars().count() {
                1 => base.to_owned(),
                // A name both abbreviated and cut keeps its break.
                _ => match original.find(['\r', '\n']) {
                    Some(_) => recut(original, base),
                    None => style(original, base),
                },
            }
        })?;
        // Past every letter, a number keeps two writings apart.
        if attempt >= 64 {
            value = format!("{value}-{}", attempt - 63);
        }
        if can_emit(dict, &dict_key, &value)
            && !used.contains(&canonical(&value))
            && !unaccented.contains(&fold_name(&value))
        {
            dict.forward.insert(dict_key.clone(), value.clone());
            dict.reverse.insert(value.clone(), dict_key);
            return Ok(value);
        }
    }
    Err(TxtError::PseudonymExhausted)
}

#[cfg(test)]
mod original_word_tests {
    use super::*;
    use crate::txt::nominal_dictionary::{lexicon, listed_place};
    use crate::txt::pseudonyms::{fold_name, repeats_a_word};

    fn unaccented(value: &str) -> String {
        let folded = fold_name(value);
        let mut chars = folded.chars();
        chars
            .next()
            .map(|first| first.to_uppercase().chain(chars).collect())
            .unwrap_or_default()
    }

    /// The pseudonym drawn for a surname detected alone, after `seed`.
    fn base_of(name: &str, role: Role, seed: [u8; 32]) -> String {
        drawn(&Dictionary::default(), name, role, seed)
    }

    fn drawn(dictionary: &Dictionary, name: &str, role: Role, seed: [u8; 32]) -> String {
        let source = format!("La note cite {name} ce jour.");
        let start = source.find(name).unwrap();
        let span = ByteSpan {
            start,
            end: start + name.len(),
        };
        let key = lexical_canonical(name);
        let plan = NominalStaging {
            confirmed: Vec::new(),
            newer: false,
            slots: vec![(span, vec![(span, key.clone())])],
            roles: BTreeMap::from([(key.clone(), role)]),
            attached: BTreeMap::new(),
            residual: BTreeMap::new(),
            decisions: Vec::new(),
            values: Vec::new(),
            asked: Vec::new(),
            initials: BTreeMap::new(),
        };
        let mut chosen = allocate(&seed, dictionary, &canonical(&source), &plan).unwrap();
        chosen.remove(&key).unwrap()
    }

    fn seed(number: u16) -> [u8; 32] {
        let mut seed = [0; 32];
        seed[..2].copy_from_slice(&number.to_le_bytes());
        seed
    }

    /// "Saint" stays in "Saint-Clair" in a first document; a later one which
    /// also meets "Saint" alone must write the composed name as before.
    #[test]
    fn a_composed_name_keeps_its_writing_when_a_half_is_met_alone() {
        let source = "La note cite Saint-Clair ce jour.";
        let at = |part: &str| {
            let start = source.find(part).unwrap();
            ByteSpan {
                start,
                end: start + part.len(),
            }
        };
        let mut dictionary = Dictionary::default();
        let key: Key = (Category::Person, "Saint-Clair".to_owned());
        dictionary
            .lexical_bases
            .insert("saint-clair".to_owned(), "Saint-Jobard".to_owned());
        dictionary
            .forward
            .insert(key.clone(), "Saint-Jobard".to_owned());
        dictionary.reverse.insert("Saint-Jobard".to_owned(), key);
        let parts = vec![
            (at("Saint"), "saint".to_owned()),
            (at("Clair"), "clair".to_owned()),
        ];
        let plan = NominalStaging {
            confirmed: Vec::new(),
            newer: false,
            slots: vec![(at("Saint-Clair"), parts)],
            roles: BTreeMap::from([
                ("saint".to_owned(), Role::Surname),
                ("clair".to_owned(), Role::Surname),
            ]),
            attached: BTreeMap::new(),
            residual: BTreeMap::new(),
            decisions: Vec::new(),
            values: Vec::new(),
            asked: Vec::new(),
            initials: BTreeMap::new(),
        };
        let emitted = assign(&seed(3), &mut dictionary, source, &canonical(source), &plan).unwrap();
        assert_eq!(emitted[&at("Saint-Clair")], "Saint-Jobard");
    }

    /// The halves of a composed pseudonym stand for the halves of its name: no
    /// other name of the case receives one.
    #[test]
    fn a_name_never_shares_the_half_of_a_composed_pseudonym() {
        let holding = |entries: &[(&str, &str)]| {
            let mut dictionary = Dictionary::default();
            for (key, base) in entries {
                dictionary
                    .lexical_bases
                    .insert((*key).to_owned(), (*base).to_owned());
            }
            dictionary
        };
        for number in 0..64 {
            // Drawn after the composed name.
            let free = base_of("Julianna", Role::Given(Gender::Feminine), seed(number));
            let composed = format!("Dorian-{free}");
            let held = holding(&[("anne-lise", &composed)]);
            let other = drawn(
                &held,
                "Julianna",
                Role::Given(Gender::Feminine),
                seed(number),
            );
            assert_ne!(other, free);
            // Drawn before it was known to be a half.
            let held = holding(&[("anne-lise", &composed), ("julianna", &free)]);
            let lise = drawn(&held, "Lise", Role::Given(Gender::Feminine), seed(number));
            assert_ne!(lise, free);
        }
    }

    /// A dictionary entry holds the name without its particle: a later
    /// document of the case which writes "brun" or "porte" could not be
    /// exported.
    #[test]
    fn the_names_after_a_particle_are_not_words() {
        let words: Vec<_> = LE_NAMES
            .iter()
            .chain(LA_NAMES)
            .filter(|name| {
                let key = lexical_canonical(name);
                lexicon::is_common_word(&key)
                    || lexicon::is_function_word(&key)
                    || lexicon::is_civil_title(&key)
                    || lexicon::is_particle(&key)
                    || listed_place(name)
            })
            .collect();
        assert!(words.is_empty(), "{words:?}");
        assert!(LE_NAMES.len() >= 10 && LA_NAMES.len() >= 10);
    }

    /// "Bert" is never replaced by "Lambert" or "Bertin".
    #[test]
    fn a_fictitious_name_never_contains_the_real_one() {
        for name in ["Bert", "Mart", "Roux", "Anne"] {
            for number in 0..512 {
                for role in [Role::Surname, Role::Given(Gender::Feminine)] {
                    let base = base_of(name, role, seed(number));
                    assert!(
                        !fold_name(&base).contains(&fold_name(name)),
                        "{name} -> {base}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_name_written_without_accents_never_receives_the_accented_one() {
        let lists = [
            &SURNAMES[..],
            &FEMININE,
            &MASCULINE,
            &UNISEX,
            AMBIVALENT_NAMES,
            LE_NAMES,
            LA_NAMES,
        ];
        let names: BTreeSet<String> = lists
            .concat()
            .into_iter()
            .filter(|name| fold_name(name) != name.to_lowercase())
            .map(unaccented)
            .collect();
        assert!(names.contains("Benoit") && names.contains("Noel"));
        let roles = [
            Role::Surname,
            Role::Given(Gender::Feminine),
            Role::Given(Gender::Masculine),
            Role::Given(Gender::Unknown),
            Role::Ambivalent(Gender::Unknown),
        ];
        let mut leaks = BTreeSet::new();
        for name in &names {
            for role in roles {
                for number in 0..1024 {
                    let base = base_of(name, role, seed(number));
                    if repeats_a_word(&base, name) {
                        leaks.insert(format!("{name} -> {base}"));
                    }
                }
            }
        }
        assert!(leaks.is_empty(), "{} leaks: {leaks:?}", leaks.len());
    }

    #[test]
    fn a_saved_name_confused_with_the_document_is_numbered() {
        let source = "Marc signe avec Benoit.";
        let span = ByteSpan { start: 0, end: 4 };
        let plan = NominalStaging {
            confirmed: Vec::new(),
            newer: false,
            slots: vec![(span, vec![(span, "marc".to_owned())])],
            roles: BTreeMap::new(),
            attached: BTreeMap::new(),
            residual: BTreeMap::new(),
            decisions: Vec::new(),
            values: Vec::new(),
            asked: Vec::new(),
            initials: BTreeMap::new(),
        };
        let mut dict = Dictionary::default();
        dict.lexical_bases
            .insert("marc".to_owned(), "Benoît".to_owned());
        let emitted = assign(&seed(0), &mut dict, source, &canonical(source), &plan).unwrap();
        // The saved base is kept: only the value confused with the name of the
        // document is refused, and the numbered one still shows that base.
        assert_eq!(emitted[&span], "Benoît-1");
        assert_eq!(dict.lexical_bases["marc"], "Benoît");
    }

    #[test]
    fn a_name_detected_alone_never_appears_in_its_base() {
        // Every fiftieth name of the lists of the review.
        let names: BTreeSet<_> = [&SURNAMES[..], &FEMININE, &MASCULINE]
            .concat()
            .into_iter()
            .step_by(50)
            .collect();
        let roles = [
            Role::Surname,
            Role::Given(Gender::Feminine),
            Role::Given(Gender::Masculine),
            Role::Ambivalent(Gender::Unknown),
        ];
        let mut leaks = Vec::new();
        for name in names {
            let source = format!("La note cite {name} ce jour.");
            let start = source.find(name).unwrap();
            let span = ByteSpan {
                start,
                end: start + name.len(),
            };
            let key = lexical_canonical(name);
            for role in roles {
                let plan = NominalStaging {
                    confirmed: Vec::new(),
                    newer: false,
                    slots: vec![(span, vec![(span, key.clone())])],
                    roles: BTreeMap::from([(key.clone(), role)]),
                    attached: BTreeMap::new(),
                    residual: BTreeMap::new(),
                    decisions: Vec::new(),
                    values: Vec::new(),
                    asked: Vec::new(),
                    initials: BTreeMap::new(),
                };
                for seed in 0..8 {
                    let chosen = allocate(
                        &[seed; 32],
                        &Dictionary::default(),
                        &canonical(&source),
                        &plan,
                    )
                    .unwrap();
                    if repeats_a_word(&chosen[&key], name) {
                        leaks.push(format!("{name} -> {}", chosen[&key]));
                    }
                }
            }
        }
        assert!(leaks.is_empty(), "{} leaks: {leaks:?}", leaks.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dictionary may already bind a given name to an "M" one.
    #[test]
    fn a_given_name_bound_to_an_m_lends_no_initial() {
        let text = "Hugo Perrin puis H. Perrin";
        let span = |word: &str, from: usize| {
            let start = from + text[from..].find(word).unwrap();
            ByteSpan {
                start,
                end: start + word.len(),
            }
        };
        let plan = NominalStaging {
            confirmed: Vec::new(),
            newer: false,
            slots: vec![
                (span("Hugo", 0), vec![(span("Hugo", 0), "hugo".into())]),
                (
                    span("Perrin", 0),
                    vec![(span("Perrin", 0), "perrin".into())],
                ),
                (
                    span("H. Perrin", 0),
                    vec![(span("Perrin", 15), "perrin".into())],
                ),
            ],
            roles: BTreeMap::new(),
            attached: BTreeMap::new(),
            residual: BTreeMap::new(),
            decisions: Vec::new(),
            values: Vec::new(),
            asked: Vec::new(),
            initials: BTreeMap::new(),
        };
        let chosen = BTreeMap::from([
            ("hugo".into(), "Marc".into()),
            ("perrin".into(), "Robert".into()),
        ]);
        for seed in 0..64 {
            let value = abbreviated(
                &[seed; 32],
                &mut Dictionary::default(),
                text,
                &plan,
                &chosen,
                span("H. Perrin", 0),
                &plan.slots[2].1,
                span("H.", 0),
                &BTreeSet::new(),
                "",
            )
            .unwrap();
            assert!(
                value.ends_with(". Robert") && !value.starts_with(['H', 'M']),
                "{value}"
            );
        }
    }
}
