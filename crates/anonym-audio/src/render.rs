//! Markdown and plain text, with the ranges the name review must not touch.

use std::collections::HashMap;
use std::ops::Range;

use crate::{AssembledWord, Content, Paragraph, Speaker, Transcript, Word};

const NOT_TRANSCRIBED: &str = "[passage non transcrit]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Markdown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub text: String,
    /// Byte ranges of timestamps, default voice labels and markers: never names.
    /// A voice name typed by the user is not in them.
    pub protected: Vec<Range<usize>>,
    /// What was said, and the voice names typed by the user: what a review may
    /// replace. No replacement may run from one of these into anything else.
    pub passages: Vec<Range<usize>>,
    /// Where each typed voice name is written.
    pub names: Vec<Range<usize>>,
}

impl Rendered {
    fn protect(&mut self, value: &str) {
        let start = self.text.len();
        self.text.push_str(value);
        self.protected.push(start..self.text.len());
    }
}

/// One paragraph per turn: `[00:12:34] Intervenant 1 : …`.
///
/// `names` maps a voice number to the name the user typed for it.
pub fn render(transcript: &Transcript, names: &HashMap<u8, String>, format: Format) -> Rendered {
    let markdown = format == Format::Markdown;
    let mut out = Rendered::default();
    for (index, paragraph) in transcript.paragraphs.iter().enumerate() {
        if index > 0 {
            out.text.push_str("\n\n");
        }
        let seconds = paragraph.start_ms / 1000;
        if markdown {
            out.text.push_str("**");
        }
        out.protect(&format!(
            "[{:02}:{:02}:{:02}]",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        ));
        out.text.push(' ');
        match paragraph.speaker {
            Speaker::Voice(number) => {
                let name = names.get(&number).map(|name| clean(name, markdown));
                match name.filter(|name| !name.is_empty()) {
                    Some(name) => {
                        let start = out.text.len();
                        out.text.push_str(&name);
                        out.passages.push(start..out.text.len());
                        out.names.push(start..out.text.len());
                    }
                    None => out.protect(&format!("Intervenant {number}")),
                }
            }
            Speaker::Unknown => out.protect("Intervenant inconnu"),
        }
        if markdown {
            out.text.push_str("**");
        }
        out.text.push_str(" :");
        match &paragraph.content {
            Content::Words(words) => {
                let mut start = None;
                for word in words {
                    let text = clean(&word.word.text, markdown);
                    if !text.is_empty() {
                        out.text.push(' ');
                        start.get_or_insert(out.text.len());
                        out.text.push_str(&text);
                    }
                }
                if let Some(start) = start {
                    out.passages.push(start..out.text.len());
                }
            }
            Content::NotTranscribed { .. } => {
                out.text.push(' ');
                if markdown {
                    out.text.push('\\');
                }
                out.protect(NOT_TRANSCRIBED);
            }
        }
    }
    if !out.text.is_empty() {
        out.text.push('\n');
    }
    out
}

/// One turn as the user accepted it, after correction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub start_ms: u64,
    pub voice: Option<u8>,
    /// `None`: speech nobody wrote down.
    pub text: Option<String>,
}

/// The plain text of accepted `turns`, rendered as a transcript is. A turn
/// emptied by the user is left out.
pub fn render_turns(turns: &[Turn], names: &HashMap<u8, String>) -> Rendered {
    let paragraphs = turns
        .iter()
        .filter(|turn| {
            turn.text
                .as_ref()
                .is_none_or(|text| !clean(text, false).is_empty())
        })
        .map(|turn| Paragraph {
            start_ms: turn.start_ms,
            speaker: turn.voice.map_or(Speaker::Unknown, Speaker::Voice),
            content: match &turn.text {
                Some(text) => Content::Words(vec![AssembledWord {
                    word: Word {
                        text: text.clone(),
                        start_ms: turn.start_ms,
                        end_ms: turn.start_ms,
                    },
                    uncertain: false,
                }]),
                None => Content::NotTranscribed {
                    end_ms: turn.start_ms,
                },
            },
        })
        .collect();
    render(&Transcript { paragraphs }, names, Format::Text)
}

/// The Markdown copy of an approved plain text, as [`render`] writes it: one
/// paragraph per turn, its label in bold. A pure function of that text, so a
/// copy can be written again without the recording. `None` when a paragraph has
/// no label, which no approved text of [`render`] has.
pub fn markdown(approved: &str) -> Option<String> {
    let approved = approved.strip_suffix('\n').unwrap_or(approved);
    let mut out = String::new();
    for (index, paragraph) in approved.split("\n\n").enumerate() {
        let colon = paragraph.find(" :")?;
        let (label, said) = (&paragraph[..colon], &paragraph[colon + 2..]);
        if !label.starts_with('[') || label.contains('\n') || said.contains('\n') {
            return None;
        }
        // The timestamp is fixed text; what follows is a name or a fixed label.
        let (time, voice) = label.split_at(label.find("] ")? + 2);
        if index > 0 {
            out.push_str("\n\n");
        }
        out.push_str("**");
        out.push_str(time);
        out.push_str(&clean(voice, true));
        out.push_str("** :");
        let said = said.trim_start();
        if said == NOT_TRANSCRIBED {
            out.push_str(" \\");
            out.push_str(said);
        } else if !said.is_empty() {
            out.push(' ');
            out.push_str(&clean(said, true));
        }
    }
    out.push('\n');
    Some(out)
}

/// Keeps a word or a name on its line, so that it cannot pass for a label, and
/// escapes what Markdown would interpret.
fn clean(value: &str, markdown: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for part in value.split(|c: char| c.is_whitespace() || c.is_control()) {
        if part.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        for character in part.chars() {
            if markdown && matches!(character, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>') {
                out.push('\\');
            }
            out.push(character);
        }
    }
    out
}
