//! Invented recordings (a 440 Hz tone) made with ffmpeg for these tests.

use std::io::Cursor;
use std::ops::ControlFlow;

use anonym_audio::{Decoded, Limits, Refusal, SAMPLE_RATE, decode};

const WAV: &[u8] = include_bytes!("fixtures/tone.wav");
const M4A: &[u8] = include_bytes!("fixtures/tone.m4a");
const FASTSTART: &[u8] = include_bytes!("fixtures/faststart.m4a");
const MP3: &[u8] = include_bytes!("fixtures/tone.mp3");
const PLAIN_MP3: &[u8] = include_bytes!("fixtures/plain.mp3");

fn read(bytes: &[u8]) -> Result<(Decoded, Vec<f32>), Refusal> {
    read_within(bytes, Limits::default())
}

fn read_within(bytes: &[u8], limits: Limits) -> Result<(Decoded, Vec<f32>), Refusal> {
    let mut samples = Vec::new();
    let decoded = decode(Cursor::new(bytes.to_vec()), limits, |chunk| {
        samples.extend_from_slice(chunk);
        ControlFlow::Continue(())
    })?;
    Ok((decoded, samples))
}

#[test]
fn reads_the_three_formats_as_sixteen_kilohertz() {
    for (name, bytes) in [
        ("wav", WAV),
        ("m4a", M4A),
        ("faststart", FASTSTART),
        ("mp3", MP3),
        ("mp3 without Xing", PLAIN_MP3),
    ] {
        let (decoded, samples) = read(bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(decoded.samples, samples.len() as u64, "{name}");
        // Two seconds, give or take the encoder's padding.
        let seconds = samples.len() as f64 / f64::from(SAMPLE_RATE);
        assert!((1.95..2.2).contains(&seconds), "{name}: {seconds}");
        let middle = &samples[8_000..24_000];
        let rms = (middle.iter().map(|x| x * x).sum::<f32>() / middle.len() as f32).sqrt();
        assert!(rms > 0.05, "{name}: {rms}");
    }
}

#[test]
fn every_cut_of_a_recording_that_declares_its_length_is_refused() {
    for (name, bytes) in [
        ("wav", WAV),
        ("m4a", M4A),
        ("faststart", FASTSTART),
        ("mp3", MP3),
    ] {
        for cut in 0..bytes.len() {
            assert!(read(&bytes[..cut]).is_err(), "{name} cut at {cut}");
        }
    }
}

/// An MP3 without a Xing frame declares no length: a cut exactly between two
/// frames cannot be seen. Any other cut is refused.
#[test]
fn a_plain_mp3_is_only_accepted_when_cut_between_two_frames() {
    // 24 kbit/s at 16 kHz, MPEG-2: frames of 108 bytes.
    let whole = read(PLAIN_MP3).unwrap().0.samples;
    let mut accepted = Vec::new();
    for cut in 0..PLAIN_MP3.len() {
        if let Ok((decoded, _)) = read(&PLAIN_MP3[..cut]) {
            assert!(decoded.samples < whole);
            accepted.push(cut);
        }
    }
    assert!(!accepted.is_empty());
    for pair in accepted.windows(2) {
        assert!(pair[1] - pair[0] >= 100, "{pair:?}");
    }
}

#[test]
fn refusals_are_distinct_and_named() {
    assert_eq!(read(&[]).unwrap_err(), Refusal::Empty);
    assert_eq!(
        read(b"not a recording at all").unwrap_err(),
        Refusal::NotARecording
    );
    assert_eq!(
        read(include_bytes!("fixtures/video.mp4")).unwrap_err(),
        Refusal::Video
    );
    for other in [
        &include_bytes!("fixtures/tone.ogg")[..],
        include_bytes!("fixtures/lossless.m4a"),
        b"#!AMR\n\x3c\x00\x00\x00\x00\x00\x00\x00\x00\x00",
    ] {
        assert_eq!(read(other).unwrap_err(), Refusal::UnsupportedFormat);
    }
    let mut encrypted = M4A.to_vec();
    let at = encrypted.windows(4).rposition(|w| w == b"mp4a").unwrap();
    encrypted[at..at + 4].copy_from_slice(b"enca");
    assert_eq!(read(&encrypted).unwrap_err(), Refusal::Encrypted);
    assert_eq!(read(&WAV[..WAV.len() / 2]).unwrap_err(), Refusal::Truncated);
    assert_eq!(read(&M4A[..M4A.len() / 2]).unwrap_err(), Refusal::Truncated);
    // Sound the header does not count would be dropped without a word.
    let mut longer = WAV.to_vec();
    longer.extend_from_slice(&[1; 4_000]);
    assert_eq!(read(&longer).unwrap_err(), Refusal::Damaged);
    let mut garbage = PLAIN_MP3.to_vec();
    garbage.extend_from_slice(&[0x55; 4_000]);
    assert_eq!(read(&garbage).unwrap_err(), Refusal::Damaged);
}

#[test]
fn a_streamed_wav_of_unknown_length_is_not_called_cut() {
    let data = WAV.windows(4).position(|w| w == b"data").unwrap() + 4;
    for size in [[0; 4], [0xff; 4]] {
        for at in [4, data] {
            let mut streamed = WAV.to_vec();
            streamed[at..at + 4].copy_from_slice(&size);
            assert_eq!(
                read(&streamed).unwrap_err(),
                Refusal::UnsupportedFormat,
                "{at}"
            );
        }
    }
}

#[test]
fn limits_are_enforced() {
    let limits = Limits {
        max_seconds: 1,
        ..Limits::default()
    };
    for bytes in [WAV, M4A, MP3] {
        assert_eq!(read_within(bytes, limits).unwrap_err(), Refusal::TooLong);
    }
    let limits = Limits {
        max_bytes: 100,
        ..Limits::default()
    };
    assert_eq!(read_within(WAV, limits).unwrap_err(), Refusal::TooLarge);
}

#[test]
fn the_caller_can_cancel() {
    let mut chunks = 0;
    let result = decode(Cursor::new(WAV.to_vec()), Limits::default(), |_| {
        chunks += 1;
        ControlFlow::Break(())
    });
    assert_eq!(result.unwrap_err(), Refusal::Cancelled);
    assert_eq!(chunks, 1);
}

#[test]
fn damaged_bytes_never_panic() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    // Raise for a longer campaign: AUDIO_DAMAGE_ROUNDS=20000 cargo test --release.
    let rounds = std::env::var("AUDIO_DAMAGE_ROUNDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(300);
    for bytes in [WAV, M4A, FASTSTART, MP3, PLAIN_MP3] {
        for _ in 0..rounds {
            let mut damaged = bytes.to_vec();
            for _ in 0..1 + next() % 8 {
                // Half the hits in the first bytes, where the headers are.
                let span = if next() % 2 == 0 { 700 } else { damaged.len() };
                let at = next() as usize % span.min(damaged.len());
                damaged[at] = next() as u8;
            }
            let _ = read(&damaged);
        }
    }
}
