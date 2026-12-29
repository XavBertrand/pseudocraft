//! The application's side: the process is not trusted. Every size, time, order
//! and string is checked, and nothing is handed out before the end.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::protocol::{
    Failure, MAX_OUTPUT, MAX_SPANS, MAX_VOICES, MAX_WORD_BYTES, MAX_WORDS, Message, Stage,
    read_frame,
};
use crate::{Limits, Refusal, VoiceSpan, Word};

/// Room left after the end of the recording for the engine's rounding.
const SLACK_MS: u64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub done_ms: u64,
    pub total_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub duration_ms: u64,
    pub words: Vec<Word>,
    pub spans: Vec<VoiceSpan>,
}

/// Reads the whole sound of a recording, at most `longest` samples.
pub fn receive_sound(
    output: impl Read,
    exited_well: impl FnOnce() -> bool,
    cancelled: &AtomicBool,
    longest: u64,
) -> Result<Vec<i16>, Failure> {
    // Two bytes a sample, the frame headers and the two messages around them.
    let mut input = output.take(longest.saturating_mul(2) + (1 << 20));
    let next = |input: &mut dyn Read| {
        if cancelled.load(Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        read_frame(input)?.ok_or(Failure::Interrupted)
    };
    let message = |frame: Vec<u8>| match serde_json::from_slice(&frame) {
        Ok(Message::Refused { code }) => {
            Err(Failure::from_code(&code).unwrap_or(Failure::Protocol))
        }
        Ok(message) => Ok(message),
        Err(_) => Err(Failure::Protocol),
    };
    let result = (|| {
        let Message::Sound { samples } = message(next(&mut input)?)? else {
            return Err(Failure::Protocol);
        };
        if samples > longest {
            return Err(Failure::Protocol);
        }
        let mut sound = Vec::with_capacity(samples as usize);
        while (sound.len() as u64) < samples {
            let frame = next(&mut input)?;
            let left = samples - sound.len() as u64;
            if frame.len() % 2 != 0 || frame.len() as u64 / 2 > left {
                return Err(Failure::Protocol);
            }
            sound.extend(
                frame
                    .chunks_exact(2)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]])),
            );
        }
        match message(next(&mut input)?)? {
            Message::Done {
                words: 0, spans: 0, ..
            } if matches!(read_frame(&mut input), Ok(None)) => Ok(sound),
            _ => Err(Failure::Protocol),
        }
    })();
    let ended_well = result.is_ok() && exited_well();
    if cancelled.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    match result {
        Ok(_) if !ended_well => Err(Failure::Interrupted),
        other => other,
    }
}

/// Reads one run to its end.
///
/// `exited_well` is asked once the output is over and must say whether the process
/// ended with a success code. `cancelled` is set by whoever killed the process.
pub fn receive(
    output: impl Read,
    exited_well: impl FnOnce() -> bool,
    cancelled: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<Output, Failure> {
    let result = read(output.take(MAX_OUTPUT), cancelled, progress);
    // Always reap the process, whatever it said.
    let ended_well = if matches!(result, Ok(_) | Err(Failure::Recording(_))) {
        exited_well()
    } else {
        false
    };
    if cancelled.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    match result {
        Ok(_) if !ended_well => Err(Failure::Interrupted),
        other => other,
    }
}

fn read(
    mut input: impl Read,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<Output, Failure> {
    let longest = Limits::default().max_seconds * 1000 + SLACK_MS;
    let mut words: Vec<Word> = Vec::new();
    let mut spans: Vec<VoiceSpan> = Vec::new();
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        let frame = read_frame(&mut input)?.ok_or(Failure::Interrupted)?;
        match serde_json::from_slice(&frame).map_err(|_| Failure::Protocol)? {
            Message::Progress {
                stage,
                done_ms,
                total_ms,
            } => {
                if done_ms > total_ms || total_ms > longest {
                    return Err(Failure::Protocol);
                }
                progress(Progress {
                    stage,
                    done_ms,
                    total_ms,
                });
            }
            Message::Words { words: batch } => {
                for word in batch {
                    let ordered = words
                        .last()
                        .is_none_or(|last| last.start_ms <= word.start_ms);
                    if !ordered
                        || word.end_ms < word.start_ms
                        || word.end_ms > longest
                        || word.text.trim().is_empty()
                        || word.text.len() > MAX_WORD_BYTES
                        || word.text.chars().any(char::is_control)
                        || words.len() >= MAX_WORDS
                    {
                        return Err(Failure::Protocol);
                    }
                    words.push(word);
                }
            }
            Message::Voices { spans: batch } => {
                for span in batch {
                    let ordered = spans
                        .last()
                        .is_none_or(|last| last.start_ms <= span.start_ms);
                    if !ordered
                        || span.end_ms < span.start_ms
                        || span.end_ms > longest
                        || span.voice >= MAX_VOICES
                        || spans.len() >= MAX_SPANS
                    {
                        return Err(Failure::Protocol);
                    }
                    spans.push(span);
                }
            }
            Message::Done {
                duration_ms,
                words: word_count,
                spans: span_count,
            } => {
                let end = duration_ms + SLACK_MS;
                if duration_ms > longest
                    || word_count != words.len()
                    || span_count != spans.len()
                    || words.iter().any(|word| word.end_ms > end)
                    || spans.iter().any(|span| span.end_ms > end)
                    || !matches!(read_frame(&mut input), Ok(None))
                {
                    return Err(Failure::Protocol);
                }
                return Ok(Output {
                    duration_ms,
                    words,
                    spans,
                });
            }
            // Sound is only sent when a clip was asked for.
            Message::Sound { .. } => return Err(Failure::Protocol),
            Message::Refused { code } => {
                return Err(match Failure::from_code(&code) {
                    Some(Failure::Recording(Refusal::Cancelled)) | None => Failure::Protocol,
                    Some(failure) => failure,
                });
            }
        }
    }
}
