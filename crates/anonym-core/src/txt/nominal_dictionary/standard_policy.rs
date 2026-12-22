//! What the names route does with information which is not a name: birth
//! dates, addresses, places, case numbers and organizations are replaced under
//! one key per value; model-only ordinary rows stay in clear; the rest keeps
//! its standard review.
use super::{
    super::{ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource},
    clear::{self, ClearReason},
    occurrences::Occurrence,
    organizations, places, tokens,
};
use crate::txt::{
    date::ParsedDate,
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
    CaseId,
    PostalCode,
    Street,
    Place,
    Department,
    DepartmentCode,
    Organization,
}

impl ValueKind {
    pub(in crate::txt) fn category(self) -> Category {
        match self {
            Self::BirthDate => Category::Date,
            Self::CaseId => Category::CaseId,
            Self::PostalCode | Self::Street => Category::Address,
            Self::Place | Self::Department | Self::DepartmentCode => Category::Location,
            Self::Organization => Category::Organization,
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
    /// Distinct questions this policy adds: values, not occurrences.
    pub questions: usize,
    /// Writings of a replaced organization left to the possible misses.
    pub unwritten: Vec<ByteSpan>,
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
/// What may follow a birth marker: a full date or an incomplete one.
static BIRTH_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:[0-9]{4}-[0-9]{2}-[0-9]{2}",
        r"|[0-9]{1,2}[\p{Zs}]?[/.\-][\p{Zs}]?[0-9]{1,2}(?:[\p{Zs}]?[/.\-][\p{Zs}]?[0-9]{2,4})?",
        r"|[0-9]{1,2}(?:er|ᵉʳ)?[\p{Zs}]+(?:", months!(), r")\b(?:[\p{Zs}]+[0-9]{4})?",
        r"|(?:(?:", months!(), r")[\p{Zs}]+)?(?:19|20)[0-9]{2})",
    ))
});
/// Something like a date which nothing above reads.
static UNREAD_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:(?:\p{L}+[\p{Zs}\-]){0,3}(?:", months!(), r")\b|[0-9]+)",
        r"(?:(?:[\p{Zs}./\-]+\p{L}+)?[\p{Zs}./\-]+[0-9]{2,4})?",
    ))
});
/// A full date, months with or without their accents.
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)(?:[0-9]{4}-[0-9]{2}-[0-9]{2}",
        r"|[0-9]{1,2}(?:[\p{Zs}]{0,8}[/.\-][\p{Zs}]{0,8}[0-9]{1,2}[\p{Zs}]{0,8}[/.\-][\p{Zs}]{0,8}",
        r"|(?:er|ᵉʳ)?[\p{Zs}]+(?:", months!(), r")[\p{Zs}]+)[0-9]{4})",
    ))
});
static SHORT_DATE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?P<d>[0-9]{1,2})[/.\-](?P<m>[0-9]{1,2})[/.\-](?P<y>[0-9]{2})")
});

fn delimited(text: &str, start: usize, end: usize) -> bool {
    let inner = |a: Option<char>, b: Option<char>| {
        a.is_some_and(char::is_alphanumeric)
            || matches!(a, Some('/' | '-' | '.')) && b.is_some_and(char::is_alphanumeric)
    };
    let mut before = text[..start].chars().rev();
    let mut after = text[end..].chars();
    !inner(before.next(), before.next()) && !inner(after.next(), after.next())
}

/// The day a writing names, accented or not.
fn read_date(written: &str) -> Option<time::Date> {
    ParsedDate::parse(&accented(written)).map(|parsed| parsed.date)
}

/// Birth dates, then every other writing of the same day. Returns the ranges
/// too incomplete to be replaced, which are asked.
fn birth_dates(slots: &mut Slots) -> Vec<ByteSpan> {
    let text = slots.text;
    let mut born = BTreeSet::new();
    let mut unclear = Vec::new();
    for marker in BIRTH.find_iter(text) {
        let before = &text[..marker.start()];
        let born_word = marker.as_str().starts_with(['n', 'N'])
            && !marker.as_str().to_lowercase().starts_with("naissance");
        // "dernier-né", "nouveau-né" and a dispute born one day are no one.
        if born_word && (before.ends_with(['-', '\u{2010}', '\u{2011}']) || NOT_HUMAN.is_match(before))
        {
            continue;
        }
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
        match read_date(value.as_str()).filter(|_| delimited(text, span.start, span.end)) {
            Some(date) => {
                born.insert(date);
                slots.add(span, ValueKind::BirthDate, date.to_string());
            }
            None => unclear.push(span),
        }
    }
    for found in DATE.find_iter(text) {
        if let Some(date) = read_date(found.as_str())
            && born.contains(&date)
            && delimited(text, found.start(), found.end())
        {
            let span = ByteSpan {
                start: found.start(),
                end: found.end(),
            };
            slots.add(span, ValueKind::BirthDate, date.to_string());
        }
    }
    for found in SHORT_DATE.captures_iter(text) {
        let whole = found.get(0).expect("match");
        let number = |name: &str| found[name].parse::<i32>().unwrap_or(-1);
        let same = born.iter().find(|date| {
            i32::from(date.day()) == number("d")
                && i32::from(u8::from(date.month())) == number("m")
                && date.year() % 100 == number("y")
        });
        if let Some(date) = same
            && delimited(text, whole.start(), whole.end())
        {
            let span = ByteSpan {
                start: whole.start(),
                end: whole.end(),
            };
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

fn groups(value: &str) -> Vec<String> {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|g| !g.is_empty())
        .map(str::to_uppercase)
        .collect()
}

/// A case number seen with its announcing word is one wherever it is written,
/// even where an identifier rule only had a doubt about it.
fn case_numbers(slots: &mut Slots, doubts: &[ByteSpan]) {
    let text = slots.text;
    let mut known = BTreeSet::new();
    for found in CASE.captures_iter(text) {
        let value = found.name("v").expect("value");
        let digits = value.as_str().chars().filter(char::is_ascii_digit).count();
        if digits < 5
            || ParsedDate::parse(value.as_str()).is_some()
            || !delimited(text, value.start(), value.end())
        {
            continue;
        }
        known.insert(groups(value.as_str()));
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
                let covered = |b: ByteSpan| {
                    doubts.contains(&b) && span.start <= b.start && b.end <= span.end
                };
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
        r"\b(?P<way>rue|avenue|boulevard|bd|impasse|allée|chemin|route|place|quai|passage|cours|square|sentier|lotissement)\b",
    ))
});
/// A street name closed by its postcode, whatever its case.
static TO_POSTCODE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^(?P<name>[^\n,;:0-9]{2,80}?(?:[\p{Zs}][0-9]{1,2}[\p{Zs}]\p{L}+(?:[\p{Zs}][0-9]{4})?)?)",
        r"(?:[\p{Zs}]*[,\-–][\p{Zs}]*|[\p{Zs}]*\r?\n[\p{Zs}]*|[\p{Zs}]+)[0-9]{5}[\p{Zs}]+\p{Lu}",
    ))
});
static DWELLING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)\b(?:demeurant|domicili[ée]e?s?|résid(?:e|ent|ant)|habit(?:e|ent|ant)|adresse)\b[^.;\n]{0,30}$")
});
static POSTCODE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?P<code>[0-9]{5})(?:[\p{Zs}]+|[\p{Zs}]*\r?\n[\p{Zs}]*)"));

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
        let wrapped = content == 0 && between.trim().is_empty() && between.matches('\n').count() == 1;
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
        if tokens::upper_initial(surface) || numbered || (!particle && content == 0 && !surface.chars().any(|c| c.is_numeric())) {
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

/// Streets and postcodes. The town which follows is a place like any other.
fn addresses(slots: &mut Slots, words: &[ByteSpan], towns: &mut BTreeSet<String>) {
    let text = slots.text;
    let mut streets = Vec::new();
    for found in STREET.captures_iter(text) {
        let whole = found.get(0).expect("match");
        let way = found.name("way").expect("way");
        let at = words.partition_point(|w| w.start < way.end());
        let rest = &text[way.end()..];
        let blank = &rest[..rest.len() - rest.trim_start().len()];
        let gap = if blank.matches('\n').count() <= 1 { blank.len() } else { 0 };
        let closed = TO_POSTCODE.captures(&text[way.end() + gap..]).map(|c| {
            way.end() + gap + c.name("name").expect("name").as_str().trim_end().len()
        });
        let walked = (gap > 0).then(|| street_end(text, words, at, way.end(), gap)).flatten();
        let Some(end) = closed.or(walked.map(|(end, _)| end)) else {
            continue;
        };
        let numbered = found.name("number").is_some();
        let announced = DWELLING.is_match(&text[..whole.start()]);
        let named = walked.is_some_and(|(_, named)| named);
        if closed.is_none() && !(named && (numbered || announced)) {
            continue;
        }
        let name = places::key(&text[way.start()..end]);
        streets.push(name.clone());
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
            let start = (from..words.len().min(from + 3))
                .find(|&i| places::key(&text[words[i].start..words[i].end]) == name.split(' ').next().unwrap_or(""));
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
    pattern(r"(?i)\b(?:en(?:[\p{Zs}]+région)?[\p{Zs}]+|dans[\p{Zs}]+(?:(?:le|la|les)[\p{Zs}]+|l['’]))")
});
static CODE_AFTER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[\p{Zs}]*\([\p{Zs}]*(?P<code>[0-9]{2,3}|2[ABab])[\p{Zs}]*\)"));

/// Places admitted by a context or a listed observation, then replaced
/// wherever they are written with a capital.
fn place_values(
    slots: &mut Slots,
    words: &[ByteSpan],
    proposed: &[ByteSpan],
    mut admitted: BTreeSet<String>,
) -> BTreeSet<String> {
    let text = slots.text;
    let word_at = |offset: usize| {
        let at = words.partition_point(|w| w.start < offset);
        words.get(at).filter(|w| w.start == offset).map(|_| at)
    };
    for found in BORN_OR_LIVING_AT.find_iter(text) {
        if let Some(span) = word_at(found.end()).and_then(|at| places::written_at(text, words, at)) {
            admitted.insert(places::key(&text[span.start..span.end]));
        }
    }
    for found in SEAT.find_iter(text) {
        if let Some((span, _)) = word_at(found.end()).and_then(|at| places::listed_at(text, words, at)) {
            admitted.insert(places::key(&text[span.start..span.end]));
        }
    }
    for found in WITHIN.find_iter(text) {
        if let Some((span, _)) = word_at(found.end()).and_then(|at| places::listed_at(text, words, at)) {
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
                    if !super::lexicon::is_common_word(&lexical_canonical(surface))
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
    admitted.retain(|key| !places::is_country(key));
    let longest = admitted.iter().map(|k| k.split(' ').count()).max().unwrap_or(0);
    let heads: BTreeSet<&str> = admitted.iter().filter_map(|k| k.split(' ').next()).collect();
    let mut at = 0;
    while at < words.len() {
        let mut next = at + 1;
        let word = &text[words[at].start..words[at].end];
        let head = places::key(word);
        if tokens::upper_initial(word)
            && head.split(' ').next().is_some_and(|h| heads.contains(h))
        {
            let mut best = None;
            for last in at..words.len().min(at + longest + 1) {
                if last > at && !places::together(text, words[last - 1], words[last].start) {
                    break;
                }
                let span = ByteSpan {
                    start: words[at].start,
                    end: words[last].end,
                };
                let key = places::key(&text[span.start..span.end]);
                if admitted.contains(&key) {
                    best = Some((span, key, last + 1));
                }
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
                    slots.add(span, ValueKind::DepartmentCode, code.as_str().to_uppercase());
                }
                next = after;
            }
        }
        at = next;
    }
    admitted
}

/// What is left of `span` around the ranges already decided, trimmed.
fn around(text: &str, span: ByteSpan, cuts: &[ByteSpan]) -> Vec<ByteSpan> {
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

/// Rewrites the standard rows of the names route. `names` are the dictionary
/// occurrences, which win over a place or an organization; `split` are the
/// neutral rows already left around them, which stay as they are.
pub(super) fn apply(
    text: &str,
    standard: &mut DetectionReport,
    independent: &[ByteSpan],
    names: &[Occurrence],
    split: &[ByteSpan],
) -> Policy {
    let words = tokens::words(text);
    // Identifier rules of other categories are never cut or replaced here.
    let owned = |category| {
        matches!(
            category,
            Category::Address | Category::Date | Category::CaseId | Category::Organization | Category::Location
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
    let unclear_births = birth_dates(&mut slots);
    case_numbers(&mut slots, &doubts);
    let mut towns = BTreeSet::new();
    addresses(&mut slots, &words, &mut towns);
    // A dictionary name wins over a town or an organization name.
    blocked.extend(names.iter().map(|o| o.span));
    blocked.sort_unstable();
    slots.blocked = blocked.clone();
    place_values(&mut slots, &words, &places_proposed, towns);

    let organizations = organizations::find(text, &words, &organizations_proposed);
    let mut cuts: Vec<ByteSpan> = slots.taken.values().map(|s| s.span).chain(blocked.iter().copied()).collect();
    cuts.sort_unstable();
    for (span, key) in &organizations.found {
        for part in around(text, *span, &cuts) {
            if part == *span || tokens::upper_initial(&text[part.start..part.end]) {
                let key = if part == *span { key.clone() } else { places::key(&text[part.start..part.end]) };
                slots.add(part, ValueKind::Organization, key);
            }
        }
    }

    let mut policy = Policy {
        unwritten: organizations
            .unwritten
            .iter()
            .copied()
            .filter(|&span| slots.free(span))
            .collect(),
        slots: slots.taken.values().cloned().collect(),
        ..Policy::default()
    };
    let decided: Vec<ByteSpan> = policy.slots.iter().map(|s| s.span).collect();
    let model_only = |d: &Detection| {
        d.source == DetectionSource::Nemo && !independent.iter().any(|&s| overlaps(s, d.span))
    };
    let mut asked = BTreeMap::<String, Vec<(ByteSpan, Category)>>::new();
    let mut kept = BTreeSet::new();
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
                if model_only(&row)
                    && let Some(reason) = clear::reason(text, span.start, span.end)
                    && (!beside || reason == ClearReason::OrdinaryWords)
                {
                    kept.insert((span, reason));
                    continue;
                }
                let part = Detection {
                    span,
                    category: if cut { Category::SensitiveData } else { row.category },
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
    for span in organizations.asked {
        if !decided.iter().any(|&d| overlaps(d, span)) {
            asked
                .entry(places::key(&text[span.start..span.end]))
                .or_default()
                .push((span, Category::Organization));
        }
    }
    for span in unclear_births {
        asked
            .entry(text[span.start..span.end].to_owned())
            .or_default()
            .push((span, Category::Date));
    }
    policy.questions = asked.len();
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
        list.sort_by_key(Detection::span);
        list.dedup_by_key(|d| d.span);
    }
    standard.identity_claims.retain(|span, _| {
        standard.identifier_reviews.iter().any(|r| r.span == *span)
    });
    policy.kept = kept.into_iter().collect();
    policy
}
