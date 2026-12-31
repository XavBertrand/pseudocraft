//! What speech leaves in a transcript that no rule written for documents sees:
//! identifiers dictated in words or half in digits, a house number, a name
//! spelled letter by letter. Each passage is to be asked about, never replaced
//! without an answer. Pure.

use super::ByteSpan;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpokenKind {
    /// A run of numbers, long enough to be a telephone or an identifier.
    Number,
    /// A house number and the address which follows it.
    Address,
    /// Letters said one by one.
    Letters,
    /// A day, month and year of birth said as such.
    BirthDate,
    /// A postal code said after a town.
    PostalCode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Spoken {
    pub span: ByteSpan,
    pub kind: SpokenKind,
}

/// Digits, once every word is converted, from which a run is questioned.
const NUMBER_DIGITS: usize = 8;
/// Letters said in a row from which they are questioned.
const SPELLED_LETTERS: usize = 3;

struct Token<'a> {
    start: usize,
    end: usize,
    text: &'a str,
    lower: String,
    /// Only spaces and light punctuation separate it from the one before.
    joined: bool,
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut found: Vec<Token> = Vec::new();
    let mut start = None;
    let mut end = 0;
    let part = |c: char| c.is_alphanumeric() || c == '\'' || c == '’';
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if part(c) {
            start.get_or_insert(at);
        } else if let Some(from) = start.take() {
            let gap = &text[end..from];
            let joined = !found.is_empty()
                && gap.matches('\n').count() < 2
                && gap
                    .chars()
                    .all(|c| c.is_whitespace() || matches!(c, ',' | '.' | '-' | '(' | ')'));
            found.push(Token {
                start: from,
                end: at,
                text: &text[from..at],
                lower: text[from..at].to_lowercase(),
                joined,
            });
            end = at;
        }
    }
    found
}

/// The word at `i`, if it follows the one before without a break.
fn next<'a>(tokens: &'a [Token<'_>], i: usize) -> Option<&'a str> {
    tokens
        .get(i)
        .filter(|token| token.joined)
        .map(|token| token.lower.as_str())
}

/// One to sixteen.
fn small(word: &str) -> Option<u32> {
    const WORDS: [&str; 16] = [
        "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze",
        "douze", "treize", "quatorze", "quinze", "seize",
    ];
    if word == "une" {
        return Some(1);
    }
    (WORDS.iter().position(|w| *w == word)).map(|at| at as u32 + 1)
}

fn tens(word: &str) -> Option<u32> {
    Some(match word {
        "vingt" | "vingts" => 20,
        "trente" => 30,
        "quarante" => 40,
        "cinquante" => 50,
        "soixante" => 60,
        "septante" => 70,
        "octante" | "huitante" => 80,
        "nonante" => 90,
        _ => return None,
    })
}

/// A number below twenty starting at `i`: its value and its length in words.
fn teens(tokens: &[Token], i: usize, first: &str) -> Option<(u32, usize)> {
    let value = small(first)?;
    if value == 10
        && let Some(unit @ 7..=9) = next(tokens, i + 1).and_then(small)
    {
        return Some((10 + unit, 2));
    }
    Some((value, 1))
}

fn below_hundred(tokens: &[Token], i: usize, first: &str) -> Option<(u32, usize)> {
    let (base, mut length) =
        if first == "quatre" && next(tokens, i + 1).is_some_and(|w| tens(w) == Some(20)) {
            (80, 2)
        } else if let Some(base) = tens(first) {
            (base, 1)
        } else {
            return teens(tokens, i, first);
        };
    let and = next(tokens, i + length) == Some("et");
    let at = i + length + usize::from(and);
    let rest = next(tokens, at).and_then(|word| teens(tokens, at, word));
    if let Some((value, words)) = rest {
        // "soixante-douze" and "quatre-vingt-douze" go up to nineteen.
        let fits = value < 10 || matches!(base, 60 | 80);
        // "et" only joins one and eleven: "vingt et un", not "vingt et deux".
        if fits && (!and || matches!(value, 1 | 11)) {
            length += usize::from(and) + words;
            return Some((base + value, length));
        }
    }
    Some((base, length))
}

fn below_thousand(tokens: &[Token], i: usize, first: &str) -> Option<(u32, usize)> {
    let hundred = |word: &str| matches!(word, "cent" | "cents");
    let (hundreds, length) = if hundred(first) {
        (100, 1)
    } else if let Some(unit @ 2..=9) = small(first)
        && next(tokens, i + 1).is_some_and(hundred)
    {
        (unit * 100, 2)
    } else {
        return below_hundred(tokens, i, first);
    };
    let at = i + length;
    Some(
        match next(tokens, at).and_then(|word| below_hundred(tokens, at, word)) {
            Some((value, words)) => (hundreds + value, length + words),
            None => (hundreds, length),
        },
    )
}

/// The number starting at `i`: how many digits it is written with, how many
/// words it took, and its value.
fn number(tokens: &[Token], i: usize) -> Option<(usize, usize, u64)> {
    let token = &tokens[i];
    if token.lower.bytes().all(|b| b.is_ascii_digit()) {
        let value = token.lower.parse().unwrap_or(u64::MAX);
        return Some((token.lower.len(), 1, value));
    }
    if token.lower == "zéro" {
        return Some((1, 1, 0));
    }
    let head = if token.lower == "mille" {
        None
    } else {
        Some(below_thousand(tokens, i, &token.lower)?)
    };
    let (mut value, mut length) = head.unwrap_or((1, 0));
    let thousand = if length == 0 {
        Some("mille")
    } else {
        next(tokens, i + length)
    };
    if thousand == Some("mille") {
        length += 1;
        value *= 1000;
        let at = i + length;
        if let Some((rest, words)) =
            next(tokens, at).and_then(|word| below_thousand(tokens, at, word))
        {
            value += rest;
            length += words;
        }
    }
    Some((value.to_string().len(), length, u64::from(value)))
}

struct Run {
    /// First and last tokens.
    from: usize,
    to: usize,
    digits: usize,
    only_years: bool,
}

/// The longest run of numbers starting at `from`.
fn run(tokens: &[Token], from: usize) -> Option<Run> {
    let mut run: Option<Run> = None;
    let mut i = from;
    while i < tokens.len() && (i == from || tokens[i].joined) {
        let Some((digits, words, value)) = number(tokens, i) else {
            break;
        };
        let current = run.get_or_insert(Run {
            from,
            to: from,
            digits: 0,
            only_years: true,
        });
        current.digits += digits;
        current.only_years &= digits == 4 && (1900..2100).contains(&value);
        i += words;
        current.to = i - 1;
    }
    run
}

/// Amounts, ages, measures: a number which counts something.
fn counted(text: &str, tokens: &[Token], run: &Run) -> bool {
    const UNITS: [&str; 16] = [
        "euro",
        "euros",
        "eur",
        "francs",
        "dollars",
        "centimes",
        "ans",
        "mois",
        "jours",
        "mètres",
        "kilomètres",
        "km",
        "kilos",
        "grammes",
        "heures",
        "personnes",
    ];
    const ARTICLES: [&str; 6] = ["article", "articles", "art", "alinéa", "alinéas", "décret"];
    let after = text[tokens[run.to].end..].trim_start();
    let before = text[..tokens[run.from].start].trim_end();
    let currency = |c: char| matches!(c, '€' | '$' | '£' | '%');
    after.starts_with(currency)
        || before.ends_with(currency)
        || tokens
            .get(run.to + 1)
            .is_some_and(|t| UNITS.contains(&t.lower.as_str()))
        || tokens[..run.from]
            .iter()
            .rev()
            .take(2)
            .any(|t| ARTICLES.contains(&t.lower.as_str()))
}

const WAYS: [&str; 14] = [
    "rue",
    "avenue",
    "boulevard",
    "chemin",
    "impasse",
    "allée",
    "place",
    "route",
    "cours",
    "quai",
    "square",
    "lotissement",
    "résidence",
    "passage",
];

/// Words of a street or town name: particles, and words with a capital.
fn name_word(token: &Token) -> bool {
    matches!(
        token.lower.as_str(),
        "de" | "des" | "du" | "la" | "le" | "les" | "aux" | "au" | "sur" | "sous" | "en"
    ) || token.text.starts_with(char::is_uppercase)
        || ["d'", "d’", "l'", "l’"]
            .iter()
            .any(|p| token.lower.starts_with(p))
}

/// The last token of the address whose way is named at `way`: the street, then
/// the postal code and the town when they follow.
fn address_end(text: &str, tokens: &[Token], way: usize) -> usize {
    // A comma or a full stop ends a name.
    let plain = |i: usize| {
        tokens.get(i).is_some_and(|t| {
            text[tokens[i - 1].end..t.start]
                .chars()
                .all(|c| c == ' ' || c == '-' || c == '\u{a0}')
        })
    };
    let mut end = way;
    while plain(end + 1) && name_word(&tokens[end + 1]) {
        end += 1;
    }
    let at = end + 1;
    if tokens.get(at).is_some_and(|t| t.joined)
        && let Some(code) = run(tokens, at)
        && code.digits == 5
    {
        end = code.to;
        while plain(end + 1) && name_word(&tokens[end + 1]) {
            end += 1;
        }
    }
    end
}

/// Whether `word` is one letter, as letters are said when spelling.
fn letter(word: &str) -> Option<char> {
    let mut chars = word.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_alphabetic() && c != 'à' => Some(c),
        _ => None,
    }
}

/// Acronyms of legal forms and courts, written letter by letter.
const ACRONYMS: [&str; 12] = [
    "SCI", "SAS", "SARL", "EARL", "EURL", "SNC", "SCP", "SCM", "GIE", "RCS", "TGI", "CPH",
];

/// The letters spelled from `from`: the last token, and whether to ask.
fn spelled(tokens: &[Token], from: usize) -> Option<(usize, bool)> {
    let mut said = String::new();
    let mut to = from;
    let mut i = from;
    while i < tokens.len() && (i == from || tokens[i].joined) {
        if let Some(c) = letter(tokens[i].text) {
            said.push(c);
            to = i;
        } else if !(matches!(tokens[i].lower.as_str(), "deux" | "double" | "2")
            && !said.is_empty()
            && tokens.get(i + 1).is_some_and(|t| letter(t.text).is_some()))
        {
            break;
        }
        i += 1;
    }
    if said.is_empty() {
        return None;
    }
    // "il y a" is made of words: in small letters, two must not be words.
    let capitals = said.chars().all(char::is_uppercase);
    let words = |c: &char| matches!(c, 'a' | 'y' | 'ô');
    let ask = said.chars().count() >= SPELLED_LETTERS
        && (capitals || said.chars().filter(|c| !words(c)).count() >= 2)
        && !ACRONYMS.contains(&said.as_str());
    Some((to, ask))
}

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

/// The last token of the year said from `i`, if one is: four digits, or two
/// which count nothing.
fn year(text: &str, tokens: &[Token], i: usize) -> Option<usize> {
    let token = tokens.get(i).filter(|token| token.joined)?;
    // "dix-neuf cent quatre-vingt-six".
    if let Some((17..=20, words)) = below_hundred(tokens, i, &token.lower)
        && next(tokens, i + words) == Some("cent")
    {
        let at = i + words + 1;
        let rest = next(tokens, at).and_then(|word| below_hundred(tokens, at, word));
        return Some(at + rest.map_or(0, |(_, words)| words) - 1);
    }
    let (digits, words, value) = number(tokens, i)?;
    let said = Run {
        from: i,
        to: i + words - 1,
        digits,
        only_years: false,
    };
    ((1900..2100).contains(&value) || (digits == 2 && !counted(text, tokens, &said)))
        .then_some(said.to)
}

/// The day and month, and the year if said, of a birth announced at `i`.
fn birth(text: &str, tokens: &[Token], i: usize) -> Option<(usize, usize)> {
    if !matches!(tokens[i].lower.as_str(), "né" | "née" | "naissance") {
        return None;
    }
    (i + 1..i + 5).find_map(|from| {
        let day = tokens.get(from)?;
        let words = if matches!(day.lower.as_str(), "premier" | "1er") {
            1
        } else {
            let (_, words, value) = number(tokens, from)?;
            (1..=31).contains(&value).then_some(words)?
        };
        let month = from + words;
        MONTHS.contains(&next(tokens, month)?).then_some(())?;
        Some((from, year(text, tokens, month + 1).unwrap_or(month)))
    })
}

/// Whether the word before `i` names a town, or a postal code is announced.
fn after_town(tokens: &[Token], i: usize) -> bool {
    if i < 2 || !tokens[i].joined || !tokens[i - 1].joined {
        return false;
    }
    tokens[i - 2..i].iter().any(|t| t.lower == "postal")
        || (tokens[i - 1].text.starts_with(char::is_uppercase)
            && matches!(
                tokens[i - 2].lower.as_str(),
                "à" | "a" | "sur" | "près" | "de" | "en"
            ))
}

/// The passages of `text` to ask about, in order, never overlapping.
pub fn passages(text: &str) -> Vec<Spoken> {
    let tokens = tokens(text);
    let mut found = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let mut push = |from: usize, to: usize, kind| {
            found.push(Spoken {
                span: ByteSpan {
                    start: tokens[from].start,
                    end: tokens[to].end,
                },
                kind,
            });
        };
        if let Some((from, to)) = birth(text, &tokens, i) {
            push(from, to, SpokenKind::BirthDate);
            i = to + 1;
        } else if let Some(run) = run(&tokens, i) {
            let mut way = run.to + 1;
            if matches!(next(&tokens, way), Some("bis" | "ter")) {
                way += 1;
            }
            if run.digits <= 4 && next(&tokens, way).is_some_and(|w| WAYS.contains(&w)) {
                let end = address_end(text, &tokens, way);
                push(run.from, end, SpokenKind::Address);
                i = end + 1;
                continue;
            }
            if run.digits >= NUMBER_DIGITS && !run.only_years && !counted(text, &tokens, &run) {
                push(run.from, run.to, SpokenKind::Number);
            } else if run.digits == 5 && after_town(&tokens, i) && !counted(text, &tokens, &run) {
                push(run.from, run.to, SpokenKind::PostalCode);
            }
            i = run.to + 1;
        } else if let Some((to, ask)) = spelled(&tokens, i) {
            if ask {
                push(i, to, SpokenKind::Letters);
            }
            i = to + 1;
        } else {
            i += 1;
        }
    }
    found
}

/// A word, or two said as one, which is close to an expected name without being
/// written like it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Near {
    pub span: ByteSpan,
    /// Position of the name in the list given.
    pub name: usize,
}

/// Said too often to be taken for a name, whatever it looks like.
const FILLERS: [&str; 40] = [
    "alors", "avec", "avant", "après", "aussi", "autre", "bien", "bonne", "cette", "chez", "comme",
    "dans", "depuis", "donc", "elle", "encore", "entre", "faire", "leur", "mais", "même", "moins",
    "notre", "nous", "oui", "parce", "pour", "puis", "quand", "sans", "sont", "sous", "tout",
    "très", "votre", "vous", "voilà", "maître", "madame", "monsieur",
];

/// Accents and capitals apart.
fn plain(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars().flat_map(char::to_lowercase) {
        out.push_str(match c {
            'à' | 'â' | 'ä' => "a",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'î' | 'ï' => "i",
            'ô' | 'ö' => "o",
            'ù' | 'û' | 'ü' => "u",
            'ÿ' => "y",
            'ç' => "s",
            'œ' => "oe",
            'æ' => "ae",
            c if c.is_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => "",
        });
    }
    out
}

/// What a French ear keeps of a word: "Marcadec", "Marcadek" and "Marcadecque"
/// sound the same.
fn sound(plain: &str) -> String {
    let mut key = plain.to_owned();
    for (from, to) in [
        ("eau", "o"),
        ("au", "o"),
        ("ai", "e"),
        ("ei", "e"),
        ("ph", "f"),
        ("qu", "k"),
        ("ck", "k"),
        ("ce", "se"),
        ("ci", "si"),
        ("c", "k"),
        ("q", "k"),
        ("z", "s"),
        ("y", "i"),
        ("h", ""),
    ] {
        key = key.replace(from, to);
    }
    let mut out: Vec<char> = key.chars().collect();
    out.dedup();
    // Letters written and not said at the end of a word.
    while out.len() > 3 && matches!(out.last(), Some('s' | 't' | 'd' | 'x' | 'e')) {
        out.pop();
    }
    out.into_iter().collect()
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &y) in b.iter().enumerate() {
            let substituted = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = substituted.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// One letter for a name of four to six letters, two beyond, or the same sound.
fn close(said: &str, expected: &str) -> bool {
    let letters = expected.chars().count();
    if letters < 4 || said.chars().count() < 3 || said == expected {
        return false;
    }
    let allowed = if letters > 6 { 2 } else { 1 };
    distance(said, expected) <= allowed || sound(said) == sound(expected)
}

/// A word of a transcript which looks like an expected name written otherwise.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Spelling {
    pub span: ByteSpan,
    /// The word of the expected name, as the user wrote it.
    pub name: String,
    /// Same sound and no doubt: written so without asking.
    pub certain: bool,
}

/// What of `text` sounds or looks like a word of an `expected` name. A word
/// which is one of the expected or `known` names is left alone, and `common`
/// and `given` say which lowercase words are ordinary and which are first names:
/// neither is ever changed without asking.
pub fn spellings(
    text: &str,
    expected: &[String],
    known: &[String],
    common: impl Fn(&str) -> bool,
    given: impl Fn(&str) -> bool,
) -> Vec<Spelling> {
    let words = |names: &[String]| -> Vec<String> {
        names
            .iter()
            .flat_map(|name| tokens(name))
            .map(|token| token.text.to_owned())
            .collect()
    };
    let expected = words(expected);
    let named: std::collections::BTreeSet<String> = expected
        .iter()
        .cloned()
        .chain(words(known))
        .map(|word| word.to_lowercase())
        .collect();
    let wanted: std::collections::BTreeMap<String, &String> = expected
        .iter()
        .filter(|word| {
            word.chars().count() >= 4 && !FILLERS.contains(&word.to_lowercase().as_str())
        })
        .map(|word| (plain(word), word))
        .collect();
    let tokens = tokens(text);
    // "d'Marcadek": what follows the elision.
    let said: Vec<(usize, &str)> = tokens
        .iter()
        .map(|token| {
            let from = token.text.rfind(['\'', '’']).map_or(0, |at| {
                at + token.text[at..].chars().next().map_or(0, char::len_utf8)
            });
            (token.start + from, &token.text[from..])
        })
        .collect();
    let free = |word: &str| {
        let lower = word.to_lowercase();
        !named.contains(&lower) && !FILLERS.contains(&lower.as_str()) && !word.is_empty()
    };
    let capital = |word: &str| word.starts_with(char::is_uppercase);
    let as_said = |name: &str, word: &str| {
        let mut name = name.to_owned();
        if capital(word)
            && let Some(first) = name.chars().next()
        {
            name.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
        }
        name
    };
    let mut found = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let (start, word) = said[i];
        // "Claire Fontaine" for "Clairefontaine".
        if let Some(&(_, next)) = said.get(i + 1)
            && text[tokens[i].end..tokens[i + 1].start]
                .chars()
                .all(|c| c == ' ' || c == '-')
            && capital(word)
            && free(word)
            && free(next)
            // A title or a particle before a name is no half of it.
            && word.chars().count() >= 3
            && next.chars().count() >= 3
        {
            let both = format!("{}{}", plain(word), plain(next));
            let like: Vec<_> = wanted
                .iter()
                .filter(|(name, _)| name.len() >= 8 && (**name == both || close(&both, name)))
                // A name one half already approaches does not take the other.
                .filter(|(name, _)| !close(&plain(word), name) && !close(&plain(next), name))
                .collect();
            if let Some((name, written)) = like.first() {
                found.push(Spelling {
                    span: ByteSpan {
                        start,
                        end: tokens[i + 1].end,
                    },
                    name: as_said(written, word),
                    certain: like.len() == 1 && sound(&both) == sound(name),
                });
                i += 2;
                continue;
            }
        }
        i += 1;
        let lower = word.to_lowercase();
        if !free(word) || (!capital(word) && common(&lower)) {
            continue;
        }
        let heard = plain(word);
        let same = |name: &str| heard == name || sound(&heard) == sound(name);
        let like: Vec<_> = wanted
            .iter()
            .filter(|(name, _)| **name == heard || close(&heard, name))
            .collect();
        let Some((_, written)) = like
            .iter()
            .find(|(name, _)| same(name))
            .or_else(|| like.first())
        else {
            continue;
        };
        found.push(Spelling {
            span: ByteSpan {
                start,
                end: tokens[i - 1].end,
            },
            name: as_said(written, word),
            certain: like.len() == 1
                && like.iter().all(|(name, _)| same(name))
                && capital(word)
                && !common(&lower)
                && !given(&lower),
        });
    }
    found
}

/// The words of `text` close to one of `names`, each word of a name apart.
pub fn near(text: &str, names: &[String]) -> Vec<Near> {
    let expected: Vec<(usize, String)> = names
        .iter()
        .enumerate()
        .flat_map(|(at, name)| {
            tokens(name)
                .into_iter()
                .map(move |token| (at, plain(&token.lower)))
        })
        .filter(|(_, word)| word.chars().count() >= 4 && !FILLERS.contains(&word.as_str()))
        .collect();
    if expected.is_empty() {
        return Vec::new();
    }
    let tokens = tokens(text);
    let said: Vec<String> = tokens
        .iter()
        .map(|token| {
            // "d'Marcadek": what follows the elision.
            let word = token.lower.rsplit(['\'', '’']).next().unwrap_or("");
            if FILLERS.contains(&word) {
                String::new()
            } else {
                plain(word)
            }
        })
        .collect();
    let written = |word: &str| expected.iter().any(|(_, name)| name == word);
    let mut found = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        // "Claire Fontaine" for "Clairefontaine".
        if let Some(next) = said.get(i + 1)
            && tokens[i + 1].joined
            && !said[i].is_empty()
            && !next.is_empty()
            && !written(&said[i])
            && !written(next)
        {
            let both = format!("{}{next}", said[i]);
            if let Some((name, _)) = expected
                .iter()
                .find(|(_, word)| word.len() >= 8 && (*word == both || close(&both, word)))
            {
                found.push(Near {
                    span: ByteSpan {
                        start: tokens[i].start,
                        end: tokens[i + 1].end,
                    },
                    name: *name,
                });
                i += 2;
                continue;
            }
        }
        if !written(&said[i])
            && let Some((name, _)) = expected.iter().find(|(_, word)| close(&said[i], word))
        {
            let elided = tokens[i].text.rfind(['\'', '’']).map_or(0, |at| {
                at + tokens[i].text[at..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8)
            });
            found.push(Near {
                span: ByteSpan {
                    start: tokens[i].start + elided,
                    end: tokens[i].end,
                },
                name: *name,
            });
        }
        i += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Vec<(&str, SpokenKind)> {
        passages(text)
            .into_iter()
            .map(|found| (&text[found.span.start..found.span.end], found.kind))
            .collect()
    }

    #[test]
    fn dictated_identifiers_are_found_in_words_digits_or_both() {
        for (text, wanted) in [
            (
                "Mon numéro : 01 99 000 quarante et un vingt-sept.",
                "01 99 000 quarante et un vingt-sept",
            ),
            (
                "C'est le zéro un, quatre-vingt-dix-neuf, zéro zéro, quarante et un, vingt-sept.",
                "zéro un, quatre-vingt-dix-neuf, zéro zéro, quarante et un, vingt-sept",
            ),
            (
                "Alors deux soixante-dix-huit zéro six vingt-neuf zéro dix-neuf.",
                "deux soixante-dix-huit zéro six vingt-neuf zéro dix-neuf",
            ),
            (
                "Le compte 30004 00823 00001234567 est ouvert.",
                "30004 00823 00001234567",
            ),
        ] {
            assert_eq!(of(text), [(wanted, SpokenKind::Number)], "{text}");
        }
    }

    #[test]
    fn a_house_number_takes_its_address() {
        for (text, wanted) in [
            (
                "Sept rue des Tilleuls, soixante-treize mille Chambéry. Très bien.",
                "Sept rue des Tilleuls, soixante-treize mille Chambéry",
            ),
            (
                "J'habite au 14 bis avenue de la Gare.",
                "14 bis avenue de la Gare",
            ),
            (
                "Sept rue des Tills. 73 000 Chambéry.",
                "Sept rue des Tills. 73 000 Chambéry",
            ),
        ] {
            assert_eq!(of(text), [(wanted, SpokenKind::Address)], "{text}");
        }
        assert_eq!(of("Il habite rue des Tilleuls."), []);
    }

    #[test]
    fn letters_said_one_by_one_are_found() {
        for (text, wanted) in [
            ("Ça s'écrit K O W A L C Z K, voilà.", "K O W A L C Z K"),
            ("K, O, W.", "K, O, W"),
            ("Alors é-m-i-l, oui.", "é-m-i-l"),
            ("Vasse, V A deux S E.", "V A deux S E"),
        ] {
            assert_eq!(of(text), [(wanted, SpokenKind::Letters)], "{text}");
        }
    }

    #[test]
    fn ordinary_numbers_and_words_are_left_alone() {
        for text in [
            "Depuis deux mille dix-neuf, puis en deux mille vingt-six.",
            "Les exercices 2019, 2020, 2021.",
            "Entre deux mille dix-neuf et deux mille vingt.",
            "Le trois mars deux mille vingt-six à quatorze heures trente.",
            "Il réclame douze millions cinq cent mille euros.",
            "La somme de 12 500 000 euros est due.",
            "Soit 15 300 250 € au total.",
            "Il a quarante-deux ans et sa fille sept ans.",
            "Voir les articles 1101, 1102 et 1103 du code civil.",
            "L'article L. 1232-1 s'applique.",
            "Un, deux, trois, on commence.",
            "Il y a à boire et il y a à manger.",
            "La S.C.I. et la S.A.S. sont associées.",
            "M. A. Durand est venu.",
            "Vingt et deux, cela ne se dit pas.",
            "[00:12:34] Intervenant 2 : oui, 2019.",
        ] {
            assert_eq!(of(text), [], "{text}");
        }
    }

    #[test]
    fn a_birth_date_takes_its_year_and_a_town_its_postal_code() {
        for year in [
            "quatre-vingt-six",
            "mille neuf cent quatre-vingt-six",
            "dix-neuf cent quatre-vingt-six",
            "deux mille dix",
            "1986",
        ] {
            let text = format!("Je suis né le quatre avril {year}, voilà.");
            let wanted = format!("quatre avril {year}");
            assert_eq!(of(&text), [(wanted.as_str(), SpokenKind::BirthDate)]);
        }
        for text in [
            "à Dole, trente-neuf mille cent.",
            "Code postal trente-neuf mille cent.",
            "Il vit à Saint-Jean-de-Losne, vingt et un mille cent soixante-dix.",
        ] {
            assert!(
                matches!(of(text)[..], [(_, SpokenKind::PostalCode)]),
                "{text}: {:?}",
                of(text)
            );
        }
        for text in [
            "Le quatre avril, douze personnes sont venues.",
            "Il a payé à Dole trente-neuf mille cent euros.",
            "Elle est restée à Dole quinze mois, puis trois heures.",
            "On se voit le deux mai à quatorze heures.",
        ] {
            assert_eq!(of(text), [], "{text}");
        }
    }

    #[test]
    fn an_expected_name_is_written_as_the_user_wrote_it_only_without_doubt() {
        let names = |list: &[&str]| list.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
        let expected = names(&[
            "Vauzelin",
            "Clairefontaine",
            "Marcadec",
            "Solenn",
            "Colline",
            "Martel",
            "Martal",
            "Tréhorel",
        ]);
        let common = |word: &str| ["colline", "claire", "fontaine"].contains(&word);
        let given = |word: &str| word == "solène";
        let of = |text: &str| {
            spellings(text, &expected, &names(&["Vauselan"]), common, given)
                .into_iter()
                .map(|s| (text[s.span.start..s.span.end].to_owned(), s.name, s.certain))
                .collect::<Vec<_>>()
        };
        let one = |heard: &str, name: &str, certain| vec![(heard.into(), name.into(), certain)];
        assert_eq!(of("Ici d’Vauselin."), one("Vauselin", "Vauzelin", true));
        assert_eq!(of("Chez Marcadek, oui."), one("Marcadek", "Marcadec", true));
        assert_eq!(of("M. Trehorel."), one("Trehorel", "Tréhorel", true));
        assert_eq!(
            of("Route de Claire Fontaine."),
            one("Claire Fontaine", "Clairefontaine", true)
        );
        // Only close, a first name, or two names it could be: asked.
        assert_eq!(of("Chez Marcadet."), one("Marcadet", "Marcadec", false));
        assert_eq!(of("Chez Vauzelan."), one("Vauzelan", "Vauzelin", false));
        assert_eq!(of("Voici Solène."), one("Solène", "Solenn", false));
        assert!(matches!(of("Chez Martol.")[..], [(_, _, false)]));
        // Small letters: asked at most; a common word, another known name, or
        // the name itself: nothing.
        assert_eq!(of("chez marcadek."), one("marcadek", "Marcadec", false));
        // A word after a name already near it is no half of it.
        assert_eq!(
            of("Chez Marcadek est venu."),
            one("Marcadek", "Marcadec", true)
        );
        assert_eq!(
            of("Chez Marcadek. C'est tout."),
            one("Marcadek", "Marcadec", true)
        );
        for text in [
            "La colline est là.",
            "Monsieur Vauselan.",
            "Monsieur Vauzelin et la Colline.",
            "La claire fontaine.",
        ] {
            assert_eq!(of(text), [], "{text}");
        }
    }

    #[test]
    fn a_blank_line_or_a_word_ends_a_run() {
        assert_eq!(of("zéro six douze\n\nquarante huit"), []);
        assert_eq!(of("zéro six douze puis quarante-huit"), []);
    }

    #[test]
    fn any_text_gives_ordered_spans_on_character_boundaries() {
        let words = [
            "un", "quatre", "vingt", "mille", "cent", "et", "rue", "K", "é", "à", "12", "zéro",
            "deux", ",", ".", "-", "\n\n", "€", "’", "Ça",
        ];
        let mut state = 0x9e37_79b9_u64;
        for _ in 0..2_000 {
            let mut text = String::new();
            for _ in 0..30 {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                text.push_str(words[(state >> 33) as usize % words.len()]);
                text.push(' ');
            }
            let mut end = 0;
            for found in passages(&text) {
                assert!(found.span.start >= end, "{text}");
                end = found.span.end;
                assert!(text.get(found.span.start..end).is_some(), "{text}");
            }
        }
    }

    #[test]
    fn a_name_written_otherwise_is_found_and_common_speech_is_not() {
        let names = vec!["Marcadec".to_owned(), "Clairefontaine".to_owned()];
        let found = |text: &str| -> Vec<(String, usize)> {
            near(text, &names)
                .iter()
                .map(|n| (text[n.span.start..n.span.end].to_owned(), n.name))
                .collect()
        };
        for written in ["Marcadek", "Marcadet", "marcadecque", "Markadek"] {
            assert_eq!(
                found(&format!("Je vois {written} demain.")),
                [(written.to_owned(), 0)],
                "{written}"
            );
        }
        assert_eq!(
            found("la société Claire Fontaine, donc"),
            [("Claire Fontaine".to_owned(), 1)]
        );
        assert_eq!(found("le dossier d'Marcadek"), [("Marcadek".to_owned(), 0)]);
        for said in [
            "Madame Marcadec est là.",
            "Alors nous avons encore bien des choses à voir avec vous.",
            "La fontaine est claire.",
        ] {
            assert!(found(said).is_empty(), "{said}");
        }
    }
}
