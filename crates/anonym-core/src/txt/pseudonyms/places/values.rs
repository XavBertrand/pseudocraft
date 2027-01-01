//! A date or a number written another way is the same value: the real one
//! takes the writing found.

use super::{Category, Dictionary, RestorePlace};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::LazyLock,
};

const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:(?P<iy>\d{4})-(?P<im>\d{2})-(?P<id>\d{2}))",
        r"|(?:(?P<d>\d{1,2})(?P<s1>[/.\-])(?P<m>\d{1,2})(?P<s2>[/.\-])(?P<y>\d{4}|\d{2}))",
        r"|(?:(?P<td>1er|\d{1,2})\s+(?P<mn>janvier|f[eé]vrier|mars|avril|mai|juin|juillet",
        r"|ao[uû]t|septembre|octobre|novembre|d[eé]cembre)\s+(?P<ty>\d{4}|\d{2}))",
    ))
    .expect("static date")
});

static PHONE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\+?\d(?:[\d \u{a0}\u{202f}.\-()]*\d)?").expect("static phone"));

fn unaccented(month: &str) -> String {
    month.replace(['é'], "e").replace('û', "u")
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Day {
    year: u32,
    month: u32,
    day: u32,
}

struct Written {
    range: Range<usize>,
    day: Day,
    short: bool,
}

/// Neither a letter nor a longer number around the writing.
fn alone(text: &str, range: &Range<usize>) -> bool {
    let glued = |mut around: std::str::Chars<'_>, reversed: bool| {
        let next = if reversed {
            around.next_back()
        } else {
            around.next()
        };
        match next {
            Some(c) if c.is_alphanumeric() => true,
            Some('/' | '.' | '-') => {
                let further = if reversed {
                    around.next_back()
                } else {
                    around.next()
                };
                further.is_some_and(|c| c.is_ascii_digit())
            }
            _ => false,
        }
    };
    !glued(text[..range.start].chars(), true) && !glued(text[range.end..].chars(), false)
}

fn dates(text: &str) -> impl Iterator<Item = Written> {
    DATE.captures_iter(text).filter_map(|found| {
        let part = |names: [&str; 3]| names.iter().find_map(|n| found.name(n));
        let number = |value: &str| value.parse::<u32>().ok();
        let day = part(["id", "d", "td"])?.as_str();
        let day = number(if day.eq_ignore_ascii_case("1er") {
            "1"
        } else {
            day
        })?;
        let month = match found.name("mn") {
            Some(name) => {
                let name = unaccented(&name.as_str().to_lowercase());
                MONTHS.iter().position(|m| unaccented(m) == name)? as u32 + 1
            }
            None => number(part(["im", "m", "m"])?.as_str())?,
        };
        if let (Some(a), Some(b)) = (found.name("s1"), found.name("s2"))
            && a.as_str() != b.as_str()
        {
            return None;
        }
        let year = part(["iy", "y", "ty"])?.as_str();
        let short = year.len() == 2;
        let range = found.get(0)?.range();
        ((1..=31).contains(&day) && (1..=12).contains(&month) && alone(text, &range)).then(|| {
            Written {
                range,
                day: Day {
                    year: number(year).unwrap_or(0),
                    month,
                    day,
                },
                short,
            }
        })
    })
}

/// The day a whole value names.
fn day_of(value: &str) -> Option<Day> {
    let value = value.trim();
    dates(value)
        .next()
        .filter(|w| w.range == (0..value.len()) && !w.short)
        .map(|w| w.day)
}

/// `real` as `written` was.
fn date_as(written: &str, real: Day) -> Option<String> {
    let found = DATE.captures(written)?;
    let padded = |like: &str, value: u32| format!("{value:0width$}", width = like.len().min(2));
    let year = |like: &str| {
        if like.len() == 2 {
            format!("{:02}", real.year % 100)
        } else {
            format!("{:04}", real.year)
        }
    };
    if found.name("iy").is_some() {
        return Some(format!(
            "{:04}-{:02}-{:02}",
            real.year, real.month, real.day
        ));
    }
    if let Some(day) = found.name("d") {
        let separator = found.name("s1")?.as_str();
        return Some(format!(
            "{}{separator}{}{separator}{}",
            padded(day.as_str(), real.day),
            padded(found.name("m")?.as_str(), real.month),
            year(found.name("y")?.as_str()),
        ));
    }
    let (day, month, years) = (found.name("td")?, found.name("mn")?, found.name("ty")?);
    let canonical = MONTHS.get(real.month.checked_sub(1)? as usize)?;
    let like = month.as_str();
    let lower = like.to_lowercase();
    let mut name = (*canonical).to_owned();
    // A month written without its accent stays without.
    if !MONTHS.contains(&lower.as_str()) {
        name = unaccented(&name);
    }
    if like.chars().all(char::is_uppercase) {
        name = name.to_uppercase();
    } else if like.starts_with(char::is_uppercase) {
        let mut letters = name.chars();
        name = letters
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(letters)
            .collect();
    }
    let day = if real.day == 1 {
        "1er".to_owned()
    } else if day.as_str().len() == 2 && day.as_str().starts_with('0') {
        format!("{:02}", real.day)
    } else {
        real.day.to_string()
    };
    let gaps = (
        &written[found.name("td")?.end()..month.start()],
        &written[month.end()..years.start()],
    );
    Some(format!(
        "{day}{}{name}{}{}",
        gaps.0,
        gaps.1,
        year(years.as_str())
    ))
}

/// "0033" is the code of France only before nine digits: a number may itself
/// start "00 33".
fn french_code(compact: &str) -> Option<&str> {
    compact.strip_prefix("0033").filter(|rest| rest.len() >= 9)
}

/// The national digits of a telephone number.
fn phone(written: &str) -> String {
    let compact: String = written
        .replace("(0)", "")
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect();
    match compact
        .strip_prefix("+33")
        .or_else(|| french_code(&compact))
    {
        Some(rest) => format!("0{rest}"),
        None => compact,
    }
}

/// `real` in the digits of `written`, when they count the same.
fn filled(written: &str, real: &str, keep: usize, wanted: fn(char) -> bool) -> Option<String> {
    let places = written.chars().filter(|&c| wanted(c)).count();
    let mut digits = real.chars();
    (places == keep + real.chars().count()).then(|| {
        let mut skipped = 0;
        written
            .chars()
            .map(|c| {
                if !wanted(c) {
                    c
                } else if skipped < keep {
                    skipped += 1;
                    c
                } else {
                    digits.next().unwrap_or(c)
                }
            })
            .collect()
    })
}

fn phone_as(written: &str, real: &str) -> Option<String> {
    let digit: fn(char) -> bool = |c| c.is_ascii_digit();
    let national = phone(real);
    let digits: String = written
        .replace("(0)", "")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let coded = written.starts_with("0033") && french_code(&digits).is_some();
    if !coded && !written.starts_with("+33") {
        return filled(written, &national, 0, digit);
    }
    // The country code stays; a written "(0)" stays where it is.
    let national = national.strip_prefix('0')?;
    let keep = if coded { 4 } else { 2 };
    let keep = keep + usize::from(written.contains("(0)"));
    filled(written, national, keep, digit)
}

/// An identifier without what only groups its characters.
fn code(written: &str) -> String {
    written
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn grouping(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '.')
}

/// The values of one kind of writing: what each one stands for.
#[derive(Default)]
struct Kind<K: Ord> {
    fakes: BTreeMap<K, (Category, String, BTreeSet<K>)>,
    /// The replacement as the dictionary writes it.
    written: BTreeMap<K, String>,
    real: BTreeSet<K>,
}

impl<K: Ord + Clone> Kind<K> {
    fn add(&mut self, category: Category, written: &str, fake: K, original: &str, real: K) {
        self.written
            .entry(fake.clone())
            .or_insert_with(|| written.to_owned());
        self.real.insert(real.clone());
        self.fakes
            .entry(fake)
            .or_insert_with(|| (category, original.to_owned(), BTreeSet::new()))
            .2
            .insert(real);
    }

    /// Two values, or a real one, and the user decides.
    fn doubtful(&self, fake: &K, values: &BTreeSet<K>) -> bool {
        values.len() > 1 || self.real.contains(fake)
    }
}

pub(super) struct Values {
    days: Kind<Day>,
    phones: Kind<String>,
    codes: Kind<String>,
}

impl Values {
    pub(super) fn new(dictionary: &Dictionary) -> Self {
        let mut values = Values {
            days: Kind::default(),
            phones: Kind::default(),
            codes: Kind::default(),
        };
        for (pseudonym, (category, original)) in &dictionary.reverse {
            match category {
                Category::PhoneNumber => {
                    let (fake, real) = (phone(pseudonym), phone(original));
                    if fake.len() >= 8 {
                        values
                            .phones
                            .add(*category, pseudonym, fake, original, real);
                    }
                }
                Category::Iban
                | Category::Nir
                | Category::Siret
                | Category::Siren
                | Category::CreditCard
                | Category::BankAccount => {
                    let fake = code(pseudonym);
                    if fake.len() >= 8 {
                        values
                            .codes
                            .add(*category, pseudonym, fake, original, code(original));
                    }
                }
                _ => {
                    if let (Some(fake), Some(real)) = (day_of(pseudonym), day_of(original)) {
                        values.days.add(*category, pseudonym, fake, original, real);
                    }
                }
            }
        }
        values
    }

    pub(super) fn find(&self, input: &str) -> Vec<(RestorePlace, bool)> {
        let mut found = Vec::new();
        let place = |range: Range<usize>, category, original: String, source: &str, fake: &str| {
            RestorePlace {
                range,
                original,
                others: Vec::new(),
                source: source.to_owned(),
                category,
                links: vec![(fake.to_owned(), source.to_owned())],
            }
        };
        for written in dates(input) {
            let matching = self.days.fakes.iter().filter(|(day, _)| {
                day.day == written.day.day
                    && day.month == written.day.month
                    && if written.short {
                        day.year % 100 == written.day.year
                    } else {
                        day.year == written.day.year
                    }
            });
            let matching: Vec<_> = matching.collect();
            if let Some((day, (category, original, values))) = matching.first() {
                let real = values.iter().next().copied();
                let value = real
                    .and_then(|real| date_as(&input[written.range.clone()], real))
                    .unwrap_or_else(|| original.clone());
                // Without its century, a date is sure when only one can be
                // meant and no real date is written so.
                let real_so = written.short
                    && self.days.real.iter().any(|real| {
                        real.day == written.day.day
                            && real.month == written.day.month
                            && real.year % 100 == written.day.year
                    });
                let doubt = real_so || matching.len() > 1 || self.days.doubtful(day, values);
                let fake = self.days.written.get(*day).map_or("", String::as_str);
                found.push((
                    place(written.range, *category, value, original, fake),
                    doubt,
                ));
            }
        }
        for matched in PHONE.find_iter(input) {
            if !alone(input, &matched.range()) {
                continue;
            }
            let fake = phone(matched.as_str());
            if let Some((category, original, values)) = self.phones.fakes.get(&fake) {
                let value =
                    phone_as(matched.as_str(), original).unwrap_or_else(|| original.clone());
                let doubt = self.phones.doubtful(&fake, values);
                let written = self.phones.written.get(&fake).map_or("", String::as_str);
                found.push((
                    place(matched.range(), *category, value, original, written),
                    doubt,
                ));
            }
        }
        if self.codes.fakes.is_empty() {
            return found;
        }
        // The text without what groups characters, and where each one stood.
        let mut bare = String::new();
        let mut from = Vec::new();
        for (at, c) in input.char_indices() {
            if !grouping(c) {
                bare.push(c.to_ascii_uppercase());
                from.resize(bare.len(), at);
            }
        }
        for (fake, (category, original, values)) in &self.codes.fakes {
            for (at, _) in bare.match_indices(fake.as_str()) {
                let start = from[at];
                let last = from[at + fake.len() - 1];
                let range = start..last + 1;
                let glued = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                if glued(input[..range.start].chars().next_back())
                    || glued(input[range.end..].chars().next())
                {
                    continue;
                }
                let value = filled(&input[range.clone()], &code(original), 0, |c| {
                    c.is_ascii_alphanumeric()
                })
                .unwrap_or_else(|| original.clone());
                let doubt = self.codes.doubtful(fake, values);
                let written = self.codes.written.get(fake).map_or("", String::as_str);
                found.push((place(range, *category, value, original, written), doubt));
            }
        }
        found
    }
}
