//! Places the words around them announce, listed or not: hamlets, localities,
//! foreign towns, former communes, misspellings.
use super::{super::ByteSpan, lexicon, organizations, places};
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
        r"(?i),[\p{Zs}]*le[\p{Zs}]+(?:[0-9]{1,2}(?:er|ᵉʳ)?[\p{Zs}]+",
        r"(?:janvier|f[ée]vrier|mars|avril|mai|juin|juillet|ao[uû]t|septembre|octobre|novembre",
        r"|d[ée]cembre)\b|[0-9]{1,2}[/.-][0-9]{1,2}[/.-](?:[0-9]{4}|[0-9]{2})\b)",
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

/// ", à" after a person or a company, whose legal form may come first.
static THEN_AT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"^[\p{{Zs}}]*(?:(?:{}|SASU|SNC|GIE|SCEA|GAEC|EARL)\b[\p{{Zs}}]*)?,[\p{{Zs}}]*(?i:à)[\p{{Zs}}]+",
        organizations::FORMS.join("|")
    ))
});

/// "X-en-Y" and the like, a capital at both ends, a line possibly ending after
/// a hyphen.
static COMPOSED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"\p{Lu}[\p{L}'’]*(?:-\p{Lu}[\p{L}'’]*)*",
        r"-(?:\r?\n)?(?i:en|sur|lès|les|lez|sous|la|aux)-(?:\r?\n)?(?:(?i:l)['’])?",
        r"\p{Lu}[\p{L}'’]*(?:-\p{Lu}[\p{L}'’]*)*",
    ))
});

/// Capitalized where a town would be, and no place when it is the whole name:
/// "Chez-Nadaud" and "Saint-Noël" are places.
const NOT_PLACES: [&str; 29] = [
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
    "lundi",
    "mardi",
    "mercredi",
    "jeudi",
    "vendredi",
    "samedi",
    "dimanche",
    "visioconference",
    "visio",
    "teletravail",
    "distance",
    "chez",
];

/// An office or a court, when written alone: "La Cour" is a hamlet.
const OFFICES: [&str; 9] = [
    "cabinet",
    "etude",
    "greffe",
    "siege",
    "bureau",
    "tribunal",
    "cour",
    "conseil",
    "prefecture",
];

/// What follows such a word and shows that it is one: "Cour-Cheverny" and
/// "Cour-et-Buis", written with hyphens, are towns.
static OFFICE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^(?:(?i:le|la)[\p{Zs}]+|(?i:l)['’])?(?:",
        r"(?i:tribunal[\p{Zs}]+(?:judiciaire|administratif|correctionnel|paritaire|pour|des|d['’]instance",
        r"|de[\p{Zs}]+(?:commerce|grande|police|proximité))",
        r"|cour[\p{Zs}]+(?:d['’](?:appel|assises)|de[\p{Zs}]+cassation|administrative|criminelle|des[\p{Zs}]+comptes)",
        r"|conseil[\p{Zs}]+(?:(?:de|des)[\p{Zs}]+prud|d['’]état|départemental|régional|municipal|constitutionnel|de[\p{Zs}]+l['’]ordre)",
        r"|(?:greffe|siège|bureau)[\p{Zs}]+(?:du|des|de)\b|siège[\p{Zs}]+social",
        r"|préfecture[\p{Zs}]+(?:de|du|des)\b|étude[\p{Zs}]+(?:de[\p{Zs}]+)?(?:maître|me\b|notariale)",
        r"|cabinet[\p{Zs}]+(?:de|d['’]|médical|juridique))",
        r"|(?i:cabinet)[\p{Zs}]+\p{Lu})",
    ))
});

/// The words of a writing, its opening article aside.
fn heads(written: &str) -> impl Iterator<Item = String> + '_ {
    written
        .split_whitespace()
        .map(lexical_canonical)
        .skip_while(|word| matches!(word.as_str(), "le" | "la" | "les"))
}

/// A commune of the official list, which its cue may make a place even where
/// its name is one of these words: "né à Aucun".
pub(super) fn commune(written: &str) -> bool {
    places::known(&places::key(written)).is_some_and(|known| known.commune)
}

/// Whether what is written at `span` is no town, whatever announces it.
pub(super) fn no_place(text: &str, span: ByteSpan) -> bool {
    let written = &text[span.start..span.end];
    let key = places::key(written);
    let words: Vec<&str> = key.split(' ').collect();
    let bare = match words.as_slice() {
        ["le" | "la" | "les", rest @ ..] => rest,
        all => all,
    };
    key.is_empty()
        || places::is_country(&key)
        || matches!(bare, [word] if NOT_PLACES.contains(word))
        || matches!(words.as_slice(), [word] if OFFICES.contains(word))
        || OFFICE.is_match(&text[span.start..])
        || FIELD.is_match(written)
}

/// Whether this is a hamlet named after whoever lived there: "Chez Nadaud".
fn chez(written: &str) -> bool {
    let key = places::key(written);
    key.strip_prefix("chez ").is_some()
}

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

/// The name written at `at`, or nothing when it names no place, and whether it
/// is surely one.
fn name_at(text: &str, words: &[ByteSpan], at: usize) -> Option<(ByteSpan, bool)> {
    let from = places::word_at(text, words, at)?;
    let mut span = places::written_at(text, words, from).filter(|span| span.start == at)?;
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
    if no_place(text, span) {
        // A listed commune is at most a doubt.
        return commune(written).then_some((span, false));
    }
    // "Salle des Fêtes", "Grand Moulin": an ordinary word which opens a writing
    // the list does not have leaves a doubt.
    let head = heads(written).next()?;
    let sure = places::known(&places::key(written)).is_some()
        || (!chez(written) && !ordinary(head.trim_start_matches("l'").trim_start_matches("l’")));
    Some((span, sure))
}

/// What the context announces: the places to hide, and those to ask about.
#[derive(Default)]
pub(super) struct Announced {
    pub(super) hidden: Vec<ByteSpan>,
    pub(super) asked: Vec<ByteSpan>,
}

impl Announced {
    /// `strict` is a context which holds nothing but a place: a doubt there is
    /// asked, and elsewhere left alone.
    fn add(&mut self, found: Option<(ByteSpan, bool)>, strict: bool) {
        match found {
            Some((span, true)) => self.hidden.push(span),
            Some((span, false)) if strict => self.asked.push(span),
            _ => {}
        }
    }
}

/// Whether a label or a cue leaves no room for anything but a place. "Lieu"
/// alone also takes a room or a venue.
fn strict(cue: &str) -> bool {
    let cue = lexical_canonical(cue);
    let cue = cue.trim_start();
    !cue.starts_with("lieu") || cue.starts_with("lieu-dit") || cue.contains("naissance")
}

/// The places a context announces. `hidden` are the people and companies
/// already replaced, after which ", à X" gives their town.
pub(super) fn announced(text: &str, words: &[ByteSpan], hidden: &[ByteSpan]) -> Announced {
    let mut found = Announced::default();
    for cue in CUE.find_iter(text) {
        let dit = lexical_canonical(cue.as_str()).starts_with("lieu-dit");
        // After a cue, "Chez X" is where somebody lives.
        let town = name_at(text, words, cue.end())
            .map(|(town, sure)| (town, sure || chez(&text[town.start..town.end])));
        found.add(town, dit);
    }
    for label in LABEL.find_iter(text) {
        found.add(name_at(text, words, label.end()), strict(label.as_str()));
    }
    for date in DATED.find_iter(text) {
        let line_of = |at: usize| text[..at].rfind('\n').map_or(0, |end| end + 1);
        let mut line = line_of(date.start());
        // A town cut after a hyphen begins on the line above.
        while line > 0 && text[..line].trim_end_matches(['\r', '\n']).ends_with('-') {
            line = line_of(line - 1);
        }
        let head = date.start() - text[line..date.start()].trim_start().len();
        let town = name_at(text, words, head).filter(|(town, _)| town.end == date.start());
        found.add(town, false);
    }
    for &before in hidden {
        let Some(cue) = THEN_AT.find(&text[before.end..]) else {
            continue;
        };
        let town = name_at(text, words, before.end + cue.end()).filter(|(town, _)| {
            text[town.end..]
                .trim_start_matches([' ', '\u{a0}', '\u{202f}'])
                .chars()
                .next()
                .is_none_or(|c| matches!(c, ',' | '.' | ';' | ':' | ')' | '\r' | '\n'))
        });
        found.add(town, false);
    }
    table_values(text, words, &mut found);
    found
}

/// The values under a place heading of a table: the headings come one after the
/// other, then the rows, cell by cell or separated by tabs.
fn table_values(text: &str, words: &[ByteSpan], found: &mut Announced) {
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
    let mut value = |(start, cell): (usize, &str), strict: bool| {
        // The whole cell, or the cell and what a hyphen carries to the next line.
        let town = name_at(text, words, start).filter(|(town, _)| {
            town.end >= start + cell.len()
                && text[town.end..]
                    .chars()
                    .next()
                    .is_none_or(|c| matches!(c, '\t' | '\r' | '\n' | ' '))
        });
        found.add(town, strict);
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
        for (column, heading) in row
            .iter()
            .enumerate()
            .filter(|(_, cell)| PLACE.is_match(cell.1))
        {
            let strict = strict(heading.1);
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
                if !cell.is_some_and(|cell| value(cell, strict)) {
                    break;
                }
                line += if tabbed { 1 } else { columns };
            }
        }
        next = next.max(first + 1);
        first = next;
    }
}

/// The composed place names, to be asked about where nothing announced them.
/// "Marie-de-Lourdes" has none of these words and stays a given name.
pub(super) fn composed(text: &str) -> Vec<ByteSpan> {
    COMPOSED
        .find_iter(text)
        .filter(|found| {
            let glued = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-');
            !glued(text[..found.start()].chars().next_back())
                && !glued(text[found.end()..].chars().next())
        })
        .map(|found| ByteSpan {
            start: found.start(),
            end: found.end(),
        })
        .collect()
}
