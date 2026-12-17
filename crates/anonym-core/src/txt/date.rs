use regex::{Match, Regex};
use std::sync::LazyLock;
use time::{Date, Month};

// Shared by detection and interpretation; context remains in the field rule.
macro_rules! date_value_pattern {
    () => {
        concat!(
            r"(?:",
            r"(?<iso_year>[0-9]{4})-(?<iso_month>[0-9]{2})-(?<iso_day>[0-9]{2})|",
            r"(?<day>[0-9]{1,2})(?:",
            r"[\p{Zs}]{0,8}[/-][\p{Zs}]{0,8}(?<numeric_month>[0-9]{1,2})[\p{Zs}]{0,8}[/-][\p{Zs}]{0,8}|",
            r"[\p{Zs}]{0,8}\.[\p{Zs}]{0,8}(?<dotted_month>[0-9]{1,2})[\p{Zs}]{0,8}\.[\p{Zs}]{0,8}|",
            r"(?<ordinal>er|ᵉʳ)?[\p{Zs}]+(?<month_name>",
            r"janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre|",
            r"january|february|march|april|may|june|july|august|september|october|november|december",
            r")[\p{Zs}]+)(?<year>[0-9]{4})",
            r")",
        )
    };
}
pub(super) use date_value_pattern;

const FRENCH_MONTHS: [&str; 12] = [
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
const ENGLISH_MONTHS: [&str; 12] = [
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
];

pub(super) struct ParsedDate<'a> {
    pub(super) date: Date,
    source: &'a str,
    year: Match<'a>,
    month: Match<'a>,
    day: Match<'a>,
    ordinal: Option<Match<'a>>,
    month_names: Option<&'static [&'static str; 12]>,
}

impl<'a> ParsedDate<'a> {
    pub(super) fn parse(source: &'a str) -> Option<Self> {
        static VALUE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(concat!(r"(?i)\A", date_value_pattern!(), r"\z")).unwrap());
        let fields = VALUE.captures(source)?;
        let year = fields.name("iso_year").or_else(|| fields.name("year"))?;
        let day = fields.name("iso_day").or_else(|| fields.name("day"))?;
        let ordinal = fields.name("ordinal");
        let (month, month_number, month_names) = if let Some(name) = fields.name("month_name") {
            let folded = name.as_str().to_lowercase();
            if let Some(index) = FRENCH_MONTHS.iter().position(|m| *m == folded) {
                (name, index as u8 + 1, Some(&FRENCH_MONTHS))
            } else {
                let index = ENGLISH_MONTHS.iter().position(|m| *m == folded)?;
                (name, index as u8 + 1, Some(&ENGLISH_MONTHS))
            }
        } else {
            let month = fields
                .name("iso_month")
                .or_else(|| fields.name("numeric_month"))
                .or_else(|| fields.name("dotted_month"))?;
            (month, month.as_str().parse().ok()?, None)
        };
        let day_value = day.as_str().parse().ok()?;
        if ordinal.is_some()
            && (day.as_str() != "1" || month_names.is_none_or(|names| names != &FRENCH_MONTHS))
        {
            return None;
        }
        let year_value = year.as_str().parse().ok()?;
        if !(1..=9999).contains(&year_value) {
            return None;
        }
        let date =
            Date::from_calendar_date(year_value, Month::try_from(month_number).ok()?, day_value)
                .ok()?;
        Some(Self {
            date,
            source,
            year,
            month,
            day,
            ordinal,
            month_names,
        })
    }

    pub(super) fn render(&self, date: Date, style: impl Fn(&str, &str) -> String) -> String {
        let month_index = u8::from(date.month());
        let month_form = if let Some(names) = self.month_names {
            let original = self.month.as_str();
            let shifted = names[usize::from(month_index - 1)];
            let mut original_chars = original.chars();
            if original_chars.next().is_some_and(char::is_uppercase)
                && original_chars.all(char::is_lowercase)
            {
                let mut shifted_chars = shifted.chars();
                let first = shifted_chars.next().expect("full month name");
                first.to_uppercase().chain(shifted_chars).collect()
            } else {
                style(original, shifted)
            }
        } else {
            format!("{:0width$}", month_index, width = self.month.as_str().len())
        };
        let mut day_form = format!("{:0width$}", date.day(), width = self.day.as_str().len());
        if let Some(ordinal) = self.ordinal.filter(|_| date.day() == 1) {
            day_form.push_str(ordinal.as_str());
        }
        let mut edits = [
            (self.year.range(), format!("{:04}", date.year())),
            (self.month.range(), month_form),
            (
                self.day.start()..self.ordinal.map_or(self.day.end(), |m| m.end()),
                day_form,
            ),
        ];
        edits.sort_unstable_by_key(|(span, _)| span.start);
        let mut cursor = 0;
        let mut result = String::new();
        for (span, value) in edits {
            result.push_str(&self.source[cursor..span.start]);
            result.push_str(&value);
            cursor = span.end;
        }
        result.push_str(&self.source[cursor..]);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_calendar_validation() {
        for input in [
            "29.02.1900",
            "2023-02-29",
            "31.11.2024",
            "23.3.0000",
            "8er mars 2024",
            "01er mai 2024",
            "1er May 2024",
            "03/04/24",
            "03.04/2024",
            "[Date de naissance]",
        ] {
            assert!(ParsedDate::parse(input).is_none(), "{input}");
        }
        let expected = Date::from_calendar_date(2024, Month::February, 29).unwrap();
        for input in [
            "29.02.2024",
            "29/02/2024",
            "29-02-2024",
            "2024-02-29",
            "29 février 2024",
            "29 February 2024",
            "29\u{202f}.\u{00a0}2.2024",
        ] {
            assert_eq!(ParsedDate::parse(input).unwrap().date, expected, "{input}");
        }
    }

    #[test]
    fn original_order_language_and_separators_are_retained() {
        let target = Date::from_calendar_date(2023, Month::April, 7).unwrap();
        for (source, expected) in [
            ("2004-01-03", "2023-04-07"),
            ("3\u{202f}.\u{00a0}1.2004", "7\u{202f}.\u{00a0}4.2023"),
            ("03\u{202f}January 2004", "07\u{202f}April 2023"),
            ("1er janvier 2004", "7 avril 2023"),
        ] {
            let actual = ParsedDate::parse(source)
                .unwrap()
                .render(target, |_, value| value.to_owned());
            assert_eq!(actual, expected);
            assert_eq!(ParsedDate::parse(&actual).unwrap().date, target);
        }
    }
}
