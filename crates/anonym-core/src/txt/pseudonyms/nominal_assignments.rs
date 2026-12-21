//! Reversible component pseudonyms of the nominal dictionary. One written
//! occurrence, compound included, maps to one emitted value.
use super::{
    Category, Dictionary, FEMININE_NAMES, Key, MASCULINE_NAMES, PERSON_SURNAMES, TxtError,
    canonical,
    lexical_assignments::{AMBIVALENT_NAMES, EPICENE, can_emit, generator_surface, matches_base},
    random, style,
};
use crate::txt::{
    ByteSpan,
    nominal_dictionary::{Gender, NominalStaging, Role, accent_key, bases, strip_accents},
    surface::{lexical_canonical, name_hyphen},
};
use std::collections::{BTreeMap, BTreeSet};

/// The pool of a role, then the one it falls back to when spent.
fn reservoir(role: Role) -> [&'static [&'static str]; 2] {
    let fallback: &[&str] = match role {
        Role::Ambivalent => PERSON_SURNAMES,
        _ => &[],
    };
    let pool = match role {
        Role::Given(Gender::Feminine) => FEMININE_NAMES,
        Role::Given(Gender::Masculine) => MASCULINE_NAMES,
        Role::Given(Gender::Unknown) => EPICENE,
        Role::Surname => PERSON_SURNAMES,
        Role::Ambivalent => AMBIVALENT_NAMES,
    };
    [pool, fallback]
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
    let free = |word: &str, used: &BTreeSet<String>| !original.contains(word) && !used.contains(word);
    let mut roles = BTreeMap::new();
    for key in needed
        .iter()
        .map(|&key| plan.attached.get(key).unwrap_or(key))
    {
        if chosen.contains_key(key) {
            continue;
        }
        // A plain spelling met after its accented one keeps the same base.
        let sibling = chosen
            .iter()
            .find(|(k, _)| *k != key && accent_key(k) == *key)
            .map(|(_, base)| strip_accents(base))
            .filter(|base| free(&canonical(base), &used));
        if let Some(base) = sibling {
            used.insert(canonical(&base));
            chosen.insert(key.clone(), base);
        } else {
            let role = plan.roles.get(key).ok_or(TxtError::Integrity)?;
            roles.insert(key.clone(), *role);
        }
    }
    let start = |key: &str| random(seed, Category::Person, key, 0) as usize;
    let new = bases(&roles, reservoir, start, |word| free(word, &used))
        .ok_or(TxtError::PseudonymExhausted)?;
    used.extend(new.values().map(|s| canonical(s)));
    chosen.extend(new);
    for (variant, base) in &plan.attached {
        if !needed.contains(variant) || dict.lexical_bases.contains_key(variant) {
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
                        && !original.contains(&k)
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
