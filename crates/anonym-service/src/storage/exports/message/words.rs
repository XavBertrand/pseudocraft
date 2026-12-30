//! The words of a message, compared with what the case already replaces.
use super::*;

/// One word of the text.
#[derive(Clone, Copy)]
struct Word {
    start: usize,
    end: usize,
}

fn words(text: &str) -> Vec<Word> {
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
fn fold(word: &str) -> String {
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
    /// Places, organizations and addresses, word by word.
    values: Vec<(Vec<String>, String, Category)>,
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
                        if written.chars().count() < 2 || ordinary_particle(written) {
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
                Category::Location | Category::Organization | Category::Address => {
                    let parts: Vec<_> = words(&original)
                        .iter()
                        .map(|w| fold(&original[w.start..w.end]))
                        .collect();
                    if parts.iter().map(String::len).sum::<usize>() > 2 {
                        known.values.push((parts, original, mapping.category));
                    }
                }
                _ => {}
            }
        }
        // The longest value first: "Saint Martin des Champs" before "Martin".
        known
            .values
            .sort_by_key(|(parts, ..)| std::cmp::Reverse(parts.len()));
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
    questions: Vec<MessageQuestion>,
}

impl Reading<'_> {
    fn free(&self, start: usize, end: usize) -> bool {
        self.edits.iter().all(|e| end <= e.start || e.end <= start)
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
        questions: Vec::new(),
    };
    let kept = typed_replacements(dictionary, &mut reading);
    let all = words(text);
    known_values(&mut reading, &all);
    people_and_doubts(&mut reading, &all);

    let Reading {
        mut edits,
        questions,
        ..
    } = reading;
    edits.sort_by_key(|e| e.start);
    let mut out = Zeroizing::new(String::with_capacity(text.len()));
    let mut must = Vec::new();
    let mut end = 0;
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

/// Places, organizations and addresses the case knows, however they are typed.
fn known_values(reading: &mut Reading, all: &[Word]) {
    let text = reading.text;
    let folded: Vec<String> = all.iter().map(|w| fold(&text[w.start..w.end])).collect();
    let values = std::mem::take(&mut reading.known.values);
    for (parts, original, category) in &values {
        for at in 0..(all.len() + 1).saturating_sub(parts.len()) {
            if folded[at..at + parts.len()] != parts[..] {
                continue;
            }
            let (start, end) = (all[at].start, all[at + parts.len() - 1].end);
            if !reading.free(start, end) {
                continue;
            }
            let typed = &text[start..end];
            // "tours", "rue": only the user can tell.
            if lower_initial(typed)
                && parts.len() == 1
                && ordinary(typed)
                && reading.ask("near", typed, Some(original)) != Some(true)
            {
                continue;
            }
            let written = if shouted_as(typed, original) {
                typed.to_owned()
            } else {
                original.to_string()
            };
            reading.keep(start, end, written, Some(*category));
        }
    }
    reading.known.values = values;
}

fn people_and_doubts(reading: &mut Reading, all: &[Word]) {
    let text = reading.text;
    for (at, word) in all.iter().enumerate() {
        let (start, end) = (word.start, word.end);
        let typed = &text[start..end];
        if !reading.free(start, end) || typed.chars().count() < 2 || ordinary_particle(typed) {
            continue;
        }
        let folded = fold(typed);
        let titled = at > 0 && {
            let before = &text[all[at - 1].start..all[at - 1].end];
            civil_title(before)
        };
        if let Some(known) = reading.known.people.get(&folded).cloned() {
            if lower_initial(typed)
                && !titled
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
        if typed.chars().any(|c| c.is_ascii_digit()) || ordinary(typed) && !titled && !named {
            continue;
        }
        let near = (folded.chars().count() >= 4)
            .then(|| {
                reading
                    .known
                    .people
                    .iter()
                    .find(|(key, _)| key.chars().count() >= 4 && almost(key, &folded))
                    .map(|(_, written)| (written.clone().into(), Category::Person))
                    .or_else(|| {
                        reading
                            .known
                            .values
                            .iter()
                            .find(|(parts, ..)| parts.len() == 1 && almost(&parts[0], &folded))
                            .map(|(_, original, _)| (original.clone(), Category::Location))
                    })
                    // "Zorvany" for "Zorvany Services".
                    .or_else(|| {
                        reading
                            .known
                            .values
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
                    reading.keep(start, end, known.to_string(), Some(category));
                    continue;
                }
                None => continue,
                // Another name: in small letters it is asked again, below.
                Some(false) => {}
            }
        }
        // A name written in small letters, which the engine could miss.
        if lower_initial(typed)
            && (titled || named)
            && reading.ask("lower", typed, None) == Some(true)
        {
            reading.keep(start, end, title_case(typed), Some(Category::Person));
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
