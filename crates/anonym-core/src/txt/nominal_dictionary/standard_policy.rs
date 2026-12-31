//! What the names route does with information which is not a name: birth
//! dates, addresses, places, case numbers and organizations are replaced under
//! one key per value; model-only ordinary rows stay in clear; the rest keeps
//! its standard review.
use super::{
    super::{ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource},
    clear::{self, ClearReason},
    decisions::Choices,
    lexicon,
    occurrences::Occurrence,
    organizations, place_contexts, places, tokens,
};
use crate::txt::{
    case_memory::CaseMemory, date::ParsedDate, pseudonyms::generator_accepts,
    surface::lexical_canonical,
};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    BirthDate,
    /// A date the user asked to replace.
    Date,
    CaseId,
    PostalCode,
    Street,
    Place,
    Department,
    DepartmentCode,
    Organization,
    /// "CEDEX 9" after a town or a postcode: hidden with it, and no address.
    Cedex,
    /// A line our address rules hide without reading a street or a postcode.
    AddressLine,
    /// Words the user says are a person and no name of the dictionary can
    /// take, as "porte bleue". Its replacement is a surname.
    PersonAlias,
    /// Words the user says are an address, with no way word to keep.
    AddressAlias,
}

impl ValueKind {
    /// Whether the user may leave such a value in clear.
    pub fn keepable(self) -> bool {
        matches!(
            self,
            Self::BirthDate
                | Self::Date
                | Self::CaseId
                | Self::Place
                | Self::Department
                | Self::Organization
                | Self::Cedex
                | Self::AddressLine
        )
    }

    pub(in crate::txt) fn category(self) -> Category {
        match self {
            Self::BirthDate | Self::Date => Category::Date,
            Self::CaseId => Category::CaseId,
            Self::PostalCode | Self::Street | Self::AddressAlias => Category::Address,
            Self::PersonAlias => Category::Person,
            Self::Place | Self::Department | Self::DepartmentCode => Category::Location,
            Self::Organization => Category::Organization,
            // A neutral mask: a CEDEX number is never replaced by an address.
            Self::Cedex | Self::AddressLine => Category::SensitiveData,
        }
    }
}

/// One replaced occurrence. Equal keys of a kind share their pseudonym.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ValueSlot {
    pub span: ByteSpan,
    pub kind: ValueKind,
    pub key: String,
}

#[derive(Clone, Default)]
pub(super) struct Policy {
    pub slots: Vec<ValueSlot>,
    pub kept: Vec<(ByteSpan, ClearReason)>,
    /// The kind of each value left in clear at the user's request.
    pub user_kept: Vec<(ByteSpan, ValueKind)>,
    /// Distinct questions this policy adds: values, not occurrences.
    pub questions: usize,
    /// Writings of a replaced organization left to the possible misses.
    pub unwritten: Vec<ByteSpan>,
    /// Ranges a temporal certificate no longer covers: asked dates, and what
    /// the user chose to keep or to replace.
    pub uncertified: Vec<ByteSpan>,
    /// A choice of the user names nothing in this plan.
    pub unmatched: bool,
    /// Values asked to be left which no slot holds: an address line, read
    /// later, may be one.
    pub to_leave: Vec<ByteSpan>,
    /// What the user asked to replace and only a neutral mask can.
    pub masked: Vec<ByteSpan>,
    /// Towns asked about without any observation: not also possible misses.
    pub towns_asked: Vec<ByteSpan>,
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

struct Slots<'a> {
    text: &'a str,
    /// Ranges an independent identifier rule or a name already owns.
    blocked: Vec<ByteSpan>,
    taken: BTreeMap<usize, ValueSlot>,
}

impl Slots<'_> {
    fn free(&self, span: ByteSpan) -> bool {
        !self.blocked.iter().any(|&b| overlaps(b, span))
            && self
                .taken
                .range(..span.end)
                .next_back()
                .is_none_or(|(_, s)| s.span.end <= span.start)
    }

    fn add(&mut self, span: ByteSpan, kind: ValueKind, key: String) {
        let surface = &self.text[span.start..span.end];
        if !key.is_empty() && surface.trim() == surface && self.free(span) {
            self.taken.insert(span.start, ValueSlot { span, kind, key });
        }
    }
}

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("fixed pattern")
}

/// "né" and what may stand between it and its "le": a maiden or given name,
/// then a place introduced by "à", "au" or "en". Any other word stops it.
static BIRTH: LazyLock<Regex> = LazyLock::new(|| {
    let space = r"(?:[\p{Zs}\t]+|[\p{Zs}\t]*\r?\n[\p{Zs}\t]*)";
    let proper = r"(?-i:\p{Lu}[\p{L}'’.\-]*)";
    let name = format!(r"(?:,?{space}(?:(?:de|du|des|de{space}la|d['’]){space}?)?{proper}){{0,6}}");
    let place = format!(
        concat!(
            r"(?:,?{space}(?:à|au|aux|en|dans){space}(?:(?:la|le|les|l['’]){space}?)?",
            r"(?:(?:hôpital|clinique|maternité){space}(?:de{space}|d['’])(?:la{space}|l['’])?)?{proper}",
            r"(?:(?:{space}|-)(?:(?:sur|sous|les|lès|lez|en|de|des|du|la|le|aux|d['’]|l['’])(?:{space}|-)?){{0,2}}{proper}){{0,5}}",
            r"(?:{space}[0-9]{{1,2}}(?:er|e|ème|eme|ᵉ)(?:{space}arrondissement)?)?",
            r"(?:{space}?\([^()\n]{{1,40}}\))?)?",
        ),
        space = space,
        proper = proper,
    );
    pattern(&format!(
        concat!(
            r"(?i)(?:\bn(?:é|e\x{{301}})(?:\(e\)s?|(?:[·.]e)?e?s?\b){name}{place},?{space}(?:le|en)\b",
            r"|\bdate(?:{space}et{space}lieu)?{space}de{space}naissance\b(?:[\p{{Zs}}]*:?[\p{{Zs}}]*{proper},{space}le\b)?",
            r"|\bddn\b|\bnaissance[\p{{Zs}}]*:(?:[\p{{Zs}}]*le\b)?)",
            r"[\p{{Zs}}\t]*:?[\p{{Zs}}\t]*(?:\r?\n[\p{{Zs}}\t]*)?",
            r"(?:(?:le{space})?(?:lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche),?{space}(?:le{space})?)?",
        ),
        name = name,
        place = place,
        space = space,
        proper = proper,
    ))
});
/// What was born without being a person, right before its "né".
static NOT_HUMAN: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:litige|différend|conflit|créance|obligation|dette|droit|contentieux)s?",
        r"(?-i:(?:[\p{Zs}]+(?:de|du|d['’]|entre)[\p{Zs}]*(?:la[\p{Zs}]+|les[\p{Zs}]+|l['’])?\p{Ll}+){0,2})",
        r"(?:[\p{Zs}]+(?:est|sont|était|serait|a[\p{Zs}]+été))?[\p{Zs}]+$",
    ))
});
macro_rules! months {
    () => {
        r"janvier|février|fevrier|mars|avril|mai|juin|juillet|août|aout|septembre|octobre|novembre|décembre|decembre"
    };
}
macro_rules! abbreviated {
    () => {
        r"(?:janv|févr|fevr|avr|juil|sept|oct|nov|déc|dec)\b\.?"
    };
}
/// The usual short forms, by month number.
pub(in crate::txt) const MONTH_ABBREVIATIONS: [&str; 12] = [
    "janv", "févr", "mars", "avr", "mai", "juin", "juil", "août", "sept", "oct", "nov", "déc",
];
/// Two-digit years above this one can only belong to the last century.
const YEAR_OF_REVIEW: i32 = 26;
/// What may follow a birth marker: a full date or an incomplete one.
static BIRTH_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:[0-9]{4}-[0-9]{2}-[0-9]{2}",
        r"|[0-9]{1,2}[\p{Zs}]?[/.\-][\p{Zs}]?[0-9]{1,2}(?:[\p{Zs}]?[/.\-][\p{Zs}]?[0-9]{2,4})?",
        r"|[0-9]{1,2}[\p{Zs}][0-9]{1,2}[\p{Zs}](?:19|20)[0-9]{2}",
        r"|[0-9]{1,2}(?:er|ᵉʳ)?[\p{Zs}]+(?:(?:",
        months!(),
        r")\b|",
        abbreviated!(),
        r")(?:[\p{Zs}]+[0-9]{4})?",
        r"|(?:(?:",
        months!(),
        r")[\p{Zs}]+)?(?:19|20)[0-9]{2})",
    ))
});
/// Something like a date which nothing above reads.
static UNREAD_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:(?:\p{L}+[\p{Zs}\-]){0,3}(?:",
        months!(),
        r")\b|[0-9]+)",
        r"(?:(?:[\p{Zs}./\-]+\p{L}+)?[\p{Zs}./\-]+[0-9]{2,4})?",
    ))
});
/// A full date, months with or without their accents.
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)(?:[0-9]{4}-[0-9]{2}-[0-9]{2}",
        r"|[0-9]{1,2}(?:[\p{Zs}]{0,8}[/.\-][\p{Zs}]{0,8}[0-9]{1,2}[\p{Zs}]{0,8}[/.\-][\p{Zs}]{0,8}",
        r"|[\p{Zs}][0-9]{2}[\p{Zs}]",
        r"|(?:er|ᵉʳ)?[\p{Zs}]+(?:(?:",
        months!(),
        r")|",
        abbreviated!(),
        r")[\p{Zs}]+)[0-9]{4})",
    ))
});
static SHORT_DATE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?P<d>[0-9]{1,2})[/.\-](?P<m>[0-9]{1,2})[/.\-](?P<y>[0-9]{2})"));

fn delimited(text: &str, start: usize, end: usize) -> bool {
    let inner = |a: Option<char>, b: Option<char>| {
        a.is_some_and(char::is_alphanumeric)
            || matches!(a, Some('/' | '-' | '.')) && b.is_some_and(char::is_alphanumeric)
    };
    let mut before = text[..start].chars().rev();
    let mut after = text[end..].chars();
    !inner(before.next(), before.next()) && !inner(after.next(), after.next())
}

/// The day a writing names: accented or not, abbreviated, spaced, or with a
/// two-digit year which can only mean one century.
fn read_date(written: &str) -> Option<time::Date> {
    let accented = accented(written);
    if let Some(parsed) = ParsedDate::parse(&accented) {
        return Some(parsed.date);
    }
    let parts: Vec<&str> = accented
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '.' | '-'))
        .filter(|p| !p.is_empty())
        .collect();
    let [day, month, year] = parts.as_slice() else {
        return None;
    };
    let month = match month.parse::<u8>() {
        Ok(number) => number,
        Err(_) => {
            let folded = month
                .to_lowercase()
                .replace("fevr", "févr")
                .replace("dec", "déc");
            MONTH_ABBREVIATIONS.iter().position(|m| *m == folded)? as u8 + 1
        }
    };
    let year = match year.len() {
        4 => year.parse().ok()?,
        2 => {
            let short: i32 = year.parse().ok()?;
            (short > YEAR_OF_REVIEW).then_some(1900 + short)?
        }
        _ => return None,
    };
    time::Date::from_calendar_date(year, time::Month::try_from(month).ok()?, day.parse().ok()?).ok()
}

/// The day a writing names, when it can be read.
pub(super) fn day_written(written: &str) -> Option<time::Date> {
    read_date(written)
}

/// Every writing of each of these days, two-digit years included, reading the
/// text once: first the full ones of a day, then its two-digit ones.
fn writings_of(text: &str, dates: &BTreeSet<time::Date>) -> BTreeMap<time::Date, Vec<ByteSpan>> {
    let mut found = BTreeMap::<time::Date, Vec<ByteSpan>>::new();
    if dates.is_empty() {
        return found;
    }
    let mut add = |date: time::Date, start, end| {
        if delimited(text, start, end) {
            found.entry(date).or_default().push(ByteSpan { start, end });
        }
    };
    for written in DATE.find_iter(text) {
        if let Some(date) = read_date(written.as_str()).filter(|d| dates.contains(d)) {
            add(date, written.start(), written.end());
        }
    }
    // Two digits name one day in each century.
    let mut short = BTreeMap::<(i32, i32, i32), Vec<time::Date>>::new();
    for &date in dates {
        let day = i32::from(date.day());
        let month = i32::from(u8::from(date.month()));
        let days = short.entry((day, month, date.year() % 100)).or_default();
        days.push(date);
    }
    for written in SHORT_DATE.captures_iter(text) {
        let number = |name: &str| written[name].parse::<i32>().unwrap_or(-1);
        let whole = written.get(0).expect("match");
        for &date in short
            .get(&(number("d"), number("m"), number("y")))
            .into_iter()
            .flatten()
        {
            add(date, whole.start(), whole.end());
        }
    }
    found
}

/// Every writing of one day, two-digit years included.
pub(super) fn writings(text: &str, date: time::Date) -> Vec<ByteSpan> {
    writings_of(text, &BTreeSet::from([date]))
        .remove(&date)
        .unwrap_or_default()
}

/// What stands before "né" says who was born.
fn person_before(text: &str, at: usize, names: &[ByteSpan]) -> bool {
    const PERSONS: [&str; 56] = [
        "il",
        "elle",
        "ils",
        "elles",
        "je",
        "tu",
        "nous",
        "vous",
        "lui",
        "iel",
        "enfant",
        "fils",
        "fille",
        "garçon",
        "époux",
        "épouse",
        "conjoint",
        "conjointe",
        "mineur",
        "mineure",
        "majeur",
        "majeure",
        "père",
        "mère",
        "frère",
        "sœur",
        "soeur",
        "bébé",
        "homme",
        "femme",
        "personne",
        "intéressé",
        "intéressée",
        "requérant",
        "requérante",
        "demandeur",
        "demanderesse",
        "défendeur",
        "défenderesse",
        "salarié",
        "salariée",
        "patient",
        "patiente",
        "victime",
        "prévenu",
        "prévenue",
        "aîné",
        "aînée",
        "cadet",
        "cadette",
        "jumeau",
        "jumelle",
        "neveu",
        "nièce",
        "concubin",
        "compagne",
    ];
    const BETWEEN: [&str; 9] = [
        "est", "sont", "était", "a", "été", "qui", "donc", "bien", "s",
    ];
    let mut head = &text[..at];
    loop {
        head = head.trim_end_matches([' ', '\t', '\u{a0}', '\u{202f}']);
        let Some(last) = head.chars().next_back() else {
            return true;
        };
        // A comma, a bracket, a dash or the start of a line.
        if !last.is_alphanumeric() {
            return true;
        }
        let start = head
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_alphanumeric())
            .last()
            .map_or(head.len(), |(i, _)| i);
        let word = &head[start..];
        let folded = lexical_canonical(word);
        if BETWEEN.contains(&folded.as_str()) {
            head = head[..start].trim_end_matches(['\'', '’']);
            continue;
        }
        let span = ByteSpan {
            start,
            end: head.len(),
        };
        return PERSONS.contains(&folded.trim_end_matches('s'))
            || PERSONS.contains(&folded.as_str())
            || lexicon::is_civil_title(&folded)
            || names.iter().any(|&n| overlaps(n, span))
            || tokens::upper_initial(word)
                && (!lexicon::is_common_word(&folded) || lexicon::female_share(&folded).is_some());
    }
}

/// Words which announce a birth, for the safety net.
static BIRTH_WORD: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:n(?:é|e\x{301})(?:\(e\)s?|(?:[·.]e)?e?s?\b)|naissances?\b",
        r"|nati(?:f|fs|ve|ves)[\p{Zs}]+(?:de\b|du\b|d['’])|venue?s?[\p{Zs}]+au[\p{Zs}]+monde\b",
        r"|a[\p{Zs}]+vu[\p{Zs}]+le[\p{Zs}]+jour\b|anniversaire\b)",
    ))
});
/// Any date, complete or not.
static ANY_DATE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:[0-9]{4}-[0-9]{2}-[0-9]{2}",
        r"|[0-9]{1,2}[\p{Zs}]?[/.\-][\p{Zs}]?[0-9]{1,2}[\p{Zs}]?[/.\-][\p{Zs}]?[0-9]{2,4}",
        r"|[0-9]{1,2} [0-9]{2} (?:19|20)[0-9]{2}",
        r"|[0-9]{1,2}(?:er|ᵉʳ)?[\p{Zs}]+(?:(?:",
        months!(),
        r")\b|",
        abbreviated!(),
        r")(?:[\p{Zs}]+(?:(?:19|20)[0-9]{2}|[0-9]{2}\b))?",
        r"|(?:",
        months!(),
        r")[\p{Zs}]+(?:19|20)[0-9]{2}",
        r"|(?:19|20)[0-9]{2})\b",
    ))
});
/// Another verb or participle between the birth word and the date: the date
/// belongs to it.
static OTHER_VERB: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)(?:\b(?:marié|pacsé|divorcé|décédé|entendu|reçu|enregistré|établi|délivré|signé|daté",
        r"|adressé|dressé|organisé|fêté|célébré|hospitalisé|placé|arrivé|inscrit|embauché|engagé)e?(?:\s|$)",
        r"|(?:[,;]|\bet\b|\bpuis\b)[\p{Zs}]+\p{Ll}+(?:é|ée|és|ées)\b",
        r"|\b(?:a|ont|est|sont|était|avait|sera|fut)\b",
        r"|\b(?:il|elle|ils|elles|on)[\p{Zs}]+\p{Ll}+)",
    ))
});

/// The end of `head` which a pattern closed by `$` can reach: its trailing
/// run of `inside` characters, and the one before for a leading `\b`. Matching
/// there is matching on `head`, without reading a long document again.
fn tail(head: &str, inside: impl Fn(char) -> bool) -> &str {
    let run = head.trim_end_matches(inside);
    let start = run.char_indices().next_back().map_or(0, |(at, _)| at);
    &head[start..]
}

/// The last `count` characters, and one more for a leading `\b`.
fn last_chars(head: &str, count: usize) -> &str {
    let start = head.char_indices().rev().nth(count).map_or(0, |(at, _)| at);
    &head[start..]
}

fn not_human(before: &str) -> bool {
    // Letters, spaces and apostrophes only: digits and punctuation end it.
    let inside = |c: char| {
        !matches!(
            c,
            '.' | ',' | ';' | ':' | '!' | '?' | '(' | ')' | '"' | '/' | '-'
        ) && !c.is_ascii_digit()
    };
    NOT_HUMAN.is_match(tail(before, inside))
}

/// Where the sentence holding `from` ends.
fn sentence_end(text: &str, from: usize) -> usize {
    static END: LazyLock<Regex> = LazyLock::new(|| pattern(r"[.!?;](?:\s|$)|\n[\p{Zs}\t\r]*\n"));
    static SHORTENED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)\b(?:M|MM|Me|Dr|St|Ste|janv|févr|fevr|avr|juil|sept|oct|nov|déc|dec|av|r|ch|bât)$",
        )
    });
    END.find_iter(&text[from..])
        .map(|found| from + found.start())
        .find(|&at| {
            !(text[at..].starts_with('.') && SHORTENED.is_match(last_chars(&text[..at], 8)))
        })
        .unwrap_or(text.len())
}

/// Every date following a birth word in its sentence is asked, unless it is
/// replaced or an explicit reason sets it aside.
fn birth_net(slots: &Slots, unclear: &mut Vec<ByteSpan>) -> Vec<ByteSpan> {
    let text = slots.text;
    let mut aside = BTreeSet::new();
    let mut asked = BTreeSet::new();
    for word in BIRTH_WORD.find_iter(text) {
        let before = &text[..word.start()];
        let born_of_another = before.ends_with(['-', '\u{2010}', '\u{2011}']) || not_human(before);
        let end = sentence_end(text, word.end());
        for date in ANY_DATE.find_iter(&text[word.end()..end]) {
            let span = ByteSpan {
                start: word.end() + date.start(),
                end: word.end() + date.end(),
            };
            if !delimited(text, span.start, span.end) || !slots.free(span) {
                continue;
            }
            if born_of_another || OTHER_VERB.is_match(&text[word.end()..span.start]) {
                aside.insert(span);
            } else {
                asked.insert(span);
            }
        }
    }
    for &span in &asked {
        if !unclear.iter().any(|&u| overlaps(u, span)) {
            unclear.push(span);
        }
    }
    aside
        .into_iter()
        .filter(|&span| !unclear.iter().any(|&u| overlaps(u, span)))
        .collect()
}

/// Birth dates, then every other writing of the same day. Returns the ranges
/// too incomplete to be replaced, which are asked.
fn birth_dates(slots: &mut Slots, names: &[ByteSpan]) -> Vec<ByteSpan> {
    let text = slots.text;
    let mut born = BTreeSet::new();
    let mut unclear = Vec::new();
    for marker in BIRTH.find_iter(text) {
        let before = &text[..marker.start()];
        let born_word = marker.as_str().starts_with(['n', 'N'])
            && !marker.as_str().to_lowercase().starts_with("naissance");
        // "dernier-né", "nouveau-né" and a dispute born one day are no one.
        if born_word && (before.ends_with(['-', '\u{2010}', '\u{2011}']) || not_human(before)) {
            continue;
        }
        // Born after a common noun which is no person: asked, not changed.
        let unknown = born_word && !person_before(text, marker.start(), names);
        let rest = &text[marker.end()..];
        let Some(value) = BIRTH_VALUE.find(rest) else {
            if let Some(unread) = UNREAD_VALUE.find(rest) {
                unclear.push(ByteSpan {
                    start: marker.end(),
                    end: marker.end() + unread.end(),
                });
            }
            continue;
        };
        let span = ByteSpan {
            start: marker.end(),
            end: marker.end() + value.end(),
        };
        if unknown {
            unclear.push(span);
            continue;
        }
        match read_date(value.as_str()).filter(|_| delimited(text, span.start, span.end)) {
            Some(date) => {
                born.insert(date);
                slots.add(span, ValueKind::BirthDate, date.to_string());
            }
            None => unclear.push(span),
        }
    }
    for (date, spans) in writings_of(text, &born) {
        for span in spans {
            slots.add(span, ValueKind::BirthDate, date.to_string());
        }
    }
    unclear.retain(|&span| slots.free(span));
    unclear
}

/// The months written without their accents, restored for the date reader of
/// the other profiles, which stays as it is.
pub(in crate::txt) fn accented(written: &str) -> std::borrow::Cow<'_, str> {
    static BARE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\b(?:fevrier|aout|decembre)\b"));
    BARE.replace_all(written, |found: &regex::Captures| {
        let month = &found[0];
        let upper = month.chars().all(char::is_uppercase);
        let letters = month.to_owned();
        match letters.to_lowercase().as_str() {
            "aout" => letters.replace('u', if upper { "Û" } else { "û" }),
            _ => letters.replacen(['e', 'E'], if upper { "É" } else { "é" }, 1),
        }
    })
}

static CASE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:dossier|affaire|r\.?[\p{Zs}]?g\.?|répertoire[\p{Zs}]+général|parquet|minute|portalis)",
        r"(?:[\p{Zs}]+(?:n[\p{Zs}]?[°º]|numéro|num\.))?(?:[\p{Zs}]+(?:r\.?g\.?|parquet))?",
        r"[\p{Zs}]*:?[\p{Zs}]*(?:n[°º][\p{Zs}]*)?",
        r"(?P<v>(?:[A-Z][\p{Zs}\-]?)?[0-9]{1,8}(?:[\p{Zs}]?[/.\-][\p{Zs}]?[A-Z0-9]{1,8}){0,4})",
    ))
});

/// A full stop and a word without a digit: the number ended there, and what
/// follows belongs to the next sentence.
static NEXT_SENTENCE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\.[\p{Zs}]+\p{L}+(?:[^\p{L}0-9]|$)"));

fn groups(value: &str) -> Vec<String> {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|g| !g.is_empty())
        .map(str::to_uppercase)
        .collect()
}

/// A case number seen with its announcing word is one wherever it is written,
/// even where an identifier rule only had a doubt about it.
fn case_numbers(slots: &mut Slots, doubts: &[ByteSpan], remembered: &BTreeSet<String>) {
    let text = slots.text;
    let mut known: BTreeSet<Vec<String>> = remembered.iter().map(|value| groups(value)).collect();
    for found in CASE.captures_iter(text) {
        let value = found.name("v").expect("value");
        let end = NEXT_SENTENCE
            .find(value.as_str())
            .map_or(value.end(), |next| value.start() + next.start());
        let written = &text[value.start()..end];
        let digits = written.chars().filter(char::is_ascii_digit).count();
        if digits < 5
            || ParsedDate::parse(written).is_some()
            || !delimited(text, value.start(), end)
        {
            continue;
        }
        known.insert(groups(written));
    }
    // A suffix glued to the number belongs to the same reference.
    let suffix = pattern(r"^(?:[/.\-][A-Za-z0-9]{1,8})*");
    for parts in known {
        let body: Vec<_> = parts.iter().map(|p| regex::escape(p)).collect();
        let every = pattern(&format!(
            r"(?i){}",
            body.join(r"[\p{Zs}]?[/.\-\x20]?[\p{Zs}]?")
        ));
        for found in every.find_iter(text) {
            let tail = suffix.find(&text[found.end()..]).map_or(0, |m| m.end());
            if delimited(text, found.start(), found.end() + tail) {
                let span = ByteSpan {
                    start: found.start(),
                    end: found.end() + tail,
                };
                let covered =
                    |b: ByteSpan| doubts.contains(&b) && span.start <= b.start && b.end <= span.end;
                let held: Vec<ByteSpan> = slots.blocked.clone();
                slots.blocked.retain(|&b| !covered(b));
                slots.add(span, ValueKind::CaseId, parts.join("/"));
                slots.blocked = held;
            }
        }
    }
}

static STREET: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)(?:\b(?P<number>[0-9]{1,4})(?:[\p{Zs}]?(?:bis|ter|quater))?[\p{Zs}]*,?[\p{Zs}]+)?",
        r"\b(?P<way>(?:rue|avenue|boulevard|bd|impasse|allée|chemin|route|place|quai|passage|cours|square|sentier",
        r"|lotissement|lieu-dit|hameau|résidence)\b|(?:av|ch)\.|(?-i:r\.|ZA\b|ZI\b))",
    ))
});
/// A street name closed by its postcode, whatever its case.
static TO_POSTCODE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^(?P<name>[^\n,;:0-9]{2,80}?(?:[\p{Zs}][0-9]{1,2}[\p{Zs}]\p{L}+(?:[\p{Zs}][0-9]{4})?)?)",
        r"(?:,[\p{Zs}]*(?:bât\.?|bâtiment|entrée|appartement|apt\.?|escalier|esc\.?)[\p{Zs}]*[0-9A-Z]{1,4})*",
        r"(?:[\p{Zs}]*[,\-–][\p{Zs}]*|[\p{Zs}]*\r?\n[\p{Zs}]*|[\p{Zs}]+)[0-9]{2}[\p{Zs}]?[0-9]{3}[\p{Zs}]+\p{Lu}",
    ))
});
static DWELLING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:demeurant|domicili[ée]e?s?|résid(?:e|ent|ant)|habit(?:e|ent|ant)|adresse)\b[^.;\n]{0,30}$",
    )
});
static POSTCODE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?P<code>[0-9]{2}[\p{Zs}]?[0-9]{3})(?:[\p{Zs}]+|[\p{Zs}]*\r?\n[\p{Zs}]*)")
});

/// The codes written just before the replaced or asked towns, which give them
/// away. A detached one is a postcode like any other; one glued to a word is
/// only read back with its whole block, which is returned to be masked.
fn codes_before(slots: &mut Slots, towns: &[ByteSpan]) -> Vec<ByteSpan> {
    static BEFORE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?P<code>[0-9]{2}[\p{Zs}]?[0-9]{3})[\p{Zs}]{0,3}$"));
    let text = slots.text;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut blocks = Vec::new();
    for town in towns {
        let Some(code) = BEFORE
            .captures(&text[..town.start])
            .and_then(|found| found.name("code"))
        else {
            continue;
        };
        // Never the end of a longer number, nor the decimals of an amount.
        if text[..code.start()].ends_with(|c: char| c.is_ascii_digit() || c == ',' || c == '.') {
            continue;
        }
        let span = ByteSpan {
            start: code.start(),
            end: code.end(),
        };
        if !slots.free(span) {
            continue;
        }
        let start = text[..span.start].trim_end_matches(word).len();
        let end = text.len() - text[span.end..].trim_start_matches(word).len();
        if start == span.start && end == span.end {
            slots.add(span, ValueKind::PostalCode, code.as_str().to_owned());
        } else {
            let block = ByteSpan { start, end };
            // A town glued to the code goes with the block.
            slots.taken.retain(|_, s| !overlaps(s.span, block));
            slots.blocked.push(block);
            slots.blocked.sort_unstable();
            blocks.push(block);
        }
    }
    blocks
}

/// The CEDEX and its number written after a postcode or a replaced town.
fn cedex_numbers(slots: &mut Slots) {
    static CEDEX: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\bcedex[\p{Zs}]*[0-9]{1,2}\b"));
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            r"(?:^|[^0-9,.])(?:[0-9]{5}|[0-9]{2}[\p{Zs}][0-9]{3})[\p{Zs}]+",
            r"(?:\p{Lu}[\p{L}'’.\-]*[\p{Zs}]+",
            r"(?:(?i:sur|sous|lès|les|en|de|du|la|le|aux)[\p{Zs}]+)*){1,6}$",
        ))
    });
    let text = slots.text;
    for found in CEDEX.find_iter(text) {
        let before = &text[text[..found.start()].rfind('\n').map_or(0, |at| at + 1)..found.start()];
        let near = before.trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == '-');
        let after_town = slots.taken.values().any(|slot| {
            matches!(slot.kind, ValueKind::Place | ValueKind::PostalCode)
                && slot.span.end == found.start() - before.len() + near.len()
        });
        if after_town || CODE.is_match(before) {
            let span = ByteSpan {
                start: found.start(),
                end: found.end(),
            };
            let key = found
                .as_str()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            slots.add(span, ValueKind::Cedex, key.to_lowercase());
        }
    }
}

/// Words of the titles and labels of a payslip or an invoice, accent-folded.
const NOT_A_COMPANY: [&str; 76] = [
    "adresse",
    "anciennete",
    "ape",
    "attestation",
    "avenant",
    "base",
    "bic",
    "brut",
    "bulletin",
    "cadre",
    "capital",
    "categorie",
    "certificat",
    "code",
    "coefficient",
    "collective",
    "conges",
    "contrat",
    "convention",
    "cour",
    "cumul",
    "cumuls",
    "date",
    "designation",
    "dossier",
    "emploi",
    "employeur",
    "encadrement",
    "entree",
    "etablissement",
    "eur",
    "euros",
    "facture",
    "heures",
    "hommes",
    "iban",
    "lettre",
    "madame",
    "matricule",
    "mme",
    "mois",
    "monsieur",
    "montant",
    "mutation",
    "naf",
    "net",
    "nir",
    "nom",
    "objet",
    "paie",
    "payer",
    "periode",
    "prenom",
    "prud",
    "qualification",
    "rcs",
    "ref",
    "rubrique",
    "salaire",
    "salarie",
    "section",
    "securite",
    "siege",
    "siren",
    "siret",
    "social",
    "sociale",
    "societe",
    "sortie",
    "statut",
    "taux",
    "total",
    "travail",
    "tribunal",
    "tva",
    "urssaf",
];
const COMPANY_FORMS: [&str; 10] = [
    "sa", "sas", "sasu", "sarl", "eurl", "sci", "sca", "scop", "snc", "selarl",
];

/// A month introduced as one.
fn month_of(text: &str, span: ByteSpan) -> bool {
    static MONTH_OF: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?i)\b(?:mois|rentr[eé]e)[\p{Zs}\r\n]+d(?:e[\p{Zs}\r\n]+|['’])$")
    });
    MONTHS.contains(&places::key(&text[span.start..span.end]).as_str())
        && MONTH_OF.is_match(&text[..span.start])
}

pub(super) const MONTHS: [&str; 12] = [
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
];

/// Words of document headings the lexicons do not know.
const HEADING_WORDS: [&str; 5] = [
    "protocole",
    "recapitulatif",
    "recapitulatives",
    "remuneration",
    "transactionnel",
];

/// A word which tells one company from another: neither a month nor a common,
/// grammatical or legal word, with or without its accents.
pub(super) fn own_word(word: &str) -> bool {
    static FOLDED: LazyLock<BTreeSet<String>> = LazyLock::new(lexicon::folded_words);
    let key = places::key(word);
    key.chars().filter(|c| c.is_alphabetic()).count() > 1
        && !MONTHS.contains(&key.as_str())
        && !FOLDED.contains(&key)
        && !HEADING_WORDS.contains(&key.as_str())
}

/// A word of a title or of a label, which no place name holds.
pub(super) fn labels_a_document(word: &str) -> bool {
    let key = places::key(word);
    NOT_A_COMPANY.contains(&key.as_str()) || lexicon::is_payslip_word(&key)
}

/// Names in capitals which open a line or a cell with, on that line or the
/// three below, a clue of a company: the employer a model does not propose.
fn company_names(text: &str) -> Vec<ByteSpan> {
    static CUT: LazyLock<Regex> = LazyLock::new(|| pattern(r"\t|\||[\p{Zs}]{2,}"));
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^(?:[\p{Lu}0-9][\p{Lu}\p{M}0-9'’.\-]*|&)(?:$|[\p{Zs},;:()])"));
    static CLUE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            r"(?i:\bau[\p{Zs}]+capital\b|\bsi[eè]ge[\p{Zs}]+soc|\b[eé]tablissement[\p{Zs}]+de\b",
            r"|\bsiret\b|\br\.?c\.?s\b|\bsoci[eé]t[eé][\p{Zs}]+(?:anonyme|civile|par[\p{Zs}]+actions",
            r"|[àa][\p{Zs}]+responsabilit[eé]))|\b(?:SA|SAS|SASU|SARL|EURL|SCI|SCA|SCOP|SNC|SELARL)\b",
        ))
    });
    // What says it of the name just beside it: its capital, its legal form or
    // its establishment, not followed by the name of another company.
    static OWN_LINE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            r"^[\p{Zs}]*(?:(?:(?i:soci[eé]t[eé][\p{Zs}]+(?:anonyme|civile|par[\p{Zs}]+actions",
            r"[\p{Zs}]+simplifi[eé]e|[àa][\p{Zs}]+responsabilit[eé][\p{Zs}]+limit[eé]e))",
            r"|SA|SAS|SASU|SARL|EURL|SCI|SCA|SCOP|SNC|SELARL)",
            r"(?:[\p{Zs}]*(?:$|\r|\n|[,;.\-–—(])|[\p{Zs}]+(?i:au[\p{Zs}]+capital))",
            r"|(?i:au[\p{Zs}]+capital|capital[\p{Zs}]|[eé]tablissement[\p{Zs}]+de))",
        ))
    });
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut found = Vec::new();
    let mut start = 0;
    for (at, line) in lines.iter().enumerate() {
        let body = line.trim_end_matches(['\n', '\r']);
        let cells = std::iter::once(0).chain(CUT.find_iter(body).map(|separator| separator.end()));
        for cell in cells {
            let mut words: Vec<(usize, usize)> = Vec::new();
            // Two spaces after some text: this cell goes on it or is a column
            // of its own, and is not prolonged.
            let before = &body[..cell];
            let after_text =
                !before.trim().is_empty() && before[before.trim_end().len()..].chars().count() == 2;
            // How many words stand before the first two spaces gone over.
            let mut column = None;
            let form = |&(from, to): &(usize, usize)| {
                COMPANY_FORMS.contains(&places::key(&body[from..to]).replace(' ', "").as_str())
            };
            let mut next = cell + body[cell..].len() - body[cell..].trim_start().len();
            while let Some(word) = WORD.find(&body[next..]) {
                let written = word
                    .as_str()
                    .trim_end_matches(|c: char| c.is_whitespace() || ",;:()".contains(c));
                words.push((next, next + written.len()));
                let after = next + written.len();
                // One space goes on in the same cell. Two, as a PDF writes
                // them, go on a name of one word only, and not into a label,
                // a month, a town or a number: else it is another column.
                let rest = body[after..].trim_start_matches([' ', '\u{a0}', '\u{202f}']);
                let spaces = body[after..body.len() - rest.len()].chars().count();
                let joined = spaces == 1
                    || spaces == 2
                        && !after_text
                        && words.iter().filter(|word| !form(word)).count() == 1
                        && rest.split_whitespace().next().is_some_and(|word| {
                            !labels_a_document(word)
                                && !MONTHS.contains(&places::key(word).as_str())
                                && !word.starts_with(|c: char| c.is_ascii_digit())
                                && places::known(&places::key(word)).is_none()
                        });
                if !joined || rest.starts_with(char::is_whitespace) {
                    break;
                }
                if spaces == 2 {
                    column.get_or_insert(words.len());
                }
                next = body.len() - rest.len();
            }
            // A prolonged name set aside is tried as cut before its column.
            for count in std::iter::once(words.len()).chain(column) {
                let prolonged = column.is_some_and(|cut| count > cut);
                let mut words = words[..count].to_vec();
                while words.first().is_some_and(&form) {
                    words.remove(0);
                }
                while words.last().is_some_and(&form) {
                    words.pop();
                }
                let (Some(&(from, _)), Some(&(_, to))) = (words.first(), words.last()) else {
                    continue;
                };
                let name = &body[from..to];
                let titled = places::key(name)
                    .split(' ')
                    .any(|word| NOT_A_COMPANY.contains(&word) || lexicon::is_payslip_word(word));
                if words.len() > 6
                    || titled
                    || prolonged
                        && name.split_whitespace().any(|word| {
                            MONTHS.contains(&places::key(word).as_str())
                                || word.chars().all(|c| c.is_ascii_digit())
                        })
                    || name.chars().filter(|c| c.is_alphabetic()).count() < 3
                    || body[to..].trim_start().starts_with(':')
                {
                    continue;
                }
                if name
                    .split(|c: char| !c.is_alphabetic())
                    .filter(|word| !word.is_empty())
                    .all(|word| MONTHS.contains(&places::key(word).as_str()))
                {
                    continue;
                }
                let end = lines[at..lines.len().min(at + 4)]
                    .iter()
                    .map(|line| line.len())
                    .sum::<usize>();
                let near = &text[start..start + end];
                let clued = if name.split(|c: char| !c.is_alphabetic()).any(own_word) {
                    CLUE.is_match(&near[to..]) || CLUE.is_match(&near[..from])
                } else {
                    // Common words alone: only what stands beside them says so.
                    CLUE.find(&body[to..]).is_some_and(|clue| {
                        ![
                            "SIRET", "siret", "RCS", "siège", "siege", "Siège", "Siege", "SIEGE",
                        ]
                        .iter()
                        .any(|weak| clue.as_str().contains(weak))
                    }) || lines
                        .get(at + 1)
                        .is_some_and(|below| OWN_LINE.is_match(below))
                };
                if clued {
                    found.push(ByteSpan {
                        start: start + from,
                        end: start + to,
                    });
                    break;
                }
            }
        }
        start += line.len();
    }
    found
}

/// The employer's names which are not for the names to read: two words or
/// more, one of them ordinary, no given name and no title. A person in the
/// column beside them says nothing of them.
pub(super) fn company_headers(text: &str) -> Vec<ByteSpan> {
    company_names(text)
        .into_iter()
        .filter(|span| {
            let words: Vec<&str> = text[span.start..span.end].split_whitespace().collect();
            words.len() > 1
                && words.iter().any(|word| !own_word(word))
                && words.iter().all(|word| {
                    let key = places::key(word);
                    lexicon::female_share(&key).is_none() && !lexicon::is_civil_title(&key)
                })
        })
        .collect()
}

/// Where the name of `key` is written, whatever its case.
fn written_as(text: &str, words: &[ByteSpan], key: &str) -> Vec<ByteSpan> {
    let count = key.split(' ').count();
    let mut found: Vec<ByteSpan> = Vec::new();
    for at in 0..words.len() {
        if found.last().is_some_and(|last| words[at].start < last.end) {
            continue;
        }
        for last in at..words.len().min(at + count + 2) {
            let span = ByteSpan {
                start: words[at].start,
                end: words[last].end,
            };
            // One break may cut the name, with nothing else between.
            let written = &text[span.start..span.end];
            if written.contains('\n')
                && (written.matches('\n').count() > 1
                    || !written
                        .chars()
                        .all(|c| c.is_alphanumeric() || c.is_whitespace() || "-'’&.".contains(c))
                    || written.contains(".\n"))
            {
                break;
            }
            if places::key(&text[span.start..span.end]) == key {
                found.push(span);
                break;
            }
        }
    }
    found
}

const TOWN_PARTICLES: [&str; 17] = [
    "de", "du", "des", "d", "la", "le", "les", "l", "sur", "sous", "en", "lès", "lez", "aux", "au",
    "saint", "sainte",
];

/// The names written after a five-digit code, on its line and in its cell: the
/// town, if a proposal says anything there.
pub(super) fn towns_after_codes(text: &str, words: &[ByteSpan]) -> Vec<ByteSpan> {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?:^|[^0-9,.])(?P<code>[0-9]{2}[\p{Zs}]?[0-9]{3})[\p{Zs}]{1,2}")
    });
    // A number some label announces is no postcode.
    static LABELLED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)(?:matricule|number|\bid|n[°º]|r[eé]f\.?|code|compte|dossier|salari[eé])[\p{Zs}:.#]*$",
        )
    });
    let mut towns = Vec::new();
    for found in CODE.captures_iter(text) {
        let code = found.name("code").expect("code");
        let from = found.get(0).expect("match").end();
        if LABELLED.is_match(last_chars(&text[..code.start()], 24)) {
            continue;
        }
        let at = words.partition_point(|w| w.start < from);
        if words.get(at).is_none_or(|w| w.start != from) {
            continue;
        }
        let mut end = None;
        let mut previous = from;
        for word in words.iter().skip(at).take(9) {
            let gap = &text[previous..word.start];
            let surface = &text[word.start..word.end];
            let folded = lexical_canonical(surface);
            let labels = text[word.end..]
                .trim_start_matches([' ', '\u{a0}'])
                .starts_with(':');
            if word.start != from && !(gap.chars().count() == 1 && places::joined(gap))
                || labels
                || folded == "cedex"
            {
                break;
            }
            if tokens::upper_initial(surface) {
                end = Some(word.end);
            } else if !TOWN_PARTICLES.contains(&folded.as_str()) {
                break;
            }
            previous = word.end;
        }
        towns.extend(end.map(|end| ByteSpan { start: from, end }));
    }
    towns
}

/// Where the way word of a street surface ends.
pub(in crate::txt) fn way_end(surface: &str) -> Option<usize> {
    STREET
        .captures(surface)
        .and_then(|c| c.name("way"))
        .map(|way| way.end())
}

/// Capitalized words and particles following a way type.
fn street_end(
    text: &str,
    words: &[ByteSpan],
    mut at: usize,
    from: usize,
    gap: usize,
) -> Option<(usize, bool)> {
    let (mut end, mut named) = (None, false);
    let mut previous = from;
    let mut content = 0;
    while let Some(word) = words.get(at) {
        let surface = &text[word.start..word.end];
        let first = previous == from && word.start == from + gap;
        let between = &text[previous..word.start];
        let wrapped =
            content == 0 && between.trim().is_empty() && between.matches('\n').count() == 1;
        if !(first || wrapped || places::joined(between)) || content > 5 {
            break;
        }
        let folded = lexical_canonical(surface);
        let particle = matches!(
            folded.as_str(),
            "de" | "des" | "du" | "d" | "la" | "le" | "les" | "l" | "aux" | "au"
        );
        let numbered = surface.chars().all(|c| c.is_ascii_digit())
            && surface.len() <= 2
            && words
                .get(at + 1)
                .is_some_and(|w| tokens::upper_initial(&text[w.start..w.end]));
        if tokens::upper_initial(surface)
            || numbered
            || (!particle && content == 0 && !surface.chars().any(|c| c.is_numeric()))
        {
            named |= tokens::upper_initial(surface);
            content += 1;
            end = Some(word.end);
        } else if !particle {
            break;
        }
        previous = word.end;
        at += 1;
    }
    end.map(|end| (end, named))
}

/// The text without the notes of the review, and where each of its pieces was.
struct Unnoted {
    text: String,
    /// Where a piece starts, here and in the original, and its length.
    pieces: Vec<(usize, usize, usize)>,
}

impl Unnoted {
    fn of(original: &str) -> Option<Self> {
        let notes = crate::txt::note_ranges(original);
        if notes.is_empty() {
            return None;
        }
        let mut read = Self {
            text: String::new(),
            pieces: Vec::new(),
        };
        let mut at = 0;
        let ends = notes.iter().map(|n| (n.start, n.end));
        for (end, next) in ends.chain([(original.len(), original.len())]) {
            let piece = original[at..end].trim();
            if !piece.is_empty() {
                if !read.text.is_empty() {
                    read.text.push(' ');
                }
                let from = at + original[at..end].find(piece).unwrap_or_default();
                read.pieces.push((read.text.len(), from, piece.len()));
                read.text.push_str(piece);
            }
            at = next;
        }
        Some(read)
    }

    /// Where a byte of this text was.
    fn place(&self, at: usize) -> usize {
        let after = self.pieces.partition_point(|p| p.0 <= at);
        let (here, there, length) = self.pieces[after.saturating_sub(1)];
        there + (at - here).min(length)
    }
}

/// Streets and postcodes. The town which follows is a place like any other.
/// A note of the review may part an address: it is also read without them, and
/// what it shows is then cut around them.
fn addresses(slots: &mut Slots, words: &[ByteSpan], towns: &mut BTreeSet<String>) {
    if let Some(read) = Unnoted::of(slots.text) {
        let mut across = Slots {
            text: &read.text,
            blocked: Vec::new(),
            taken: BTreeMap::new(),
        };
        addresses_as_written(&mut across, &tokens::words(&read.text), towns);
        for slot in across.taken.into_values() {
            let span = ByteSpan {
                start: read.place(slot.span.start),
                end: read.place(slot.span.end - 1) + 1,
            };
            slots.add(span, slot.kind, slot.key);
        }
    }
    addresses_as_written(slots, words, towns);
}

fn addresses_as_written(slots: &mut Slots, words: &[ByteSpan], towns: &mut BTreeSet<String>) {
    let text = slots.text;
    let mut streets = Vec::new();
    for found in STREET.captures_iter(text) {
        let whole = found.get(0).expect("match");
        let way = found.name("way").expect("way");
        let at = words.partition_point(|w| w.start < way.end());
        let rest = &text[way.end()..];
        let blank = &rest[..rest.len() - rest.trim_start().len()];
        let gap = if blank.matches('\n').count() <= 1 {
            blank.len()
        } else {
            0
        };
        let closed = TO_POSTCODE
            .captures(&text[way.end() + gap..])
            .map(|c| way.end() + gap + c.name("name").expect("name").as_str().trim_end().len());
        let walked = (gap > 0)
            .then(|| street_end(text, words, at, way.end(), gap))
            .flatten();
        let Some(end) = closed.or(walked.map(|(end, _)| end)) else {
            continue;
        };
        let numbered = found.name("number").is_some();
        let announced = DWELLING.is_match(last_chars(&text[..whole.start()], 64));
        let named = walked.is_some_and(|(_, named)| named);
        if closed.is_none() && !(named && (numbered || announced)) {
            continue;
        }
        let name = places::key(&text[way.start()..end]);
        if !streets.contains(&name) {
            streets.push(name.clone());
        }
        let span = ByteSpan {
            start: whole.start(),
            end,
        };
        slots.add(span, ValueKind::Street, name);
    }
    // The same street written again without its number.
    for found in STREET.find_iter(text) {
        for name in &streets {
            let count = name.split(' ').count();
            let from = words.partition_point(|w| w.start < found.start());
            let start = (from..words.len().min(from + 3)).find(|&i| {
                places::key(&text[words[i].start..words[i].end])
                    == name.split(' ').next().unwrap_or("")
            });
            let Some(start) = start else { continue };
            for last in start..words.len().min(start + count + 2) {
                let span = ByteSpan {
                    start: words[start].start,
                    end: words[last].end,
                };
                if places::key(&text[span.start..span.end]) == *name {
                    slots.add(span, ValueKind::Street, name.clone());
                    break;
                }
            }
        }
    }
    for found in POSTCODE.captures_iter(text) {
        let code = found.name("code").expect("code");
        let whole = found.get(0).expect("match");
        if !delimited(text, code.start(), code.end()) {
            continue;
        }
        let at = words.partition_point(|w| w.start < whole.end());
        if words.get(at).is_none_or(|w| w.start != whole.end()) {
            continue;
        }
        let after_street = slots
            .taken
            .range(..code.start())
            .next_back()
            .is_some_and(|(_, s)| {
                s.kind == ValueKind::Street
                    && text[s.span.end..code.start()]
                        .chars()
                        .all(|c| c.is_whitespace() || matches!(c, ',' | '-' | '–'))
            });
        let town = match places::listed_at(text, words, at) {
            Some(_) => places::written_at(text, words, at),
            None if after_street => places::written_at(text, words, at),
            None => None,
        };
        if let Some(town) = town {
            let span = ByteSpan {
                start: code.start(),
                end: code.end(),
            };
            slots.add(span, ValueKind::PostalCode, code.as_str().to_owned());
            towns.insert(places::key(&text[town.start..town.end]));
        }
    }
}

static BORN_OR_LIVING_AT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:n(?:é|e\x{301})(?:e|\(e\))?s?|demeurant|domicili[ée]e?s?|résid(?:e|ent|ant)|habit(?:e|ent|ant))\b",
        r"(?:\b(?:M|MM|Me|Dr|St)\.|[^.;:\n]){0,60}?(?:\bà|\bau)[\p{Zs}]+",
    ))
});
/// Living somewhere admits a listed town.
static LIVING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:habit(?:e|ent|ant)(?:[\p{Zs}]+(?:à|au|aux))?",
        r"|(?:vit|vivent|réside|résident|résidant|situ(?:é|ée|és|ées))[\p{Zs}]+(?:à|au|aux))[\p{Zs}]+",
    ))
});
static SEAT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:tribunal(?:[\p{Zs}]+(?:judiciaire|de[\p{Zs}]+grande[\p{Zs}]+instance|de[\p{Zs}]+commerce|pour[\p{Zs}]+enfants))?",
        r"|cour[\p{Zs}]+d['’]appel|cour[\p{Zs}]+d['’]assises|barreau|conseil[\p{Zs}]+de[\p{Zs}]+prud['’]hommes",
        r"|mairie|préfecture|commune|ville|chu|hôpital|clinique|lycée|université|rectorat|académie)",
        r"[\p{Zs}]+(?:de[\p{Zs}]+(?:la[\p{Zs}]+|l['’])?|d['’]|du[\p{Zs}]+|des[\p{Zs}]+)",
    ))
});
/// Regions and departments follow "en" or "dans le".
static WITHIN: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:en(?:[\p{Zs}]+région)?[\p{Zs}]+|dans[\p{Zs}]+(?:(?:le|la|les)[\p{Zs}]+|l['’]))",
    )
});
static CODE_AFTER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[\p{Zs}]*\([\p{Zs}]*(?P<code>[0-9]{2,3}|2[ABab])[\p{Zs}]*\)"));

/// The word which, right before a town, shows it is written as a place.
static TOWARDS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)(?:^|[^\p{L}])(?:(?:à|vers|depuis|jusqu['’]à|près[\p{Zs}]+de|entre|sur|via|de)\s+",
        r"|d['’])$",
    ))
});
/// Those of them which alone show a place: "de" and "sur" announce anything.
static CLEARLY_TOWARDS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)(?:^|[^\p{L}])(?:à|vers|entre|depuis|jusqu['’]à|près[\p{Zs}]+de)\s+$")
});

/// What separates two members of a list.
static LISTED_WITH: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?:\s*(?:[,/–—]|\s-\s)\s*(?:(?:et|ou|puis)\s+)?|\s+(?:et|ou|puis)\s+)$")
});

/// Where a name may begin at this word, the longest first, each with the first
/// word of its key: a name may open on the "L'" before the word.
fn starts(text: &str, word: ByteSpan) -> impl Iterator<Item = (usize, String)> {
    let key = places::key(&text[word.start..word.end]);
    let head = key.split(' ').next().unwrap_or_default().to_owned();
    places::opening(text, word)
        .map(|at| (at, "l".to_owned()))
        .into_iter()
        .chain([(word.start, head)])
}

/// Every capitalized writing of one of these values, on whole words only, with
/// the value it repeats.
fn written_again<'a>(
    text: &str,
    words: &[ByteSpan],
    values: &'a BTreeSet<String>,
) -> Vec<(ByteSpan, &'a str)> {
    let keys: BTreeMap<String, &str> = values
        .iter()
        .map(|value| (places::key(value), value.as_str()))
        .filter(|(key, _)| !key.is_empty())
        .collect();
    let longest = keys.keys().map(|k| k.split(' ').count()).max().unwrap_or(0);
    // Most words open none of these values: they are read once.
    let heads: BTreeSet<&str> = keys.keys().filter_map(|k| k.split(' ').next()).collect();
    let mut found = Vec::new();
    if heads.is_empty() {
        return found;
    }
    let mut at = 0;
    while at < words.len() {
        let mut next = at + 1;
        let word = &text[words[at].start..words[at].end];
        for (start, head) in starts(text, words[at]) {
            if !tokens::upper_initial(word) || !heads.contains(head.as_str()) {
                continue;
            }
            for last in at..words.len().min(at + longest + 1) {
                if last > at && !places::carried(text, words[last - 1], words[last].start) {
                    break;
                }
                let span = ByteSpan {
                    start,
                    end: words[last].end,
                };
                if let Some(&value) = keys.get(&places::key(&text[span.start..span.end])) {
                    found.retain(|&(s, _): &(ByteSpan, &str)| s.start != span.start);
                    found.push((span, value));
                    next = last + 1;
                }
            }
            if next > at + 1 {
                break;
            }
        }
        at = next;
    }
    found
}

/// Every writing of a remembered value in these pieces of text, once each, in
/// the order met.
pub(in crate::txt) fn written(memory: &CaseMemory, pieces: &[&str]) -> Vec<String> {
    let mut found = Vec::<String>::new();
    let numbers: Vec<_> = memory
        .case_numbers
        .iter()
        .map(|value| (value, groups(value)))
        .collect();
    for text in pieces {
        let words = tokens::words(text);
        let mut here: Vec<ByteSpan> = words
            .iter()
            .flat_map(|&word| std::iter::once(word).chain(tokens::parts(text, word)))
            .filter(|word| {
                let surface = &text[word.start..word.end];
                tokens::upper_initial(surface) && memory.names.contains(&tokens::key(surface))
            })
            .collect();
        for values in [&memory.places, &memory.organizations] {
            here.extend(written_again(text, &words, values).iter().map(|v| v.0));
        }
        here.sort_unstable();
        for span in here {
            let surface = &text[span.start..span.end];
            if !found.iter().any(|known| known == surface) {
                found.push(surface.to_owned());
            }
        }
        for (value, parts) in &numbers {
            if words.windows(parts.len()).any(|window| {
                window
                    .iter()
                    .map(|w| text[w.start..w.end].to_uppercase())
                    .eq(parts.iter().cloned())
            }) && !found.contains(value)
            {
                found.push((*value).clone());
            }
        }
    }
    found
}

/// A town name which may as well be something else: ordinary words ("Tours",
/// "La Réunion"), a given name, or too short to tell. Read as written: the
/// word lists keep their accents, place keys do not.
fn doubtful(written: &str) -> bool {
    written.chars().count() < 3
        || lexical_canonical(written)
            .split(|c: char| !c.is_alphabetic())
            .filter(|word| !word.is_empty())
            .all(|word| {
                lexicon::is_common_word(word)
                    || lexicon::female_share(word).is_some()
                    || lexicon::is_function_word(word)
                    || lexicon::is_civil_title(word)
                    || lexicon::is_legal_stopword(word)
            })
}

/// A town whose name is also an ordinary word, and nothing else: "Tours",
/// "Bordeaux". A given name or a title stays a question.
fn ordinary_word(written: &str) -> bool {
    doubtful(written)
        && written.chars().count() >= 3
        && lexical_canonical(written)
            .split(|c: char| !c.is_alphabetic())
            .filter(|word| !word.is_empty())
            .all(|word| {
                lexicon::female_share(word).is_none()
                    && !lexicon::is_civil_title(word)
                    && !lexicon::is_legal_stopword(word)
            })
}

/// What may follow the first word of a longer name: "Forges de la Clairière",
/// "Bordeaux Métropole", "Sens & Fils".
static GOES_ON: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^[\p{Zs}]+(?:(?:&|(?:de|des|du)(?:[\p{Zs}]+(?:la|les|l['’]))?|d['’])[\p{Zs}]*)?",
        r"\p{Lu}",
    ))
});

/// Whether the whole line of `at` is written in capitals.
fn capitals_line(text: &str, at: usize) -> bool {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    !text[start..end].contains(char::is_lowercase)
}

/// The listed communes the words around them show as places, whatever the
/// model said of this document: a preposition, or a list one member of which
/// is a place. Returns those admitted nowhere, to be asked: every town which is
/// nothing else, and the others only where a place is shown; then the towns,
/// also ordinary words, admitted here by a clear context alone.
fn towns_in_context(
    slots: &Slots,
    words: &[ByteSpan],
    admitted: &mut BTreeSet<String>,
) -> (Vec<ByteSpan>, BTreeSet<String>) {
    let text = slots.text;
    let mut towns = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let Some((span, next)) = places::listed_at(text, words, at) else {
            at += 1;
            continue;
        };
        let key = places::key(&text[span.start..span.end]);
        if slots.free(span)
            && places::known(&key).is_some_and(|k| k.commune)
            && !places::is_country(&key)
            && !super::clear::is_general(&key)
        {
            towns.push((span, key));
        }
        at = next;
    }
    let mut shown = vec![false; towns.len()];
    // A preposition or a list member which leaves no doubt.
    let mut sure = vec![false; towns.len()];
    let clearly = |span: ByteSpan| {
        !capitals_line(text, span.start)
            && CLEARLY_TOWARDS.is_match(last_chars(&text[..span.start], 16))
    };
    let mut from = 0;
    while from < towns.len() {
        let mut to = from + 1;
        while to < towns.len()
            && LISTED_WITH.is_match(&text[towns[to - 1].0.end..towns[to].0.start])
        {
            to += 1;
        }
        let listed = towns[from..to].iter().any(|(span, key)| {
            admitted.contains(key) || TOWARDS.is_match(last_chars(&text[..span.start], 16))
        });
        shown[from..to].fill(listed);
        let certain = towns[from..to].iter().any(|(span, key)| {
            let surface = &text[span.start..span.end];
            admitted.contains(key)
                || clearly(*span)
                || (listed && !doubtful(surface) && !capitals_line(text, span.start))
        });
        sure[from..to].fill(certain);
        from = to;
    }
    for ((span, key), &shown) in towns.iter().zip(&shown) {
        if shown && !doubtful(&text[span.start..span.end]) {
            admitted.insert(key.clone());
        }
    }
    let mut cautious = BTreeSet::new();
    for ((span, key), &sure) in towns.iter().zip(&sure) {
        let surface = &text[span.start..span.end];
        if sure
            && ordinary_word(surface)
            && !GOES_ON.is_match(&text[span.end..])
            && !capitals_line(text, span.start)
            && !super::admission::sentence_initial(text, span.start)
            && admitted.insert(key.clone())
        {
            cautious.insert(key.clone());
        }
    }
    let unsure = towns
        .into_iter()
        .zip(shown)
        .filter(|((span, key), shown)| {
            let surface = &text[span.start..span.end];
            // In a line of capitals an ordinary word needs a clear clue.
            let proves_nothing = capitals_line(text, span.start)
                && ordinary_word(surface)
                && !CLEARLY_TOWARDS.is_match(last_chars(&text[..span.start], 16));
            !admitted.contains(key) && (*shown || !doubtful(surface)) && !proves_nothing
        })
        .map(|((span, _), _)| span)
        .collect();
    (unsure, cautious)
}

/// Places admitted by a context or a listed observation, then replaced
/// wherever they are written with a capital. Returns the towns to ask about.
fn place_values(
    slots: &mut Slots,
    words: &[ByteSpan],
    proposed: &[ByteSpan],
    mut admitted: BTreeSet<String>,
) -> Vec<ByteSpan> {
    let text = slots.text;
    let word_at = |offset: usize| places::word_at(text, words, offset);
    for found in BORN_OR_LIVING_AT.find_iter(text) {
        if let Some(span) = word_at(found.end())
            .and_then(|at| places::written_at(text, words, at))
            .filter(|&span| span.start == found.end())
            .filter(|&span| {
                !place_contexts::no_place(text, span)
                    || place_contexts::commune(&text[span.start..span.end])
            })
        {
            admitted.insert(places::key(&text[span.start..span.end]));
        }
    }
    for found in SEAT.find_iter(text).chain(LIVING.find_iter(text)) {
        if let Some((span, _)) =
            word_at(found.end()).and_then(|at| places::listed_at(text, words, at))
        {
            admitted.insert(places::key(&text[span.start..span.end]));
        }
    }
    for found in WITHIN.find_iter(text) {
        if let Some((span, _)) =
            word_at(found.end()).and_then(|at| places::listed_at(text, words, at))
        {
            let key = places::key(&text[span.start..span.end]);
            if places::known(&key).is_some_and(|k| k.region || k.department) {
                admitted.insert(key);
            }
        }
    }
    for row in proposed {
        let from = words.partition_point(|w| w.end <= row.start);
        let mut at = from;
        while at < words.len() && words[at].start < row.end {
            match places::listed_at(text, words, at) {
                Some((span, next)) if span.end <= row.end => {
                    let surface = &text[span.start..span.end];
                    if !lexicon::is_common_word(&lexical_canonical(surface))
                        || !super::admission::sentence_initial(text, span.start)
                    {
                        admitted.insert(places::key(surface));
                    }
                    at = next;
                }
                _ => at += 1,
            }
        }
    }
    let (mut unsure, cautious) = towns_in_context(slots, words, &mut admitted);
    admitted.retain(|key| !places::is_country(key));
    let longest = admitted
        .iter()
        .map(|k| k.split(' ').count())
        .max()
        .unwrap_or(0);
    let heads: BTreeSet<&str> = admitted
        .iter()
        .filter_map(|k| k.split(' ').next())
        .collect();
    let mut at = 0;
    while at < words.len() {
        let mut next = at + 1;
        let word = &text[words[at].start..words[at].end];
        let mut best = None;
        for (start, head) in starts(text, words[at]) {
            if !tokens::upper_initial(word) || !heads.contains(head.as_str()) {
                continue;
            }
            for last in at..words.len().min(at + longest + 1) {
                if last > at && !places::carried(text, words[last - 1], words[last].start) {
                    break;
                }
                let span = ByteSpan {
                    start,
                    end: words[last].end,
                };
                let key = places::key(&text[span.start..span.end]);
                if admitted.contains(&key) {
                    best = Some((span, key, last + 1));
                }
            }
            if best.is_some() {
                break;
            }
        }
        {
            // Where it opens a sentence or a longer name, such a town may be
            // the word itself.
            if let Some((span, _, after)) = best.take_if(|(span, key, _)| {
                cautious.contains(key)
                    && !capitals_line(text, span.start)
                    && (super::admission::sentence_initial(text, span.start)
                        || GOES_ON.is_match(&text[span.end..]))
            }) {
                if slots.free(span) {
                    unsure.push(span);
                }
                next = after;
            }
            if let Some((span, key, after)) = best {
                let kind = match places::known(&key) {
                    Some(k) if k.department && !k.commune => ValueKind::Department,
                    _ => ValueKind::Place,
                };
                slots.add(span, kind, key);
                if let Some(code) = CODE_AFTER.captures(&text[span.end..]) {
                    let code = code.name("code").expect("code");
                    let span = ByteSpan {
                        start: span.end + code.start(),
                        end: span.end + code.end(),
                    };
                    slots.add(
                        span,
                        ValueKind::DepartmentCode,
                        code.as_str().to_uppercase(),
                    );
                }
                next = after;
            }
        }
        at = next;
    }
    unsure
}

/// What is left of `span` around the ranges already decided, trimmed.
pub(super) fn around(text: &str, span: ByteSpan, cuts: &[ByteSpan]) -> Vec<ByteSpan> {
    let mut left = Vec::new();
    let mut at = span.start;
    let first = cuts.partition_point(|c| c.end <= span.start);
    for cut in cuts[first..].iter().take_while(|c| c.start < span.end) {
        left.push((at, cut.start));
        at = at.max(cut.end);
    }
    left.push((at, span.end));
    left.into_iter()
        .filter(|(start, end)| start < end)
        .filter_map(|(start, end)| {
            let gap = &text[start..end];
            let kept = gap.trim_matches(|c: char| !c.is_alphanumeric());
            let offset = gap.find(kept)?;
            (!kept.is_empty()).then(|| ByteSpan {
                start: start + offset,
                end: start + offset + kept.len(),
            })
        })
        .collect()
}

/// The key under which a town, a department or an organization is replaced.
pub(super) fn place_key(written: &str) -> String {
    places::key(written)
}

/// What a line break can cut among what the names route reads by itself:
/// organizations, addresses, case numbers and birth dates.
pub(super) fn read_across(
    memory: &CaseMemory,
    text: &str,
    blocked: &[ByteSpan],
    names: &[ByteSpan],
    choices: &Choices,
) -> Vec<ByteSpan> {
    let words = tokens::words(text);
    let mut slots = Slots {
        text,
        blocked: blocked.to_vec(),
        taken: BTreeMap::new(),
    };
    let asked = birth_dates(&mut slots, names);
    case_numbers(&mut slots, &[], &memory.case_numbers);
    addresses(&mut slots, &words, &mut BTreeSet::new());
    let organizations = organizations::find(text, &words, &[], &choices.organizations);
    slots
        .taken
        .values()
        .map(|s| s.span)
        .chain(organizations.found.iter().map(|&(span, _)| span))
        .chain(asked)
        .collect()
}

/// Rewrites the standard rows of the names route. `names` are the dictionary
/// occurrences, which win over a place or an organization; `split` are the
/// neutral rows already left around them, which stay as they are.
pub(super) fn apply(
    memory: &CaseMemory,
    text: &str,
    standard: &mut DetectionReport,
    independent: &[ByteSpan],
    names: &[Occurrence],
    // The neutral rows left around names, then the towns after their postcode
    // and whether each is to be asked.
    (split, after_codes): (&[ByteSpan], &[(ByteSpan, bool)]),
    choices: &Choices,
) -> Policy {
    let words = tokens::words(text);
    // Identifier rules of other categories are never cut or replaced here.
    let owned = |category| {
        matches!(
            category,
            Category::Address
                | Category::Date
                | Category::CaseId
                | Category::Organization
                | Category::Location
        )
    };
    let rows = || standard.entities.iter().chain(&standard.identifier_reviews);
    let iban = crate::txt::rules::iban_amount_boundaries(text);
    let (verified, suspicious) = iban
        .as_ref()
        .map(|iban| crate::txt::rules::account_identifiers(text, iban))
        .unwrap_or_default();
    let mut blocked: Vec<ByteSpan> = crate::txt::rules::detections_observed(text, None)
        .iter()
        .chain(&verified)
        .chain(&suspicious)
        .chain(rows().filter(|d| d.source == DetectionSource::Rule))
        .filter(|d| !owned(d.category))
        .map(|d| d.span)
        .collect();
    let doubts: Vec<ByteSpan> = rows()
        .chain(&suspicious)
        .filter(|d| d.category == Category::SensitiveData && d.source == DetectionSource::Rule)
        .map(|d| d.span)
        .collect();
    let proposed = |categories: &[Category]| -> Vec<ByteSpan> {
        rows()
            .filter(|d| d.source == DetectionSource::Nemo && categories.contains(&d.category))
            .map(|d| d.span)
            .collect()
    };
    let places_proposed = proposed(&[Category::Location, Category::Address]);
    let organizations_proposed = proposed(&[Category::Organization]);

    let mut slots = Slots {
        text,
        blocked: blocked.clone(),
        taken: BTreeMap::new(),
    };
    let name_spans: Vec<ByteSpan> = names.iter().map(|o| o.span).collect();
    let mut unclear_births = birth_dates(&mut slots, &name_spans);
    let aside = birth_net(&slots, &mut unclear_births);
    case_numbers(&mut slots, &doubts, &memory.case_numbers);
    let mut towns = BTreeSet::new();
    addresses(&mut slots, &words, &mut towns);
    towns.extend(
        choices
            .places
            .iter()
            .filter_map(|&span| text.get(span.start..span.end))
            .map(places::key),
    );
    // Places the case replaced; the doubtful ones are asked further down.
    towns.extend(
        memory
            .places
            .iter()
            .filter(|written| !doubtful(written))
            .map(|written| places::key(written)),
    );
    // A dictionary name wins over a town or an organization name.
    blocked.extend(names.iter().map(|o| o.span));
    blocked.sort_unstable();
    slots.blocked = blocked.clone();
    // The whole name first, so that no part of it is read alone.
    let mut unsure_after_codes = Vec::new();
    for &(span, ask) in after_codes {
        if !ask {
            slots.add(
                span,
                ValueKind::Place,
                places::key(&text[span.start..span.end]),
            );
        } else if slots.free(span) {
            unsure_after_codes.push(span);
            slots.blocked.push(span);
            slots.blocked.sort_unstable();
        }
    }
    // What the words around it announce as a place, listed or not.
    let companies = organizations::find(
        text,
        &words,
        &organizations_proposed,
        &choices.organizations,
    );
    let people: Vec<ByteSpan> = names
        .iter()
        .map(|o| o.span)
        .chain(companies.found.iter().map(|&(span, _)| span))
        .collect();
    let announced = place_contexts::announced(text, &words, &people);
    towns.extend(
        announced
            .hidden
            .iter()
            .map(|span| places::key(&text[span.start..span.end])),
    );
    let mut unsure_towns = place_values(&mut slots, &words, &places_proposed, towns);
    unsure_towns.extend(unsure_after_codes);
    unsure_towns.extend(place_contexts::composed(text));
    unsure_towns.extend(announced.asked.into_iter().filter(|&span| slots.free(span)));
    // A month introduced as one is no town, whatever town has its name.
    unsure_towns.retain(|&span| !month_of(text, span));
    slots
        .taken
        .retain(|_, s| !(s.kind == ValueKind::Place && month_of(text, s.span)));
    let replaced: Vec<ByteSpan> = slots
        .taken
        .values()
        .filter(|s| s.kind == ValueKind::Place)
        .map(|s| s.span)
        .chain(unsure_towns.iter().copied())
        .chain(
            standard
                .entities
                .iter()
                .chain(&standard.identifier_reviews)
                .filter(|d| d.category == Category::Location && d.source == DetectionSource::Nemo)
                .map(|d| d.span),
        )
        .collect();
    let code_blocks = codes_before(&mut slots, &replaced);
    unsure_towns.retain(|&town| !code_blocks.iter().any(|&b| overlaps(b, town)));

    // What the case replaced, wherever its words are written again.
    let again = written_again(text, &words, &memory.organizations);
    let places_again = written_again(text, &words, &memory.places);
    let mut known_organizations = organizations_proposed;
    known_organizations.extend(
        again
            .iter()
            .filter(|(_, written)| !doubtful(written))
            .map(|&(span, _)| span),
    );
    let organizations =
        organizations::find(text, &words, &known_organizations, &choices.organizations);
    let mut unsure: Vec<(ByteSpan, Category)> = unsure_towns
        .into_iter()
        .map(|span| (span, Category::Location))
        .collect();
    for (remembered, category) in [
        (&places_again, Category::Location),
        (&again, Category::Organization),
    ] {
        unsure.extend(
            remembered
                .iter()
                .filter(|(_, written)| doubtful(written))
                .map(|&(span, _)| (span, category)),
        );
    }
    let mut cuts: Vec<ByteSpan> = slots
        .taken
        .values()
        .map(|s| s.span)
        .chain(blocked.iter().copied())
        .collect();
    cuts.sort_unstable();
    // What is left of one around what is already decided, when it names nobody.
    let mut fillers = Vec::new();
    for (span, key) in &organizations.found {
        for part in around(text, *span, &cuts) {
            // The short name of a unit says its arm, not which unit.
            if super::report::establishments::is_unit_acronym(
                text,
                part.start,
                &text[part.start..part.end],
            ) || super::clear::is_body(&text[part.start..part.end])
                || part != *span && super::clear::never_a_name(text, part.start, part.end)
            {
                fillers.push(part);
            } else if part == *span || tokens::upper_initial(&text[part.start..part.end]) {
                let key = if part == *span {
                    key.clone()
                } else {
                    places::key(&text[part.start..part.end])
                };
                slots.add(part, ValueKind::Organization, key);
            }
        }
    }

    cedex_numbers(&mut slots);

    let unmatched = choices
        .places
        .iter()
        .chain(&choices.organizations)
        .any(|&span| !slots.taken.values().any(|s| overlaps(s.span, span)));
    let mut user_kept = Vec::new();
    let mut user_kept_kinds = Vec::new();
    let mut to_leave = Vec::new();
    for &span in &choices.keep {
        let Some((kind, key)) = slots
            .taken
            .get(&span.start)
            .filter(|s| s.span == span && s.kind.keepable())
            .map(|s| (s.kind, s.key.clone()))
        else {
            to_leave.push(span);
            continue;
        };
        let same: Vec<ByteSpan> = slots
            .taken
            .values()
            .filter(|s| s.kind == kind && s.key == key)
            .map(|s| s.span)
            .collect();
        for span in same {
            slots.taken.remove(&span.start);
            user_kept.push(span);
            user_kept_kinds.push((span, kind));
            // The code written after a kept place stays with it.
            let code = slots
                .taken
                .range(span.end..)
                .next()
                .filter(|(_, s)| {
                    s.kind == ValueKind::DepartmentCode
                        && text[span.end..s.span.start].trim() == "("
                })
                .map(|(&at, s)| (at, s.span));
            if let Some((at, code)) = code {
                slots.taken.remove(&at);
                user_kept.push(code);
                user_kept_kinds.push((code, ValueKind::DepartmentCode));
            }
        }
    }
    user_kept.sort_unstable();
    user_kept_kinds.sort_unstable_by_key(|&(span, _)| span);
    let mut policy = Policy {
        unmatched,
        to_leave,
        user_kept: user_kept_kinds,
        unwritten: organizations
            .unwritten
            .iter()
            .copied()
            .filter(|&span| slots.free(span))
            .collect(),
        slots: slots.taken.values().cloned().collect(),
        kept: fillers
            .into_iter()
            .map(|span| (span, ClearReason::OrdinaryWords))
            .collect(),
        ..Policy::default()
    };
    // A kept value is cut out of the other rows like a replaced one.
    let mut decided: Vec<ByteSpan> = policy
        .slots
        .iter()
        .map(|s| s.span)
        .chain(user_kept.iter().copied())
        .collect();
    decided.sort_unstable();
    let model_only = |d: &Detection| {
        d.source == DetectionSource::Nemo && !independent.iter().any(|&s| overlaps(s, d.span))
    };
    let mut asked = BTreeMap::<String, Vec<(ByteSpan, Category)>>::new();
    let mut kept = BTreeSet::new();
    let mut keepable = BTreeSet::new();
    // A date set aside for an explicit reason is not replaced by the birth
    // rule of the other routes either.
    let set_aside =
        |d: &Detection| d.category == Category::Date && aside.iter().any(|&s| overlaps(s, d.span));
    for list in [&mut standard.entities, &mut standard.identifier_reviews] {
        list.retain(|d| !set_aside(d));
    }
    kept.extend(aside.iter().map(|&span| (span, ClearReason::NotABirthDate)));
    kept.extend(user_kept.iter().map(|&span| (span, ClearReason::UserKept)));
    for (reviews, list) in [
        (false, &mut standard.entities),
        (true, &mut standard.identifier_reviews),
    ] {
        let mut remaining = Vec::new();
        for row in std::mem::take(list) {
            let parts = around(text, row.span, &decided);
            let cut = parts != [row.span] && decided.iter().any(|&d| overlaps(d, row.span));
            let parts = if cut { parts } else { vec![row.span] };
            for span in parts {
                // Beside a name, only ordinary words may stay.
                let beside = split.iter().any(|&s| overlaps(s, row.span));
                if model_only(&row) && beside && clear::beside_a_name(text, span.start, span.end) {
                    kept.insert((span, ClearReason::OrdinaryWords));
                    continue;
                }
                if model_only(&row)
                    && let Some(reason) = clear::reason(text, span.start, span.end)
                    && (!beside || reason == ClearReason::OrdinaryWords)
                {
                    kept.insert((span, reason));
                    continue;
                }
                // Ordinary words left of a cut line may still be a name: they
                // are asked, and the user may answer that they stay.
                if model_only(&row)
                    && (beside || cut)
                    && clear::common_words(&text[span.start..span.end])
                {
                    keepable.insert(span);
                }
                let part = Detection {
                    span,
                    category: if cut {
                        Category::SensitiveData
                    } else {
                        row.category
                    },
                    ..row.clone()
                };
                // An unconfirmed place is one question, not a silent mask.
                if !reviews && !cut && model_only(&row) && row.category == Category::Location {
                    asked
                        .entry(places::key(&text[span.start..span.end]))
                        .or_default()
                        .push((span, Category::Location));
                    continue;
                }
                remaining.push(part);
            }
        }
        *list = remaining;
    }
    standard.keepable_remainders = keepable;
    // A name already decides its bytes: no question is asked about them too.
    let named = |span: ByteSpan| names.iter().any(|o| overlaps(o.span, span));
    for span in organizations.asked {
        if !decided.iter().any(|&d| overlaps(d, span)) && !named(span) {
            asked
                .entry(places::key(&text[span.start..span.end]))
                .or_default()
                .push((span, Category::Organization));
        }
    }
    // The employer the model did not propose, asked wherever it is written.
    let mut companies = BTreeSet::new();
    // The longest names first: a part of one is then no other company.
    let mut found = company_names(text);
    found.sort_by_key(|s| std::cmp::Reverse(places::key(&text[s.start..s.end]).len()));
    for span in found {
        let key = places::key(&text[span.start..span.end]);
        let taken = |span: ByteSpan, asked: &BTreeMap<String, Vec<(ByteSpan, Category)>>| {
            decided.iter().any(|&d| overlaps(d, span))
                || named(span)
                || asked.values().flatten().any(|&(s, _)| overlaps(s, span))
        };
        if taken(span, &asked) || !companies.insert(key.clone()) {
            continue;
        }
        for span in written_as(text, &words, &key) {
            if !taken(span, &asked) {
                asked
                    .entry(key.clone())
                    .or_default()
                    .push((span, Category::Organization));
            }
        }
    }
    // Its capital names a company too.
    if !companies.is_empty() || !organizations.found.is_empty() {
        static CAPITAL: LazyLock<Regex> = LazyLock::new(|| {
            pattern(concat!(
                r"(?i)\bau[\p{Zs}]+capital(?:[\p{Zs}]+social)?[\p{Zs}]+de[\p{Zs}]*:?[\p{Zs}]*",
                r"(?P<n>[0-9]{1,3}(?:[\p{Zs}.][0-9]{3})+(?:,[0-9]{1,2})?|[0-9]+(?:,[0-9]{1,2})?)",
            ))
        });
        for number in CAPITAL.captures_iter(text).filter_map(|c| c.name("n")) {
            let span = ByteSpan {
                start: number.start(),
                end: number.end(),
            };
            if !decided.iter().any(|&d| overlaps(d, span)) {
                standard.keepable_remainders.insert(span);
                asked
                    .entry(format!("capital {}", number.as_str()))
                    .or_default()
                    .push((span, Category::SensitiveData));
            }
        }
    }
    for span in unclear_births {
        asked
            .entry(format!("date {}", &text[span.start..span.end]))
            .or_default()
            .push((span, Category::Date));
    }
    // A town or a remembered word nothing decided is a question, unless
    // another row or value already covers it.
    for (span, category) in unsure {
        let covered = decided
            .iter()
            .copied()
            .chain(
                standard
                    .entities
                    .iter()
                    .chain(&standard.identifier_reviews)
                    .map(|d| d.span),
            )
            .chain(asked.values().flatten().map(|&(s, _)| s))
            .any(|other| overlaps(other, span));
        if !covered && !named(span) {
            asked
                .entry(places::key(&text[span.start..span.end]))
                .or_default()
                .push((span, category));
            policy.towns_asked.push(span);
        }
    }
    policy.towns_asked.sort_unstable();
    policy.questions = asked.len();
    policy.uncertified = asked
        .values()
        .flatten()
        .filter(|(_, category)| *category == Category::Date)
        .map(|(span, _)| *span)
        .chain(user_kept.iter().copied())
        .collect();
    let questioned: Vec<(ByteSpan, Category)> = asked.into_values().flatten().collect();
    // A question replaces any other row on the same bytes.
    standard
        .entities
        .retain(|d| !questioned.iter().any(|&(s, _)| overlaps(s, d.span)));
    standard
        .identifier_reviews
        .retain(|d| !questioned.iter().any(|&(s, _)| overlaps(s, d.span)));
    standard
        .identifier_reviews
        .extend(questioned.iter().map(|&(span, category)| Detection {
            span,
            category,
            confidence: Confidence(1.0),
            source: DetectionSource::Nemo,
            identity: None,
        }));
    for list in [&mut standard.entities, &mut standard.identifier_reviews] {
        list.retain(|d| !code_blocks.iter().any(|&b| overlaps(b, d.span)));
    }
    standard
        .entities
        .extend(code_blocks.iter().map(|&span| Detection {
            span,
            category: Category::SensitiveData,
            confidence: Confidence(1.0),
            source: DetectionSource::Nemo,
            identity: None,
        }));
    for list in [&mut standard.entities, &mut standard.identifier_reviews] {
        // Another date can only be written for a day which can be read:
        // "septembre 2020", once to be replaced, receives a neutral mask.
        for row in list.iter_mut() {
            if row.category == Category::Date
                && !text
                    .get(row.span.start..row.span.end)
                    .is_some_and(|written| generator_accepts(Category::Date, written))
            {
                row.category = Category::SensitiveData;
            }
        }
        list.sort_by_key(Detection::span);
        list.dedup_by_key(|d| d.span);
    }
    standard
        .identity_claims
        .retain(|span, _| standard.identifier_reviews.iter().any(|r| r.span == *span));
    policy.kept = kept.into_iter().collect();
    policy
}
