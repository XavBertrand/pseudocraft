use super::{ByteSpan, Category, Confidence, Detection, DetectionSource, surface::boundary};
use regex::Regex;
use std::sync::LazyLock;
use time::{Date, Month};

pub(super) const MONTHS: [&str; 12] = [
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

pub(super) fn detections(text: &str) -> Vec<Detection> {
    static RULES: LazyLock<Vec<(Category, Regex)>> = LazyLock::new(|| {
        use Category::*;
        [
            (Email, r"(?i)(?<v>[a-z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-z0-9]+(?:[.-][a-z0-9]+)*\.[a-z]{2,63})"),
            (PhoneNumber, r"(?i)(?<v>(?:0[1-9]|(?:\+33|0033)[ .\-\x{a0}\x{202f}]?(?:\(0\)[ .\-\x{a0}\x{202f}]?)?[1-9])(?:[ .\-\x{a0}\x{202f}]?[0-9]{2}){4})"),
            (Iban, r"(?i)(?<v>FR[0-9]{2}(?:[ \x{a0}\x{202f}]?[A-Z0-9]{4}){5}[ \x{a0}\x{202f}]?[A-Z0-9]{3})"),
            (Siret, r"(?i)\bSIRET[ :\t]+(?<v>[0-9]{3}(?:[ \x{a0}\x{202f}]?[0-9]{3}){2}[ \x{a0}\x{202f}]?[0-9]{5})"),
            (Siren, r"(?i)\bSIREN[ :\t]+(?<v>[0-9]{3}(?:[ \x{a0}\x{202f}]?[0-9]{3}){2})"),
            (Nir, r"(?i)\b(?:NIR|n°[ \t]+sécurité sociale)[ :\t]+(?<v>[1-8][ \x{a0}\x{202f}]?[0-9]{2}[ \x{a0}\x{202f}]?[0-9]{2}[ \x{a0}\x{202f}]?(?:[0-9]{2}|2[AB])[ \x{a0}\x{202f}]?[0-9]{3}[ \x{a0}\x{202f}]?[0-9]{3}[ \x{a0}\x{202f}]?[0-9]{2})"),
            (Date, r"(?i)\b(?:date de naissance[ \t]*:?|né(?:e)?[ \t]+le)[ \t]+(?<v>[0-9]{1,2}(?:[/-][0-9]{1,2}[/-]|[ \t\x{a0}\x{202f}]+(?:janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre)[ \t\x{a0}\x{202f}]+)[0-9]{4})"),
            (CaseId, r"(?i)\b(?:dossier(?:[ \t]+n[°º])?|(?:n[°º][ \t]+)?RG)[ :\t]+(?<v>[A-Z]-[0-9]{4}-[A-Z]{2}|[0-9]{2}/[0-9]{5})"),
            (Username, r"(?i)\b(?:identifiant[ \t]+(?:applicatif|de[ \t]+connexion)|nom[ \t]+d['’]utilisateur|login|(?:ouvrez|ouvrir)[ \t]+(?:votre|mon|son)[ \t]+(?:espace|compte)[ \t]+(?:avec|utilisez))[ :\t=]+[«\x22]?[ \t]*(?<v>[a-z0-9][a-z0-9_.-]{1,62}[a-z0-9])"),
            (Passport, r"(?i)\bpasseport(?:[ \t]+n[°º])?[ :\t]+(?<v>[0-9]{2}[A-Z]{2}[0-9]{5})"),
            (LicensePlate, r"(?i)(?<v>[A-Z]{2}-[0-9]{3}-[A-Z]{2})"),
            (Address, r"(?ix)
                (?<v>(?:(?:bâtiment|immeuble|résidence)[\x20\t]+[\p{L}\p{M}0-9'-]+[\x20\t]*\r?\n)?
                [0-9]{1,5}(?:[\x20\t]*(?:bis|ter|quater))?[\x20\t]+
                (?:rue|avenue|boulevard|impasse|allée|chemin|route|place|quai|passage|cours)[\x20\t]+
                [\p{L}\p{M}0-9'’-]+(?:[\x20\t]+[\p{L}\p{M}0-9'’-]+){0,8}?
                (?:[\x20\t]*,[\x20\t]*|[\x20\t]*\r?\n[\x20\t]*)[0-9]{5}[\x20\t]+
                (?-i:\p{Lu}[\p{L}\p{M}'’-]*(?:[\x20\t]+\p{Lu}[\p{L}\p{M}'’-]*){0,3}))"),
        ].into_iter().map(|(category, pattern)| (category, Regex::new(pattern).unwrap())).collect()
    });
    let mut result = Vec::new();
    for (category, rule) in RULES.iter() {
        for captures in rule.captures_iter(text) {
            let value = captures.name("v").expect("rule has a value group");
            let span = ByteSpan {
                start: value.start(),
                end: value.end(),
            };
            if !boundary(text, span.start, span.end, false)
                || !valid(
                    *category,
                    value.as_str(),
                    &text[..span.start],
                    &text[span.end..],
                )
            {
                continue;
            }
            result.push(Detection {
                span,
                category: *category,
                confidence: Confidence(1.0),
                source: DetectionSource::Rule,
                identity: None,
            });
        }
    }
    result
}

fn valid(category: Category, value: &str, before: &str, after: &str) -> bool {
    match category {
        Category::Iban => {
            let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
            if !compact.is_ascii() {
                return false;
            }
            let mut remainder = 0;
            for byte in compact[4..].bytes().chain(compact[..4].bytes()) {
                remainder = if byte.is_ascii_digit() {
                    (remainder * 10 + u32::from(byte - b'0')) % 97
                } else {
                    (remainder * 100 + u32::from(byte.to_ascii_uppercase() - b'A') + 10) % 97
                };
            }
            remainder == 1
        }
        Category::Siren | Category::Siret => luhn(value.bytes().filter(u8::is_ascii_digit)),
        Category::Nir => {
            let compact: String = value
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_ascii_uppercase();
            let number = &compact[..13];
            let number = number.replace("2A", "19").replace("2B", "18");
            number
                .parse::<u64>()
                .is_ok_and(|n| compact[13..].parse::<u64>() == Ok(97 - n % 97))
        }
        Category::Date => parse_date(value).is_some(),
        Category::PhoneNumber => {
            // Avoid compact stock references. Explicit international prefixes and grouped numbers
            // carry evidence independently of field labels.
            static PHONE_CUE: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(
                r"(?i)(?:tél(?:éphone)?\.?|mobile|portable|joignable(?:s)?[ \t]+au|appeler(?:[ \t]+au)?|rappeler(?:[ \t]+au)?|au)[ :\t=]*$"
            ).unwrap()
            });
            value.starts_with("+33")
                || value.starts_with("0033")
                || value.bytes().any(|b| !b.is_ascii_digit())
                || PHONE_CUE.is_match(before.rsplit(['\n', '\r']).next().unwrap_or(before))
                || table_column(before, |header| {
                    header.starts_with("téléphone") || header.starts_with("portable")
                })
        }
        Category::LicensePlate => {
            static CUE: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(
                    r"(?i)\b(?:immatriculation|plaque)(?:[ \t]+[\p{L}’']+){0,6}[ \t]*[:=][ \t]*$",
                )
                .unwrap()
            });
            CUE.is_match(before.rsplit(['\n', '\r']).next().unwrap_or(before))
                || table_column(before, |header| {
                    matches!(header, "plaque" | "immatriculation")
                })
        }
        Category::Username => {
            let explicit_field = before
                .rsplit(['\n', '\r', '.', ';'])
                .next()
                .unwrap_or(before)
                .to_lowercase();
            !after.starts_with('@')
                && !after.starts_with('/')
                && (value.contains(['.', '_', '-'])
                    || value.bytes().any(|b| b.is_ascii_digit())
                    || !explicit_field.contains("utilisez"))
        }
        _ => true,
    }
}

pub(super) fn luhn(digits: impl DoubleEndedIterator<Item = u8>) -> bool {
    digits
        .rev()
        .enumerate()
        .map(|(i, digit)| {
            let n = (digit - b'0') * (if i % 2 == 0 { 1 } else { 2 });
            u32::from(n / 10 + n % 10)
        })
        .sum::<u32>()
        % 10
        == 0
}

pub(super) fn parse_date(value: &str) -> Option<Date> {
    let mut fields = value
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '-'))
        .filter(|field| !field.is_empty());
    let day = fields.next()?.parse().ok()?;
    let month = fields.next()?;
    let number = month.parse().ok().or_else(|| {
        MONTHS
            .iter()
            .position(|name| *name == month.to_lowercase())
            .map(|i| (i + 1) as u8)
    })?;
    let year = fields.next()?.parse().ok()?;
    if fields.next().is_some() || !(1..=9999).contains(&year) {
        return None;
    }
    Date::from_calendar_date(year, Month::try_from(number).ok()?, day).ok()
}

fn table_column(before: &str, matches_header: impl Fn(&str) -> bool) -> bool {
    let mut lines = before.rsplit('\n');
    let field = lines.next().unwrap_or_default();
    let field = field.trim_start();
    if !field.starts_with('|') {
        return false;
    }
    let column = field.bytes().filter(|&byte| byte == b'|').count();
    lines
        .take_while(|line| line.trim_start().starts_with('|'))
        .any(|line| {
            line.trim_start()
                .split('|')
                .nth(column)
                .is_some_and(|header| matches_header(&header.trim().to_lowercase()))
        })
}

pub(super) fn plausible_model(category: Category, value: &str) -> bool {
    let digits = value.bytes().filter(u8::is_ascii_digit).count();
    match category {
        Category::PhoneNumber => {
            (9..=15).contains(&digits) && !value.chars().any(char::is_alphabetic)
        }
        Category::Email => value.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !value.chars().any(char::is_whitespace)
        }),
        Category::Iban => {
            (15..=34).contains(&value.chars().filter(|c| !c.is_whitespace()).count()) && digits >= 8
        }
        Category::CreditCard => {
            (13..=19).contains(&digits) && !value.chars().any(char::is_alphabetic)
        }
        Category::BankAccount => digits >= 6,
        Category::LicensePlate => digits >= 2 && value.bytes().any(|b| b.is_ascii_alphabetic()),
        Category::Passport => digits >= 5,
        _ => true,
    }
}
