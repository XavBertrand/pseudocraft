//! A transcription process that lies, dies or floods.

use std::sync::atomic::{AtomicBool, Ordering};

use anonym_audio::protocol::{
    Clip, Failure, MAX_CLIP_MS, MAX_FRAME, Message, Request, SCHEMA, Stage, write_frame,
};
use anonym_audio::{Output, Refusal, VoiceSpan, Word, receive, receive_clip};

fn word(text: &str, start_ms: u64, end_ms: u64) -> Word {
    Word {
        text: text.into(),
        start_ms,
        end_ms,
    }
}

fn span(voice: u32, start_ms: u64, end_ms: u64) -> VoiceSpan {
    VoiceSpan {
        voice,
        start_ms,
        end_ms,
    }
}

fn frames(messages: &[Message]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for message in messages {
        write_frame(&mut bytes, message).unwrap();
    }
    bytes
}

fn whole() -> Vec<Message> {
    vec![
        Message::Progress {
            stage: Stage::Words,
            done_ms: 1,
            total_ms: 2,
        },
        Message::Voices {
            spans: vec![span(0, 0, 900), span(1, 800, 2_000)],
        },
        Message::Words {
            words: vec![word("Bonjour", 0, 400), word("é", 500, 900)],
        },
        Message::Done {
            duration_ms: 2_000,
            words: 2,
            spans: 2,
        },
    ]
}

fn run(bytes: &[u8], exited_well: bool) -> Result<Output, Failure> {
    receive(bytes, || exited_well, &AtomicBool::new(false), |_| {})
}

#[test]
fn a_complete_run_is_accepted_only_with_a_success_code() {
    let output = run(&frames(&whole()), true).unwrap();
    assert_eq!((output.words.len(), output.spans.len()), (2, 2));
    assert_eq!(run(&frames(&whole()), false), Err(Failure::Interrupted));
}

#[test]
fn a_pipe_cut_anywhere_gives_nothing() {
    let bytes = frames(&whole());
    for cut in 0..bytes.len() {
        assert_eq!(
            run(&bytes[..cut], true),
            Err(Failure::Interrupted),
            "cut {cut}"
        );
    }
}

#[test]
fn oversized_and_malformed_frames_are_refused() {
    let huge = (MAX_FRAME as u32 + 1).to_le_bytes();
    assert_eq!(run(&huge, true), Err(Failure::Protocol));
    for body in [
        &b"{}"[..],
        b"{\"type\":\"words\",\"words\":[{\"text\":\"\xff\",\"start_ms\":0,\"end_ms\":1}]}",
        b"{\"type\":\"done\",\"duration_ms\":0,\"words\":0,\"spans\":0,\"more\":1}",
    ] {
        let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(body);
        assert_eq!(run(&bytes, true), Err(Failure::Protocol));
    }
}

#[test]
fn inconsistent_words_voices_and_counts_are_refused() {
    let done = |words, spans| Message::Done {
        duration_ms: 2_000,
        words,
        spans,
    };
    let words = |words: Vec<Word>| {
        let count = words.len();
        vec![Message::Words { words }, done(count, 0)]
    };
    let spans = |spans: Vec<VoiceSpan>| {
        let count = spans.len();
        vec![Message::Voices { spans }, done(0, count)]
    };
    for messages in [
        words(vec![word("b", 500, 600), word("a", 100, 200)]),
        words(vec![word("a", 300, 200)]),
        words(vec![word("a", 0, 60_000)]),
        words(vec![word(" ", 0, 1)]),
        words(vec![word("a\nb", 0, 1)]),
        words(vec![word(&"a".repeat(201), 0, 1)]),
        spans(vec![span(99, 0, 1)]),
        spans(vec![span(0, 500, 600), span(0, 100, 200)]),
        spans(vec![span(0, 0, 60_000)]),
        vec![done(1, 0)],
        vec![done(0, 0), done(0, 0)],
        vec![Message::Progress {
            stage: Stage::Words,
            done_ms: 3,
            total_ms: 2,
        }],
        vec![Message::Refused {
            code: "made_up".into(),
        }],
    ] {
        assert_eq!(
            run(&frames(&messages), true),
            Err(Failure::Protocol),
            "{messages:?}"
        );
    }
}

#[test]
fn a_late_refusal_discards_what_came_before() {
    let mut messages = whole();
    messages.pop();
    messages.push(Message::Refused {
        code: Refusal::Damaged.code().into(),
    });
    assert_eq!(
        run(&frames(&messages), false),
        Err(Failure::Recording(Refusal::Damaged))
    );
}

#[test]
fn cancellation_wins_over_a_complete_answer() {
    let cancelled = AtomicBool::new(false);
    let bytes = frames(&whole());
    let result = receive(
        &bytes[..],
        || true,
        &cancelled,
        |_| cancelled.store(true, Ordering::Release),
    );
    assert_eq!(result, Err(Failure::Cancelled));
}

#[test]
fn requests_are_bounded() {
    let request = |vocabulary| Request {
        schema: SCHEMA,
        audio_handle: 4,
        threads: 6,
        vocabulary,
        clip: None,
    };
    assert!(request(vec!["Le Goff".into()]).is_valid());
    assert!(!request(vec![String::new()]).is_valid());
    assert!(!request(vec!["a\nb".into()]).is_valid());
    assert!(!request(vec!["a".repeat(81)]).is_valid());
    assert!(!request(vec!["a".into(); 201]).is_valid());
}

#[test]
fn every_failure_survives_its_code() {
    for failure in [
        Failure::CpuUnsupported,
        Failure::Unconfined,
        Failure::ModelUnavailable,
        Failure::Recording(Refusal::Truncated),
    ] {
        assert_eq!(Failure::from_code(failure.code()), Some(failure));
    }
}

#[test]
fn a_clip_is_bounded_and_only_sound() {
    let request = |start_ms, end_ms| Request {
        schema: SCHEMA,
        audio_handle: 4,
        threads: 6,
        vocabulary: Vec::new(),
        clip: Some(Clip { start_ms, end_ms }),
    };
    assert!(request(0, MAX_CLIP_MS).is_valid());
    for (start, end) in [(5, 5), (6, 5), (0, MAX_CLIP_MS + 1)] {
        assert!(!request(start, end).is_valid(), "{start} {end}");
    }

    let frames = |messages: &[Message]| {
        let mut bytes = Vec::new();
        for message in messages {
            write_frame(&mut bytes, message).unwrap();
        }
        bytes
    };
    let sound = Message::Sound {
        samples: vec![1, -2, 3],
    };
    let done = Message::Done {
        duration_ms: 10,
        words: 0,
        spans: 0,
    };
    let read =
        |bytes: &[u8], longest| receive_clip(bytes, || true, &AtomicBool::new(false), longest);
    let whole = frames(&[sound.clone(), done.clone()]);
    assert_eq!(read(&whole, 3), Ok(vec![1, -2, 3]));
    assert_eq!(read(&whole, 2), Err(Failure::Protocol));
    for cut in 0..whole.len() {
        assert!(read(&whole[..cut], 3).is_err(), "{cut}");
    }
    let words = Message::Words { words: Vec::new() };
    assert_eq!(
        read(&frames(&[words, done.clone()]), 3),
        Err(Failure::Protocol)
    );
    let after = frames(&[done, sound]);
    assert_eq!(read(&after, 3), Err(Failure::Protocol));
}
