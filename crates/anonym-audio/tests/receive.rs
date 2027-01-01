//! A transcription process that lies, dies or floods.

use std::sync::atomic::{AtomicBool, Ordering};

use anonym_audio::protocol::{
    Failure, MAX_FRAME, Message, Request, SCHEMA, Stage, write_bytes, write_frame,
};
use anonym_audio::{Output, Refusal, VoiceSpan, Word, receive, receive_sound};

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
        play: false,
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
fn the_sound_of_a_recording_is_announced_bounded_and_whole() {
    let message = |m: &Message| {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, m).unwrap();
        bytes
    };
    let raw = |body: &[u8]| {
        let mut bytes = Vec::new();
        write_bytes(&mut bytes, body).unwrap();
        bytes
    };
    let header = message(&Message::Sound { samples: 3 });
    let done = message(&Message::Done {
        duration_ms: 10,
        words: 0,
        spans: 0,
    });
    let samples: Vec<u8> = [1i16, -2, 3].iter().flat_map(|s| s.to_le_bytes()).collect();
    let read = |parts: &[&[u8]], longest| {
        let bytes = parts.concat();
        receive_sound(&bytes[..], || true, &AtomicBool::new(false), longest)
    };
    let two = [raw(&samples[..4]), raw(&samples[4..])].concat();
    assert_eq!(read(&[&header, &two, &done], 3), Ok(vec![1, -2, 3]));
    // Too long, odd, too many, short, followed by something.
    for (name, parts, longest) in [
        ("long", vec![header.clone(), two.clone(), done.clone()], 2),
        (
            "odd",
            vec![header.clone(), raw(&samples[..3]), done.clone()],
            3,
        ),
        ("many", vec![header.clone(), raw(&[0; 8]), done.clone()], 3),
        (
            "short",
            vec![header.clone(), raw(&samples[..4]), done.clone()],
            3,
        ),
        (
            "after",
            vec![header.clone(), two.clone(), done.clone(), done.clone()],
            3,
        ),
        ("no header", vec![two.clone(), done.clone()], 3),
    ] {
        let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
        assert!(read(&parts, longest).is_err(), "{name}");
    }
    let whole = [header, two, done].concat();
    for cut in 0..whole.len() {
        assert!(read(&[&whole[..cut]], 3).is_err(), "{cut}");
    }
}
