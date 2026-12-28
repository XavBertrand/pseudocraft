use super::{
    Category, Dictionary, Key, Revision, TxtError, TxtSession, canonical, explains_key,
    neutral_identity, preserve_whitespace, shifted_date_surface, surname,
};
use crate::txt::{
    detection::Form,
    review::{identity_category, mapping_category, masked_owner_id, separate_owner},
};
use aho_corasick::AhoCorasick;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
};

const LEGACY_VERSION: u32 = 1;
const STRUCTURAL_SUFFIX_VERSION: u32 = 2;
const ALIAS_OWNER_VERSION: u32 = 3;
const IDENTITY_FORM_VERSION: u32 = 4;
const REVIEWED_IDENTITY_VERSION: u32 = 5;
const NEUTRAL_IDENTITY_VERSION: u32 = 6;
const LEXICAL_VERSION: u32 = 7;
/// Adds the value dictionaries; older revisions keep their exact encoding.
const VALUE_VERSION: u32 = 8;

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    alias_owners: Vec<AliasOwner>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reviewed: Vec<ReviewedAssignment>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    lexical_bases: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    values: Vec<Assignment>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    value_bases: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pairs: Option<Vec<(String, String)>>,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    category: Category,
    original: String,
    pseudonym: String,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct AliasOwner {
    category: Category,
    original: String,
    owner: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    form: Option<Form>,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct ReviewedAssignment {
    category: Category,
    original: String,
    owner: String,
    form: Form,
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
    pub(in crate::txt) fn dictionary_digest(&self) -> Result<[u8; 32], TxtError> {
        if let Some(digest) = self.revision.digest.get() {
            return Ok(*digest);
        }
        let mut hash = Sha256::new();
        serde_json::to_writer(&mut hash, &self.snapshot()).map_err(|_| TxtError::Integrity)?;
        let digest = hash.finalize().into();
        let _ = self.revision.digest.set(digest);
        Ok(digest)
    }

    pub fn snapshot(&self) -> DictionarySnapshot {
        let dictionary = &self.revision.dictionary;
        DictionarySnapshot {
            version: if !dictionary.values.is_empty() {
                VALUE_VERSION
            } else if !dictionary.lexical_bases.is_empty() {
                LEXICAL_VERSION
            } else if dictionary
                .reviewed
                .values()
                .any(|owners| owners.keys().any(|owner| masked_owner_id(owner).is_some()))
            {
                NEUTRAL_IDENTITY_VERSION
            } else if !dictionary.reviewed.is_empty() {
                REVIEWED_IDENTITY_VERSION
            } else if !dictionary.identity_forms.is_empty() {
                IDENTITY_FORM_VERSION
            } else if !dictionary.alias_owners.is_empty() {
                ALIAS_OWNER_VERSION
            } else if dictionary.reverse.keys().any(|key| key.trim_end() != key) {
                STRUCTURAL_SUFFIX_VERSION
            } else {
                LEGACY_VERSION
            },
            seed: self.seed,
            date_shift: dictionary.date_shift,
            lexical_bases: dictionary.lexical_bases.clone(),
            values: Assignment::from_map(&dictionary.values),
            value_bases: dictionary.value_bases.clone(),
            pairs: dictionary
                .pairs
                .as_ref()
                .map(|pairs| pairs.iter().cloned().collect()),
            substitutions: Assignment::from_map(&dictionary.forward),
            name_bases: Assignment::from_map(&dictionary.names),
            alias_owners: dictionary
                .alias_owners
                .iter()
                .map(|(key, owner)| AliasOwner {
                    category: key.0,
                    original: key.1.clone(),
                    owner: owner.clone(),
                    form: dictionary.identity_forms.get(key).copied(),
                })
                .collect(),
            reviewed: dictionary
                .reviewed
                .iter()
                .flat_map(|((category, original), owners)| {
                    owners
                        .iter()
                        .map(|(owner, (form, pseudonym))| ReviewedAssignment {
                            category: *category,
                            original: original.clone(),
                            owner: owner.clone(),
                            form: *form,
                            pseudonym: pseudonym.clone(),
                        })
                })
                .collect(),
        }
    }

    pub fn from_snapshot(snapshot: DictionarySnapshot) -> Result<Self, TxtError> {
        let DictionarySnapshot {
            version,
            seed,
            date_shift,
            substitutions,
            name_bases,
            alias_owners,
            reviewed,
            lexical_bases,
            values,
            value_bases,
            pairs,
        } = snapshot;
        if !matches!(
            version,
            LEGACY_VERSION
                | STRUCTURAL_SUFFIX_VERSION
                | ALIAS_OWNER_VERSION
                | IDENTITY_FORM_VERSION
                | REVIEWED_IDENTITY_VERSION
                | NEUTRAL_IDENTITY_VERSION
                | LEXICAL_VERSION
                | VALUE_VERSION
        ) {
            return Err(TxtError::UnsupportedDictionaryVersion);
        }
        if (version == VALUE_VERSION) == values.is_empty()
            || values.is_empty() && !value_bases.is_empty()
        {
            return Err(TxtError::Integrity);
        }
        // Under the value version, the rest is checked as what it would be alone.
        let version = if version != VALUE_VERSION {
            version
        } else if !lexical_bases.is_empty() {
            LEXICAL_VERSION
        } else if reviewed
            .iter()
            .any(|entry| masked_owner_id(&entry.owner).is_some())
        {
            NEUTRAL_IDENTITY_VERSION
        } else if !reviewed.is_empty() {
            REVIEWED_IDENTITY_VERSION
        } else if alias_owners.iter().any(|entry| entry.form.is_some()) {
            IDENTITY_FORM_VERSION
        } else if !alias_owners.is_empty() {
            ALIAS_OWNER_VERSION
        } else {
            STRUCTURAL_SUFFIX_VERSION
        };
        if (version == LEXICAL_VERSION) == lexical_bases.is_empty() {
            return Err(TxtError::Integrity);
        }
        let version = if version != LEXICAL_VERSION {
            version
        } else if reviewed
            .iter()
            .any(|entry| masked_owner_id(&entry.owner).is_some())
        {
            NEUTRAL_IDENTITY_VERSION
        } else if !reviewed.is_empty() {
            REVIEWED_IDENTITY_VERSION
        } else if alias_owners.iter().any(|entry| entry.form.is_some()) {
            IDENTITY_FORM_VERSION
        } else if !alias_owners.is_empty() {
            ALIAS_OWNER_VERSION
        } else {
            STRUCTURAL_SUFFIX_VERSION
        };
        if date_shift.is_some_and(|days| !(366..=3652).contains(&days.unsigned_abs()))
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
                let expected =
                    shifted_date_surface(&original, date_shift.ok_or(TxtError::Integrity)?)
                        .ok_or(TxtError::Integrity)?;
                if preserve_whitespace(&original, expected) != pseudonym {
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
            ) || !(valid_surface(&original) && canonical(&original) == original
                || version >= REVIEWED_IDENTITY_VERSION
                    && mapping_category(category)
                    && separate_owner(&original))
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
        if (version >= REVIEWED_IDENTITY_VERSION) == reviewed.is_empty()
            || (version == NEUTRAL_IDENTITY_VERSION)
                != reviewed
                    .iter()
                    .any(|entry| masked_owner_id(&entry.owner).is_some())
            || (version < REVIEWED_IDENTITY_VERSION
                && ((version >= ALIAS_OWNER_VERSION) == alias_owners.is_empty()
                    || (version == IDENTITY_FORM_VERSION)
                        != alias_owners.iter().any(|entry| entry.form.is_some())))
        {
            return Err(TxtError::Integrity);
        }
        for AliasOwner {
            category,
            original,
            owner,
            form,
        } in alias_owners
        {
            let key = (category, original);
            if let Some(form) = form {
                let emitted = dictionary.forward.get(&key).ok_or(TxtError::Integrity)?;
                let base = dictionary
                    .names
                    .get(&(category, owner.clone()))
                    .ok_or(TxtError::Integrity)?;
                if !form.valid_for(category) || !explains_key(category, base, form, &key.1, emitted)
                {
                    return Err(TxtError::Integrity);
                }
                dictionary.identity_forms.insert(key.clone(), form);
            }
            if !matches!(category, Category::Person | Category::Organization)
                || separate_owner(&owner)
                || !dictionary.forward.contains_key(&key)
                || !dictionary.names.contains_key(&(category, owner.clone()))
                || dictionary.alias_owners.insert(key, owner).is_some()
            {
                return Err(TxtError::Integrity);
            }
        }
        for ReviewedAssignment {
            category,
            original,
            owner,
            form,
            pseudonym,
        } in reviewed
        {
            let key = (category, original);
            let explained = if let Some(marker) = neutral_identity(&owner, &key.1) {
                version == NEUTRAL_IDENTITY_VERSION
                    && identity_category(category)
                    && form == Form::Full
                    && marker == pseudonym
            } else {
                dictionary
                    .names
                    .get(&(category, owner.clone()))
                    .is_some_and(|base| explains_key(category, base, form, &key.1, &pseudonym))
            };
            let folded = canonical(&pseudonym);
            let valid_form =
                form.valid_for(category) || (category == Category::Location && form == Form::Full);
            if !valid_form
                || !valid_surface(&key.1)
                || !valid_replacement(&key.1, &pseudonym)
                || folded == canonical(&key.1)
                || !explained
                || owners.contains_key(&folded)
                || dictionary
                    .reviewed
                    .entry(key.clone())
                    .or_default()
                    .insert(owner, (form, pseudonym.clone()))
                    .is_some()
                || dictionary.reverse.insert(pseudonym, key.clone()).is_some()
            {
                return Err(TxtError::Integrity);
            }
            owners.insert(folded, (category, canonical(&key.1)));
        }
        // A lexical key must have at least one emitted, reversible surface.
        // Names and roles are never decoded as a fictitious identity owner.
        if !lexical_bases.is_empty() {
            use crate::txt::surface::lexical_canonical;
            let mut used = BTreeSet::new();
            for (key, base) in &lexical_bases {
                let base_key = lexical_canonical(base);
                let explains = |alias: &str| {
                    let rendered = lexical_canonical(alias.trim_end());
                    rendered == base_key
                        || rendered
                            .strip_prefix(&base_key)
                            .and_then(|tail| tail.strip_prefix('-'))
                            .is_some_and(|tail| {
                                tail.parse::<u16>().is_ok_and(|i| (1..=512).contains(&i))
                            })
                };
                let emitted = dictionary.forward.iter().any(|((kind, surface), alias)| {
                    *kind == Category::Person
                        && lexical_canonical(surface) == *key
                        && explains(alias)
                });
                if !valid_surface(key)
                    || lexical_canonical(key) != *key
                    || !valid_surface(base)
                    || base_key == *key
                    || !used.insert(base_key.clone())
                    || dictionary.reserved_names.contains(&base_key)
                    || dictionary.person_surnames.contains(&base_key)
                    || !emitted
                {
                    return Err(TxtError::Integrity);
                }
            }
        }
        dictionary.lexical_bases = lexical_bases;
        for Assignment {
            category,
            original,
            pseudonym,
        } in values
        {
            let key = (category, original);
            if !valid_surface(&key.1)
                || !valid_surface(&pseudonym)
                || canonical(&pseudonym) == canonical(&key.1)
                || dictionary
                    .values
                    .insert(key.clone(), pseudonym.clone())
                    .is_some()
                || dictionary.reverse.insert(pseudonym, key).is_some()
            {
                return Err(TxtError::Integrity);
            }
        }
        if value_bases.values().any(|base| !valid_surface(base)) {
            return Err(TxtError::Integrity);
        }
        dictionary.value_bases = value_bases;
        if pairs.iter().flatten().any(|(one, other)| {
            !dictionary.reverse.contains_key(one) && !valid_surface(one)
                || !dictionary.reverse.contains_key(other) && !valid_surface(other)
        }) {
            return Err(TxtError::Integrity);
        }
        dictionary.pairs = pairs.map(|pairs| pairs.into_iter().collect());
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
                digest: Default::default(),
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
                .alias_owners
                .iter()
                .all(|(key, value)| dictionary.alias_owners.get(key) == Some(value))
            && prior_dictionary
                .identity_forms
                .iter()
                .all(|(key, value)| dictionary.identity_forms.get(key) == Some(value))
            && prior_dictionary.reviewed.iter().all(|(key, owners)| {
                dictionary.reviewed.get(key).is_some_and(|new| {
                    owners
                        .iter()
                        .all(|(owner, entry)| new.get(owner) == Some(entry))
                })
            })
            && prior_dictionary
                .values
                .iter()
                .all(|(key, value)| dictionary.values.get(key) == Some(value))
            && prior_dictionary
                .value_bases
                .iter()
                .all(|(key, value)| dictionary.value_bases.get(key) == Some(value))
            && prior_dictionary
                .lexical_bases
                .iter()
                .all(|(key, value)| dictionary.lexical_bases.get(key) == Some(value))
            && prior_dictionary
                .names
                .iter()
                .all(|(key, value)| dictionary.names.get(key) == Some(value))
            && prior_dictionary.pairs.as_ref().is_none_or(|prior| {
                dictionary
                    .pairs
                    .as_ref()
                    .is_some_and(|new| new.is_superset(prior))
            })
    }
}

fn valid_surface(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && !text.contains('\0')
}

fn valid_replacement(original: &str, pseudonym: &str) -> bool {
    if valid_surface(pseudonym) {
        return true;
    }
    // M4E.2B also wrote this shape under version 1. Validate both versions
    // against the historical separator contract, independent of future rendering.
    static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let component = pseudonym.trim_end();
    valid_surface(component)
        && component.split_whitespace().count() == 1
        && SPACE
            .find_iter(original)
            .map(|gap| gap.as_str())
            .filter(|gap| gap.bytes().any(|byte| byte != b' '))
            .flat_map(str::bytes)
            .eq(pseudonym[component.len()..].bytes())
}
