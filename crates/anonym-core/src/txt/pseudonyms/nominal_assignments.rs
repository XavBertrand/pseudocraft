//! Reversible component pseudonyms of the nominal dictionary. One written
//! occurrence, compound included, maps to one emitted value.
use super::{
    Category, Dictionary, FEMININE_NAMES, Key, MASCULINE_NAMES, PERSON_SURNAMES, TxtError,
    canonical, fold_name,
    pools::{AMBIVALENT_NAMES, EPICENE, LIGATURE_NAMES, can_emit, generator_surface, matches_base},
    random, style,
};
use crate::txt::{
    ByteSpan,
    nominal_dictionary::{
        Gender, NominalStaging, Particle, Role, bases, derive, related, typographic_key,
    },
    surface::{lexical_canonical, name_hyphen},
};
use std::collections::{BTreeMap, BTreeSet};

/// Surnames written after "Le": Le Goff, Le Bihan, Le Gall…
const LE_NAMES: &[&str] = &[
    "Goff", "Bihan", "Gall", "Floch", "Guen", "Corre", "Moal", "Meur", "Gouil", "Roux", "Brun",
    "Bras", "Du", "Henaff", "Lay", "Quéré",
];

/// Surnames written after "La": La Fontaine, La Roche, La Porte…
const LA_NAMES: &[&str] = &[
    "Fontaine", "Roche", "Porte", "Croix", "Salle", "Motte", "Borde", "Barre", "Rivière", "Forge",
];

/// The pool of a role, its fallback when spent, then ligatured surnames, only
/// reached by a family which needs one.
fn reservoir(role: Role) -> [&'static [&'static str]; 3] {
    let fallback: &[&str] = match role {
        Role::Ambivalent(_) | Role::Bound(_) => PERSON_SURNAMES,
        _ => &[],
    };
    let pool = match role {
        Role::Given(Gender::Feminine) => FEMININE_NAMES,
        Role::Given(Gender::Masculine) => MASCULINE_NAMES,
        Role::Given(Gender::Unknown) => EPICENE,
        Role::Surname => PERSON_SURNAMES,
        // Names which read with the particle written before them; the normal
        // surname pool follows once these are spent.
        Role::Bound(Particle::Le) => LE_NAMES,
        Role::Bound(Particle::La) => LA_NAMES,
        // A tie keeps the gender the list knows: never a name of the other one.
        Role::Ambivalent(Gender::Feminine) => FEMININE_NAMES,
        Role::Ambivalent(Gender::Masculine) => AMBIVALENT_NAMES,
        Role::Ambivalent(Gender::Unknown) => EPICENE,
    };
    [pool, fallback, LIGATURE_NAMES]
}

/// Bases already bound in this session, parts of bound compounds included.
fn known(dict: &Dictionary) -> BTreeMap<String, String> {
    let mut known = BTreeMap::new();
    for (key, base) in &dict.lexical_bases {
        let keys: Vec<_> = key.split(name_hyphen).collect();
        let values: Vec<_> = base.split(name_hyphen).collect();
        if keys.len() > 1 && keys.len() == values.len() {
            for (key, value) in keys.into_iter().zip(values) {
                if lexical_canonical(value) != key {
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
            return Err(TxtError::Integrity);
        }
    }
    let start = |key: &str| random(seed, Category::Person, key, 0) as usize;
    // A new name is also refused when only case or accents tell it apart from
    // the original. Saved names and their written variants keep the exact check.
    let unaccented = fold_name(original);
    let new = bases(&roles, &plan.attached, &chosen, reservoir, start, |word| {
        free(word, &used) && !unaccented.contains(&fold_name(word))
    })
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
        let base = chosen.get(base).ok_or(TxtError::Integrity)?;
        let value = (2..=512)
            .map(|i| format!("{base}-{i}"))
            .find(|value| free(&canonical(value), &used))
            .ok_or(TxtError::PseudonymExhausted)?;
        used.insert(canonical(&value));
        chosen.insert(variant.clone(), value);
    }
    Ok(chosen)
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
        let base = chosen.get(key).ok_or(TxtError::Integrity)?;
        value.push_str(text.get(at..span.start).ok_or(TxtError::InvalidSpan)?);
        value.push_str(&render(span.slice(text)?, base));
        at = span.end;
    }
    value.push_str(text.get(at..occurrence.end).ok_or(TxtError::InvalidSpan)?);
    Ok(value)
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
        let surface = span.slice(text)?;
        if !generator_surface(surface) {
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
        let base = assemble(text, *span, parts, &chosen, |_, base| base.to_owned())?;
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
        let rendered = assemble(text, *span, parts, &chosen, style)?;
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
        emitted.insert(*span, value);
    }
    Ok(emitted)
}

#[cfg(test)]
mod original_word_tests {
    use super::*;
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
        let source = format!("La note cite {name} ce jour.");
        let start = source.find(name).unwrap();
        let span = ByteSpan {
            start,
            end: start + name.len(),
        };
        let key = lexical_canonical(name);
        let plan = NominalStaging {
            slots: vec![(span, vec![(span, key.clone())])],
            roles: BTreeMap::from([(key.clone(), role)]),
            attached: BTreeMap::new(),
            residual: BTreeMap::new(),
            decisions: Vec::new(),
            values: Vec::new(),
            asked: Vec::new(),
        };
        let mut chosen =
            allocate(&seed, &Dictionary::default(), &canonical(&source), &plan).unwrap();
        chosen.remove(&key).unwrap()
    }

    fn seed(number: u16) -> [u8; 32] {
        let mut seed = [0; 32];
        seed[..2].copy_from_slice(&number.to_le_bytes());
        seed
    }

    #[test]
    fn a_name_written_without_accents_never_receives_the_accented_one() {
        let lists = [
            PERSON_SURNAMES,
            FEMININE_NAMES,
            MASCULINE_NAMES,
            EPICENE,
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
            slots: vec![(span, vec![(span, "marc".to_owned())])],
            roles: BTreeMap::new(),
            attached: BTreeMap::new(),
            residual: BTreeMap::new(),
            decisions: Vec::new(),
            values: Vec::new(),
            asked: Vec::new(),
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
        let names: BTreeSet<_> = [PERSON_SURNAMES, FEMININE_NAMES, MASCULINE_NAMES]
            .concat()
            .into_iter()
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
                    slots: vec![(span, vec![(span, key.clone())])],
                    roles: BTreeMap::from([(key.clone(), role)]),
                    attached: BTreeMap::new(),
                    residual: BTreeMap::new(),
                    decisions: Vec::new(),
                    values: Vec::new(),
                    asked: Vec::new(),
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
