//! The words of a message, compared with what the case already replaces.
use super::cues::{before, never_asked, pronoun_not_title, stands_as_a_name};
use super::inside::{Held, address, held};
use super::values::{Values, sealed};
use super::*;

/// One word of the text.
#[derive(Clone, Copy)]
pub(super) struct Word {
    pub start: usize,
    pub end: usize,
}

pub(super) fn words(text: &str) -> Vec<Word> {
    let mut found = Vec::new();
    let mut start = None;
    for (at, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        let inside = c.is_alphanumeric() || unicode_normalization::char::is_combining_mark(c);
        match start {
            None if inside => start = Some(at),
            Some(from) if !inside => {
                found.push(Word {
                    start: from,
                    end: at,
                });
                start = None;
            }
            _ => {}
        }
    }
    found
}

/// Lowercase without accents: how two writings of one name are compared.
pub(super) fn fold(word: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    word.nfd()
        .filter(|&c| !unicode_normalization::char::is_combining_mark(c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn lower_initial(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_lowercase)
}

/// Written as the case writes it, or all in capitals.
fn shouted_as(typed: &str, known: &str) -> bool {
    typed == known
        || !typed.chars().any(char::is_lowercase) && typed.to_lowercase() == known.to_lowercase()
}

fn title_case(word: &str) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    first
        .to_uppercase()
        .chain(chars.flat_map(char::to_lowercase))
        .collect()
}

/// A word which says nothing of a person when written in small letters.
fn ordinary(word: &str) -> bool {
    let key = word.to_lowercase();
    lexicon::is_common_word(&key)
        || lexicon::is_function_word(&key)
        || lexicon::is_legal_stopword(&key)
        || lexicon::is_particle(&key)
        || lexicon::is_civil_title(&key)
}

/// Everyday words which the list of given names also holds. Asking about
/// each of them would bury the real questions.
const EVERYDAY: &str = "aima aimable aime aimé aimée alias alla amande amante ambre amen amer ami amour an ana \
    ange anges arcade argentine art ascension atlas augure automne avril azur bambou barbe belle bi bienvenu \
    bienvenue blanche bonheur bonne boubou brune bulle buse béni candide cannelle cassis cerise chance chine \
    cire clair colline conception consolation constance constant corail court cris cristal céleste dauphine \
    destinée diamant dine diva divin divine don donne duc dune délia désiré désirée engin esprit espérance \
    fauve fiacre fleur fleurette flore florin fortune franc fructueux félicité gala gentil germain gloire \
    gorge gracieuse gui harmonie hermine honore honoré imam incarnation innocent innocente iris islam jade \
    janvier jasmin jazz jersey job juste lady laid laissa lance largo lester leu li lie liesse lilas lin \
    line lissa lois long loua louange loue loup lourdes louve love lune lys magnolia mai malle manille \
    manuel manuelle mari marin marina marine mark martial mat mats mauve merveille messie miles mimi mine \
    miracle mirette moche modeste modestie myrtille médina mélodie nada natale neige nova néo octave océan \
    ode olive opale opaline oracle ours pacifique papa pape parfait parfaite paris patience patient pelage \
    perle pervenche pie placide plume pomme primo prince princesse promesse prudence prudent prune prunelle \
    précieuse précieux purification racine raid rais rameaux rares ravi reine remise rime rimes rital \
    river rock roman romance rosaire rosette rubis sali salle samba sana saphir saule sauveur semi sierra \
    sire sol soleil sondes stone sublime sultan sultane tais tata timon trésor tuba urbain vanille venant \
    victoire viola violette vital vu yu éden émeraude";

/// A given name written in small letters, worth a question.
fn given_name(word: &str) -> bool {
    let key = word.to_lowercase();
    lexicon::female_share(&key).is_some() && !EVERYDAY.split_whitespace().any(|w| w == key)
}

fn civil_title(word: &str) -> bool {
    let key = word.to_lowercase();
    lexicon::is_civil_title(&key) || lexicon::is_civil_title(&format!("{key}."))
}

/// One letter changed, added, dropped, or two swapped.
fn one_apart(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    if long.len() - short.len() > 1 || a == b {
        return false;
    }
    let same = short.iter().zip(long).take_while(|(x, y)| x == y).count();
    if short.len() < long.len() {
        return short[same..] == long[same + 1..];
    }
    short[same + 1..] == long[same + 1..]
        || same + 1 < short.len()
            && short[same] == long[same + 1]
            && short[same + 1] == long[same]
            && short[same + 2..] == long[same + 2..]
}

/// Doubled letters and a silent ending: "Quermelle" for "Quermel".
fn sounds_alike(a: &str, b: &str) -> bool {
    let bare = |word: &str| {
        let mut letters: Vec<char> = word.chars().collect();
        letters.dedup();
        while letters.len() > 4 && matches!(letters.last(), Some('e' | 's')) {
            letters.pop();
        }
        letters
    };
    a != b && bare(a) == bare(b)
}

fn almost(a: &str, b: &str) -> bool {
    one_apart(a, b) || sounds_alike(a, b)
}

/// What the case replaces, by folded words.
#[derive(Default)]
struct Known {
    /// Single words of people's names, with the writing to read them as.
    people: BTreeMap<String, String>,
    /// The names of one letter, as in "Mme D.": read after a title only.
    initials: BTreeSet<String>,
    /// Everything else the case replaces.
    values: Values,
}

impl Known {
    fn new(dictionary: &TxtSession) -> Self {
        let mut known = Self::default();
        for mapping in dictionary.mappings() {
            let original = mapping.original;
            match mapping.category {
                Category::Person => {
                    for word in words(&original) {
                        let written = &original[word.start..word.end];
                        if written.chars().count() < 2 {
                            if written.chars().all(char::is_uppercase) {
                                known.initials.insert(written.to_owned());
                            }
                            continue;
                        }
                        if ordinary_particle(written) {
                            continue;
                        }
                        // "DUPONT" and "dupont" are read as "Dupont".
                        let shouted = written.chars().all(|c| !c.is_lowercase());
                        let written = if shouted || lower_initial(written) {
                            title_case(written)
                        } else {
                            written.to_owned()
                        };
                        let entry = known.people.entry(fold(&written));
                        let entry = entry.or_insert_with(|| written.clone());
                        // The accented writing is the fuller one.
                        if written.len() > entry.len() {
                            *entry = written;
                        }
                    }
                }
                category => known.values.add(&original, category),
            }
        }
        known.values.sort();
        known
    }
}

fn ordinary_particle(word: &str) -> bool {
    let key = word.to_lowercase();
    lexicon::is_particle(&key) || civil_title(word) || lexicon::is_function_word(&key)
}

/// One stretch of the typed text which is read differently, or must be hidden.
struct Edit {
    start: usize,
    end: usize,
    written: String,
    /// Set when it must be replaced in the copy.
    must: Option<Category>,
}

struct Reading<'a> {
    text: &'a str,
    known: Known,
    answers: BTreeMap<&'a str, bool>,
    edits: Vec<Edit>,
    /// Mails, web addresses and file names.
    sealed: Vec<ByteSpan>,
    /// Stretches already asked about as a whole.
    asked: Vec<ByteSpan>,
    questions: Vec<MessageQuestion>,
}

impl Reading<'_> {
    fn free(&self, start: usize, end: usize) -> bool {
        self.edits.iter().all(|e| end <= e.start || e.end <= start)
    }

    /// Inside a mail or a file name, and not the whole of it.
    fn inside_sealed(&self, start: usize, end: usize) -> bool {
        self.sealed
            .iter()
            .any(|s| s.start <= start && end <= s.end && end - start < s.end - s.start)
    }

    /// The answer to a question, or the question, asked once per writing.
    fn ask(&mut self, kind: &'static str, typed: &str, known: Option<&str>) -> Option<bool> {
        let id = format!("{kind}:{}", typed.to_lowercase());
        if let Some(&yes) = self.answers.get(id.as_str()) {
            return Some(yes);
        }
        if !self.questions.iter().any(|q| q.id == id) {
            self.questions.push(MessageQuestion {
                id,
                kind,
                typed: typed.to_owned(),
                known: known.map(str::to_owned),
            });
        }
        None
    }

    fn keep(&mut self, start: usize, end: usize, written: String, must: Option<Category>) {
        self.edits.push(Edit {
            start,
            end,
            written,
            must,
        });
    }
}

pub(super) fn read(dictionary: &TxtSession, text: &str, answers: &[MessageAnswer]) -> Message {
    let mut reading = Reading {
        text,
        known: Known::new(dictionary),
        answers: answers.iter().map(|a| (a.id.as_str(), a.yes)).collect(),
        edits: Vec::new(),
        sealed: sealed(text),
        asked: Vec::new(),
        questions: Vec::new(),
    };
    let kept = typed_replacements(dictionary, &mut reading);
    let all = words(text);
    literal_values(&mut reading);
    dates_and_numbers(&mut reading, &all);
    known_values(&mut reading, &all);
    plurals(&mut reading, &all);
    streets(&mut reading, &all);
    people_and_doubts(&mut reading, &all);
    let mut inside = held_inside(&mut reading);

    let Reading {
        mut edits,
        sealed,
        questions,
        ..
    } = reading;
    edits.sort_by_key(|e| e.start);
    let mut out = Zeroizing::new(String::with_capacity(text.len()));
    let mut must = Vec::new();
    let mut end = 0;
    // Where the sealed stretches stand once rewritten: nothing is inside them.
    for held in &mut inside {
        let shift: isize = edits
            .iter()
            .filter(|e| e.end <= held.span.start)
            .map(|e| e.written.len() as isize - (e.end - e.start) as isize)
            .sum();
        let length = held.span.end - held.span.start;
        held.span.start = held.span.start.saturating_add_signed(shift);
        held.span.end = held.span.start + length;
    }
    for edit in edits {
        out.push_str(&text[end..edit.start]);
        let start = out.len();
        out.push_str(&edit.written);
        if let Some(category) = edit.must {
            must.push((
                ByteSpan {
                    start,
                    end: out.len(),
                },
                category,
            ));
        }
        end = edit.end;
    }
    out.push_str(&text[end..]);
    // Asked above, or already declined there.
    let settled = questions
        .iter()
        .map(|q| q.typed.to_lowercase())
        .chain(never_asked(text))
        .chain(only_sealed(text, &sealed))
        .chain(
            answers
                .iter()
                .filter(|a| !a.yes)
                .filter_map(|a| a.id.strip_prefix("lower:").map(str::to_owned)),
        )
        .collect();
    Message {
        settled,
        text: out,
        questions,
        kept,
        must,
        held: inside,
    }
}

/// A replacement of the case typed or pasted back stands for its real value.
fn typed_replacements(dictionary: &TxtSession, reading: &mut Reading) -> Vec<String> {
    let text = reading.text;
    let restored = dictionary.restore_pasted(text);
    let mut kept = BTreeSet::new();
    // Where each found replacement stands in the typed text.
    let mut from = 0;
    let found: Vec<_> = restored
        .segments
        .iter()
        .filter_map(|segment| {
            let typed = match (&segment.original_pseudonym, segment.is_restored) {
                (Some(pseudonym), true) => pseudonym.as_str(),
                _ => segment.text.as_str(),
            };
            let at = from + text[from..].find(typed)?;
            from = at + typed.len();
            segment
                .is_restored
                .then(|| (at, from, segment.text.clone(), segment.category))
        })
        .collect();
    for (start, end, real, category) in found {
        let typed = &text[start..end];
        let category = category.unwrap_or(Category::SensitiveData);
        if reading.inside_sealed(start, end) {
            continue;
        }
        // "Paul Aury", with a first name which is not of this case: maybe a
        // real person of that name.
        let other = category == Category::Person && {
            let before = text[..start].trim_end_matches([' ', '\u{a0}', '-']);
            let previous = words(before).last().copied();
            previous.is_some_and(|w| {
                let word = &before[w.start..w.end];
                w.end == before.len()
                    && !lower_initial(word)
                    && given_name(word)
                    && !reading.known.people.contains_key(&fold(word))
                    && !restored
                        .segments
                        .iter()
                        .any(|s| s.original_pseudonym.as_deref() == Some(word))
            })
        };
        if other && reading.ask("taken", typed, Some(&real)) != Some(true) {
            // Someone else: the word is hidden under a replacement of its own.
            let must = reading
                .answers
                .contains_key(format!("taken:{}", typed.to_lowercase()).as_str())
                .then_some(Category::Person);
            reading.keep(start, end, typed.to_owned(), must);
            continue;
        }
        kept.insert(typed.to_owned());
        reading.keep(start, end, real, Some(category));
    }
    kept.into_iter().collect()
}

/// Writes `original` where the user typed it otherwise.
fn replace_known(
    reading: &mut Reading,
    start: usize,
    end: usize,
    original: &str,
    category: Category,
) {
    let typed = &reading.text[start..end];
    let written = if shouted_as(typed, original) {
        typed.to_owned()
    } else {
        original.to_owned()
    };
    reading.keep(start, end, written, Some(category));
}

/// Mails and accounts, whatever their capitals.
fn literal_values(reading: &mut Reading) {
    let text = reading.text;
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    for value in reading.known.values.literals() {
        for (start, hit) in lower.match_indices(&value.original.to_ascii_lowercase()) {
            let end = start + hit.len();
            let word = |c: char| c.is_alphanumeric();
            if !text[..start].ends_with(word) && !text[end..].starts_with(word) {
                found.push((start, end, value.original.clone(), value.category));
            }
        }
    }
    for (start, end, original, category) in found {
        if reading.free(start, end) {
            reading.keep(start, end, original, Some(category));
        }
    }
}

fn dates_and_numbers(reading: &mut Reading, all: &[Word]) {
    let text = reading.text;
    let values = std::mem::take(&mut reading.known.values);
    // A full year or a long number is sure; the rest is asked.
    let dates = values.dates_in(text, all);
    let numbers = values.numbers_in(text, all);
    let found = dates
        .into_iter()
        .map(|(start, end, full, value)| (start, end, !full, value))
        .chain(numbers);
    for (start, end, doubt, value) in found {
        if !reading.free(start, end) || reading.inside_sealed(start, end) {
            continue;
        }
        if doubt && reading.ask("near", &text[start..end], Some(&value.original)) != Some(true) {
            continue;
        }
        // The case's own writing gets the case's own replacement.
        reading.keep(start, end, value.original.clone(), Some(value.category));
    }
    reading.known.values = values;
}

/// Places, organizations, addresses and hidden words, however they are typed.
fn known_values(reading: &mut Reading, all: &[Word]) {
    let text = reading.text;
    let folded: Vec<String> = all.iter().map(|w| fold(&text[w.start..w.end])).collect();
    let values = std::mem::take(&mut reading.known.values);
    for (parts, original, category) in &values.words {
        for at in 0..(all.len() + 1).saturating_sub(parts.len()) {
            if folded[at..at + parts.len()] != parts[..] {
                continue;
            }
            let (start, end) = (all[at].start, all[at + parts.len() - 1].end);
            if !reading.free(start, end) || reading.inside_sealed(start, end) {
                continue;
            }
            let typed = &text[start..end];
            // "tours", "rue": only the user can tell. A word the user hid
            // is hidden however it is capitalized.
            let hidden = *category == Category::SensitiveData
                && typed.to_lowercase() == original.to_lowercase();
            if !hidden
                && lower_initial(typed)
                && parts.len() == 1
                && ordinary(typed)
                && reading.ask("near", typed, Some(original)) != Some(true)
            {
                continue;
            }
            // The case may hold this very writing under its own replacement.
            let exact = values.words.iter().find(|(_, known, _)| known == typed);
            match exact {
                Some((_, known, category)) => replace_known(reading, start, end, known, *category),
                None => replace_known(reading, start, end, original, *category),
            }
        }
    }
    reading.known.values = values;
}

/// The plural of a hidden word of the case, of four letters or more: the user
/// tells. Never for a person.
fn plurals(reading: &mut Reading, all: &[Word]) {
    let text = reading.text;
    let values = std::mem::take(&mut reading.known.values);
    for word in all {
        let typed = &text[word.start..word.end];
        let Some(one) = typed.strip_suffix(['s', 'x', 'S', 'X']) else {
            continue;
        };
        if one.chars().count() < 4
            || !reading.free(word.start, word.end)
            || reading.inside_sealed(word.start, word.end)
        {
            continue;
        }
        let known = values.words.iter().find(|(parts, known, _)| {
            parts.len() == 1 && known.to_lowercase() == one.to_lowercase()
        });
        if let Some((_, known, _)) = known
            && reading.ask("near", typed, Some(known)) == Some(true)
        {
            reading.keep(
                word.start,
                word.end,
                typed.to_owned(),
                Some(Category::SensitiveData),
            );
        }
    }
    reading.known.values = values;
}

/// The street of a known address, without its number: the user tells.
fn streets(reading: &mut Reading, all: &[Word]) {
    let text = reading.text;
    let values = std::mem::take(&mut reading.known.values);
    for (start, end, original) in values.streets_in(text, all) {
        if !reading.free(start, end) || reading.inside_sealed(start, end) {
            continue;
        }
        let typed = &text[start..end];
        // Asked as a street: its words are not asked about again.
        reading.asked.push(ByteSpan { start, end });
        if reading.ask("near", typed, Some(original)) == Some(true) {
            reading.keep(start, end, typed.to_owned(), Some(Category::Address));
        }
    }
    reading.known.values = values;
}

/// The file names, web addresses and mails which hold a value of the case. A
/// file name is asked about: the engine reads none.
fn held_inside(reading: &mut Reading) -> Vec<Held> {
    let text = reading.text;
    let mut found = Vec::new();
    for span in reading.sealed.clone() {
        // Already rewritten as a whole, or in part.
        if !reading.free(span.start, span.end) {
            continue;
        }
        let token = &text[span.start..span.end];
        let known = held(token, &reading.known.people, &reading.known.values);
        if known.is_empty() {
            continue;
        }
        let file = !address(token);
        let answer = if file {
            reading.ask("file", token, Some(&known.join(", ")))
        } else {
            None
        };
        found.push(Held { span, file, answer });
    }
    found
}

/// The words written nowhere but in file names and addresses: asked there as a
/// whole, or not at all.
fn only_sealed(text: &str, sealed: &[ByteSpan]) -> Vec<String> {
    let mut found: BTreeMap<String, bool> = BTreeMap::new();
    let mut start = 0;
    let breaks = |c: char| !(c.is_alphanumeric() || "-'’".contains(c));
    for piece in text.split_inclusive(breaks) {
        let word = piece.trim_end_matches(breaks);
        let end = start + word.len();
        if !word.is_empty() {
            let inside = sealed.iter().any(|s| s.start <= start && end <= s.end);
            *found.entry(word.to_lowercase()).or_insert(true) &= inside;
        }
        start += piece.len();
    }
    found
        .into_iter()
        .filter_map(|(word, inside)| inside.then_some(word))
        .collect()
}

fn people_and_doubts(reading: &mut Reading, all: &[Word]) {
    let text = reading.text;
    for (at, word) in all.iter().enumerate() {
        let (start, end) = (word.start, word.end);
        let typed = &text[start..end];
        if !reading.free(start, end) || reading.inside_sealed(start, end) {
            continue;
        }
        if reading.known.initials.contains(typed)
            && text[end..].starts_with('.')
            && at
                .checked_sub(1)
                .is_some_and(|w| civil_title(&text[all[w].start..all[w].end]))
        {
            reading.keep(start, end, typed.to_owned(), Some(Category::Person));
            continue;
        }
        if typed.chars().count() < 2 || ordinary_particle(typed) {
            continue;
        }
        let folded = fold(typed);
        let titled = at > 0 && {
            let before = &text[all[at - 1].start..all[at - 1].end];
            civil_title(before) && !pronoun_not_title(text, all, at)
        };
        if let Some(known) = reading.known.people.get(&folded).cloned() {
            // "pré colvert": two names of the case side by side say a name,
            // even where one is also a word.
            let paired = [at.checked_sub(1), Some(at + 1)]
                .into_iter()
                .flatten()
                .filter_map(|other| all.get(other))
                .any(|other| {
                    let beside = &text[other.start..other.end];
                    let between = &text[end.min(other.end)..start.max(other.start)];
                    between.chars().all(|c| c == ' ')
                        && lower_initial(beside)
                        && reading.known.people.contains_key(&fold(beside))
                });
            if lower_initial(typed)
                && !titled
                && !paired
                && ordinary(typed)
                && reading.ask("near", typed, Some(&known)) != Some(true)
            {
                continue;
            }
            // Capitals are kept as typed; small letters and lost accents are
            // read as the case writes the name.
            let written = if shouted_as(typed, &known) {
                typed.to_owned()
            } else {
                known
            };
            reading.keep(start, end, written, Some(Category::Person));
            continue;
        }
        // "julien" is also a way to cut vegetables: a given name is asked.
        let named = lower_initial(typed) && given_name(typed);
        // "Contre Boulanger", "face à Meunier": the engine may read a word.
        let shouted = !typed.chars().any(char::is_lowercase);
        // "Julien Aury": beside a word already read, the engine sees both.
        let beside = given_name(typed)
            && all
                .get(at + 1)
                .is_some_and(|w| !reading.free(w.start, w.end));
        let cued = !titled
            && !beside
            && (ordinary(typed) || shouted)
            && !reading
                .asked
                .iter()
                .any(|s| s.start <= start && end <= s.end)
            && stands_as_a_name(text, all, at);
        // "tanguy delorme": the family name after a first name.
        let follows = lower_initial(typed)
            && !ordinary(typed)
            && before(text, all, at).is_some_and(|w| given_name(w) && !ordinary(w));
        if typed.chars().any(|c| c.is_ascii_digit())
            || ordinary(typed) && !titled && !named && !cued
        {
            continue;
        }
        let near = (folded.chars().count() >= 4)
            .then(|| {
                reading
                    .known
                    .people
                    .iter()
                    .find(|(key, _)| key.chars().count() >= 4 && almost(key, &folded))
                    .map(|(_, written)| (written.clone(), Category::Person))
                    .or_else(|| {
                        reading
                            .known
                            .values
                            .words
                            .iter()
                            .find(|(parts, ..)| parts.len() == 1 && almost(&parts[0], &folded))
                            .map(|(_, original, _)| (original.clone(), Category::Location))
                    })
                    // "Zorvany" for "Zorvany Services".
                    .or_else(|| {
                        reading
                            .known
                            .values
                            .words
                            .iter()
                            .find(|(parts, _, category)| {
                                *category == Category::Organization
                                    && parts.len() > 1
                                    && parts.contains(&folded)
                            })
                            .map(|(_, original, category)| (original.clone(), *category))
                    })
            })
            .flatten();
        if let Some((known, category)) = near {
            match reading.ask("near", typed, Some(&known)) {
                Some(true) => {
                    reading.keep(start, end, known, Some(category));
                    continue;
                }
                None => continue,
                // Another name: in small letters it is asked again, below.
                Some(false) => {}
            }
        }
        // A name written in small letters, which the engine could miss.
        let small = lower_initial(typed) && (titled || named || follows);
        if (small || cued) && reading.ask("lower", typed, None) == Some(true) {
            let written = if small {
                title_case(typed)
            } else {
                typed.to_owned()
            };
            reading.keep(start, end, written, Some(Category::Person));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_letter_apart() {
        for (a, b) in [
            ("dupont", "dupond"),
            ("dupont", "dupon"),
            ("martin", "matrin"),
        ] {
            assert!(one_apart(a, b) && one_apart(b, a), "{a} {b}");
        }
        for (a, b) in [("dupont", "dupont"), ("dupont", "durand"), ("abcd", "cdab")] {
            assert!(!one_apart(a, b), "{a} {b}");
        }
    }
}
