//! The values of a case other than names, found however the user types them:
//! a date by its value, a number without its separators, an address without
//! its house number.
use super::words::{Word, fold, words};
use super::*;
use anonym_core::txt::nominal_dictionary::lexicon;

const MONTHS: [[&str; 12]; 2] = [
    [
        "janvier",
        "fevrier",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "aout",
        "septembre",
        "octobre",
        "novembre",
        "decembre",
    ],
    [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ],
];

/// What separates the groups of one number or date.
fn joins(gap: &str) -> bool {
    !gap.is_empty()
        && gap.chars().count() <= 3
        && gap.chars().all(|c| " .-/_\u{a0}\u{202f}".contains(c))
}

/// The day, month and year, in small letters without accents. The year is as
/// written: two digits stay two.
pub(super) type Date = (u32, u32, u32);

fn number(word: &str, digits: std::ops::RangeInclusive<usize>) -> Option<u32> {
    (digits.contains(&word.len()) && word.bytes().all(|b| b.is_ascii_digit()))
        .then(|| word.parse().ok())
        .flatten()
}

fn month(word: &str) -> Option<u32> {
    if let Some(value) = number(word, 1..=2) {
        return (1..=12).contains(&value).then_some(value);
    }
    MONTHS
        .iter()
        .find_map(|names| names.iter().position(|&name| name == word))
        .map(|at| at as u32 + 1)
}

fn day(word: &str) -> Option<u32> {
    let word = word.strip_suffix("er").unwrap_or(word);
    number(word, 1..=2).filter(|value| (1..=31).contains(value))
}

/// A full date written by these three words.
fn date(a: &str, b: &str, c: &str) -> Option<Date> {
    if let Some(year) = number(a, 4..=4) {
        return Some((day(c)?, month(b)?, year));
    }
    let year = number(c, 4..=4).or_else(|| number(c, 2..=2))?;
    Some((day(a)?, month(b)?, year))
}

/// The date written from `all[at]`, over three words.
fn date_at(text: &str, all: &[Word], at: usize) -> Option<Date> {
    let [a, b, c] = *all.get(at..at + 3)? else {
        return None;
    };
    if !joins(&text[a.end..b.start]) || !joins(&text[b.end..c.start]) {
        return None;
    }
    let part = |w: Word| fold(&text[w.start..w.end]);
    date(&part(a), &part(b), &part(c))
}

/// The whole of `value` as a date.
fn as_date(value: &str) -> Option<Date> {
    let all = words(value);
    (all.len() == 3).then(|| date_at(value, &all, 0)).flatten()
}

/// Letters and digits only. A French number written from abroad is read as at
/// home.
fn compact(value: &str, phone: bool) -> String {
    let letters: String = value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if phone {
        for prefix in ["0033", "33"] {
            if let Some(rest) = letters.strip_prefix(prefix)
                && (rest.len() == 9 || rest.len() == 10 && rest.starts_with('0'))
            {
                return format!("0{}", rest.trim_start_matches('0'));
            }
        }
    }
    letters
}

/// One value the case replaces.
pub(super) struct Value {
    pub original: String,
    pub category: Category,
}

/// What the case replaces besides people, by how it is recognised.
#[derive(Default)]
pub(super) struct Values {
    /// Mails, web addresses and accounts: compared without capitals.
    literal: Vec<Value>,
    dates: Vec<(Date, Value)>,
    numbers: Vec<(String, Value)>,
    /// Folded words.
    pub words: Vec<(Vec<String>, String, Category)>,
    /// The street of an address, without number, postcode and town.
    streets: Vec<(Vec<String>, String)>,
}

fn folded(value: &str) -> Vec<String> {
    words(value)
        .iter()
        .map(|w| fold(&value[w.start..w.end]))
        .collect()
}

fn street(parts: &[String]) -> Option<Vec<String>> {
    let digits = |word: &str| word.starts_with(|c: char| c.is_ascii_digit());
    let from = parts
        .iter()
        .position(|w| !digits(w) && !matches!(w.as_str(), "bis" | "ter" | "quater"))?;
    let to = parts[from..]
        .iter()
        .position(|w| w.len() == 5 && w.bytes().all(|b| b.is_ascii_digit()))
        .map_or(parts.len(), |at| from + at);
    let street = &parts[from..to];
    (street.len() >= 2 && street.len() < parts.len()).then(|| street.to_vec())
}

impl Values {
    pub fn add(&mut self, original: &str, category: Category) {
        use Category::*;
        let value = || Value {
            original: original.to_owned(),
            category,
        };
        if matches!(category, Email | Url | Username) || original.contains('@') {
            self.literal.push(value());
            return;
        }
        if let Some(date) = as_date(original) {
            self.dates.push((date, value()));
            return;
        }
        let parts = folded(original);
        let numbered = original.chars().any(|c| c.is_ascii_digit());
        if category == Address
            && let Some(street) = street(&parts)
        {
            self.streets.push((street, original.to_owned()));
        }
        let named = matches!(category, Location | Organization | Address | SensitiveData);
        let letters = parts.iter().map(String::len).sum::<usize>();
        // "29000" is a number, "14 rue des Lilas" is read word by word.
        let pure = numbered
            && original
                .split(|c: char| !c.is_alphabetic())
                .all(|w| w.chars().count() < 3);
        if !named || pure {
            let key = compact(original, category == PhoneNumber);
            if key.len() > 1 {
                self.numbers.push((key, value()));
            }
        } else if letters > 2 {
            self.words.push((parts, original.to_owned(), category));
        }
    }

    /// The longest value first: "Saint Martin des Champs" before "Martin".
    pub fn sort(&mut self) {
        self.words
            .sort_by_key(|(parts, ..)| std::cmp::Reverse(parts.len()));
        self.numbers
            .sort_by_key(|(key, _)| std::cmp::Reverse(key.len()));
    }

    /// The value which `joined`, letters and digits only, writes.
    pub fn compact_match(&self, joined: &str) -> Option<&str> {
        let whole = |value: &str| compact(&fold(value), false);
        let number = self.numbers.iter().find(|(key, value)| {
            let phone = value.category == Category::PhoneNumber;
            key == joined || phone && *key == compact(joined, true)
        });
        if let Some((_, value)) = number {
            return Some(&value.original);
        }
        // A date written without separators.
        let date = self.dates.iter().find(|((day, month, year), _)| {
            joined == format!("{year}{month:02}{day:02}")
                || joined == format!("{day:02}{month:02}{year}")
        });
        if let Some((_, value)) = date {
            return Some(&value.original);
        }
        if let Some(value) = self.literal.iter().find(|v| whole(&v.original) == joined) {
            return Some(&value.original);
        }
        let worded = self.words.iter().find(|(parts, _, category)| {
            parts.concat() == joined
                // "zorvany" for "Zorvany Services".
                || *category == Category::Organization
                    && parts.len() > 1
                    && joined.len() > 3
                    && parts.iter().any(|p| p == joined && !lexicon::is_common_word(p))
        });
        if let Some((_, original, _)) = worded {
            return Some(original);
        }
        self.streets
            .iter()
            .find(|(parts, _)| parts.concat() == joined)
            .map(|(_, original)| original.as_str())
    }

    /// The date of the case which these three words write.
    pub fn date_of(&self, a: &str, b: &str, c: &str) -> Option<&str> {
        let (day, month, year) = date(a, b, c)?;
        self.dates
            .iter()
            .find(|((d, m, y), _)| (*d, *m, *y) == (day, month, year))
            .map(|(_, value)| value.original.as_str())
    }

    pub fn literals(&self) -> impl Iterator<Item = &Value> {
        self.literal.iter()
    }

    /// Every stretch of `text` which writes a date of the case: whether the
    /// year is in full, and the value.
    pub fn dates_in<'a>(
        &'a self,
        text: &str,
        all: &[Word],
    ) -> Vec<(usize, usize, bool, &'a Value)> {
        let mut found = Vec::new();
        for at in 0..all.len() {
            let Some((day, month, year)) = date_at(text, all, at) else {
                continue;
            };
            let value = self.dates.iter().find(|((d, m, y), _)| {
                (*d, *m) == (day, month) && (*y == year || year < 100 && y % 100 == year)
            });
            if let Some((_, value)) = value {
                found.push((all[at].start, all[at + 2].end, year >= 100, value));
            }
        }
        found
    }

    /// Every stretch of `text` which writes a number of the case, whatever its
    /// separators. `true` when it is too short to be sure of.
    pub fn numbers_in<'a>(
        &'a self,
        text: &str,
        all: &[Word],
    ) -> Vec<(usize, usize, bool, &'a Value)> {
        let mut found = Vec::new();
        for (key, value) in &self.numbers {
            let phone = value.category == Category::PhoneNumber;
            let longest = key.len() + 4;
            for at in 0..all.len() {
                let mut to = at;
                while to < all.len() {
                    if to > at && !joins(&text[all[to - 1].end..all[to].start]) {
                        break;
                    }
                    let mut start = all[at].start;
                    let end = all[to].end;
                    if phone && text[..start].ends_with('+') {
                        start -= 1;
                    }
                    let read = compact(&text[start..end], phone);
                    if read == *key {
                        found.push((start, end, key.len() <= 4, value));
                        break;
                    }
                    if read.len() > longest {
                        break;
                    }
                    to += 1;
                }
            }
        }
        found
    }

    /// Every stretch of `text` which names the street of an address.
    pub fn streets_in<'a>(&'a self, text: &str, all: &[Word]) -> Vec<(usize, usize, &'a str)> {
        let typed: Vec<String> = all.iter().map(|w| fold(&text[w.start..w.end])).collect();
        let mut found = Vec::new();
        for (parts, original) in &self.streets {
            for at in 0..(all.len() + 1).saturating_sub(parts.len()) {
                if typed[at..at + parts.len()] == parts[..] {
                    let end = all[at + parts.len() - 1].end;
                    found.push((all[at].start, end, original.as_str()));
                }
            }
        }
        found
    }
}

/// The mails, web addresses and file names of a text: one word each, which is
/// never rewritten nor asked about from the inside.
pub(super) fn sealed(text: &str) -> Vec<ByteSpan> {
    let mut found = Vec::new();
    let mut from = 0;
    for piece in text.split_inclusive(char::is_whitespace) {
        let start = from;
        from += piece.len();
        let head = piece.trim_start_matches(['(', '[', '<', '«', '"', '\'']);
        let token =
            head.trim_end_matches(|c: char| c.is_whitespace() || ".,;:!?)]>»\"'…".contains(c));
        let lower = token.to_ascii_lowercase();
        let file = lower
            .rsplit_once('.')
            .is_some_and(|(stem, ending)| !stem.is_empty() && super::inside::extension(ending));
        let mail = lower
            .split_once('@')
            .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'));
        if file || mail || lower.contains("://") || lower.starts_with("www.") {
            let start = start + piece.len() - head.len();
            found.push(ByteSpan {
                start,
                end: start + token.len(),
            });
        }
    }
    found
}
