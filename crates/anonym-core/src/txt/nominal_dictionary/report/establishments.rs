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

/// A numbered unit: its number says which one it is.
static UNIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(\d{1,3}[\p{Zs}]?(?:er|e|ème|ᵉ|ᵉʳ)?)[\p{Zs}]+",
        r"(?:(?i:r[eé]giment|bataillon|escadron|escadrille|flottille)|RIMa|RPIMa|RHP|BCA)\b",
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
        .filter_map(|c| {
            let number = c.get(1)?;
            Some(Named {
                type_words: ByteSpan {
                    start: number.start(),
                    end: number.start(),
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
