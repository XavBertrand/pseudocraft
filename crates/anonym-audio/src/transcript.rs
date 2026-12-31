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
    /// The voices an uncertain word hesitates between, its own included; 0 is
    /// a voice not shown by number, or none. Empty when certain.
    #[serde(default)]
    pub between: Vec<u8>,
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
    /// A doubtful stretch of another voice this short, in the middle of a
    /// sentence, stays with whoever is speaking.
    pub island_words: usize,
    pub island_ms: u64,
}

impl Default for Assembly {
    fn default() -> Self {
        Self {
            untranscribed_ms: 2_000,
            voice_margin_ms: 500,
            word_margin_ms: 300,
            max_word_ms: 2_000,
            pause_ms: 10_000,
            island_words: 3,
            island_ms: 1_500,
        }
    }
}

pub fn assemble(words: &[Word], spans: &[VoiceSpan], options: Assembly) -> Transcript {
    let shown = main_voices(spans);
    let gaps = untranscribed(words, spans, options);
    let mut previous = None;
    let mut before = gaps.iter().peekable();
    let mut heard: Vec<Heard> = words
        .iter()
        .map(|word| {
            while let Some(gap) = before.next_if(|gap| gap.middle_ms < middle(word)) {
                previous = gap.voice;
            }
            let found = voice_of(word, spans, previous, options.voice_margin_ms);
            previous = found.voice;
            found
        })
        .collect();
    settle(words, &mut heard, &gaps, &shown, options);

    let mut gaps = gaps.into_iter().peekable();
    let mut numbers: HashMap<u32, u8> = HashMap::new();
    let mut speaker_of = |voice: Option<u32>| match voice.filter(|voice| shown.contains(voice)) {
        Some(voice) => {
            let next = numbers.len() as u8 + 1;
            Speaker::Voice(*numbers.entry(voice).or_insert(next))
        }
        None => Speaker::Unknown,
    };

    let mut paragraphs: Vec<Paragraph> = Vec::new();
    // Where each doubtful word went, to number its voices once all are known.
    let mut doubts: Vec<(usize, usize, Vec<u32>)> = Vec::new();
    let mut previous_end = 0u64;
    for (word, heard) in words.iter().zip(heard) {
        let middle = middle(word);
        while let Some(gap) = gaps.next_if(|gap| gap.middle_ms < middle) {
            paragraphs.push(gap.paragraph(speaker_of(gap.voice)));
        }
        let speaker = speaker_of(heard.voice);
        let uncertain = heard.uncertain || speaker == Speaker::Unknown;
        let assembled = AssembledWord {
            word: word.clone(),
            uncertain,
            between: Vec::new(),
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
        if uncertain && let Some(Content::Words(list)) = paragraphs.last().map(|p| &p.content) {
            doubts.push((paragraphs.len() - 1, list.len() - 1, heard.between));
        }
        previous_end = word.end_ms;
    }
    for gap in gaps {
        paragraphs.push(gap.paragraph(speaker_of(gap.voice)));
    }
    for (paragraph, word, voices) in doubts {
        let mut between: Vec<u8> = voices
            .iter()
            .map(|voice| numbers.get(voice).copied().unwrap_or(0))
            .collect();
        if between.is_empty() {
            between.push(0);
        }
        between.sort_unstable();
        between.dedup();
        if let Content::Words(list) = &mut paragraphs[paragraph].content {
            list[word].between = between;
        }
    }
    Transcript { paragraphs }
}

/// The voice heard for one word.
struct Heard {
    voice: Option<u32>,
    uncertain: bool,
    /// The voices it could be.
    between: Vec<u32>,
}

/// What may well be an answer is never taken from the voice which says it.
const ANSWERS: [&str; 21] = [
    "oui",
    "non",
    "ouais",
    "si",
    "ok",
    "okay",
    "d'accord",
    "accord",
    "voilà",
    "exactement",
    "absolument",
    "merci",
    "bonjour",
    "bonsoir",
    "pardon",
    "bien",
    "jamais",
    "entendu",
    "parfait",
    "mhm",
    "ah",
];

fn ends_sentence(word: &Word) -> bool {
    word.text
        .trim_end_matches(|c: char| c.is_whitespace() || "\"')]»”".contains(c))
        .ends_with(['.', '?', '!', '…'])
}

fn answers(word: &Word) -> bool {
    let bare = word
        .text
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
        .replace('’', "'");
    ANSWERS.contains(&bare.as_str())
}

/// Two voices heard over each other make a word or two jump to the other in the
/// middle of a sentence. Such a stretch, short and doubtful with the same voice
/// on both sides, stays with that voice, still doubtful. Nothing certain moves,
/// and nothing which could be a reply: the wrong speaker for an answer would be
/// far worse than a cut.
fn settle(words: &[Word], heard: &mut [Heard], gaps: &[Gap], shown: &[u32], options: Assembly) {
    let mut start = 0;
    while start < heard.len() {
        let voice = heard[start].voice;
        let end = start
            + heard[start..]
                .iter()
                .take_while(|next| next.voice == voice)
                .count();
        let around = (start > 0 && end < heard.len())
            .then(|| (heard[start - 1].voice, heard[end].voice))
            .and_then(|(left, right)| left.filter(|left| Some(*left) == right));
        if let Some(speaker) = around.filter(|speaker| shown.contains(speaker)) {
            let island = &words[start..end];
            let short = island.len() <= options.island_words
                && island[island.len() - 1]
                    .end_ms
                    .saturating_sub(island[0].start_ms)
                    <= options.island_ms;
            let close = (start..=end).all(|at| {
                words[at].start_ms < words[at - 1].end_ms.saturating_add(options.pause_ms)
            });
            let unbroken = !gaps.iter().any(|gap| {
                middle(&words[start - 1]) < gap.middle_ms && gap.middle_ms < middle(&words[end])
            });
            if short
                && close
                && unbroken
                && heard[start..end].iter().all(|word| word.uncertain)
                && !ends_sentence(&words[start - 1])
                && !island
                    .iter()
                    .any(|word| ends_sentence(word) || answers(word))
            {
                for word in &mut heard[start..end] {
                    word.between.extend(word.voice);
                    word.between.push(speaker);
                    word.voice = Some(speaker);
                }
            }
        }
        start = end;
    }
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
fn voice_of(word: &Word, spans: &[VoiceSpan], previous: Option<u32>, margin_ms: u64) -> Heard {
    let middle = middle(word);
    let covering: Vec<&VoiceSpan> = spans
        .iter()
        .filter(|span| span.start_ms <= middle && middle < span.end_ms)
        .collect();
    if let Some(first) = covering.first() {
        let uncertain = covering.iter().any(|span| span.voice != first.voice);
        // Two voices at once: stay with the current speaker if it is one of them.
        let voice = if uncertain {
            covering
                .iter()
                .max_by_key(|span| {
                    (
                        Some(span.voice) == previous,
                        overlap(word.start_ms, word.end_ms, span.start_ms, span.end_ms),
                    )
                })
                .map(|span| span.voice)
        } else {
            Some(first.voice)
        };
        return Heard {
            voice,
            uncertain,
            between: covering.iter().map(|span| span.voice).collect(),
        };
    }
    let distance = |span: &VoiceSpan| {
        span.start_ms
            .saturating_sub(middle)
            .max(middle.saturating_sub(span.end_ms))
    };
    let Some(nearest) = spans.iter().min_by_key(|span| distance(span)) else {
        return Heard {
            voice: None,
            uncertain: true,
            between: Vec::new(),
        };
    };
    let mut between = vec![nearest.voice];
    between.extend(
        spans
            .iter()
            .filter(|span| span.voice != nearest.voice && distance(span) <= margin_ms)
            .map(|span| span.voice),
    );
    Heard {
        voice: Some(nearest.voice),
        uncertain: between.len() > 1 || distance(nearest) > margin_ms,
        between,
    }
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
