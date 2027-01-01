//! Voices, then words, from sound already decoded and checked.

use std::sync::Mutex;

use anonym_audio::models::{NEMOTRON, PARAKEET};
use anonym_audio::protocol::{Failure, MAX_VOICES, MAX_WORD_BYTES, Message, Stage};
use anonym_audio::{SAMPLE_RATE, VoiceSpan, Word};
use transcribe_cpp::{
    DiarizeOptions, DiarizeSessionOptions, Model, RunOptions, SessionOptions, TimestampKind,
};

use pseudocraft_audio_worker::chunk::chunks;

use crate::Tuning;

const PER_MS: usize = SAMPLE_RATE as usize / 1_000;
/// Sound handed to the voice separation at a time.
const VOICE_PIECE: usize = 10 * SAMPLE_RATE as usize;

pub(crate) type Report<'a> = &'a Mutex<dyn FnMut(Message) + Send>;

fn progress(report: Report<'_>, stage: Stage, done: usize, total: usize) {
    if let Ok(mut report) = report.lock() {
        report(Message::Progress {
            stage,
            done_ms: (done / PER_MS) as u64,
            total_ms: (total / PER_MS) as u64,
        });
    }
}

fn float(samples: &[i16], into: &mut Vec<f32>) {
    into.clear();
    into.extend(samples.iter().map(|&s| f32::from(s) / 32_768.0));
}

pub(crate) fn run(
    samples: &[i16],
    vocabulary: &[String],
    tuning: Tuning,
    report: Report<'_>,
) -> Result<(Vec<VoiceSpan>, Vec<Word>), Failure> {
    // No engine message may carry what was said.
    transcribe_cpp::disable_logging();
    if tuning.parallel {
        std::thread::scope(|scope| {
            let voices = scope.spawn(|| voices(samples, tuning.voice_threads, report));
            let words = words(samples, vocabulary, tuning, report);
            let voices = voices.join().map_err(|_| Failure::Engine)?;
            Ok((voices?, words?))
        })
    } else {
        let voices = voices(samples, tuning.voice_threads, report)?;
        let words = words(samples, vocabulary, tuning, report)?;
        Ok((voices, words))
    }
}

/// Streaming voice separation: its memory does not grow with the recording.
fn voices(samples: &[i16], threads: i32, report: Report<'_>) -> Result<Vec<VoiceSpan>, Failure> {
    let model = Model::load(NEMOTRON.file).map_err(|_| Failure::ModelUnavailable)?;
    let mut session = model
        .diarize_session_with(&DiarizeSessionOptions { n_threads: threads })
        .map_err(|_| Failure::Engine)?;
    let mut stream = session
        .stream(&DiarizeOptions::default())
        .map_err(|_| Failure::Engine)?;
    let mut piece = Vec::new();
    for (index, chunk) in samples.chunks(VOICE_PIECE).enumerate() {
        float(chunk, &mut piece);
        stream.feed(&piece).map_err(|_| Failure::Engine)?;
        progress(
            report,
            Stage::Voices,
            index * VOICE_PIECE + chunk.len(),
            samples.len(),
        );
    }
    let end = (samples.len() / PER_MS) as i64;
    let mut spans: Vec<VoiceSpan> = stream
        .flush()
        .map_err(|_| Failure::Engine)?
        .segments
        .iter()
        .map(|segment| {
            let start = segment.t0_ms.clamp(0, end);
            VoiceSpan {
                voice: (segment.speaker_id.max(0) as u32).min(MAX_VOICES - 1),
                start_ms: start as u64,
                end_ms: segment.t1_ms.clamp(start, end) as u64,
            }
        })
        .collect();
    spans.sort_by_key(|span| (span.start_ms, span.end_ms, span.voice));
    Ok(spans)
}

/// The word model, piece by piece: its memory stays that of one piece.
fn words(
    samples: &[i16],
    vocabulary: &[String],
    tuning: Tuning,
    report: Report<'_>,
) -> Result<Vec<Word>, Failure> {
    let model = Model::load(PARAKEET.file).map_err(|_| Failure::ModelUnavailable)?;
    let mut session = model
        .session_with(&SessionOptions {
            n_threads: tuning.word_threads,
            ..Default::default()
        })
        .map_err(|_| Failure::Engine)?;
    let options = RunOptions {
        timestamps: TimestampKind::Word,
        language: Some("fr".into()),
        vocabulary: vocabulary.to_vec(),
        ..Default::default()
    };

    let second = SAMPLE_RATE as usize;
    let mut words: Vec<Word> = Vec::new();
    let mut piece = Vec::new();
    for range in chunks(samples, tuning.chunk_seconds * second, 15 * second) {
        float(&samples[range.clone()], &mut piece);
        let answer = session.run(&piece, &options).map_err(|_| Failure::Engine)?;
        // A partial answer must not pass for a whole one.
        if session.was_truncated() {
            return Err(Failure::Engine);
        }
        let (from, to) = (range.start / PER_MS, range.end / PER_MS);
        for word in &answer.words {
            let previous = words.last().map_or(0, |w| w.start_ms);
            let at = |ms: i64| (from as u64 + ms.max(0) as u64).min(to as u64);
            let start_ms = at(word.t0_ms).max(previous);
            let end_ms = at(word.t1_ms).max(start_ms);
            for text in pieces(&word.text) {
                words.push(Word {
                    text,
                    start_ms,
                    end_ms,
                });
            }
        }
        progress(report, Stage::Words, range.end, samples.len());
    }
    Ok(words)
}

/// A word as the application accepts it: trimmed, without control characters, and
/// cut rather than dropped if it is absurdly long.
fn pieces(word: &str) -> Vec<String> {
    let clean: String = word
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut pieces = vec![String::new()];
    for character in clean.trim().chars() {
        if pieces
            .last()
            .is_some_and(|last| last.len() + character.len_utf8() > MAX_WORD_BYTES)
        {
            pieces.push(String::new());
        }
        if let Some(last) = pieces.last_mut() {
            last.push(character);
        }
    }
    pieces.retain(|piece| !piece.trim().is_empty());
    pieces
}
