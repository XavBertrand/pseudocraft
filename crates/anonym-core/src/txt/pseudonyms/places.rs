//! Where the replacements of a text stand, for a document edited in place.
//!
//! What is restored is what pasted text restores, found by the same code. Three
//! things are added, which text restoration does not read: a space which does
//! not break or a curly apostrophe stands for the plain one, a name is read
//! after a common noun and a hyphen, and a writing only close to a replacement
//! is reported for the user to decide.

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
    /// Of a writing the user decides on: what is known to stand for what, a
    /// replacement and its real value.
    pub links: Vec<(String, String)>,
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
pub(super) struct Folded {
    pub(super) text: String,
    from: Vec<usize>,
    to: Vec<usize>,
}

impl Folded {
    pub(super) fn new(text: &str, fold: fn(char) -> char) -> Self {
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

    pub(super) fn source(&self, found: Range<usize>) -> Range<usize> {
        self.from[found.start]..self.to[found.end - 1]
    }
}

/// Word and writing assistants change one apostrophe for another: they all
/// stand for the plain one.
pub(super) fn apostrophe(c: char) -> char {
    match c {
        '\u{2019}' | '\u{2018}' | '\u{2bc}' => '\'',
        c => c,
    }
}

/// What Word and a writing assistant put for a plain character.
fn typography(c: char) -> char {
    match c {
        '\u{a0}' | '\u{202f}' | '\u{2007}' => ' ',
        '\u{2011}' => '-',
        c => apostrophe(c),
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

/// "un échange voisin-Odette": a hyphen joins the name to a word without a
/// capital, which is no part of it. "Boulogne-sur-Mer" stays one name.
fn after_common_noun(text: &str, range: &Range<usize>) -> bool {
    let hyphen = |c: char| matches!(c, '-' | '\u{2010}' | '\u{2011}');
    let Some(before) = text[..range.start].strip_suffix(hyphen) else {
        return false;
    };
    let word = before
        .rsplit(|c: char| !c.is_alphanumeric() && !hyphen(c))
        .next()
        .unwrap_or_default();
    word.ends_with(char::is_alphabetic)
        && word.chars().all(|c| c.is_lowercase() || hyphen(c))
        && text[range.start..].starts_with(char::is_uppercase)
        && restoration_boundary(&text[range.start..], 0, range.len())
}

/// Forms searched in a folded text. A form standing for two values, or written
/// like a real one, is only ever doubtful.
struct Form {
    form: String,
    category: Category,
    value: String,
    /// The mapping it comes from.
    link: (String, String),
    /// Written exactly so, it needs no question. Only read by `close`.
    exact: bool,
}

struct Forms {
    found: Vec<(RestorePlace, bool)>,
    /// The exact spellings which need no question, typography set aside.
    exact: BTreeSet<String>,
    matcher: Option<AhoCorasick>,
    fold: fn(char) -> char,
}

impl Forms {
    fn new(
        fold: fn(char) -> char,
        written: impl IntoIterator<Item = Form>,
        real: &BTreeSet<String>,
    ) -> Self {
        let folded = |value: &str| Folded::new(value, fold).text;
        let real: BTreeSet<String> = real.iter().map(|value| folded(value)).collect();
        let mut forms = BTreeMap::<String, (RestorePlace, bool)>::new();
        let mut exact = BTreeSet::new();
        for written in written {
            let Form {
                category,
                value: original,
                link,
                ..
            } = written;
            if written.exact {
                exact.insert(Folded::new(&written.form, typography).text);
            }
            let form = folded(&written.form);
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
                links: vec![link],
            };
            forms
                .entry(form)
                .and_modify(|known| {
                    known.1 |= known.0.original != place.original;
                    if !known.0.links.contains(&place.links[0]) {
                        known.0.links.push(place.links[0].clone());
                    }
                })
                .or_insert((place, doubt));
        }
        let (names, found): (Vec<_>, Vec<_>) = forms.into_iter().unzip();
        let matcher = AhoCorasick::new(&names).ok();
        Self {
            found,
            exact,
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
            .filter(|m| {
                restoration_boundary(&folded.text, m.start(), m.end())
                    || after_common_noun(text, &folded.source(m.start()..m.end()))
            })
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
/// The last member says the writing is the whole value, its lines answering one
/// for one, and so needs no question.
fn parts(pseudonym: &str, original: &str) -> Vec<(String, String, bool)> {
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
    let paired = fake.len() == real.len();
    let mut found: Vec<(String, String, bool)> = [", ", " - ", " \u{2013} ", "; ", " / "]
        .iter()
        .map(|mark| (fake.join(mark), real.join(mark), paired))
        .collect();
    for (at, line) in fake.iter().enumerate() {
        // A single short word is found everywhere.
        if line.contains(char::is_whitespace) || line.chars().any(|c| c.is_ascii_digit()) {
            let value = if paired {
                real[at].clone()
            } else {
                real.join(", ")
            };
            found.push((line.clone(), value, false));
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
        let form = |form: String, category, value: String, exact, from: (&str, &str)| Form {
            form,
            category,
            value,
            link: (from.0.to_owned(), from.1.to_owned()),
            exact,
        };
        let close = written
            .iter()
            .filter(|(_, category, _)| names(*category))
            .flat_map(|(pseudonym, category, original)| {
                altered(pseudonym, *category, original)
                    .into_iter()
                    .map(move |(written, value)| {
                        form(written, *category, value, false, (pseudonym, original))
                    })
            });
        let close = Forms::new(loose, close, &real);
        let capitals = written
            .iter()
            .filter(|(_, category, _)| names(*category))
            .map(|(pseudonym, category, original)| {
                let value = original.to_uppercase();
                form(
                    pseudonym.clone(),
                    *category,
                    value,
                    false,
                    (pseudonym, original),
                )
            });
        let capitals = Forms::new(loose, capitals, &real);
        let parts = written.iter().flat_map(|(pseudonym, category, original)| {
            parts(pseudonym, original)
                .into_iter()
                .map(move |(written, value, exact)| {
                    form(written, *category, value, exact, (pseudonym, original))
                })
        });
        let parts = Forms::new(typography, parts, &real);
        Self {
            dictionary,
            matcher,
            reflowed: Reflowed::new(dictionary),
            unescaped: markdown.then(|| Unescaped::new(dictionary)),
            typography: Forms::new(
                typography,
                written.iter().map(|(pseudonym, category, original)| {
                    let from = (pseudonym.as_str(), original.as_str());
                    form(pseudonym.clone(), *category, original.clone(), false, from)
                }),
                &real,
            ),
            capitals,
            values: Values::new(dictionary),
            parts,
            close,
        }
    }

    /// Every writing which shows that a replacement was left: the whole of it,
    /// and each word of a name, so that a name restored by half is told. A
    /// word which a real value also holds says nothing. A date may be anyone's.
    pub fn marks(&self) -> Vec<String> {
        let words = |value: &str| -> Vec<String> {
            value
                .split(|c: char| !c.is_alphanumeric() && c != '-' && apostrophe(c) != '\'')
                .filter(|word| !word.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let real: BTreeSet<String> = self
            .dictionary
            .reverse
            .values()
            .flat_map(|(_, original)| words(&fold_name(original)))
            .collect();
        let mut marks = BTreeSet::new();
        for (pseudonym, (category, _)) in &self.dictionary.reverse {
            if *category == Category::Date {
                continue;
            }
            for line in pseudonym.lines().map(str::trim) {
                if names(*category) || line.chars().count() >= 5 {
                    marks.insert(line.to_owned());
                }
                if !names(*category) {
                    continue;
                }
                marks.extend(words(line).into_iter().filter(|word| {
                    let folded = fold_name(word);
                    word.chars().count() > 2
                        && word.starts_with(char::is_uppercase)
                        && !TITLES.contains(&folded.as_str())
                        && !real.contains(&folded)
                }));
            }
        }
        marks.into_iter().collect()
    }

    /// The replacements written side by side with `name`, on either side.
    fn partners(&self, name: &str) -> BTreeSet<&str> {
        let name = fold_name(name);
        self.dictionary
            .pairs
            .iter()
            .flatten()
            .filter_map(|(one, other)| {
                if fold_name(one) == name {
                    Some(other.as_str())
                } else {
                    (fold_name(other) == name).then_some(one.as_str())
                }
            })
            .collect()
    }

    /// The real value of a replacement, as written or in capitals.
    fn real(&self, pseudonym: &str) -> Option<&str> {
        self.dictionary
            .reverse
            .get(pseudonym)
            .map(|(_, original)| original.as_str())
    }

    /// `links` as the user can read them: a single name with those written
    /// beside it, "Demba Ducrocq" for "Tibor Quellanec".
    fn known(&self, links: &[(String, String)]) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for (fake, real) in links {
            let beside: Vec<_> = self
                .partners(fake)
                .into_iter()
                .filter_map(|other| Some((other, self.real(other)?)))
                .collect();
            if beside.is_empty() {
                found.push((fake.clone(), real.clone()));
            }
            for (other, value) in beside {
                let first = self
                    .dictionary
                    .pairs
                    .iter()
                    .flatten()
                    .any(|(one, two)| one == other && fold_name(two) == fold_name(fake));
                found.push(if first {
                    (format!("{other} {fake}"), format!("{value} {real}"))
                } else {
                    (format!("{fake} {other}"), format!("{real} {value}"))
                });
            }
        }
        found.sort();
        found.dedup();
        found
    }

    /// The given names which the initial `letter` may stand for beside
    /// `surname`, each with whether the dossier wrote the two together, and
    /// whether every link since the dossier began is known.
    fn given_beside(&self, letter: char, surname: &str) -> (Vec<(&str, &str, bool)>, bool) {
        let givens = || {
            self.dictionary
                .reverse
                .iter()
                .filter(move |(fake, (category, _))| {
                    *category == Category::Person
                        && !fake.contains(char::is_whitespace)
                        && fake.starts_with(letter)
                        && given(fake)
                })
                .map(|(fake, (_, original))| (fake.as_str(), original.as_str()))
        };
        let partners = self.partners(surname);
        let mut known: Vec<(&str, &str, bool)> = givens()
            .filter(|(fake, _)| partners.iter().any(|p| p == fake))
            .map(|(fake, original)| (fake, original, true))
            .collect();
        // A whole name of two words says it too.
        let surname = fold_name(surname);
        let whole: Vec<(&str, &str, bool)> = self
            .dictionary
            .reverse
            .iter()
            .filter_map(|(fake, (category, original))| {
                let words: Vec<&str> = fake.split_whitespace().collect();
                let real: Vec<&str> = original.split_whitespace().collect();
                (*category == Category::Person
                    && words.len() == 2
                    && real.len() == 2
                    && words[0].starts_with(letter)
                    && given(words[0])
                    && fold_name(words[1]) == surname)
                    .then(|| (words[0], real[0], true))
            })
            .collect();
        known.extend(whole);
        // Without every link since the dossier began, nothing is sure.
        let complete = self.dictionary.pairs.is_some();
        if !complete || known.is_empty() {
            return (givens().map(|(f, o)| (f, o, false)).collect(), complete);
        }
        // A given name the dossier never wrote beside any name may be this
        // person's too: written alone, "Nom, Prénom" or in another cell.
        let initials: BTreeSet<Option<char>> = known
            .iter()
            .map(|(_, original, _)| original.chars().next())
            .collect();
        let elsewhere = |fake: &str| {
            !self.partners(fake).is_empty()
                || self.dictionary.reverse.keys().any(|whole| {
                    let mut words = whole.split_whitespace();
                    words.next() == Some(fake) && words.next().is_some()
                })
        };
        let unplaced: Vec<_> = givens()
            .filter(|(fake, original)| {
                !initials.contains(&original.chars().next()) && !elsewhere(fake)
            })
            .map(|(fake, original)| (fake, original, false))
            .collect();
        known.extend(unplaced);
        (known, complete)
    }

    /// "G. Bastin", where "G." begins a given name of the dictionary: the
    /// initial is the real one's. It needs no question when the surname stands
    /// for one value and the given names beside it all give the same initial.
    fn initials(&self, input: &str, result: &RestorePlaces) -> Vec<(RestorePlace, bool)> {
        let sure = result.places.iter().map(|p| (p, true));
        sure.chain(result.doubtful.iter().map(|p| (p, false)))
            .filter(|(p, _)| p.category == Category::Person)
            .filter_map(|(p, surname_sure)| {
                let before = input[..p.range.start].trim_end_matches([' ', '\u{a0}', '\u{202f}']);
                let before = before.strip_suffix('.')?;
                let letter = before.chars().next_back().filter(|c| c.is_uppercase())?;
                let start = before.len() - letter.len_utf8();
                if input[..start].ends_with(char::is_alphanumeric) {
                    return None;
                }
                let surname = &input[p.range.clone()];
                let (names, complete) = self.given_beside(letter, surname);
                // Every real initial one of these given names may stand for.
                let reals: BTreeSet<char> = names
                    .iter()
                    .filter_map(|(_, original, _)| original.chars().next())
                    .collect();
                if reals.len() < 2 && reals.contains(&letter) {
                    return None;
                }
                let gap = &input[start + letter.len_utf8()..p.range.start];
                let mut values = reals
                    .into_iter()
                    .map(|real| format!("{real}{gap}{}", p.original));
                let original = values.next()?;
                let others: Vec<String> = values.collect();
                let linked = names.iter().all(|&(.., together)| together);
                let doubt = !(complete
                    && linked
                    && surname_sure
                    && others.is_empty()
                    && p.others.is_empty());
                let links = names
                    .iter()
                    .flat_map(|&(fake, real, together)| {
                        if together {
                            vec![(
                                format!("{fake} {surname}"),
                                format!("{real} {}", p.original),
                            )]
                        } else {
                            vec![
                                (fake.to_owned(), real.to_owned()),
                                (surname.to_owned(), p.original.clone()),
                            ]
                        }
                    })
                    .collect();
                let place = RestorePlace {
                    range: start..p.range.end,
                    source: original.clone(),
                    original,
                    others,
                    category: Category::Person,
                    links,
                };
                Some((place, doubt))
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
                    links: Vec::new(),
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
        // A value whose lines are written apart or joined is sure; one line
        // alone is asked.
        for (place, doubt) in search(&self.parts) {
            let written = &input[place.range.clone()];
            if written != place.original {
                let written = Folded::new(written, typography).text;
                let doubt = doubt || !self.parts.exact.contains(&written);
                merge(&mut result, place, doubt);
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
        for (place, doubt) in self.initials(input, &result) {
            merge(&mut result, place, doubt);
        }
        result.places.sort_by_key(|p| p.range.start);
        result.doubtful.sort_by_key(|p| p.range.start);
        for place in &mut result.places {
            place.links.clear();
        }
        for place in &mut result.doubtful {
            place.links = self.known(&place.links);
        }
        result
    }
}
