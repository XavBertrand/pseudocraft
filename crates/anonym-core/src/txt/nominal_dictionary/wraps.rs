//! Names cut by one line break, as extracted or justified text writes them.
//! Nothing is joined across a blank line, and the text is never rewritten:
//! a half is replaced under its own key, masked, or asked about.
use super::{
    super::ByteSpan,
    admission::{Status, title_key},
    clear, lexicon, places, seeds,
    tokens::{self, key, upper_initial},
};
use crate::txt::{identity::name_component, surface::name_hyphen};
use std::collections::{BTreeMap, BTreeSet};

/// Words which open a form line, whatever stands above them.
const LABELS: [&str; 6] = [
    "nom",
    "prénom",
    "prénoms",
    "courriel",
    "adresse",
    "téléphone",
];

#[derive(Default)]
pub(super) struct Wraps {
    /// A cut writing of a known name or commune: hidden whole.
    pub masked: Vec<ByteSpan>,
    /// Every other word cut by a hyphen: the written piece on each side of
    /// the break.
    pub cuts: Vec<(ByteSpan, ByteSpan)>,
    /// A person's name cut by a hyphen: the whole of it, and each of its name
    /// parts with its key. A word cut inside is one part; a capital after the
    /// hyphen makes a compound of two.
    pub names: Vec<(ByteSpan, Vec<(ByteSpan, String)>)>,
}

/// What follows a hyphen at a line end without being the rest of a name:
/// "Tormel-⏎il", "celui-⏎là".
const LINKING: [&str; 17] = [
    "il", "elle", "ils", "elles", "on", "je", "tu", "nous", "vous", "ce", "là", "ci", "t", "moi",
    "toi", "lui", "même",
];

/// Why the word after a break may be a name.
#[derive(Clone, Copy, PartialEq)]
enum Announce {
    /// A civil title or a listed given name.
    Person,
    /// A name already admitted.
    Name,
}

fn proven(keys: &BTreeMap<String, Status>, surface: &str) -> bool {
    matches!(
        keys.get(&key(surface)),
        Some(Status::Auto | Status::AutoHomograph)
    )
}

fn known(text: &str, keys: &BTreeMap<String, Status>, word: ByteSpan) -> bool {
    upper_initial(&text[word.start..word.end])
        && std::iter::once(word)
            .chain(tokens::parts(text, word))
            .any(|w| proven(keys, &text[w.start..w.end]))
}

fn particle(text: &str, word: ByteSpan) -> bool {
    lexicon::is_particle(&key(&text[word.start..word.end]))
}

/// What the words ending at `words[at]` say about the one which follows.
fn announce(
    text: &str,
    words: &[ByteSpan],
    keys: &BTreeMap<String, Status>,
    mut at: usize,
) -> Option<(Announce, usize)> {
    while at > 0
        && particle(text, words[at])
        && tokens::name_gap(&text[words[at - 1].end..words[at].start])
    {
        at -= 1;
    }
    let word = words[at];
    if tokens::title_end(text, word).is_some()
        || upper_initial(&text[word.start..word.end]) && seeds::given_name(text, word)
    {
        return Some((Announce::Person, at));
    }
    known(text, keys, word).then_some((Announce::Name, at))
}

/// A word and, for a compound, each of its parts.
fn pieces(text: &str, word: ByteSpan) -> Vec<ByteSpan> {
    let parts = tokens::parts(text, word);
    if parts.is_empty() { vec![word] } else { parts }
}

/// Asks about a capitalized word as about a name of unknown nature; `false`
/// when nothing in it could be one.
fn ask(text: &str, keys: &mut BTreeMap<String, Status>, word: ByteSpan, why: Announce) -> bool {
    let mut possible = false;
    for part in pieces(text, word) {
        let surface = &text[part.start..part.end];
        let key = key(surface);
        let ordinary = !upper_initial(surface)
            || key.chars().filter(|c| c.is_alphabetic()).count() < 2
            || !name_component(&key)
            || title_key(&key)
            || lexicon::is_particle(&key)
            || LABELS.contains(&key.as_str())
            || lexicon::is_function_word(&key)
            || lexicon::is_legal_stopword(&key)
            || clear::is_general(&key)
            // After a surname, a common word or a town opens the next line
            // of a signature or a heading.
            || why == Announce::Name
                && (lexicon::is_common_word_as_written(&key)
                    || places::known(&places::key(surface)).is_some());
        if !ordinary {
            keys.entry(key).or_insert(Status::Ask);
            possible = true;
        }
    }
    possible
}

/// The whole name a hyphen at a line end cut in two, when its first half is
/// recognized as a person's: by what announces it, by itself, or because the
/// whole word is one already.
fn cut_name(
    text: &str,
    words: &[ByteSpan],
    keys: &BTreeMap<String, Status>,
    remembered: &BTreeSet<String>,
    at: usize,
) -> Option<(Status, ByteSpan, ByteSpan)> {
    let left = pieces(text, words[at - 1]).pop()?;
    let right = pieces(text, words[at])[0];
    let (head, tail) = (&text[left.start..left.end], &text[right.start..right.end]);
    if !upper_initial(head) || LINKING.contains(&key(tail).as_str()) {
        return None;
    }
    let compound = upper_initial(tail);
    let joined = if compound {
        format!("{head}-{tail}")
    } else {
        format!("{head}{tail}")
    };
    let whole = key(&joined);
    let proven_whole = proven(keys, &joined) || remembered.contains(&whole);
    let titled = at >= 2
        && matches!(
            announce(text, words, keys, at - 2),
            Some((Announce::Person, _))
        );
    if !(proven_whole || titled || keys.contains_key(&key(head))) {
        return None;
    }
    // A common word after a name the document writes in full opens the next
    // line, it does not end the name.
    let in_full = words
        .iter()
        .enumerate()
        .any(|(i, w)| i + 1 != at && &text[w.start..w.end] == head);
    if !proven_whole && in_full && lexicon::is_common_word(&key(tail)) {
        return None;
    }
    // A town cut in two keeps to the place rules.
    if !(proven_whole || titled) && places::known(&places::key(&joined)).is_some_and(|k| k.commune)
    {
        return None;
    }
    let sure = proven_whole
        || ((titled || proven(keys, head)) && (compound || !lexicon::is_common_word(&whole)));
    Some((if sure { Status::Auto } else { Status::Ask }, left, right))
}

pub(super) fn apply(
    text: &str,
    keys: &mut BTreeMap<String, Status>,
    remembered: &BTreeSet<String>,
) -> Wraps {
    let mut found = Wraps::default();
    let words = tokens::words(text);
    for at in 1..words.len() {
        let (left, right) = (words[at - 1], words[at]);
        let title = tokens::title_end(text, left);
        let gap = &text[title.unwrap_or(left.end)..right.start];
        if tokens::single_break(tokens::without_elision(gap)) {
            let Some((why, clue)) = announce(text, &words, keys, at - 1) else {
                continue;
            };
            let mut next = at;
            while next + 1 < words.len()
                && particle(text, words[next])
                && tokens::name_gap(&text[words[next].end..words[next + 1].start])
            {
                next += 1;
            }
            let name = words[next];
            let known_name = known(text, keys, name);
            let possible = known_name || ask(text, keys, name, why);
            // A given name cut from its surname goes where the surname goes.
            let given = words[clue];
            if possible
                && tokens::title_end(text, given).is_none()
                && why == Announce::Person
                && !known(text, keys, given)
            {
                for part in pieces(text, given) {
                    let key = key(&text[part.start..part.end]);
                    let status = match (known_name, lexicon::is_common_word(&key)) {
                        (false, _) => Status::Ask,
                        (true, false) => Status::Auto,
                        (true, true) => Status::AutoHomograph,
                    };
                    keys.entry(key).or_insert(status);
                }
            }
            continue;
        }
        let Some(rest) = gap.strip_prefix(name_hyphen) else {
            continue;
        };
        if !tokens::single_break(rest) {
            continue;
        }
        if let Some((status, head, tail)) = cut_name(text, &words, keys, remembered, at) {
            let span = ByteSpan {
                start: head.start,
                end: tail.end,
            };
            let parts = if upper_initial(&text[tail.start..tail.end]) {
                [head, tail]
                    .map(|p| (p, key(&text[p.start..p.end])))
                    .to_vec()
            } else {
                let joined = format!(
                    "{}{}",
                    &text[head.start..head.end],
                    &text[tail.start..tail.end]
                );
                vec![(span, key(&joined))]
            };
            for (_, name) in &parts {
                let known = keys.entry(name.clone()).or_insert(status);
                if status == Status::Auto && *known == Status::Ask {
                    *known = status;
                }
            }
            found.names.push((span, parts));
            continue;
        }
        let (head, tail) = (&text[left.start..left.end], &text[right.start..right.end]);
        let joined = format!("{head}{tail}");
        // A town cut inside a word; a capitalized second half is read by
        // the place rules themselves.
        let town = upper_initial(head)
            && !upper_initial(tail)
            && !lexicon::is_common_word(&key(&joined))
            && places::known(&places::key(&joined)).is_some_and(|k| k.commune);
        if town || proven(keys, &joined) || proven(keys, &format!("{head}-{tail}")) {
            if !(proven(keys, head) && proven(keys, tail)) {
                found.masked.push(ByteSpan {
                    start: left.start,
                    end: right.end,
                });
            }
            continue;
        }
        let last = pieces(text, left).pop().unwrap_or(left);
        found.cuts.push((last, pieces(text, right)[0]));
    }
    // A half which is written nowhere else is no name of its own.
    let cut_names: Vec<ByteSpan> = found.names.iter().map(|n| n.0).collect();
    let inside = |word: ByteSpan| {
        found
            .masked
            .iter()
            .chain(&cut_names)
            .any(|m| m.start <= word.start && word.end <= m.end)
    };
    let every = || {
        words
            .iter()
            .flat_map(|&w| std::iter::once(w).chain(tokens::parts(text, w)))
    };
    let wholes: BTreeSet<&str> = found
        .names
        .iter()
        .flat_map(|n| &n.1)
        .map(|p| p.1.as_str())
        .collect();
    for word in every().filter(|&w| inside(w)) {
        let name = key(&text[word.start..word.end]);
        if !wholes.contains(name.as_str())
            && !every().any(|w| !inside(w) && key(&text[w.start..w.end]) == name)
        {
            keys.remove(&name);
        }
    }
    found
}
