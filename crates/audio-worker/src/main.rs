//! `pseudocraft-audio-worker`: one recording in, its words and voices out.
//!
//! No argument, no environment variable, no file of its own. The request comes on
//! the standard input, the recording through an inherited read-only handle, the
//! models from the current directory; the answer leaves on the standard output.

mod confine;
mod engine;
#[cfg(feature = "confinement-probe")]
mod probe;

use std::io::{self, Write};
use std::ops::ControlFlow;
use std::process::ExitCode;
use std::sync::Mutex;

use anonym_audio::protocol::{
    BATCH, Failure, MAX_FRAME, Message, Request, Stage, read_frame, write_frame,
};
use anonym_audio::{Limits, SAMPLE_RATE, VoiceSpan, Word, cpu_supported, decode};

/// How the work is shared; fixed outside measurement builds.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tuning {
    pub parallel: bool,
    pub voice_threads: i32,
    pub word_threads: i32,
    pub chunk_seconds: usize,
}

fn tuning(threads: u8) -> Tuning {
    #[cfg(feature = "bench")]
    if let Ok(text) = std::fs::read_to_string("bench.json")
        && let Ok(tuning) = serde_json::from_str(&text)
    {
        return tuning;
    }
    let threads = i32::from(threads);
    Tuning {
        parallel: false,
        voice_threads: threads,
        word_threads: threads,
        chunk_seconds: 120,
    }
}

fn send(message: &Message) -> Result<(), Failure> {
    write_frame(io::stdout().lock(), message).map_err(|_| Failure::Interrupted)
}

#[cfg(windows)]
fn recording(handle: u64) -> Result<std::fs::File, Failure> {
    use std::os::windows::io::FromRawHandle;
    if handle == 0 || handle == u64::MAX {
        return Err(Failure::Protocol);
    }
    // SAFETY: the launcher put this handle in the list this process inherits, and
    // nothing else here owns it.
    Ok(unsafe { std::fs::File::from_raw_handle(handle as usize as *mut _) })
}

/// Measurement builds elsewhere: the recording follows the request.
#[cfg(not(windows))]
fn recording(_: u64) -> Result<io::Cursor<Vec<u8>>, Failure> {
    use std::io::Read;
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(Limits::default().max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Protocol)?;
    Ok(io::Cursor::new(bytes))
}

fn run() -> Result<(), Failure> {
    confine::require().map_err(|()| Failure::Unconfined)?;
    if !cpu_supported() {
        return Err(Failure::CpuUnsupported);
    }
    #[cfg(feature = "confinement-probe")]
    if probe::run() {
        return Ok(());
    }
    let frame = read_frame(io::stdin().lock())?.ok_or(Failure::Protocol)?;
    let request: Request = serde_json::from_slice(&frame).map_err(|_| Failure::Protocol)?;
    if !request.is_valid() {
        return Err(Failure::Protocol);
    }

    // The whole recording is decoded before any model hears it: a defect found
    // at the end costs nothing that would have to be thrown away.
    let mut samples: Vec<i16> = Vec::new();
    let decoded = decode(
        recording(request.audio_handle)?,
        Limits::default(),
        |chunk| {
            samples.extend(
                chunk
                    .iter()
                    .map(|&s| (s * 32_768.0).clamp(-32_768.0, 32_767.0) as i16),
            );
            ControlFlow::Continue(())
        },
    )
    .map_err(Failure::Recording)?;
    let total_ms = decoded.duration_ms();
    send(&Message::Progress {
        stage: Stage::Decoding,
        done_ms: total_ms,
        total_ms,
    })?;
    debug_assert_eq!(
        total_ms,
        samples.len() as u64 * 1000 / u64::from(SAMPLE_RATE)
    );

    // A lost pipe cannot be answered; the run ends on the next frame anyway.
    let report = Mutex::new(|message| {
        let _ = send(&message);
    });
    let (spans, words) = engine::run(
        &samples,
        &request.vocabulary,
        tuning(request.threads),
        &report,
    )?;
    answer(total_ms, &spans, &words)
}

fn answer(duration_ms: u64, spans: &[VoiceSpan], words: &[Word]) -> Result<(), Failure> {
    const _: () = assert!(BATCH * 600 < MAX_FRAME);
    for batch in spans.chunks(BATCH) {
        send(&Message::Voices {
            spans: batch.to_vec(),
        })?;
    }
    for batch in words.chunks(BATCH) {
        send(&Message::Words {
            words: batch.to_vec(),
        })?;
    }
    send(&Message::Done {
        duration_ms,
        words: words.len(),
        spans: spans.len(),
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            // A fixed code and nothing else: no path, no content, no engine text.
            let _ = send(&Message::Refused {
                code: failure.code().into(),
            });
            let _ = io::stdout().flush();
            ExitCode::from(2)
        }
    }
}
