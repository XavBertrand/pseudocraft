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

/// An article, a particle or a word of grammar.
#[cfg(feature = "nominal-dictionary")]
fn small(key: &str) -> bool {
    lexicon::is_particle(key) || lexicon::is_function_word(key) || lexicon::is_legal_stopword(key)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::txt) struct CaseMemory {
    /// Single words of people's names, as keys.
    pub names: BTreeSet<String>,
    /// The other values, as they were written.
    pub places: BTreeSet<String>,
    pub organizations: BTreeSet<String>,
    pub case_numbers: BTreeSet<String>,
    /// Words written as a name of their own, outside any composed writing:
    /// no organization holding them stops the search.
    #[cfg(feature = "nominal-dictionary")]
    #[serde(skip)]
    own: BTreeSet<String>,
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

    /// Once every value is added: an ordinary word which an organization
    /// holds is only looked for with the whole organization.
    #[cfg(feature = "nominal-dictionary")]
    pub fn settle(&mut self) {
        let held: BTreeSet<String> = self
            .organizations
            .iter()
            .flat_map(|value| value.split(|c: char| !c.is_alphabetic()))
            .map(lexical_canonical)
            .collect();
        self.names.retain(|name| {
            self.own.contains(name) || !(held.contains(name) && lexicon::is_common_word(name))
        });
        self.organizations.retain(|value| {
            let key = lexical_canonical(value);
            value.contains(char::is_whitespace) || !(lexicon::is_common_word(&key) || small(&key))
        });
    }

    #[cfg(feature = "nominal-dictionary")]
    pub fn add(&mut self, category: Category, original: &str) {
        match category {
            // Words only: an initial or a small word says nothing alone.
            Category::Person => {
                let written = unbroken(original);
                let words: Vec<&str> = written
                    .split(|c: char| !c.is_alphabetic() && !name_hyphen(c))
                    .filter(|word| !word.is_empty())
                    .collect();
                for (at, word) in words.iter().enumerate() {
                    let halves: Vec<_> = word.split(name_hyphen).map(lexical_canonical).collect();
                    let composed = halves.len() > 1;
                    if composed {
                        self.names.insert(lexical_canonical(word));
                    }
                    for half in halves {
                        // Of a composed writing, an ordinary word is only
                        // looked for with the whole; "Saint" only when it is
                        // written as a name of its own.
                        let part = composed && lexicon::is_common_word(&half)
                            || (composed || at + 1 < words.len())
                                && lexicon::is_hagiographic(&half);
                        let small = small(&half) && !lexicon::is_hagiographic(&half);
                        if half.chars().count() > 1 && !small && !part {
                            if !composed {
                                self.own.insert(half.clone());
                            }
                            self.names.insert(half);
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

#[cfg(all(test, feature = "nominal-dictionary"))]
mod tests {
    use super::*;

    #[test]
    fn a_surname_of_its_own_stays_whatever_organization_shares_it() {
        let mut memory = CaseMemory::default();
        memory.add(Category::Person, "Paul Moulin");
        memory.add(Category::Person, "Jean-Gestion");
        memory.add(Category::Organization, "Moulin Gestion");
        memory.settle();
        assert!(memory.names.contains("moulin"));
        assert!(!memory.names.contains("gestion"));
    }
}
