//! Words and voices, as the transcription process will report them, assembled into
//! paragraphs. No word is ever removed or reordered.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Voices shown by name; further ones are shown as an unidentified voice.
const MAX_SPEAKERS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// A stretch during which the voice separation hears one voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSpan {
    pub voice: u32,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// `Voice(1)` is the first voice to appear in the transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Speaker {
    Voice(u8),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Content {
    Words(Vec<AssembledWord>),
    /// A voice was heard and no word was written.
    NotTranscribed {
        end_ms: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssembledWord {
    pub word: Word,
    /// Two voices at once, or none, or a voice beyond the fourth.
    pub uncertain: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paragraph {
    pub start_ms: u64,
    pub speaker: Speaker,
    pub content: Content,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcript {
    pub paragraphs: Vec<Paragraph>,
}

#[derive(Clone, Copy, Debug)]
pub struct Assembly {
    /// Speech without any word, added up between two words, that is reported.
    pub untranscribed_ms: u64,
    /// The separation cuts turns a few tenths of a second short: a word this
    /// close to a single voice belongs to it without doubt.
    pub voice_margin_ms: u64,
    /// Margin around a word within which speech counts as written.
    pub word_margin_ms: u64,
    /// No word covers more than this: a stretched end must not hide a gap.
    pub max_word_ms: u64,
    /// A silence of the same voice this long starts a new paragraph.
    pub pause_ms: u64,
}

impl Default for Assembly {
    fn default() -> Self {
        Self {
            untranscribed_ms: 2_000,
            voice_margin_ms: 500,
            word_margin_ms: 300,
            max_word_ms: 2_000,
            pause_ms: 10_000,
        }
    }
}

pub fn assemble(words: &[Word], spans: &[VoiceSpan], options: Assembly) -> Transcript {
    let shown = main_voices(spans);
    let mut gaps = untranscribed(words, spans, options).into_iter().peekable();
    let mut numbers: HashMap<u32, u8> = HashMap::new();
    let mut speaker_of = |voice: Option<u32>| match voice.filter(|voice| shown.contains(voice)) {
        Some(voice) => {
            let next = numbers.len() as u8 + 1;
            Speaker::Voice(*numbers.entry(voice).or_insert(next))
        }
        None => Speaker::Unknown,
    };

    let mut paragraphs: Vec<Paragraph> = Vec::new();
    let mut previous: Option<u32> = None;
    let mut previous_end = 0u64;
    for word in words {
        let middle = middle(word);
        while gaps.peek().is_some_and(|gap| gap.middle_ms < middle) {
            if let Some(gap) = gaps.next() {
                paragraphs.push(gap.paragraph(speaker_of(gap.voice)));
                previous = gap.voice;
            }
        }
        let (voice, mut uncertain) = voice_of(word, spans, previous, options.voice_margin_ms);
        let speaker = speaker_of(voice);
        uncertain |= speaker == Speaker::Unknown;
        let assembled = AssembledWord {
            word: word.clone(),
            uncertain,
        };
        match paragraphs.last_mut() {
            Some(Paragraph {
                speaker: last,
                content: Content::Words(list),
                ..
            }) if *last == speaker
                && word.start_ms < previous_end.saturating_add(options.pause_ms) =>
            {
                list.push(assembled);
            }
            _ => paragraphs.push(Paragraph {
                start_ms: word.start_ms,
                speaker,
                content: Content::Words(vec![assembled]),
            }),
        }
        previous = voice;
        previous_end = word.end_ms;
    }
    for gap in gaps {
        paragraphs.push(gap.paragraph(speaker_of(gap.voice)));
    }
    Transcript { paragraphs }
}

fn middle(word: &Word) -> u64 {
    word.start_ms + word.end_ms.saturating_sub(word.start_ms) / 2
}

fn overlap(a_start: u64, a_end: u64, b_start: u64, b_end: u64) -> u64 {
    a_end.min(b_end).saturating_sub(a_start.max(b_start))
}

/// The voices that speak most, at most [`MAX_SPEAKERS`].
fn main_voices(spans: &[VoiceSpan]) -> Vec<u32> {
    let mut total: HashMap<u32, u64> = HashMap::new();
    for span in spans {
        *total.entry(span.voice).or_default() += span.end_ms.saturating_sub(span.start_ms);
    }
    let mut voices: Vec<(u32, u64)> = total.into_iter().collect();
    voices.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    voices.truncate(MAX_SPEAKERS);
    voices.into_iter().map(|(voice, _)| voice).collect()
}

/// The voice covering the middle of the word, and whether that is doubtful.
fn voice_of(
    word: &Word,
    spans: &[VoiceSpan],
    previous: Option<u32>,
    margin_ms: u64,
) -> (Option<u32>, bool) {
    let middle = middle(word);
    let mut covering = spans
        .iter()
        .filter(|span| span.start_ms <= middle && middle < span.end_ms);
    if let Some(first) = covering.next() {
        let others: Vec<&VoiceSpan> = covering.filter(|span| span.voice != first.voice).collect();
        if others.is_empty() {
            return (Some(first.voice), false);
        }
        // Two voices at once: stay with the current speaker if it is one of them.
        let all = std::iter::once(first).chain(others);
        let chosen = all
            .max_by_key(|span| {
                (
                    Some(span.voice) == previous,
                    overlap(word.start_ms, word.end_ms, span.start_ms, span.end_ms),
                )
            })
            .map(|span| span.voice);
        return (chosen, true);
    }
    let distance = |span: &VoiceSpan| {
        span.start_ms
            .saturating_sub(middle)
            .max(middle.saturating_sub(span.end_ms))
    };
    let Some(nearest) = spans.iter().min_by_key(|span| distance(span)) else {
        return (None, true);
    };
    let doubtful = distance(nearest) > margin_ms
        || spans
            .iter()
            .any(|span| span.voice != nearest.voice && distance(span) <= margin_ms);
    (Some(nearest.voice), doubtful)
}

#[derive(Clone, Copy, Debug)]
struct Gap {
    start_ms: u64,
    end_ms: u64,
    middle_ms: u64,
    voice: Option<u32>,
}

impl Gap {
    fn paragraph(self, speaker: Speaker) -> Paragraph {
        Paragraph {
            start_ms: self.start_ms,
            speaker,
            content: Content::NotTranscribed {
                end_ms: self.end_ms,
            },
        }
    }
}

/// Merged, sorted, non-empty intervals.
fn merge(mut intervals: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    intervals.retain(|(start, end)| start < end);
    intervals.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(intervals.len());
    for (start, end) in intervals {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Holes between words that hold at least the threshold of speech.
fn untranscribed(words: &[Word], spans: &[VoiceSpan], options: Assembly) -> Vec<Gap> {
    let speech = merge(spans.iter().map(|s| (s.start_ms, s.end_ms)).collect());
    let written = merge(
        words
            .iter()
            .map(|word| {
                let end = word
                    .end_ms
                    .max(word.start_ms)
                    .min(word.start_ms.saturating_add(options.max_word_ms));
                (
                    word.start_ms.saturating_sub(options.word_margin_ms),
                    end.saturating_add(options.word_margin_ms),
                )
            })
            .collect(),
    );
    let mut holes = Vec::new();
    let mut from = 0;
    for (start, end) in written {
        holes.push((from, start));
        from = end;
    }
    holes.push((from, u64::MAX));

    let mut gaps = Vec::new();
    for (from, to) in holes {
        let first = speech.partition_point(|(_, end)| *end <= from);
        let mut heard = speech[first..]
            .iter()
            .take_while(|(start, _)| *start < to)
            .map(|(start, end)| ((*start).max(from), (*end).min(to)));
        let Some((start, mut end)) = heard.next() else {
            continue;
        };
        let mut total = end - start;
        for (next_start, next_end) in heard {
            total += next_end - next_start;
            end = next_end;
        }
        if total < options.untranscribed_ms {
            continue;
        }
        let voice = spans
            .iter()
            .max_by_key(|span| overlap(start, end, span.start_ms, span.end_ms))
            .map(|span| span.voice);
        gaps.push(Gap {
            start_ms: start,
            end_ms: end,
            middle_ms: start + (end - start) / 2,
            voice,
        });
    }
    gaps
}
