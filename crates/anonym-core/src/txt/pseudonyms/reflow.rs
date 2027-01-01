//! A replacement which keeps the line break of its value is also recognized
//! written without it, or with the other line ending, when pasted text is
//! restored. Nothing here is stored:
//! the forms are read from the dictionary each time.

use super::{Category, Dictionary};
use crate::txt::surface::name_hyphen;
use std::collections::{BTreeMap, BTreeSet};

/// The original a form stands for, written on one line.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Joined {
    pub category: Category,
    pub original: String,
}

/// The one-line forms of every replacement which holds a break. A form is left
/// out when it is another replacement, stands for two different originals, or
/// is a real value of the case.
pub(super) fn forms(dictionary: &Dictionary) -> BTreeMap<String, Joined> {
    let real: BTreeSet<String> = dictionary
        .reverse
        .values()
        .chain(dictionary.forward.keys())
        .chain(dictionary.values.keys())
        .flat_map(|(category, original)| [original.clone(), joined(*category, original)])
        .collect();
    let mut found = BTreeMap::<String, Option<Joined>>::new();
    for (pseudonym, (category, original)) in &dictionary.reverse {
        if !pseudonym.contains(['\r', '\n']) {
            continue;
        }
        let one_line_original = joined(*category, original);
        let mut written: Vec<(String, String)> = one_line(pseudonym)
            .into_iter()
            .map(|form| (form, one_line_original.clone()))
            .collect();
        written.push(other_ending(pseudonym, original));
        for (form, original) in written {
            if dictionary.reverse.contains_key(&form) || real.contains(&form) {
                continue;
            }
            let joined = Joined {
                category: *category,
                original,
            };
            found
                .entry(form)
                .and_modify(|known| {
                    if known
                        .as_ref()
                        .is_some_and(|k| k.original != joined.original)
                    {
                        *known = None;
                    }
                })
                .or_insert(Some(joined));
        }
    }
    found
        .into_iter()
        .filter_map(|(form, joined)| Some((form, joined?)))
        .collect()
}

/// The lines of `value` and what was before each break: true for a hyphen.
fn lines(value: &str) -> Vec<&str> {
    value
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

/// How an answer may write a replacement on one line: each break removed or
/// turned into a space, and a hyphen at a break dropped with it.
fn one_line(pseudonym: &str) -> BTreeSet<String> {
    let lines = lines(pseudonym);
    let mut forms = BTreeSet::from([lines.concat(), lines.join(" ")]);
    let mut unhyphened = String::new();
    for (at, line) in lines.iter().enumerate() {
        let cut = at + 1 < lines.len();
        match line.strip_suffix(name_hyphen) {
            Some(kept) if cut => unhyphened.push_str(kept),
            _ => unhyphened.push_str(line),
        }
    }
    forms.insert(unhyphened);
    forms.retain(|form| !form.is_empty());
    forms
}

/// A replacement and its original with the line ending an answer may give
/// them instead: `\n` for `\r\n`, which a text area writes, or the reverse.
fn other_ending(pseudonym: &str, original: &str) -> (String, String) {
    let lines = |value: &str| value.replace("\r\n", "\n");
    if pseudonym.contains("\r\n") {
        (lines(pseudonym), lines(original))
    } else {
        (
            lines(pseudonym).replace('\n', "\r\n"),
            lines(original).replace('\n', "\r\n"),
        )
    }
}

/// The original on one line. Nothing goes between the halves of an address of
/// the web or of e-mail, nor after a hyphen, which before a lowercase letter
/// only cut a word; other halves take a space.
fn joined(category: Category, original: &str) -> String {
    let mut value = String::new();
    for line in lines(original) {
        if !value.is_empty() && !matches!(category, Category::Email | Category::Url) {
            if !value.ends_with(name_hyphen) {
                value.push(' ');
            } else if matches!(
                category,
                Category::Person | Category::Location | Category::Organization
            ) && line.starts_with(char::is_lowercase)
            {
                value.pop();
            }
        }
        value.push_str(line);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary(pairs: &[(Category, &str, &str)]) -> Dictionary {
        let mut dictionary = Dictionary::default();
        for &(category, pseudonym, original) in pairs {
            dictionary
                .reverse
                .insert(pseudonym.into(), (category, original.into()));
        }
        dictionary
    }

    fn read(dictionary: &Dictionary) -> Vec<(String, String)> {
        forms(dictionary)
            .into_iter()
            .map(|(form, joined)| (form, joined.original))
            .collect()
    }

    fn pair(form: &str, original: &str) -> (String, String) {
        (form.into(), original.into())
    }

    #[test]
    fn a_form_is_written_and_read_on_one_line() {
        use Category::*;
        let found = read(&dictionary(&[
            (Email, "x@courrier.invalid\n", "a.zar@\nexemple.invalid"),
            (PhoneNumber, "00\r\n67 62", "01\r\n99 00"),
        ]));
        assert_eq!(
            found,
            [
                pair("00\n67 62", "01\n99 00"),
                pair("00 67 62", "01 99 00"),
                pair("0067 62", "01 99 00"),
                pair("x@courrier.invalid", "a.zar@exemple.invalid"),
                pair("x@courrier.invalid\r\n", "a.zar@\r\nexemple.invalid"),
            ]
        );
        let name = read(&dictionary(&[(Person, "Paul-\nus", "Mail-\nlard")]));
        assert_eq!(
            name,
            [
                pair("Paul-\r\nus", "Mail-\r\nlard"),
                pair("Paul- us", "Maillard"),
                pair("Paul-us", "Maillard"),
                pair("Paulus", "Maillard"),
            ]
        );
    }

    #[test]
    fn an_ambiguous_form_is_not_used() {
        use Category::*;
        // Another replacement, two originals, and a real value of the case.
        let found = read(&dictionary(&[
            (Address, "4 rue\ndes Aulnes", "7 rue\ndes Ormes"),
            (Address, "4 rue des Aulnes", "9 quai Bas"),
            (PhoneNumber, "00\n11", "01\n22"),
            (PhoneNumber, "00\r\n11", "03\r\n44"),
            (Person, "Nora\nBelle", "Lise\nVorn"),
            (Person, "Zed", "Nora Belle"),
        ]));
        assert_eq!(
            found,
            [
                pair("4 rue\r\ndes Aulnes", "7 rue\r\ndes Ormes"),
                pair("4 ruedes Aulnes", "7 rue des Ormes"),
                pair("Nora\r\nBelle", "Lise\r\nVorn"),
                pair("NoraBelle", "Lise Vorn"),
            ]
        );
    }

    #[test]
    fn a_break_is_also_read_with_the_other_ending() {
        use Category::*;
        let found = read(&dictionary(&[(PhoneNumber, "00\r\n67", "01\r\n99")]));
        assert!(found.contains(&pair("00\n67", "01\n99")), "{found:?}");
        let found = read(&dictionary(&[(PhoneNumber, "00\n67", "01\n99")]));
        assert!(found.contains(&pair("00\r\n67", "01\r\n99")), "{found:?}");
        // Another replacement, and two originals, keep a form out.
        let found = read(&dictionary(&[
            (PhoneNumber, "00\r\n11", "01\n22"),
            (PhoneNumber, "00\n11", "03\n44"),
        ]));
        assert!(
            found.iter().all(|(form, _)| !form.contains('\n')),
            "{found:?}"
        );
    }
}
