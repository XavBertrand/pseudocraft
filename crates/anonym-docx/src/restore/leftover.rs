//! What a written document still holds of the replacements. It does not use the
//! search, nor the reading, which restore: it takes every text of every part,
//! sets capitals, accents and elements aside, and asks for no word boundary.

use std::collections::BTreeMap;

use craft_xml::{El, Node};

use super::scan::percent_decoded;

/// A replacement still written, in its sentence.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Leftover {
    pub before: String,
    pub written: String,
    pub after: String,
}

/// Under this many letters a mark is only reported where a word starts or ends:
/// inside longer words it is found everywhere.
const SHORT: usize = 5;

fn fold(c: char) -> char {
    let c = match c {
        '\u{a0}' | '\u{202f}' | '\u{2007}' => ' ',
        '\u{2019}' => '\'',
        '\u{2010}' | '\u{2011}' => '-',
        c => c,
    };
    match c.to_lowercase().next().unwrap_or(c) {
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

/// The text folded, without soft hyphens, and where each of its characters
/// stands in the source.
fn folded(text: &str) -> (Vec<char>, Vec<(usize, usize)>) {
    text.char_indices()
        .filter(|&(_, c)| c != '\u{ad}')
        .map(|(at, c)| (fold(c), (at, at + c.len_utf8())))
        .unzip()
}

fn positions<'a>(text: &'a [char], wanted: &'a [char]) -> impl Iterator<Item = usize> + 'a {
    text.windows(wanted.len().max(1))
        .enumerate()
        .filter(move |(_, w)| *w == wanted)
        .map(|(at, _)| at)
}

/// Every text a person or a program may read in the parts, paragraph by
/// paragraph, the pieces of one glued together.
fn texts(el: &El, paragraph: &mut Option<String>, found: &mut Vec<String>) {
    for (name, value) in &el.attrs {
        let local = name.rsplit(':').next().unwrap_or(name);
        match local {
            "author" | "tooltip" | "instr" | "descr" | "title" | "alt" | "string" => {
                found.push(value.clone());
            }
            "Target" if el.attr("TargetMode") == Some("External") => {
                found.push(percent_decoded(value).0);
            }
            _ => {}
        }
    }
    if matches!(el.name.as_str(), "w:p" | "a:p") {
        let mut own = Some(String::new());
        for node in &el.children {
            gather(node, &mut own, found);
        }
        found.extend(own);
        return;
    }
    for node in &el.children {
        gather(node, paragraph, found);
    }
}

fn gather(node: &Node, paragraph: &mut Option<String>, found: &mut Vec<String>) {
    match node {
        Node::Comment(_) | Node::Pi { .. } => {}
        Node::El(child) => texts(child, paragraph, found),
        Node::Text(text) | Node::CData(text) => match paragraph {
            // Indentation between elements is not text of the paragraph.
            Some(own) if !(text.contains('\n') && text.trim().is_empty()) => own.push_str(text),
            Some(_) => {}
            None if !text.trim().is_empty() => found.push(text.clone()),
            None => {}
        },
    }
}

/// A telephone, an account or another number: many digits, hardly a letter.
/// Its digits tell it, however it is punctuated.
fn numeric(mark: &[char]) -> bool {
    mark.iter().filter(|c| c.is_numeric()).count() >= 8
        && mark.iter().filter(|c| c.is_alphabetic()).count() <= 4
}

/// Where `mark` stands in `text`, as ranges of `text`.
fn occurrences(text: &[char], mark: &[char]) -> Vec<(usize, usize)> {
    if !numeric(mark) {
        return positions(text, mark)
            .map(|start| (start, start + mark.len()))
            .collect();
    }
    // What was consumed still parts what stands on its two sides.
    let kept = |c: &char| c.is_alphanumeric() || *c == '\0';
    let (bare, at): (Vec<char>, Vec<usize>) = text
        .iter()
        .enumerate()
        .filter(|(_, c)| kept(c))
        .map(|(at, &c)| (c, at))
        .unzip();
    let wanted: Vec<char> = mark.iter().copied().filter(|c| kept(c)).collect();
    positions(&bare, &wanted)
        .filter_map(|start| {
            let last = at.get(start + wanted.len().checked_sub(1)?)?;
            Some((*at.get(start)?, last + 1))
        })
        .collect()
}

/// So that what was counted once is not found again.
fn consume(text: &mut [char], range: std::ops::Range<usize>) {
    if let Some(found) = text.get_mut(range) {
        found.fill('\0');
    }
}

/// `marks` still written in `parts`, out of the values put back, `asked` being
/// the writings already shown to the user, which are not listed twice.
pub(super) fn leftovers(
    parts: &BTreeMap<String, El>,
    marks: &[String],
    restored: &[&str],
    asked: &[&str],
) -> Vec<Leftover> {
    let mut wanted: Vec<Vec<char>> = marks
        .iter()
        .map(|m| folded(m).0)
        .filter(|m| m.len() > 1)
        .collect();
    // The longest first: a whole name is told once, not word by word.
    wanted.sort_by_key(|m| (std::cmp::Reverse(m.len()), m.clone()));
    wanted.dedup();
    let restored: Vec<Vec<char>> = restored
        .iter()
        .flat_map(|v| v.lines())
        .map(|v| folded(v).0)
        .filter(|v| v.len() > 2)
        .collect();
    let mut known = BTreeMap::<usize, usize>::new();
    for written in asked {
        let mut text = folded(written).0;
        for (at, mark) in wanted.iter().enumerate() {
            for (start, end) in occurrences(&text, mark) {
                *known.entry(at).or_default() += 1;
                consume(&mut text, start..end);
            }
        }
    }
    let mut all = Vec::new();
    for (name, root) in parts {
        if name != "[Content_Types].xml" {
            texts(root, &mut None, &mut all);
        }
    }
    let mut result = Vec::new();
    for source in &all {
        let (mut text, places) = folded(source);
        for value in &restored {
            let hits: Vec<_> = positions(&text, value).collect();
            for start in hits {
                consume(&mut text, start..start + value.len());
            }
        }
        let mut here = Vec::new();
        for (at, mark) in wanted.iter().enumerate() {
            for (start, end) in occurrences(&text, mark) {
                // Counted since, as part of another.
                if text.get(start..end).is_none_or(|w| w.contains(&'\0')) {
                    continue;
                }
                let outside = |c: Option<&char>| c.is_none_or(|c| !c.is_alphanumeric());
                if mark.len() < SHORT
                    && !outside(start.checked_sub(1).and_then(|b| text.get(b)))
                    && !outside(text.get(end))
                {
                    continue;
                }
                consume(&mut text, start..end);
                match known.get_mut(&at).filter(|n| **n > 0) {
                    Some(left) => *left -= 1,
                    None => here.extend(
                        places
                            .get(start)
                            .zip(places.get(end - 1))
                            .map(|(from, to)| (from.0, to.1)),
                    ),
                }
            }
        }
        here.sort_unstable();
        result.extend(here.into_iter().map(|(start, end)| {
            let (before, after) = super::context(source, &(start..end));
            Leftover {
                before,
                written: source.get(start..end).unwrap_or_default().to_owned(),
                after,
            }
        }));
    }
    result
}
