//! What the documents of one case already had replaced, by kind, so that the
//! next ones are searched for it. It is read from the dictionary when a review
//! is opened, sealed with it and kept with its saved copy.
#[cfg(feature = "nominal-dictionary")]
use super::{
    Category,
    nominal_dictionary::lexicon,
    surface::{lexical_canonical, name_hyphen, unbroken},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::txt) struct CaseMemory {
    /// Single words of people's names, as keys.
    pub names: BTreeSet<String>,
    /// The other values, as they were written.
    pub places: BTreeSet<String>,
    pub organizations: BTreeSet<String>,
    pub case_numbers: BTreeSet<String>,
}

impl CaseMemory {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
            && self.places.is_empty()
            && self.organizations.is_empty()
            && self.case_numbers.is_empty()
    }

    /// Leaves only what `known` does not hold.
    #[cfg(feature = "nominal-dictionary")]
    pub fn forget(&mut self, known: &Self) {
        self.names.retain(|v| !known.names.contains(v));
        self.places.retain(|v| !known.places.contains(v));
        self.organizations
            .retain(|v| !known.organizations.contains(v));
        self.case_numbers
            .retain(|v| !known.case_numbers.contains(v));
    }

    #[cfg(feature = "nominal-dictionary")]
    pub fn add(&mut self, category: Category, original: &str) {
        match category {
            // Words only: an initial or a particle says nothing alone.
            Category::Person => {
                let written = unbroken(original);
                let words: Vec<&str> = written
                    .split(|c: char| !c.is_alphabetic() && !name_hyphen(c))
                    .filter(|word| !word.is_empty())
                    .collect();
                for (at, word) in words.iter().enumerate() {
                    let halves: Vec<_> = word.split(name_hyphen).map(lexical_canonical).collect();
                    for half in &halves {
                        // "Saint" only when it is written as a name of its own.
                        let part = (halves.len() > 1 || at + 1 < words.len())
                            && lexicon::is_hagiographic(half);
                        if half.chars().count() > 1 && !part {
                            self.names.insert(half.clone());
                        }
                    }
                }
            }
            // A department code is a place too, but no word to look for.
            Category::Location if original.chars().any(char::is_alphabetic) => {
                self.places.insert(original.to_owned());
            }
            Category::Organization => {
                self.organizations.insert(original.to_owned());
            }
            Category::CaseId => {
                self.case_numbers.insert(original.to_owned());
            }
            _ => {}
        }
    }
}
