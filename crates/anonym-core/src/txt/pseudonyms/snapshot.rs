use super::{
    Category, Dictionary, Key, Revision, TxtError, TxtSession, canonical, date_surface, layout,
    parse_date, preserve_whitespace, surname,
};
use aho_corasick::AhoCorasick;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use time::Duration;

const VERSION: u32 = 1;

/// Portable representation of a dictionary revision. Handle as confidential data.
/// Inverse entries, collision reservations and the matcher are derived on load.
#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DictionarySnapshot {
    version: u32,
    seed: [u8; 32],
    date_shift: Option<i64>,
    substitutions: Vec<Assignment>,
    name_bases: Vec<Assignment>,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    category: Category,
    original: String,
    pseudonym: String,
}

impl Assignment {
    fn from_map(map: &BTreeMap<Key, String>) -> Vec<Self> {
        map.iter()
            .map(|((category, original), pseudonym)| Self {
                category: *category,
                original: original.clone(),
                pseudonym: pseudonym.clone(),
            })
            .collect()
    }
}

impl TxtSession {
    pub fn snapshot(&self) -> DictionarySnapshot {
        let dictionary = &self.revision.dictionary;
        DictionarySnapshot {
            version: VERSION,
            seed: self.seed,
            date_shift: dictionary.date_shift,
            substitutions: Assignment::from_map(&dictionary.forward),
            name_bases: Assignment::from_map(&dictionary.names),
        }
    }

    pub fn from_snapshot(snapshot: DictionarySnapshot) -> Result<Self, TxtError> {
        let DictionarySnapshot {
            version,
            seed,
            date_shift,
            substitutions,
            name_bases,
        } = snapshot;
        if version != VERSION
            || date_shift.is_some_and(|days| !(366..=3652).contains(&days.unsigned_abs()))
            || date_shift.is_some()
                != substitutions
                    .iter()
                    .any(|entry| entry.category == Category::Date)
        {
            return Err(TxtError::Integrity);
        }
        let mut dictionary = Dictionary {
            date_shift,
            ..Dictionary::default()
        };
        let mut owners = BTreeMap::new();
        for entry in substitutions {
            let Assignment {
                category,
                original,
                pseudonym,
            } = entry;
            if !valid_surface(&original) || !valid_replacement(&original, &pseudonym) {
                return Err(TxtError::Integrity);
            }
            if category == Category::Date {
                let shifted = parse_date(&original)
                    .and_then(|date| date.checked_add(Duration::days(date_shift?)))
                    .filter(|date| (1..=9999).contains(&date.year()))
                    .ok_or(TxtError::Integrity)?;
                if preserve_whitespace(&original, date_surface(&original, shifted)) != pseudonym {
                    return Err(TxtError::Integrity);
                }
            }
            let folded = canonical(&pseudonym);
            let owner = (category, canonical(&original));
            let key = (category, original);
            if folded == owner.1
                || owners
                    .get(&folded)
                    .is_some_and(|previous| *previous != owner)
                || dictionary
                    .forward
                    .insert(key.clone(), pseudonym.clone())
                    .is_some()
                || dictionary.reverse.insert(pseudonym, key).is_some()
            {
                return Err(TxtError::Integrity);
            }
            owners.insert(folded, owner);
        }
        for Assignment {
            category,
            original,
            pseudonym,
        } in name_bases
        {
            if !matches!(
                category,
                Category::Person | Category::Organization | Category::Location
            ) || !valid_surface(&original)
                || canonical(&original) != original
                || !valid_surface(&pseudonym)
                || !dictionary.reserved_names.insert(canonical(&pseudonym))
                || (category == Category::Person
                    && (pseudonym.split_whitespace().count() != 2
                        || !dictionary
                            .person_surnames
                            .insert(canonical(surname(&pseudonym)))))
                || dictionary
                    .names
                    .insert((category, original), pseudonym)
                    .is_some()
            {
                return Err(TxtError::Integrity);
            }
        }
        let matcher = if dictionary.reverse.is_empty() {
            None
        } else {
            Some(AhoCorasick::new(dictionary.reverse.keys()).map_err(|_| TxtError::Integrity)?)
        };
        Ok(Self {
            seed,
            revision: Arc::new(Revision {
                dictionary,
                matcher,
            }),
        })
    }

    /// Whether this state preserves all allocations and generator settings of a prior revision.
    pub fn preserves(&self, prior: &Self) -> bool {
        let dictionary = &self.revision.dictionary;
        let prior_dictionary = &prior.revision.dictionary;
        self.seed == prior.seed
            && prior_dictionary
                .date_shift
                .is_none_or(|days| dictionary.date_shift == Some(days))
            && prior_dictionary
                .forward
                .iter()
                .all(|(key, value)| dictionary.forward.get(key) == Some(value))
            && prior_dictionary
                .names
                .iter()
                .all(|(key, value)| dictionary.names.get(key) == Some(value))
    }
}

fn valid_surface(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && !text.contains('\0')
}

fn valid_replacement(original: &str, pseudonym: &str) -> bool {
    if valid_surface(pseudonym) {
        return true;
    }
    // A one-component replacement can carry the source's structural separators
    // after that component. Validate the exact layout before loading such a key.
    let component = pseudonym.trim_end();
    valid_surface(component)
        && component.split_whitespace().count() == 1
        && layout(original, component) == pseudonym
}
