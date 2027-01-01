//! A school, a hospital or a numbered military unit which is named. Its name
//! is asked, and only its type stays readable.
use super::{ByteSpan, overlaps, tokens};
use regex::Regex;
use std::sync::LazyLock;

/// The type, with the words which may stand between it and the name.
static TYPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:coll[eè]ge|lyc[eé]e|[eé]cole|h[oô]pital|chu|chru|clinique|ehpad|cr[eè]che",
        r"|r[eé]giment|bataillon|escadron|caserne|base\s+a[eé]rienne|base\s+navale)\b",
        r"(?:[\p{Zs}]+(?:maternelle|primaire|[eé]l[eé]mentaire|priv[eé]e?|public|publique",
        r"|professionnel|g[eé]n[eé]ral|technologique|militaire|universitaire|r[eé]gional))*",
    ))
    .expect("static establishment pattern")
});

/// Short names of numbered units which need no rank before them.
const UNITS: [&str; 20] = [
    "RIMa", "RPIMa", "RHP", "BCA", "BIMa", "REP", "REI", "REG", "RCP", "RHC", "RAMa", "RSMA",
    "RDP", "RMT", "RMED", "RPC", "RCS", "RG", "RI", "RCA",
];

/// Of those, the ones which also write other things: they need a rank.
const AMBIGUOUS: [&str; 4] = ["RG", "RI", "RCA", "RCS"];

/// What a rank may precede and is no unit: procedures, banks, addresses.
const NOT_UNITS: [&str; 8] = ["RG", "BC", "RDC", "RDV", "RIB", "RAR", "BP", "BIC"];

/// After a rank, any short name of this shape is the one of a unit.
fn shaped(written: &str) -> bool {
    (2..=5).contains(&written.len())
        && written.starts_with(['R', 'B'])
        && written.bytes().all(|b| b.is_ascii_uppercase())
        && !NOT_UNITS.contains(&written)
}

const RANK: &str = r"\d{1,3}[\p{Zs}]?(?:er|e|ème|ᵉ|ᵉʳ)";

/// Whether the word written at `at` names the arm of a unit, not which unit.
pub(in super::super) fn is_unit_acronym(text: &str, at: usize, written: &str) -> bool {
    static RANKED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"\b{RANK}[\p{{Zs}}]+(?:du[\p{{Zs}}]+)?$"))
            .expect("static rank pattern")
    });
    UNITS.contains(&written) || shaped(written) && RANKED.is_match(&text[..at])
}

/// A numbered unit: its number says which one it is.
static UNIT: LazyLock<Regex> = LazyLock::new(|| {
    let listed: Vec<&str> = UNITS
        .into_iter()
        .filter(|unit| !AMBIGUOUS.contains(unit))
        .collect();
    Regex::new(&format!(
        concat!(
            r"\b(?:({rank}?)[\p{{Zs}}]+(?:du[\p{{Zs}}]+)?",
            r"(?:(?i:r[eé]giment|bataillon|escadron|escadrille|flottille)|{listed})",
            r"|({rank})[\p{{Zs}}]+(?:du[\p{{Zs}}]+)?(?P<short>[RB][A-Z]{{1,4}}))\b",
        ),
        rank = RANK,
        listed = listed.join("|"),
    ))
    .expect("static unit pattern")
});

const LINKS: [&str; 7] = ["de", "du", "des", "d", "la", "le", "l"];

pub(super) struct Named {
    pub type_words: ByteSpan,
    pub name: ByteSpan,
}

/// The capitalised words written after `at`, linked by particles. One line
/// break may part them from the type or from a particle.
fn name_after(text: &str, words: &[ByteSpan], at: usize) -> Option<ByteSpan> {
    let mut end = at;
    let mut name: Option<ByteSpan> = None;
    let mut linked = false;
    for &word in &words[words.partition_point(|w| w.start < at)..] {
        let gap = &text[end..word.start];
        let beside = gap.chars().all(|c| {
            c.is_whitespace()
                    || matches!(c, '\'' | '’' | '«' | '»' | '"')
                    // A hyphen links the words of a name, never the type to it.
                    || c == '-' && name.is_some()
        }) && gap.matches('\n').count() <= usize::from(linked);
        if !beside {
            break;
        }
        let surface = &text[word.start..word.end];
        let key = tokens::key(surface);
        end = word.end;
        if LINKS.contains(&key.as_str()) {
            linked = true;
        } else if tokens::upper_initial(surface)
            && tokens::title_end(text, word).is_none()
            && !super::lexicon::is_function_word(&key)
        {
            linked = false;
            name = Some(ByteSpan {
                start: name.map_or(word.start, |n| n.start),
                end: word.end,
            });
        } else {
            break;
        }
    }
    name
}

/// Every named establishment of which nothing in `covered` already decides.
pub(super) fn named(text: &str, covered: &[ByteSpan]) -> Vec<Named> {
    let words = tokens::words(text);
    let free = |span: ByteSpan| !covered.iter().any(|&c| overlaps(c, span));
    let mut found: Vec<Named> = UNIT
        .captures_iter(text)
        .filter(|c| c.name("short").is_none_or(|short| shaped(short.as_str())))
        .filter_map(|c| {
            let number = c.get(1).or_else(|| c.get(2))?;
            Some(Named {
                // A proposal which only reads the unit is answered by the
                // question on its number.
                type_words: ByteSpan {
                    start: number.start(),
                    end: c.get(0).expect("match").end(),
                },
                name: ByteSpan {
                    start: number.start(),
                    end: number.end(),
                },
            })
        })
        .filter(|n| free(n.name))
        .collect();
    for kind in TYPE.find_iter(text) {
        // "La Vieille-École" is the name of a place, not a school.
        // So is "L'Hôpital", a town.
        let before = &text[..kind.start()];
        let town = before.ends_with(['\'', '’']) && tokens::upper_initial(kind.as_str());
        if town || before.ends_with('-') || text[kind.end()..].starts_with('-') {
            continue;
        }
        let Some(name) = name_after(text, &words, kind.end()) else {
            continue;
        };
        if free(name) && !found.iter().any(|n| overlaps(n.name, name)) {
            found.push(Named {
                type_words: ByteSpan {
                    start: kind.start(),
                    end: name.start,
                },
                name,
            });
        }
    }
    found
}
