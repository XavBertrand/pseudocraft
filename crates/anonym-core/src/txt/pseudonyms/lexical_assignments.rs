use super::{
    Category, Dictionary, FEMININE_NAMES, Key, MASCULINE_NAMES, PERSON_SURNAMES, TxtError,
    canonical, random, style,
};
use crate::txt::{
    ByteSpan,
    lexical_components::{ComponentClass, ComponentGender, LexicalKey, component_key},
    surface::{lexical_canonical, name_hyphen},
};
use std::collections::{BTreeMap, BTreeSet};

// Small neutral list for documentary ambiguity. A true exhausted pool
// blocks rather than using a real source token or alias of another key.
pub(super) const EPICENE: &[&str] = &[
    "Camille",
    "Claude",
    "Dominique",
    "Sacha",
    "Morgan",
    "Alix",
    "Charlie",
    "Lou",
    "Noa",
    "Eden",
    "Marion",
    "Maël",
    "Ariel",
    "Andréa",
    "Céleste",
];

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

pub(super) fn assign(
    seed: &[u8; 32],
    dict: &mut Dictionary,
    text: &str,
    original: &str,
    slots: &BTreeMap<ByteSpan, LexicalKey>,
) -> Result<BTreeMap<ByteSpan, String>, TxtError> {
    let mut used: BTreeSet<_> = dict.reverse.keys().map(|s| canonical(s)).collect();
    used.extend(dict.reserved_names.iter().cloned());
    used.extend(dict.person_surnames.iter().cloned());
    let mut bases: BTreeSet<_> = dict.lexical_bases.values().map(|s| canonical(s)).collect();
    const MIXED_MASCULINE: &[&str] = &[
        "Alexis", "Martin", "Laurent", "Claude", "André", "Michel", "Thomas", "Rémi", "Robin",
        "Olivier", "Marin", "Valentin", "Romain", "Noël", "Germain", "Julien", "Gaël",
    ];
    const MIXED_FEMININE: &[&str] = &[
        "Rose",
        "Violette",
        "Claire",
        "Florence",
        "Claude",
        "Camille",
        "Dominique",
        "Aurore",
        "Agathe",
        "Alice",
    ];
    let mut emitted = BTreeMap::new();
    for (&span, key) in slots {
        let surface = span.slice(text)?;
        if component_key(surface) != key.key || !generator_surface(surface) {
            return Err(TxtError::InvalidPseudonymSurface);
        }
        let dict_key = (Category::Person, surface.to_owned());
        if dict.has_alias_owner(Category::Person, surface)
            || dict
                .names
                .contains_key(&(Category::Person, canonical(surface)))
        {
            return Err(TxtError::IdentityConflict);
        }
        let known = dict.lexical_bases.get(&key.key).cloned();
        if known.is_none() && dict.forward.contains_key(&dict_key) {
            return Err(TxtError::IdentityConflict);
        }
        let pool = match (key.class, key.gender) {
            (ComponentClass::Surname, _) => PERSON_SURNAMES,
            (ComponentClass::Mixed, ComponentGender::UnprovenOrConflicting) => EPICENE,
            (ComponentClass::Mixed, ComponentGender::Masculine) => MIXED_MASCULINE,
            (ComponentClass::Mixed, ComponentGender::Feminine) => MIXED_FEMININE,
            (_, ComponentGender::Masculine) => MASCULINE_NAMES,
            (_, ComponentGender::Feminine) => FEMININE_NAMES,
            _ => EPICENE,
        };
        let separators = separators(surface);
        let base = if let Some(base) = known {
            let first = base.split(separator).next().unwrap_or(&base);
            if key.gender != ComponentGender::UnprovenOrConflicting
                && key.class != ComponentClass::Surname
                && !pool.contains(&first)
                && !EPICENE.contains(&first)
            {
                return Err(TxtError::IdentityConflict);
            }
            base
        } else {
            let start = random(seed, Category::Person, &key.key, 0) as usize % pool.len();
            let candidate = (0..pool.len())
                .map(|i| {
                    let mut value = pool[(start + i) % pool.len()].to_owned();
                    for (j, sep) in separators.iter().enumerate() {
                        value.push_str(&lexical_canonical(sep));
                        value.push_str(pool[(start + i + j + 1) % pool.len()]);
                    }
                    value
                })
                .find(|value| {
                    let word = lexical_canonical(value);
                    !original.contains(&word)
                        && !used.contains(&word)
                        && !bases.contains(&word)
                        && value
                            .split(separator)
                            .all(|part| !original.contains(&canonical(part)))
                })
                .ok_or(TxtError::PseudonymExhausted)?;
            bases.insert(canonical(&candidate));
            dict.lexical_bases
                .insert(key.key.clone(), candidate.clone());
            candidate
        };
        let mut words = base.split(separator).filter(|word| !word.is_empty());
        let Some(first) = words.next() else {
            return Err(TxtError::InvalidPseudonymSurface);
        };
        let mut shaped = first.to_owned();
        for sep in separators {
            shaped.push_str(sep);
            shaped.push_str(words.next().ok_or(TxtError::IdentityConflict)?);
        }
        if words.next().is_some() {
            return Err(TxtError::IdentityConflict);
        }
        let rendered = style(surface, &shaped);
        let existing = dict.forward.get(&dict_key);
        let value = if let Some(value) = existing {
            if dict.reverse.get(value) != Some(&dict_key) || !matches_base(value, &base) {
                return Err(TxtError::IdentityConflict);
            }
            value.clone()
        } else {
            let variants = rendered.clone();
            let one = std::iter::once(rendered).chain((1..=512).map(|i| format!("{variants}-{i}")));
            let value = one
                .into_iter()
                .find(|value| {
                    let k = canonical(value);
                    can_emit(dict, &dict_key, value)
                        && !original.contains(&k)
                        && (!used.contains(&k) || canonical(&base) == k)
                        && (canonical(&base) == k || !bases.contains(&k))
                })
                .ok_or(TxtError::PseudonymExhausted)?;
            used.insert(canonical(&value));
            dict.forward.insert(dict_key.clone(), value.clone());
            dict.reverse.insert(value.clone(), dict_key);
            value
        };
        emitted.insert(span, value);
    }
    Ok(emitted)
}

pub(super) fn can_emit(dict: &Dictionary, key: &Key, value: &str) -> bool {
    !value.is_empty()
        && dict.reverse.iter().all(|(emitted, orig)| {
            canonical(emitted) != canonical(value)
                || (emitted != value
                    && component_key(&orig.1) == component_key(&key.1)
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

fn separator(c: char) -> bool {
    crate::txt::nominal_context::horizontal(c) || name_hyphen(c) || matches!(c, '’' | '\'')
}

fn separators(value: &str) -> Vec<&str> {
    let mut result = vec![];
    let mut start = None;
    for (i, c) in value.char_indices() {
        if separator(c) {
            start.get_or_insert(i);
        } else if let Some(old) = start.take() {
            result.push(&value[old..i]);
        }
    }
    result
}

#[cfg(all(test, feature = "nominal-dictionary"))]
mod tests {
    use super::*;
    use crate::txt::nominal_dictionary::lexicon;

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
