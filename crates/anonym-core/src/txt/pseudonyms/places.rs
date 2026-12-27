//! Where the replacements of a text stand, for a document edited in place.
//!
//! What is restored is what pasted text restores, found by the same code. Two
//! things are added, which text restoration does not read: a space which does
//! not break or a curly apostrophe stands for the plain one, and a writing only
//! close to a replacement is reported for the user to decide.

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
mod values;

use super::{
    AhoCorasick, Category, Dictionary, Found, Reflowed, fold_name, given_name_gender,
    markdown_forms::{Unescaped, View, found_markdown},
    reflow, restoration_boundary,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::LazyLock,
};
use values::Values;

/// A replacement standing at `range`, and the value it stands for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestorePlace {
    pub range: Range<usize>,
    pub original: String,
    /// Other values it may stand for: the user chooses, none is preferred.
    pub others: Vec<String>,
    /// The value as the dictionary holds it, whatever its writing here.
    pub source: String,
    pub category: Category,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct RestorePlaces {
    /// To restore, in text order and apart from each other.
    pub places: Vec<RestorePlace>,
    /// The backticks our Markdown copy put around a replacement.
    pub removed: Vec<Range<usize>>,
    /// Never restored without the user: an ambiguous or altered writing. One
    /// may hold places, which it replaces when taken.
    pub doubtful: Vec<RestorePlace>,
}

/// One character for another, and where each byte of the result comes from.
struct Folded {
    text: String,
    from: Vec<usize>,
    to: Vec<usize>,
}

impl Folded {
    fn new(text: &str, fold: fn(char) -> char) -> Self {
        let mut folded = Folded {
            text: String::with_capacity(text.len()),
            from: Vec::with_capacity(text.len()),
            to: Vec::with_capacity(text.len()),
        };
        for (at, c) in text.char_indices() {
            folded.text.push(fold(c));
            folded.from.resize(folded.text.len(), at);
            folded.to.resize(folded.text.len(), at + c.len_utf8());
        }
        folded
    }

    fn source(&self, found: Range<usize>) -> Range<usize> {
        self.from[found.start]..self.to[found.end - 1]
    }
}

/// What Word and a writing assistant put for a plain character.
fn typography(c: char) -> char {
    match c {
        '\u{a0}' | '\u{202f}' | '\u{2007}' => ' ',
        '\u{2019}' => '\'',
        '\u{2011}' => '-',
        c => c,
    }
}

/// Typography, capitals and accents set aside.
fn loose(c: char) -> char {
    let lower = typography(c).to_lowercase().next().unwrap_or(c);
    match lower {
        'à' | 'á' | 'â' | 'ä' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' => 'i',
        'ô' | 'ö' | 'ó' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ÿ' => 'y',
        c => c,
    }
}

/// Forms searched in a folded text. A form standing for two values, or written
/// like a real one, is only ever doubtful.
struct Forms {
    found: Vec<(RestorePlace, bool)>,
    matcher: Option<AhoCorasick>,
    fold: fn(char) -> char,
}

impl Forms {
    fn new(
        fold: fn(char) -> char,
        written: impl IntoIterator<Item = (String, Category, String)>,
        real: &BTreeSet<String>,
    ) -> Self {
        let folded = |value: &str| Folded::new(value, fold).text;
        let real: BTreeSet<String> = real.iter().map(|value| folded(value)).collect();
        let mut forms = BTreeMap::<String, (RestorePlace, bool)>::new();
        for (form, category, original) in written {
            let form = folded(&form);
            if form.trim().is_empty() {
                continue;
            }
            let doubt = real.contains(&form);
            let place = RestorePlace {
                range: 0..0,
                source: original.clone(),
                original,
                others: Vec::new(),
                category,
            };
            forms
                .entry(form)
                .and_modify(|known| known.1 |= known.0.original != place.original)
                .or_insert((place, doubt));
        }
        let (names, found): (Vec<_>, Vec<_>) = forms.into_iter().unzip();
        let matcher = AhoCorasick::new(&names).ok();
        Self {
            found,
            matcher,
            fold,
        }
    }

    /// Every match in `text`, whose ranges `source` maps back, longest first.
    fn find(
        &self,
        text: &str,
        source: impl Fn(Range<usize>) -> Range<usize>,
    ) -> Vec<(RestorePlace, bool)> {
        let Some(matcher) = &self.matcher else {
            return Vec::new();
        };
        let folded = Folded::new(text, self.fold);
        let mut found: Vec<_> = matcher
            .find_overlapping_iter(&folded.text)
            .filter(|m| restoration_boundary(&folded.text, m.start(), m.end()))
            .map(|m| {
                let (place, doubt) = &self.found[m.pattern().as_usize()];
                let mut place = place.clone();
                place.range = source(folded.source(m.start()..m.end()));
                (place, *doubt)
            })
            .collect();
        found.sort_by_key(|(p, _)| (p.range.start, std::cmp::Reverse(p.range.end)));
        found
    }
}

/// The given names a names review draws from, besides those of the pools.
static DRAWN: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
    include_str!("../../../data/names/pseudonym_given.tsv")
        .lines()
        .filter_map(|line| line.split('\t').next())
        .map(fold_name)
        .collect()
});

fn given(fake: &str) -> bool {
    let folded = fold_name(fake);
    DRAWN.contains(&folded) || given_name_gender(&folded).is_some()
}

/// Words of a title, which alone name nobody.
const TITLES: [&str; 8] = ["m", "mm", "mme", "mlle", "me", "maître", "dr", "pr"];

fn names(category: Category) -> bool {
    matches!(
        category,
        Category::Person | Category::Organization | Category::Location
    )
}

/// How an answer may have altered a name: its surname or given name alone, an
/// initial, a plural.
fn altered(pseudonym: &str, category: Category, original: &str) -> Vec<(String, String)> {
    let mut found = vec![(pseudonym.to_owned(), original.to_owned())];
    let words: Vec<&str> = pseudonym.split_whitespace().collect();
    let real: Vec<&str> = original.split_whitespace().collect();
    if category == Category::Person && words.len() > 1 {
        let named = |word: &str| {
            word.chars().count() > 2 && !TITLES.contains(&word.to_lowercase().as_str())
        };
        for (at, word) in words.iter().enumerate() {
            if named(word) {
                let value = (words.len() == real.len()).then(|| real[at]);
                let value = value.or_else(|| real.last().copied()).unwrap_or(original);
                found.push(((*word).to_owned(), value.to_owned()));
            }
        }
        if let (Some(first), Some(initial), true) = (
            words[0].chars().next(),
            real.first().and_then(|w| w.chars().next()),
            named(words[0]) && words.len() == real.len(),
        ) {
            found.push((
                format!("{first}. {}", words[1..].join(" ")),
                format!("{initial}. {}", real[1..].join(" ")),
            ));
        }
    }
    let plurals: Vec<_> = found
        .iter()
        .filter(|(form, _)| !form.ends_with(['s', 'x', 'z']))
        .map(|(form, value)| (format!("{form}s"), value.clone()))
        .collect();
    found.extend(plurals);
    found
}

/// Every letter is a capital, and there are several.
fn in_capitals(written: &str) -> bool {
    let mut letters = written.chars().filter(|c| c.is_alphabetic());
    letters.clone().count() > 1 && letters.all(char::is_uppercase)
}

/// Longest first: a longer writing takes the place of the shorter ones it
/// holds, so that no name is restored by halves. A doubtful one only replaces
/// what is restored when it is surer than a close writing.
fn merge(result: &mut RestorePlaces, place: RestorePlace, doubt: bool) {
    let overlap = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
    let holds = |a: &Range<usize>, b: &Range<usize>| a.start <= b.start && b.end <= a.end;
    let range = place.range.clone();
    let fits = !result
        .places
        .iter()
        .any(|p| overlap(&p.range, &range) && (p.range == range || !holds(&range, &p.range)))
        && !result
            .removed
            .iter()
            .chain(result.doubtful.iter().map(|p| &p.range))
            .any(|r| overlap(r, &range));
    if !fits {
        return;
    }
    if doubt {
        result.doubtful.push(place);
    } else {
        result.places.retain(|p| !overlap(&p.range, &range));
        result.places.push(place);
    }
}

/// The lines of a value which holds several, each alone and all joined by a
/// mark an answer may put between them.
fn parts(pseudonym: &str, original: &str) -> Vec<(String, String)> {
    let lines = |value: &str| -> Vec<String> {
        value
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (fake, real) = (lines(pseudonym), lines(original));
    if fake.len() < 2 {
        return Vec::new();
    }
    let mut found: Vec<(String, String)> = [", ", " - ", " \u{2013} ", "; ", " / "]
        .iter()
        .map(|mark| (fake.join(mark), real.join(mark)))
        .collect();
    for (at, line) in fake.iter().enumerate() {
        // A single short word is found everywhere.
        if line.contains(char::is_whitespace) || line.chars().any(|c| c.is_ascii_digit()) {
            let value = if fake.len() == real.len() {
                real[at].clone()
            } else {
                real.join(", ")
            };
            found.push((line.clone(), value));
        }
    }
    found
}

/// The search of one dictionary, compiled once for all the texts of a document.
pub struct RestoreSearch<'a> {
    dictionary: &'a Dictionary,
    matcher: Option<&'a AhoCorasick>,
    reflowed: Reflowed,
    unescaped: Option<Unescaped>,
    typography: Forms,
    /// Names written in capitals.
    capitals: Forms,
    values: Values,
    /// The lines of a value of several lines, alone or joined by a mark.
    parts: Forms,
    close: Forms,
}

impl<'a> RestoreSearch<'a> {
    pub(super) fn new(
        dictionary: &'a Dictionary,
        matcher: Option<&'a AhoCorasick>,
        markdown: bool,
    ) -> Self {
        let real: BTreeSet<String> = dictionary
            .reverse
            .values()
            .chain(dictionary.forward.keys())
            .chain(dictionary.values.keys())
            .map(|(_, original)| original.clone())
            .collect();
        let written: Vec<(String, Category, String)> = dictionary
            .reverse
            .iter()
            .map(|(pseudonym, (category, original))| {
                (pseudonym.clone(), *category, original.clone())
            })
            .chain(
                reflow::forms(dictionary)
                    .into_iter()
                    .map(|(form, joined)| (form, joined.category, joined.original)),
            )
            .collect();
        let close = written
            .iter()
            .filter(|(_, category, _)| names(*category))
            .flat_map(|(pseudonym, category, original)| {
                altered(pseudonym, *category, original)
                    .into_iter()
                    .map(move |(form, value)| (form, *category, value))
            });
        let close = Forms::new(loose, close, &real);
        let capitals = written
            .iter()
            .filter(|(_, category, _)| names(*category))
            .map(|(pseudonym, category, original)| {
                (pseudonym.clone(), *category, original.to_uppercase())
            });
        let capitals = Forms::new(loose, capitals, &real);
        let parts = written.iter().flat_map(|(pseudonym, category, original)| {
            parts(pseudonym, original)
                .into_iter()
                .map(move |(form, value)| (form, *category, value))
        });
        let parts = Forms::new(typography, parts, &real);
        Self {
            dictionary,
            matcher,
            reflowed: Reflowed::new(dictionary),
            unescaped: markdown.then(|| Unescaped::new(dictionary)),
            typography: Forms::new(typography, written, &real),
            capitals,
            values: Values::new(dictionary),
            parts,
            close,
        }
    }

    /// "G. Bastin", where "G." begins a given name of the dictionary: the
    /// initial is the real one's.
    fn initials(&self, input: &str, result: &RestorePlaces) -> Vec<RestorePlace> {
        result
            .places
            .iter()
            .chain(&result.doubtful)
            .filter(|p| p.category == Category::Person)
            .filter_map(|p| {
                let before = input[..p.range.start].trim_end_matches([' ', '\u{a0}', '\u{202f}']);
                let before = before.strip_suffix('.')?;
                let initial = before.chars().next_back().filter(|c| c.is_uppercase())?;
                let start = before.len() - initial.len_utf8();
                if input[..start].ends_with(char::is_alphanumeric) {
                    return None;
                }
                // Every real initial one of these given names may stand for.
                let reals: BTreeSet<char> = self
                    .dictionary
                    .reverse
                    .iter()
                    .filter(|(fake, (category, _))| {
                        *category == Category::Person
                            && !fake.contains(char::is_whitespace)
                            && fake.starts_with(initial)
                            && given(fake)
                    })
                    .filter_map(|(_, (_, original))| original.chars().next())
                    .collect();
                if reals.len() < 2 && reals.contains(&initial) {
                    return None;
                }
                let gap = &input[start + initial.len_utf8()..p.range.start];
                let mut values = reals
                    .into_iter()
                    .map(|real| format!("{real}{gap}{}", p.original));
                let original = values.next()?;
                Some(RestorePlace {
                    range: start..p.range.end,
                    source: original.clone(),
                    original,
                    others: values.collect(),
                    category: Category::Person,
                })
            })
            .collect()
    }

    pub fn find(&self, input: &str) -> RestorePlaces {
        let (found, removed): (Vec<Found<'_>>, _) = match &self.unescaped {
            Some(unescaped) => found_markdown(
                input,
                self.dictionary,
                self.matcher,
                &self.reflowed,
                unescaped,
            ),
            None => (
                super::found_reflowed(input, self.dictionary, self.matcher, &self.reflowed),
                Vec::new(),
            ),
        };
        let mut result = RestorePlaces {
            places: found
                .into_iter()
                .map(|f| RestorePlace {
                    range: f.start..f.end,
                    source: f.original.clone().into_owned(),
                    original: f.original.into_owned(),
                    others: Vec::new(),
                    category: f.category,
                })
                .collect(),
            // Of what our copy added, a document only loses the backticks.
            removed: removed
                .into_iter()
                .flat_map(|cut| {
                    input[cut.clone()]
                        .match_indices('`')
                        .map(move |(at, mark)| cut.start + at..cut.start + at + mark.len())
                        .collect::<Vec<_>>()
                })
                .collect(),
            doubtful: Vec::new(),
        };
        // A Markdown writing is undone before the typography is set aside.
        let view = self.unescaped.is_some().then(|| View::new(input));
        let search = |forms: &Forms| match &view {
            Some(view) => forms.find(&view.text, |range| view.source(range)),
            None => forms.find(input, |range| range),
        };
        for (place, doubt) in search(&self.typography) {
            merge(&mut result, place, doubt);
        }
        for (place, doubt) in search(&self.capitals) {
            if in_capitals(&input[place.range.clone()]) {
                merge(&mut result, place, doubt);
            }
        }
        for (place, doubt) in self.values.find(input) {
            merge(&mut result, place, doubt);
        }
        for (place, _) in search(&self.parts) {
            if input[place.range.clone()] != place.original {
                merge(&mut result, place, true);
            }
        }
        // A close writing only proposes: what is restored inside it stays so
        // until the user takes the longer one.
        for (mut place, _) in search(&self.close) {
            let written = &input[place.range.clone()];
            // A real value is not a mistake, and a name starts with a capital.
            if written.starts_with(char::is_uppercase) && written != place.original {
                if in_capitals(written) {
                    place.original = place.original.to_uppercase();
                }
                merge(&mut result, place, true);
            }
        }
        for place in self.initials(input, &result) {
            merge(&mut result, place, true);
        }
        result.places.sort_by_key(|p| p.range.start);
        result.doubtful.sort_by_key(|p| p.range.start);
        result
    }
}
