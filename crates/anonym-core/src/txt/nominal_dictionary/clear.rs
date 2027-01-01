//! What may stay in clear without a question, when only the model proposed it:
//! temporal expressions, ordinary words, general abbreviations, public short
//! numbers, countries. Any doubt keeps the row.
use super::{places, tokens};
use crate::txt::{date::ParsedDate, surface::lexical_canonical};
use regex::Regex;
use serde::Serialize;
use std::{collections::HashSet, sync::LazyLock};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearReason {
    Temporal,
    OrdinaryWords,
    PublicNumber,
    Geography,
    /// A date the model calls a birth date, after no birth word.
    ModelBirthLabel,
    /// A date after a birth word which explicitly belongs to something else.
    NotABirthDate,
    UserKept,
}

const ABBREVIATIONS: &str = include_str!("../../../data/places/abbreviations.tsv");
const INSTITUTIONS: &str = include_str!("../../../data/places/institutions.txt");
const PUBLIC_NUMBERS: &str = include_str!("../../../data/places/public_numbers.txt");

static GENERAL: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    ABBREVIATIONS
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(a, _)| a))
        .chain(INSTITUTIONS.lines())
        .collect()
});

pub(super) fn is_general(key: &str) -> bool {
    GENERAL.contains(key)
}

const CARDINALS: [&str; 10] = [
    "nord",
    "sud",
    "est",
    "ouest",
    "centre",
    "nord est",
    "nord ouest",
    "sud est",
    "sud ouest",
    "métropole",
];

const MARKERS: [&str; 46] = [
    "janvier",
    "février",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
    "decembre",
    "lundi",
    "mardi",
    "mercredi",
    "jeudi",
    "vendredi",
    "samedi",
    "dimanche",
    "noël",
    "noel",
    "pâques",
    "toussaint",
    "ascension",
    "pentecôte",
    "printemps",
    "été",
    "automne",
    "hiver",
    "an",
    "ans",
    "année",
    "années",
    "mois",
    "semaine",
    "semaines",
    "jour",
    "jours",
    "heure",
    "heures",
    "minute",
    "minutes",
    "h",
];

/// Documents and meetings a date may introduce.
const DATED: [&str; 10] = [
    "mail", "courriel", "courrier", "lettre", "sms", "message", "appel", "audience", "réunion",
    "séance",
];

/// Words of correspondence: beside a name they are what was sent, not who.
const CORRESPONDENCE: [&str; 11] = [
    "mail", "email", "e-mail", "mél", "courriel", "courrier", "lettre", "sms", "texto", "message",
    "appel",
];

/// "cf", "voir": what introduces a reference.
const REFERRALS: [&str; 2] = ["cf", "voir"];

const LINKS: [&str; 34] = [
    "le",
    "la",
    "les",
    "l",
    "de",
    "d",
    "du",
    "des",
    "au",
    "aux",
    "à",
    "en",
    "et",
    "ou",
    "depuis",
    "pendant",
    "durant",
    "vers",
    "environ",
    "début",
    "fin",
    "mi",
    "courant",
    "dernier",
    "dernière",
    "prochain",
    "prochaine",
    "vacances",
    "rentrée",
    "scolaire",
    "matin",
    "soir",
    "midi",
    "âgé",
];

static SHAPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?x)^(?:",
        r"[0-9]{1,2}[/.\-][0-9]{1,2}(?:[/.\-](?:[0-9]{2}|[0-9]{4}))? |",
        r"(?:19|20)[0-9]{2}(?:[/\-](?:19|20)?[0-9]{2})? |",
        r"[0-9]{1,2}[h:](?:[0-9]{2})? |",
        r"[0-9]{1,2}(?:er|ᵉʳ)?)$"
    ))
    .unwrap()
});

/// Whether every number written in `surface` is one of a date, a time or a
/// duration. Words are not looked at: an identifier is told by its digits.
pub(super) fn dated_numbers(surface: &str) -> bool {
    static SPACED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\b(?:0?[1-9]|[12][0-9]|3[01])(?:\p{Zs}*[/.\-]\p{Zs}*|\p{Zs}+)",
            r"(?:0?[1-9]|1[0-2])(?:\p{Zs}*[/.\-]\p{Zs}*|\p{Zs}+)(?:19|20)[0-9]{2}\b",
        ))
        .expect("static spaced date")
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:[0-9]{1,3}(?:er|ᵉʳ|e|ème|h|j|min)?",
            r"|(?:19|20)[0-9]{2}(?:[/\-](?:19|20)?[0-9]{2})?",
            r"|[0-9]{1,2}[/.\-][0-9]{1,2}(?:[/.\-](?:[0-9]{2}|[0-9]{4}))?",
            r"|(?:0?[1-9]|1[0-2])[/.\-](?:19|20)[0-9]{2}",
            r"|[0-9]{1,2}[h:](?:[0-9]{2}(?:min)?)?(?::[0-9]{2})?",
            r"(?:[\-–][0-9]{1,2}[h:](?:[0-9]{2})?)?",
            r"|(?:19|20)[0-9]{2}-[0-9]{2}-[0-9]{2}(?:[T][0-9:.+Z]*)?)$",
        ))
        .expect("static dated number")
    });
    let rest = SPACED.replace_all(surface, " date ");
    let mut after_short = false;
    for token in rest.split(|c: char| c.is_whitespace() || matches!(c, '\'' | '’')) {
        let token = token.trim_matches(|c: char| !c.is_alphanumeric());
        if !token.contains(|c: char| c.is_ascii_digit()) {
            after_short = false;
            continue;
        }
        // Two short groups in a row are a longer number written in pieces.
        let digits = token.bytes().all(|b| b.is_ascii_digit());
        if !NUMBER.is_match(token) || digits && after_short {
            return false;
        }
        after_short = digits && token.len() <= 3;
    }
    true
}

/// A recognised time expression: every token is a marker, a linking word or a
/// bounded number, and at least one of them says it is about time.
fn temporal(surface: &str) -> bool {
    if ParsedDate::parse(surface).is_some() {
        return true;
    }
    let mut marked = false;
    let mut counts = false;
    let mut numbers = 0;
    for token in surface
        .split(|c: char| c.is_whitespace() || matches!(c, '\'' | '’' | ',' | '(' | ')'))
        .filter(|t| !t.is_empty())
    {
        let folded = lexical_canonical(token.trim_end_matches('.'));
        if MARKERS.contains(&folded.as_str()) {
            marked = true;
        } else if SHAPE.is_match(&folded) {
            numbers += 1;
            // A full or yearly form marks itself; a bare 1–31 does not.
            counts |= folded.len() >= 4;
        } else if !LINKS.contains(&folded.as_str())
            && !DATED.contains(&folded.as_str())
            && folded != "âgée"
        {
            return false;
        }
    }
    marked || counts && numbers > 0
}

fn listed(folded: &str) -> bool {
    folded.split(crate::txt::surface::name_hyphen).all(|p| {
        super::lexicon::is_common_word_as_written(p) || super::lexicon::is_function_word(p)
    })
}

fn correspondence(folded: &str) -> bool {
    CORRESPONDENCE.contains(&folded)
        || folded
            .strip_suffix('s')
            .is_some_and(|one| CORRESPONDENCE.contains(&one))
        || REFERRALS.contains(&folded)
}

/// Every written word of `surface` passes `accepted`, which gets where it starts
/// in `surface`, how it is written and its folded form. A number or an address
/// never does.
fn every_word(surface: &str, accepted: impl Fn(usize, &str, &str) -> bool) -> bool {
    if surface.chars().any(|c| c.is_numeric() || c == '@') {
        return false;
    }
    let words = tokens::words(surface);
    !words.is_empty()
        && words.iter().all(|word| {
            let written = &surface[word.start..word.end];
            accepted(word.start, written, &lexical_canonical(written))
        })
}

/// Words of the trade and sites which are no one's name, however written.
const GENERIC: [&str; 17] = [
    "affaires",
    "service",
    "services",
    "éducatif",
    "éducatifs",
    "officiel",
    "officielle",
    "échange",
    "échanges",
    "facebook",
    "instagram",
    "whatsapp",
    "messenger",
    "snapchat",
    "twitter",
    "internet",
    "youtube",
];

/// Short names of public and care bodies, only as capitals: what kind of
/// service, never which one.
const BODIES: [&str; 20] = [
    "CMP", "CMPP", "CAMSP", "CSAPA", "CAF", "CPAM", "MSA", "MDPH", "PMI", "ASE", "CCAS", "SPIP",
    "PJJ", "AEMO", "CRIP", "UDAF", "SESSAD", "IME", "ITEP", "CSA",
];

pub(super) fn is_body(written: &str) -> bool {
    BODIES.contains(&written)
}

/// Kinds of establishments and courts: what something is, never which one.
const KINDS: [&str; 32] = [
    "conseil",
    "départemental",
    "départementale",
    "régional",
    "régionale",
    "municipal",
    "municipale",
    "mairie",
    "préfecture",
    "rectorat",
    "académie",
    "collège",
    "lycée",
    "école",
    "hôpital",
    "chu",
    "chru",
    "clinique",
    "ehpad",
    "crèche",
    "régiment",
    "bataillon",
    "escadron",
    "caserne",
    "cabinet",
    "chambre",
    "famille",
    "pôle",
    "greffe",
    "parquet",
    "cour",
    "tribunal",
];

/// Offices: what someone is, never who.
const OFFICES: [&str; 26] = [
    "procureur",
    "procureure",
    "juge",
    "greffier",
    "greffière",
    "bâtonnier",
    "bâtonnière",
    "avocat",
    "avocate",
    "huissier",
    "commissaire",
    "notaire",
    "médiateur",
    "médiatrice",
    "expert",
    "experte",
    "président",
    "présidente",
    "directeur",
    "directrice",
    "proviseur",
    "maire",
    "préfet",
    "docteur",
    "maître",
    "substitut",
];

pub(super) fn is_office(word: &str) -> bool {
    OFFICES.contains(&lexical_canonical(word).as_str())
}

/// The year of a date written without its day.
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:19|20)[0-9]{2}\b").expect("static year"));

/// A proposal of a name made only of functions, titles, legal forms, months,
/// general institutions, sites and lowercase ordinary words, with nothing
/// beside it which says a name: no civil title before it, no given name in it
/// or beside it. Any other capitalised word may be a name.
pub(super) fn never_a_name(text: &str, start: usize, end: usize) -> bool {
    // A year says when, never who.
    let undated = YEAR.replace_all(&text[start..end], "    ");
    let all = every_word(&undated, |at, written, folded| {
        let key = tokens::key(written);
        super::lexicon::is_function_word(&key)
            || super::lexicon::is_particle(&key)
            || super::admission::title_key(&key)
            || super::lexicon::is_legal_stopword(&key)
            || super::standard_policy::MONTHS.contains(&super::places::key(written).as_str())
            || GENERAL.contains(folded)
            || GENERIC.contains(&folded)
            || folded.starts_with('e') && GENERIC.contains(&format!("é{}", &folded[1..]).as_str())
            || KINDS.contains(&folded)
            || is_body(written)
            || OFFICES.contains(&folded)
            || super::report::establishments::is_unit_acronym(text, start + at, written)
            || correspondence(folded)
            || !tokens::upper_initial(written) && listed(folded)
    });
    if !all {
        return false;
    }
    let all_words = tokens::words(text);
    let first = all_words.partition_point(|w| w.end <= start);
    let beside = |w: &crate::txt::ByteSpan| super::seeds::given_name(text, *w);
    let before = first.checked_sub(1).map(|i| all_words[i]);
    let titled = before.is_some_and(|w| {
        tokens::title_end(text, w)
            .is_some_and(|after| after <= start && tokens::only_horizontal(&text[after..start]))
    });
    // The words written in the range, the year left aside above included.
    let past = all_words.partition_point(|w| w.start < end);
    let next = all_words.get(past).filter(|w| {
        tokens::name_gap(&text[end..w.start]) && tokens::upper_initial(&text[w.start..w.end])
    });
    !titled
        && !month_after_an_office(text, start, end)
        && !before.is_some_and(|w| {
            tokens::upper_initial(&text[w.start..w.end])
                && tokens::name_gap(&text[w.end..start])
                && beside(&w)
        })
        // "Collège de" is no part of the name which follows it.
        && (!next.is_some_and(beside) || of_a_kind(&text[start..end]))
        && !all_words[first..past]
            .iter()
            .any(|w| tokens::upper_initial(&text[w.start..w.end]) && beside(w))
}

/// Whether `surface` ends as "Collège de" or "conseil départemental de la" do.
fn of_a_kind(surface: &str) -> bool {
    let words = tokens::words(surface);
    let link = |w: &&crate::txt::ByteSpan| {
        let word = lexical_canonical(&surface[w.start..w.end]);
        matches!(word.as_str(), "de" | "du" | "des" | "d" | "la" | "le" | "l")
    };
    let links = words.iter().rev().take_while(link).count();
    links > 0
        && words.len() > links
        && words[..words.len() - links]
            .last()
            .is_some_and(|w| KINDS.contains(&lexical_canonical(&surface[w.start..w.end]).as_str()))
}

/// "le Président Mars": a capitalised month right after an office is someone's
/// surname. After a civil title the names dictionary already reads it.
fn month_after_an_office(text: &str, start: usize, end: usize) -> bool {
    let words = tokens::words(text);
    words.windows(2).any(|pair| {
        let (before, month) = (pair[0], pair[1]);
        let written = &text[month.start..month.end];
        start <= month.start
            && month.end <= end
            && tokens::upper_initial(written)
            && super::standard_policy::MONTHS.contains(&super::places::key(written).as_str())
            && tokens::name_gap(&text[before.end..month.start])
            && is_office(&text[before.start..before.end])
    })
}

/// An ordinary word where it stands.
fn plain(text: &str, at: usize, written: &str, folded: &str) -> bool {
    GENERAL.contains(folded)
        || is_body(written)
        // A capital in the middle of a sentence may be a proper name.
        || listed(folded)
            && (!tokens::upper_initial(written) || super::admission::sentence_initial(text, at))
}

fn ordinary(text: &str, start: usize, surface: &str) -> bool {
    every_word(surface, |at, written, folded| {
        plain(text, start + at, written, folded)
    })
}

/// What is left of a line beside a name and needs no question: words of
/// correspondence, however written, and ordinary words.
pub(super) fn beside_a_name(text: &str, start: usize, end: usize) -> bool {
    every_word(&text[start..end], |at, written, folded| {
        correspondence(folded) || plain(text, start + at, written, folded)
    })
}

/// Ordinary words whatever their capitals: possibly a name, never an identifier.
pub(super) fn common_words(surface: &str) -> bool {
    every_word(surface, |_, _, folded| {
        correspondence(folded) || GENERAL.contains(folded) || listed(folded)
    })
}

fn isolated(text: &str, start: usize, end: usize) -> bool {
    let glued = |c: char| c.is_alphanumeric() || matches!(c, '/' | '-' | '+');
    !text[..start]
        .trim_end()
        .ends_with(|c: char| c.is_numeric() || c == '+')
        && !text[end..].trim_start().starts_with(char::is_numeric)
        && !text[..start].chars().next_back().is_some_and(glued)
        && !text[end..].chars().next().is_some_and(glued)
}

/// The caller has already established that no independent rule touches the
/// fragment `text[start..end]`, proposed by the model alone.
pub(super) fn reason(text: &str, start: usize, end: usize) -> Option<ClearReason> {
    let surface = &text[start..end];
    let compact: String = surface.split_whitespace().collect();
    if PUBLIC_NUMBERS.lines().any(|n| n == compact) && isolated(text, start, end) {
        return Some(ClearReason::PublicNumber);
    }
    let folded = places::key(surface);
    if places::is_country(&folded) || CARDINALS.iter().any(|c| places::key(c) == folded) {
        return Some(ClearReason::Geography);
    }
    if temporal(surface) {
        return Some(ClearReason::Temporal);
    }
    (ordinary(text, start, surface) || ranked_word(text, start, end) || cut_word(text, start, end))
        .then_some(ClearReason::OrdinaryWords)
}

/// What a rank counts in an army: its number says which unit.
const UNIT_WORDS: [&str; 6] = [
    "régiment",
    "bataillon",
    "escadron",
    "escadrille",
    "flottille",
    "compagnie",
];

/// "4ème étage", "3ème fois": a rank of an ordinary thing, proposed whole or
/// only as its number.
fn ranked_word(text: &str, start: usize, end: usize) -> bool {
    static RANK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[0-9]{1,3}(?:er|re|ère|e|ème|ᵉ|ᵉʳ)\b\p{Zs}*").expect("static rank")
    });
    let Some(rank) = RANK.find(&text[start..]) else {
        return false;
    };
    let from = start + rank.end();
    let word: String = text[from..]
        .chars()
        .take_while(|c| c.is_alphabetic())
        .collect();
    let folded = lexical_canonical(&word);
    // Nothing else of the proposal may be left out of that reading.
    (end <= from || end == from + word.len())
        && !word.starts_with(char::is_uppercase)
        && !word.is_empty()
        && !super::lexicon::is_function_word(&folded)
        && !UNIT_WORDS.contains(&folded.as_str())
        && listed(&folded)
}

/// "en-⏎fants": the end of an ordinary word which a line or a page cut.
fn cut_word(text: &str, start: usize, end: usize) -> bool {
    let piece = text[start..end].trim_end_matches(|c: char| !c.is_alphabetic());
    if piece.is_empty() || !piece.chars().all(|c| c.is_alphabetic() && c.is_lowercase()) {
        return false;
    }
    let before = text[..start].trim_end();
    if !text[before.len()..start].contains('\n') {
        return false;
    }
    let before = before
        .strip_suffix(crate::txt::surface::name_hyphen)
        .unwrap_or(before);
    let head = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphabetic())
        .last()
        .map_or("", |(at, _)| &before[at..]);
    !head.is_empty() && listed(&lexical_canonical(&format!("{head}{piece}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str, part: &str) -> Option<ClearReason> {
        let start = text.find(part).unwrap();
        reason(text, start, start + part.len())
    }

    #[test]
    fn a_number_is_dated_only_by_its_shape() {
        for dated in [
            "12/03/2024",
            "12 03 2024",
            "3 juin",
            "1er mars 2019",
            "mars 2019",
            "12/2024",
            "2023-2024",
            "14h30",
            "8h-12h",
            "10:15:00",
            "120 jours",
            "du 3 au 5 mai",
            "exercice 2023",
            "l'été 2022",
            "2024-03-12T10:00",
            "trois ans",
        ] {
            assert!(dated_numbers(dated), "{dated}");
        }
        for other in [
            "999 004 179 00027",
            "999 004 179",
            "24/01234",
            "004817",
            "88412",
            "2 84 05 29 178 042 18",
            "01 99 00 41 27",
        ] {
            assert!(!dated_numbers(other), "{other}");
        }
    }

    #[test]
    fn ordinary_temporal_and_public_values_stay_in_clear() {
        for (text, part) in [
            ("Le père appelle.", "père"),
            ("Un sms arrive.", "sms"),
            ("Le mail du 4 août suit.", "mail du 4 août"),
            ("Vu à noël 2017.", "noël 2017"),
            ("Depuis 3 ans déjà.", "3 ans"),
            ("Saisir le TGI compétent.", "TGI"),
            ("Il faut appeler le 119 vite.", "119"),
            ("Un voyage en France.", "France"),
        ] {
            assert!(of(text, part).is_some(), "{text}");
        }
    }

    #[test]
    fn any_doubt_keeps_the_row() {
        for (text, part) in [
            ("Il voit Xyzor demain.", "Xyzor"),
            ("Il habite chez Petit depuis.", "Petit"),
            ("Le code 4521 suit.", "4521"),
            ("Compte 119 222 ouvert.", "119"),
            ("Note 12 reçue.", "12"),
            (
                "Écrire à jean@exemple.invalid vite.",
                "jean@exemple.invalid",
            ),
        ] {
            assert_eq!(of(text, part), None, "{text}");
        }
    }

    #[test]
    fn every_abbreviation_says_what_it_means() {
        for line in ABBREVIATIONS.lines() {
            let (short, meaning) = line.split_once('\t').expect("short and meaning");
            assert!(!short.is_empty() && !meaning.is_empty());
            assert_eq!(short.to_lowercase(), short);
        }
    }
}
