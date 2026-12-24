//! List labels as Word computes them. What is not supported is reported, never guessed.

use std::collections::{BTreeMap, BTreeSet};

use craft_xml::El;

use crate::styles::{hides, on_off};

/// Longest label built.
const MAX_LABEL: usize = 255;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Decimal,
    DecimalZero,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
    Bullet,
    None,
    Other,
}

#[derive(Clone, Copy)]
struct Level<'a> {
    start: Option<u32>,
    format: Format,
    text: &'a str,
    /// `isLgl`: every number of the label is written in decimal.
    legal: bool,
    restart: Option<u8>,
    style: Option<&'a str>,
    hidden: bool,
}

#[derive(Default)]
struct Definition<'a> {
    levels: BTreeMap<u8, Level<'a>>,
    /// The numbering style that holds the levels.
    link: Option<&'a str>,
}

struct Instance<'a> {
    definition: &'a str,
    levels: BTreeMap<u8, Level<'a>>,
    starts: BTreeMap<u8, u32>,
}

#[derive(Default)]
pub(crate) struct Lists<'a> {
    definitions: BTreeMap<&'a str, Definition<'a>>,
    instances: BTreeMap<&'a str, Instance<'a>>,
    /// Numbering style → the list it designates.
    styles: BTreeMap<&'a str, &'a str>,
}

/// Where each list stands in one story.
#[derive(Default)]
pub(crate) struct Counters<'a> {
    values: BTreeMap<&'a str, [Option<u32>; 9]>,
    /// Levels shown in a deeper label before any paragraph of their own.
    implied: BTreeSet<(&'a str, u8)>,
    overridden: BTreeSet<(&'a str, u8)>,
    /// Lists whose next numbers are uncertain.
    broken: BTreeSet<&'a str>,
}

pub(crate) struct Numbered {
    pub ordered: bool,
    pub label: Option<String>,
    /// Word shows a label that could not be computed.
    pub unsupported: bool,
}

pub(crate) fn level_index(value: Option<&str>) -> Option<u8> {
    value.and_then(|v| v.parse::<u8>().ok()).filter(|l| *l < 9)
}

fn levels<'a>(list: impl Iterator<Item = &'a El>) -> BTreeMap<u8, Level<'a>> {
    let mut out = BTreeMap::new();
    for el in list {
        let Some(index) = level_index(el.attr("w:ilvl")) else {
            continue;
        };
        let format = match el.child_attr("w:numFmt", "w:val") {
            // A custom format is wrapped in alternate content.
            None if el.child("mc:AlternateContent").is_some() => Format::Other,
            None | Some("decimal") => Format::Decimal,
            Some("decimalZero") => Format::DecimalZero,
            Some("lowerLetter") => Format::LowerLetter,
            Some("upperLetter") => Format::UpperLetter,
            Some("lowerRoman") => Format::LowerRoman,
            Some("upperRoman") => Format::UpperRoman,
            Some("bullet") => Format::Bullet,
            Some("none") => Format::None,
            Some(_) => Format::Other,
        };
        out.insert(
            index,
            Level {
                start: el
                    .child_attr("w:start", "w:val")
                    .and_then(|v| v.parse().ok()),
                format,
                text: el.child_attr("w:lvlText", "w:val").unwrap_or_default(),
                legal: on_off(el, "w:isLgl") == Some(true),
                restart: el
                    .child_attr("w:lvlRestart", "w:val")
                    .and_then(|v| v.parse().ok()),
                style: el.child_attr("w:pStyle", "w:val"),
                hidden: el.child("w:rPr").and_then(hides) == Some(true),
            },
        );
    }
    out
}

fn write_number(value: u32, format: Format) -> Option<String> {
    match format {
        Format::Decimal => Some(value.to_string()),
        Format::DecimalZero => Some(format!("{value:02}")),
        Format::LowerLetter | Format::UpperLetter => {
            // Word repeats the letter after z: aa, bb, cc.
            let index = value.checked_sub(1)?;
            let letter = char::from(b'a' + u8::try_from(index % 26).ok()?);
            let count = usize::try_from(index / 26).ok()?.checked_add(1)?;
            if count > 10 {
                return None;
            }
            let text = letter.to_string().repeat(count);
            Some(if format == Format::UpperLetter {
                text.to_ascii_uppercase()
            } else {
                text
            })
        }
        Format::LowerRoman | Format::UpperRoman => {
            if !(1..=3999).contains(&value) {
                return None;
            }
            let mut rest = value;
            let mut text = String::new();
            for (step, digits) in [
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ] {
                while rest >= step {
                    text.push_str(digits);
                    rest -= step;
                }
            }
            Some(if format == Format::UpperRoman {
                text.to_ascii_uppercase()
            } else {
                text
            })
        }
        Format::Bullet | Format::None | Format::Other => None,
    }
}

impl<'a> Lists<'a> {
    pub fn new(numbering: Option<&'a El>, styles: Option<&'a El>) -> Self {
        let mut out = Lists::default();
        for style in styles.into_iter().flat_map(|s| s.children("w:style")) {
            if let Some(id) = style.attr("w:styleId")
                && style.attr("w:type") == Some("numbering")
                && let Some(num) = style
                    .path(&["w:pPr", "w:numPr", "w:numId"])
                    .and_then(|n| n.attr("w:val"))
            {
                out.styles.insert(id, num);
            }
        }
        let Some(root) = numbering else {
            return out;
        };
        for el in root.children("w:abstractNum") {
            if let Some(id) = el.attr("w:abstractNumId") {
                let definition = Definition {
                    levels: levels(el.children("w:lvl")),
                    link: el.child_attr("w:numStyleLink", "w:val"),
                };
                out.definitions.insert(id, definition);
            }
        }
        for el in root.children("w:num") {
            let (Some(id), Some(definition)) = (
                el.attr("w:numId"),
                el.child_attr("w:abstractNumId", "w:val"),
            ) else {
                continue;
            };
            let starts = el
                .children("w:lvlOverride")
                .filter_map(|o| {
                    Some((
                        level_index(o.attr("w:ilvl"))?,
                        o.child_attr("w:startOverride", "w:val")?.parse().ok()?,
                    ))
                })
                .collect();
            let instance = Instance {
                definition,
                levels: levels(
                    el.children("w:lvlOverride")
                        .filter_map(|o| o.child("w:lvl")),
                ),
                starts,
            };
            out.instances.insert(id, instance);
        }
        out
    }

    /// The definition that holds the levels of `num`, following one numbering style.
    fn definition(&self, num: &str) -> Option<(&'a str, &Definition<'a>)> {
        let mut id = self.instances.get(num)?.definition;
        let definition = self.definitions.get(id)?;
        if definition.levels.is_empty()
            && let Some(target) = definition.link.and_then(|s| self.styles.get(s))
        {
            id = self.instances.get(target)?.definition;
        }
        Some((id, self.definitions.get(id)?))
    }

    fn level(&self, num: &str, index: u8) -> Option<Level<'a>> {
        let instance = self.instances.get(num)?;
        instance
            .levels
            .get(&index)
            .or_else(|| self.definition(num)?.1.levels.get(&index))
            .copied()
    }

    /// The level of `num` linked to one of these paragraph styles.
    pub fn level_of_style(&self, num: &str, styles: &[&str]) -> Option<u8> {
        let (_, definition) = self.definition(num)?;
        styles.iter().find_map(|s| {
            definition
                .levels
                .iter()
                .find(|(_, l)| l.style == Some(*s))
                .map(|(i, _)| *i)
        })
    }

    /// Numbers one paragraph. `None` when `num` designates no list. Without counters, the
    /// story's place in the sequence is unknown and no number is computed.
    pub fn advance(
        &self,
        counters: Option<&mut Counters<'a>>,
        num: &'a str,
        index: u8,
    ) -> Option<Numbered> {
        let (list, _) = self.definition(num)?;
        let level = self.level(num, index);
        let Some(level) = level else {
            return Some(Numbered {
                ordered: true,
                label: None,
                unsupported: true,
            });
        };
        let ordered = !matches!(level.format, Format::Bullet | Format::None);
        if level.format == Format::Bullet {
            if let Some(counters) = counters {
                self.reset_below(counters, list, num, index);
            }
            // A checkbox used as a bullet says something: it is kept as the label.
            let checkbox =
                matches!(level.text, "☐" | "☑" | "☒" | "✓" | "✔" | "✗" | "✘") && !level.hidden;
            return Some(Numbered {
                ordered,
                label: checkbox.then(|| level.text.to_owned()),
                // A bullet is one sign; words written as a bullet would be lost.
                unsupported: level.text.chars().count() > 1
                    && level.text.chars().any(char::is_alphabetic),
            });
        }
        let numbers_shown = ordered || level.text.contains('%');
        let label = match counters {
            Some(counters) => self.label(counters, list, num, index, level),
            None if numbers_shown => None,
            None => Some(level.text.to_owned()),
        };
        let unsupported = label.is_none();
        Some(Numbered {
            ordered,
            label: label
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty() && !level.hidden),
            unsupported: unsupported && !level.hidden,
        })
    }

    fn reset_below(&self, counters: &mut Counters<'a>, list: &'a str, num: &str, index: u8) {
        let values = counters.values.entry(list).or_default();
        for (deeper, value) in (0u8..).zip(values.iter_mut()).skip(usize::from(index) + 1) {
            let restart = self.level(num, deeper).and_then(|l| l.restart);
            if restart.is_none_or(|after| index < after) {
                *value = None;
                counters.implied.remove(&(list, deeper));
            }
        }
    }

    fn start(
        &self,
        counters: &mut Counters<'a>,
        num: &'a str,
        index: u8,
        level: Level<'a>,
    ) -> Option<u32> {
        // A level that shows no number needs no real start.
        let declared = level.start.or((level.format == Format::None).then_some(1));
        match self.instances.get(num)?.starts.get(&index) {
            Some(start) if counters.overridden.insert((num, index)) => Some(*start),
            // Whether a later restart of a sublevel repeats the override is not guessed.
            Some(start) if index > 0 && declared != Some(*start) => None,
            // An absent start is not guessed.
            _ => declared,
        }
    }

    fn label(
        &self,
        counters: &mut Counters<'a>,
        list: &'a str,
        num: &'a str,
        index: u8,
        level: Level<'a>,
    ) -> Option<String> {
        let at = usize::from(index);
        let restarts = self.instances.get(num)?.starts.contains_key(&index)
            && !counters.overridden.contains(&(num, index));
        let current = counters
            .values
            .get(list)
            .and_then(|v| v.get(at).copied().flatten());
        let value = if restarts || current.is_none() {
            self.start(counters, num, index, level)
        } else {
            // Word's numbering after a skipped level is not reproduced.
            if counters.implied.contains(&(list, index)) {
                counters.broken.insert(list);
            }
            current.and_then(|v| v.checked_add(1))
        };
        let Some(value) = value else {
            counters.broken.insert(list);
            return None;
        };
        let values = counters.values.entry(list).or_default();
        *values.get_mut(at)? = Some(value);
        counters.implied.remove(&(list, index));
        self.reset_below(counters, list, num, index);

        let mut out = String::new();
        let mut rest = level.text.chars().peekable();
        while let Some(c) = rest.next() {
            let reference = (c == '%')
                .then(|| rest.peek().and_then(|d| d.to_digit(10)))
                .flatten()
                .filter(|d| *d >= 1);
            let Some(reference) = reference else {
                out.push(c);
                continue;
            };
            rest.next();
            let other = u8::try_from(reference - 1).ok()?;
            if other > index {
                return None;
            }
            let shown = self.level(num, other)?;
            let stored = counters
                .values
                .get(list)
                .and_then(|v| v.get(usize::from(other)).copied().flatten());
            let pending = other != index
                && self.instances.get(num)?.starts.contains_key(&other)
                && !counters.overridden.contains(&(num, other));
            let value = match stored {
                // The override of a level not yet met under this number is ambiguous.
                Some(_) if pending => return None,
                Some(value) => value,
                None => {
                    let value = self.start(counters, num, other, shown)?;
                    let values = counters.values.entry(list).or_default();
                    *values.get_mut(usize::from(other))? = Some(value);
                    counters.implied.insert((list, other));
                    value
                }
            };
            if shown.format == Format::None && !level.legal {
                continue;
            }
            let format = if level.legal && shown.format != Format::DecimalZero {
                Format::Decimal
            } else {
                shown.format
            };
            out.push_str(&write_number(value, format)?);
            if out.len() > MAX_LABEL {
                return None;
            }
        }
        (out.len() <= MAX_LABEL && !counters.broken.contains(list)).then_some(out)
    }
}
