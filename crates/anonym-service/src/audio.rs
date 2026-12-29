//! A recording: opened once, transcribed by the confined process, kept in memory
//! until it is accepted. Nothing of it is copied or written by the application,
//! and no message here carries its name or its words.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use anonym_audio::protocol::{Failure, Stage};

/// The worker this build was made with, as PDFium's: fixed at compile time.
#[cfg_attr(not(windows), allow(dead_code))]
const WORKER_SHA256: Option<&str> = option_env!("PSEUDOCRAFT_AUDIO_WORKER_SHA256");
pub use anonym_audio::Progress;
use anonym_audio::protocol::{Clip, MAX_CLIP_MS, MAX_VOCABULARY, MAX_VOCABULARY_BYTES};
use anonym_audio::{Assembly, Content, Limits, Output, Speaker, Transcript, assemble};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::files::{self, Source};

/// The extensions which take the audio route. The content decides what is read.
pub const EXTENSIONS: [&str; 5] = ["m4a", "mp4", "mp3", "wav", "aac"];

/// A verified recording, held open: on Windows nothing can then change it.
pub struct AudioInput {
    source: Source,
    file: File,
    digest: [u8; 32],
}

impl AudioInput {
    pub(crate) fn open(path: &Path) -> Result<Self, files::Error> {
        let limit = Limits::default().max_bytes;
        let (source, mut file) = files::open_recording(path, &EXTENSIONS, limit)?;
        let mut hash = Sha256::new();
        let mut block = vec![0; 1 << 20];
        let mut length = 0u64;
        loop {
            let read = file
                .read(&mut block)
                .map_err(|_| files::Error::ReadFailed)?;
            if read == 0 {
                break;
            }
            length += read as u64;
            if length > limit {
                return Err(files::Error::FileTooLarge);
            }
            hash.update(&block[..read]);
        }
        Ok(Self {
            source,
            file,
            digest: hash.finalize().into(),
        })
    }
}

/// One turn of speech as it is shown. No `text`: speech nobody wrote down.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paragraph {
    pub start_ms: u64,
    pub end_ms: u64,
    /// `None`: nobody in particular.
    pub voice: Option<u8>,
    pub text: Option<String>,
    /// Some of its words may belong to another voice.
    pub uncertain: bool,
}

/// The expected names, cut down to what the process accepts.
pub fn vocabulary(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if !name.is_empty()
            && name.len() <= MAX_VOCABULARY_BYTES
            && !name.chars().any(char::is_control)
            && !kept.contains(&name)
            && kept.len() < MAX_VOCABULARY
        {
            kept.push(name);
        }
    }
    kept
}

/// Copies the worker into `destination` and returns the copy, held open against
/// any change, only if its digest is `pin`. Verifying the copy and not the
/// source leaves nothing to swap between the check and the launch.
#[cfg_attr(not(windows), allow(dead_code))]
fn verified_copy(source: &Path, destination: &Path, pin: Option<&str>) -> Result<File, Failure> {
    let pin = pin.ok_or(Failure::WorkerUnverified)?;
    let refuse = |_| Failure::WorkerUnverified;
    std::fs::copy(source, destination).map_err(refuse)?;
    let mut copy = files::open_read(destination).map_err(refuse)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut copy, &mut hash).map_err(refuse)?;
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !digest.eq_ignore_ascii_case(pin) {
        return Err(Failure::WorkerUnverified);
    }
    Ok(copy)
}

/// Where the worker and the verified models are, and how to run them.
pub struct Settings {
    pub worker: PathBuf,
    pub models: PathBuf,
    /// Names the user expects. Sent through the pipe, never on a command line.
    pub vocabulary: Vec<String>,
    pub threads: u8,
}

/// A transcription waiting to be read and accepted. In memory only: closing the
/// application loses it.
pub struct AudioSession {
    source: Source,
    digest: [u8; 32],
    duration_ms: u64,
    transcript: Transcript,
}

impl AudioSession {
    fn new(source: Source, digest: [u8; 32], output: &Output) -> Self {
        Self {
            source,
            digest,
            duration_ms: output.duration_ms,
            transcript: assemble(&output.words, &output.spans, Assembly::default()),
        }
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    /// The paragraphs to read, correct and listen to.
    pub fn paragraphs(&self) -> Vec<Paragraph> {
        let paragraphs = &self.transcript.paragraphs;
        paragraphs
            .iter()
            .enumerate()
            .map(|(index, paragraph)| {
                let voice = match paragraph.speaker {
                    Speaker::Voice(voice) => Some(voice),
                    Speaker::Unknown => None,
                };
                let next = paragraphs.get(index + 1).map(|next| next.start_ms);
                let (end_ms, text, uncertain) = match &paragraph.content {
                    Content::Words(words) => (
                        words.iter().map(|w| w.word.end_ms).max(),
                        Some(
                            words
                                .iter()
                                .map(|w| w.word.text.trim())
                                .collect::<Vec<_>>()
                                .join(" "),
                        ),
                        words.iter().any(|w| w.uncertain),
                    ),
                    Content::NotTranscribed { end_ms } => (Some(*end_ms), None, false),
                };
                Paragraph {
                    start_ms: paragraph.start_ms,
                    end_ms: end_ms.or(next).unwrap_or(self.duration_ms),
                    voice,
                    text,
                    uncertain,
                }
            })
            .collect()
    }

    /// The sound between two instants, at most [`MAX_CLIP_MS`] of it, decoded by
    /// the confined process. The recording must still be the one transcribed.
    pub fn play(
        &self,
        start_ms: u64,
        end_ms: u64,
        settings: &Settings,
        cancelled: &AtomicBool,
    ) -> Result<Vec<i16>, Failure> {
        let gone = Failure::Recording(anonym_audio::Refusal::Unreadable);
        let mut input = AudioInput::open(&self.source.path).map_err(|_| gone)?;
        if input.digest != self.digest {
            return Err(gone);
        }
        input.file.seek(SeekFrom::Start(0)).map_err(|_| gone)?;
        let end_ms = end_ms.min(self.duration_ms).max(start_ms + 1);
        let clip = Clip {
            start_ms,
            end_ms: end_ms.min(start_ms.saturating_add(MAX_CLIP_MS)),
        };
        confined::play(&input.file, clip, settings, cancelled)
    }

    /// The recording it was made from, as it was then.
    pub fn source(&self) -> (&Source, [u8; 32]) {
        (&self.source, self.digest)
    }
}

/// Transcribes `input` in the confined process. Blocks for minutes: the caller
/// holds no lock. Setting `cancelled` kills the process at once; `progress` is
/// called as it advances. Nothing is returned before the whole run succeeded.
pub fn transcribe(
    mut input: AudioInput,
    settings: &Settings,
    cancelled: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<AudioSession, Failure> {
    // The handle is shared with the process, position included.
    input
        .file
        .seek(SeekFrom::Start(0))
        .map_err(|_| Failure::Interrupted)?;
    if cancelled.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    let output = confined::run(&input.file, settings, cancelled, progress)?;
    Ok(AudioSession::new(input.source, input.digest, &output))
}

#[cfg(windows)]
mod confined {
    use super::*;
    use anonym_audio::models::{MODELS, stage};
    use anonym_audio::protocol::{Request, SCHEMA, write_frame};
    use anonym_audio::{SAMPLE_RATE, cpu_supported, receive, receive_clip};
    use pseudocraft_windows_sandbox_probe::{AudioSandbox, AudioWorker, Killer, WORKER_EXE};
    use std::sync::atomic::AtomicU32;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// Three hours of sound on a slow machine, with room to spare.
    const DEADLINE: Duration = Duration::from_secs(4 * 3600);
    /// Decoding a whole recording, to play a part of it.
    const CLIP_DEADLINE: Duration = Duration::from_secs(120);

    /// The private directory the process may read, removed with this value.
    struct Staging {
        path: PathBuf,
        name: String,
    }

    impl Staging {
        fn create() -> Result<Self, Failure> {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Failure::Unconfined)?;
            let name = format!(
                "PseudoCraft.AUDIO.{}.{}.{}",
                std::process::id(),
                now.as_millis(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(&name);
            std::fs::create_dir(&path).map_err(|_| Failure::Unconfined)?;
            Ok(Self { path, name })
        }
    }

    impl Drop for Staging {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// Ends the watcher even when what it watches panics.
    struct Over<'a>(&'a AtomicBool);

    impl Drop for Over<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    /// One confined run. The fields are dropped in this order: the process and
    /// its sandbox first, the open files next, the directory last.
    struct Run {
        worker: Option<AudioWorker>,
        _sandbox: AudioSandbox,
        _held: Vec<File>,
        _staging: Staging,
    }

    impl Run {
        fn start(
            recording: &File,
            settings: &Settings,
            clip: Option<Clip>,
            cancelled: &AtomicBool,
        ) -> Result<Self, Failure> {
            if !cpu_supported() {
                return Err(Failure::CpuUnsupported);
            }
            let staging = Staging::create()?;
            let mut sandbox =
                AudioSandbox::new(&staging.name, &staging.path).map_err(|_| Failure::Unconfined)?;
            let worker = staging.path.join(WORKER_EXE);
            let mut held = vec![verified_copy(&settings.worker, &worker, WORKER_SHA256)?];
            // Playing a part of the recording loads no model.
            if clip.is_none() {
                for model in MODELS {
                    held.push(stage(model, &settings.models, &staging.path, cancelled)?);
                }
            }
            let request = Request {
                schema: SCHEMA,
                audio_handle: 0,
                threads: settings.threads,
                vocabulary: match clip {
                    None => settings.vocabulary.clone(),
                    Some(_) => Vec::new(),
                },
                clip,
            };
            if !request.is_valid() {
                return Err(Failure::Protocol);
            }
            let worker = sandbox
                .spawn(
                    &staging.path,
                    recording,
                    |audio_handle| {
                        let mut frame = Vec::new();
                        // Writing to memory: the only failure is an oversized
                        // frame, which the check above excludes.
                        let _ = write_frame(
                            &mut frame,
                            &Request {
                                audio_handle,
                                ..request
                            },
                        );
                        frame
                    },
                    if clip.is_some() {
                        CLIP_DEADLINE
                    } else {
                        DEADLINE
                    },
                )
                .map_err(|_| Failure::Unconfined)?;
            Ok(Self {
                worker: Some(worker),
                _sandbox: sandbox,
                _held: held,
                _staging: staging,
            })
        }

        /// Hands the output to `read`, killing the process as soon as
        /// `cancelled` is set or the answer is refused.
        fn read<T>(
            mut self,
            cancelled: &AtomicBool,
            read: impl FnOnce(File, &mut dyn FnMut() -> bool) -> Result<T, Failure>,
        ) -> Result<T, Failure> {
            let mut worker = self.worker.take().ok_or(Failure::Interrupted)?;
            let output = worker.output().ok_or(Failure::Interrupted)?;
            let killer: Killer = worker.killer();
            let over = AtomicBool::new(false);
            let mut worker = Some(worker);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !over.load(Ordering::Acquire) {
                        if cancelled.load(Ordering::Acquire) {
                            killer.kill();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                });
                let _over = Over(&over);
                let result = read(output, &mut || {
                    worker
                        .take()
                        .and_then(|worker| worker.wait(Duration::from_secs(30)).ok())
                        .is_some_and(|exit| exit.success)
                });
                // After a refused frame the process may still run.
                if result.is_err() {
                    killer.kill();
                }
                if let Some(worker) = worker.take() {
                    let _ = worker.wait(Duration::from_secs(10));
                }
                result
            })
        }
    }

    pub(super) fn run(
        recording: &File,
        settings: &Settings,
        cancelled: &AtomicBool,
        progress: impl FnMut(Progress),
    ) -> Result<Output, Failure> {
        Run::start(recording, settings, None, cancelled)?.read(cancelled, |output, exited_well| {
            receive(output, exited_well, cancelled, progress)
        })
    }

    pub(super) fn play(
        recording: &File,
        clip: Clip,
        settings: &Settings,
        cancelled: &AtomicBool,
    ) -> Result<Vec<i16>, Failure> {
        let longest = (clip.end_ms - clip.start_ms) as usize * SAMPLE_RATE as usize / 1000;
        Run::start(recording, settings, Some(clip), cancelled)?
            .read(cancelled, |output, exited_well| {
                receive_clip(output, exited_well, cancelled, longest)
            })
    }
}

#[cfg(not(windows))]
mod confined {
    use super::*;

    /// There is no confinement here, and no unconfined fallback.
    pub(super) fn run(
        _: &File,
        _: &Settings,
        _: &AtomicBool,
        _: impl FnMut(Progress),
    ) -> Result<Output, Failure> {
        Err(Failure::Unconfined)
    }

    pub(super) fn play(
        _: &File,
        _: Clip,
        _: &Settings,
        _: &AtomicBool,
    ) -> Result<Vec<i16>, Failure> {
        Err(Failure::Unconfined)
    }
}

#[cfg(test)]
mod tests;
