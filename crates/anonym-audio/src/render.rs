//! Markdown and plain text, with the ranges the name review must not touch.

use std::collections::HashMap;
use std::ops::Range;

use crate::{Content, Speaker, Transcript};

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
                    Some(name) => out.text.push_str(&name),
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
                for word in words {
                    let text = clean(&word.word.text, markdown);
                    if !text.is_empty() {
                        out.text.push(' ');
                        out.text.push_str(&text);
                    }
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
