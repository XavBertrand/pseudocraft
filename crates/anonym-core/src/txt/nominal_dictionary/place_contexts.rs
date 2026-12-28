//! Places the words around them announce, listed or not: hamlets, localities,
//! foreign towns, former communes, misspellings.
use super::{super::ByteSpan, lexicon, places, tokens};
use crate::txt::surface::lexical_canonical;
use regex::Regex;
use std::sync::LazyLock;

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("fixed pattern")
}

/// Words which say that what follows is a place.
static CUE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)\b(?:(?:n[ée](?:e|\(e\))?s?|demeurant|domicili[ée](?:e|\(e\))?s?|r[ée]sidant",
        r"|situ[ée](?:e|\(e\))?s?|fait)[\p{Zs}]+(?:[àa]|au|aux)[\p{Zs}]+",
        r"|(?:commune|ville|mairie)[\p{Zs}]+(?:de[\p{Zs}]+|d['’])",
        r"|lieu-dit[\p{Zs}]+)",
    ))
});

/// A field which holds a place, its value after a colon, in the next cell or on
/// the next line.
static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?im)(?:^|\t)[\p{Zs}]*(?:ville|commune|lieu(?:[\p{Zs}]+de[\p{Zs}]+naissance)?|domicile",
        r"|r[ée]sidence)[\p{Zs}]*(?:[:=][\p{Zs}\t]*(?:\r?\n[\p{Zs}\t]*)?|\r?\n[\p{Zs}\t]*|\t[\p{Zs}\t]*)",
    ))
});

/// What follows the town at the head of a letter.
static DATED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i),[\p{Zs}]*le[\p{Zs}]+[0-9]{1,2}(?:er|ᵉʳ)?[\p{Zs}]+",
        r"(?:janvier|f[ée]vrier|mars|avril|mai|juin|juillet|ao[uû]t|septembre|octobre|novembre",
        r"|d[ée]cembre)\b",
    ))
});

/// A cell or a line which is the label of a field, not a value.
static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:nom|pr[ée]noms?|adresse|nationalit[ée]|emploi|fonction|poste|matricule|date",
        r"|date[\p{Zs}]+de[\p{Zs}]+naissance|t[ée]l[ée]phone|courriel|service|statut|salaire",
        r"|employeur|salari[ée]|qualification|ville|commune|lieu|lieu[\p{Zs}]+de[\p{Zs}]+naissance",
        r"|domicile|r[ée]sidence)[\p{Zs}]*[:=]?$",
    ))
});

static THEN_AT: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^[\p{Zs}]*,[\p{Zs}]*à[\p{Zs}]+"));

/// "X-en-Y" and the like, a capital at both ends, a line possibly ending after
/// a hyphen.
static COMPOSED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"\p{Lu}[\p{L}'’]*(?:-\p{Lu}[\p{L}'’]*)*",
        r"-(?:\r?\n)?(?i:en|sur|lès|les|lez|sous|la|aux)-(?:\r?\n)?(?:(?i:l)['’])?",
        r"\p{Lu}[\p{L}'’]*(?:-\p{Lu}[\p{L}'’]*)*",
    ))
});

/// Capitalized where a town would be, and no place.
const NOT_PLACES: [&str; 17] = [
    "neant",
    "non",
    "aucun",
    "aucune",
    "sans",
    "inconnu",
    "inconnue",
    "idem",
    "voir",
    "noel",
    "paques",
    "toussaint",
    "pentecote",
    "domicile",
    "lui",
    "elle",
    "partir",
];

const PARTICLES: [&str; 12] = [
    "sur", "sous", "les", "lès", "la", "le", "de", "des", "du", "en", "aux", "d",
];

/// A word which alone names no place.
fn ordinary(folded: &str) -> bool {
    lexicon::is_common_word(folded)
        || lexicon::is_function_word(folded)
        || lexicon::is_legal_stopword(folded)
        || lexicon::is_civil_title(folded)
        || lexicon::is_payslip_word(folded)
}

/// The name written at `at`, or nothing when it names no place.
fn name_at(text: &str, words: &[ByteSpan], at: usize) -> Option<ByteSpan> {
    let from = words.partition_point(|w| w.start < at);
    words.get(from).filter(|w| w.start == at)?;
    let mut span = places::written_at(text, words, from)?;
    // In a line of capitals every word looks like a name: a function word ends
    // this one.
    for word in words[from + 1..].iter().take_while(|w| w.end <= span.end) {
        let folded = lexical_canonical(&text[word.start..word.end]);
        if lexicon::is_function_word(&folded) && !PARTICLES.contains(&folded.as_str()) {
            span.end = text[..word.start].trim_end().len();
            break;
        }
    }
    let written = &text[span.start..span.end];
    let key = places::key(written);
    if key.is_empty()
        || key.split(' ').any(|part| NOT_PLACES.contains(&part))
        || FIELD.is_match(written)
    {
        return None;
    }
    // "Salle des Fêtes", "Bureau du Maire": an ordinary word which opens a
    // longer writing, its article aside, names no town.
    let mut heads = written
        .split_whitespace()
        .map(lexical_canonical)
        .skip_while(|word| matches!(word.as_str(), "le" | "la" | "les"));
    let ordinary_head = heads.next().is_none_or(|head| ordinary(&head));
    (places::known(&key).is_some() || !ordinary_head).then_some(span)
}

/// The places a context announces. `hidden` are the people and companies
/// already replaced, after which ", à X" gives their town.
pub(super) fn announced(text: &str, words: &[ByteSpan], hidden: &[ByteSpan]) -> Vec<ByteSpan> {
    let mut found: Vec<ByteSpan> = CUE
        .find_iter(text)
        .chain(LABEL.find_iter(text))
        .filter_map(|cue| name_at(text, words, cue.end()))
        .collect();
    for date in DATED.find_iter(text) {
        let line_of = |at: usize| text[..at].rfind('\n').map_or(0, |end| end + 1);
        let mut line = line_of(date.start());
        // A town cut after a hyphen begins on the line above.
        while line > 0 && text[..line].trim_end_matches(['\r', '\n']).ends_with('-') {
            line = line_of(line - 1);
        }
        let head = date.start() - text[line..date.start()].trim_start().len();
        if let Some(town) = name_at(text, words, head).filter(|town| town.end == date.start()) {
            found.push(town);
        }
    }
    for &before in hidden {
        let Some(cue) = THEN_AT.find(&text[before.end..]) else {
            continue;
        };
        let town = name_at(text, words, before.end + cue.end()).filter(|town| {
            text[town.end..]
                .trim_start_matches([' ', '\u{a0}', '\u{202f}'])
                .chars()
                .next()
                .is_none_or(|c| matches!(c, ',' | '.' | ';' | ':' | ')' | '\r' | '\n'))
        });
        found.extend(town);
    }
    found.extend(table_values(text, words));
    found
}

/// The values under a place heading of a table: the headings come one after the
/// other, then the rows, cell by cell or separated by tabs.
fn table_values(text: &str, words: &[ByteSpan]) -> Vec<ByteSpan> {
    static PLACE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)^(?:ville|commune|lieu(?:[\p{Zs}]+de[\p{Zs}]+naissance)?|domicile|r[ée]sidence)$",
        )
    });
    // Each cell with the line it is on: a line holds several when it has tabs.
    let mut lines = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let mut start = at;
        let mut cells = Vec::new();
        for cell in line.trim_end_matches(['\r', '\n']).split('\t') {
            let lead = cell.len() - cell.trim_start().len();
            cells.push((start + lead, cell.trim()));
            start += cell.len() + 1;
        }
        lines.push(cells);
        at += line.len();
    }
    let mut found = Vec::new();
    let mut value = |(start, cell): (usize, &str)| {
        // The whole cell, or the cell and what a hyphen carries to the next line.
        let town = name_at(text, words, start).filter(|town| {
            town.end >= start + cell.len()
                && text[town.end..]
                    .chars()
                    .next()
                    .is_none_or(|c| matches!(c, '\t' | '\r' | '\n' | ' '))
        });
        found.extend(town);
        town.is_some()
    };
    let mut first = 0;
    while first < lines.len() {
        let tabbed = lines[first].len() > 1;
        // The headings of one row, and where its values begin.
        let (row, mut next) = if tabbed {
            (lines[first].clone(), first + 1)
        } else {
            let run = lines[first..]
                .iter()
                .take_while(|cells| cells.len() == 1 && FIELD.is_match(cells[0].1))
                .count();
            let row = lines[first..first + run].iter().map(|c| c[0]).collect();
            (row, first + run.max(1))
        };
        let columns = row.len();
        if columns < 2 || !row.iter().all(|cell| FIELD.is_match(cell.1)) {
            first += 1;
            continue;
        }
        for (column, _) in row
            .iter()
            .enumerate()
            .filter(|(_, cell)| PLACE.is_match(cell.1))
        {
            let mut line = next;
            loop {
                let cell = if tabbed {
                    lines
                        .get(line)
                        .filter(|cells| cells.len() == columns)
                        .map(|cells| cells[column])
                } else {
                    lines
                        .get(line + column)
                        .filter(|cells| cells.len() == 1)
                        .map(|cells| cells[0])
                };
                if !cell.is_some_and(&mut value) {
                    break;
                }
                line += if tabbed { 1 } else { columns };
            }
        }
        next = next.max(first + 1);
        first = next;
    }
    found
}

/// The composed place names, to be asked about where nothing announced them. A
/// given name such as "Marie-de-Lourdes" has none of these words.
pub(super) fn composed(text: &str) -> Vec<ByteSpan> {
    COMPOSED
        .find_iter(text)
        .filter(|found| {
            let glued = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-');
            !glued(text[..found.start()].chars().next_back())
                && !glued(text[found.end()..].chars().next())
                && !found
                    .as_str()
                    .split(|c: char| c == '-' || c.is_whitespace())
                    .next()
                    .is_some_and(|head| tokens::upper_initial(head) && given(head))
        })
        .map(|found| ByteSpan {
            start: found.start(),
            end: found.end(),
        })
        .collect()
}

fn given(word: &str) -> bool {
    lexicon::female_share(&tokens::key(word)).is_some()
}
