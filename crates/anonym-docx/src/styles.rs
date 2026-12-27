//! The few style properties that change what text is read or how it is labelled.

use std::collections::{BTreeMap, BTreeSet};

use craft_xml::El;

use crate::numbering::{Lists, level_index};

/// Longest `basedOn` chain followed.
const MAX_CHAIN: usize = 32;

/// `<w:x/>` and `<w:x w:val="true"/>` are on; `w:val="false"`, `"0"`, `"off"`, `"none"` are off.
pub(crate) fn on_off(el: &El, name: &str) -> Option<bool> {
    el.child(name)
        .map(|c| !matches!(c.attr("w:val"), Some("false" | "0" | "off" | "none")))
}

pub(crate) fn hides(properties: &El) -> Option<bool> {
    match (
        on_off(properties, "w:vanish"),
        on_off(properties, "w:specVanish"),
    ) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (None, None) => None,
        _ => Some(false),
    }
}

#[derive(Default)]
struct Style<'a> {
    based_on: Option<&'a str>,
    hidden: Option<bool>,
    outline: Option<u8>,
    num_id: Option<&'a str>,
    num_level: Option<u8>,
    name: &'a str,
}

#[derive(Default)]
pub(crate) struct Styles<'a> {
    styles: BTreeMap<&'a str, Style<'a>>,
    default_paragraph: Option<&'a str>,
    default_character: Option<&'a str>,
    default_hidden: bool,
}

fn level(el: Option<&El>) -> Option<u8> {
    level_index(el.and_then(|e| e.attr("w:val")))
}

impl<'a> Styles<'a> {
    pub fn new(styles: Option<&'a El>) -> Self {
        let mut out = Styles::default();
        if let Some(root) = styles {
            out.default_hidden = root
                .path(&["w:docDefaults", "w:rPrDefault", "w:rPr"])
                .and_then(hides)
                == Some(true);
            for el in root.children("w:style") {
                let Some(id) = el.attr("w:styleId") else {
                    continue;
                };
                let paragraph = el.child("w:pPr");
                let numbering = paragraph.and_then(|p| p.child("w:numPr"));
                // A table style may hide text only in some of its conditional parts.
                let conditional = el
                    .find_all("w:rPr")
                    .any(|p| hides(p) == Some(true))
                    .then_some(true);
                let style = Style {
                    based_on: el.child_attr("w:basedOn", "w:val"),
                    hidden: conditional.or_else(|| el.child("w:rPr").and_then(hides)),
                    outline: level(paragraph.and_then(|p| p.child("w:outlineLvl"))),
                    num_id: numbering.and_then(|n| n.child_attr("w:numId", "w:val")),
                    num_level: level(numbering.and_then(|n| n.child("w:ilvl"))),
                    name: el.child_attr("w:name", "w:val").unwrap_or_default(),
                };
                if matches!(el.attr("w:default"), Some("1" | "true" | "on")) {
                    match el.attr("w:type") {
                        Some("paragraph") => out.default_paragraph = Some(id),
                        Some("character") => out.default_character = Some(id),
                        _ => {}
                    }
                }
                out.styles.insert(id, style);
            }
        }
        out
    }

    fn chain(&self, id: Option<&'a str>) -> Vec<&Style<'a>> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut next = id;
        while let Some(id) = next {
            if out.len() >= MAX_CHAIN || !seen.insert(id) {
                break;
            }
            let Some(style) = self.styles.get(id) else {
                break;
            };
            next = style.based_on;
            out.push(style);
        }
        out
    }

    fn style_hides(&self, id: Option<&'a str>) -> Option<bool> {
        self.chain(id).iter().find_map(|s| s.hidden)
    }

    /// Direct formatting wins; otherwise any applying style or the default hides the run.
    pub fn run_hidden(
        &self,
        run: Option<&'a El>,
        paragraph_style: Option<&'a str>,
        table_style: Option<&'a str>,
    ) -> bool {
        if let Some(direct) = run.and_then(hides) {
            return direct;
        }
        let character = run
            .and_then(|p| p.child_attr("w:rStyle", "w:val"))
            .or(self.default_character);
        self.default_hidden
            || [
                character,
                paragraph_style.or(self.default_paragraph),
                table_style,
            ]
            .into_iter()
            .any(|id| self.style_hides(id) == Some(true))
    }

    /// Heading level (1 to 9) of a paragraph.
    pub fn heading(&self, properties: Option<&'a El>, style: Option<&'a str>) -> Option<u8> {
        let chain = self.chain(style.or(self.default_paragraph));
        let direct = level(properties.and_then(|p| p.child("w:outlineLvl")));
        direct
            .or_else(|| chain.iter().find_map(|s| s.outline))
            .or_else(|| {
                chain.iter().find_map(|s| {
                    let name = s.name.to_ascii_lowercase();
                    let number = name.strip_prefix("heading ")?.parse::<u8>().ok()?;
                    (1..=9).contains(&number).then(|| number - 1)
                })
            })
            .map(|l| l + 1)
    }

    /// The list and level of a paragraph, from its own properties or its style.
    pub fn list(
        &self,
        lists: &Lists<'a>,
        properties: Option<&'a El>,
        style: Option<&'a str>,
    ) -> Option<(&'a str, u8)> {
        let style = style.or(self.default_paragraph);
        let chain = self.chain(style);
        let direct = properties.and_then(|p| p.child("w:numPr"));
        let id = direct
            .and_then(|n| n.child_attr("w:numId", "w:val"))
            .or_else(|| chain.iter().find_map(|s| s.num_id))?;
        if id == "0" {
            return None;
        }
        let index = level(direct.and_then(|n| n.child("w:ilvl")))
            .or_else(|| {
                // A list level may name the style that uses it.
                let names: Vec<&str> = style
                    .into_iter()
                    .chain(chain.iter().filter_map(|s| s.based_on))
                    .collect();
                lists.level_of_style(id, &names)
            })
            .or_else(|| chain.iter().find_map(|s| s.num_level))
            .unwrap_or(0);
        Some((id, index))
    }
}
