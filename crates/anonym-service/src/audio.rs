//! A recording: opened once, transcribed by the confined process, kept in memory
//! until it is accepted. Nothing of it is copied or written by the application,
//! and no message here carries its name or its words.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use anonym_audio::protocol::{Failure, Stage};
use anonym_audio::{Assembly, Limits, Output, assemble};
pub use anonym_audio::{Progress, Transcript};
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

    pub fn transcript(&self) -> &Transcript {
        &self.transcript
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
    use anonym_audio::{cpu_supported, receive};
    use pseudocraft_windows_sandbox_probe::{AudioSandbox, WORKER_EXE};
    use std::sync::atomic::AtomicU32;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// Three hours of sound on a slow machine, with room to spare.
    const DEADLINE: Duration = Duration::from_secs(4 * 3600);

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

    pub(super) fn run(
        recording: &File,
        settings: &Settings,
        cancelled: &AtomicBool,
        progress: impl FnMut(Progress),
    ) -> Result<Output, Failure> {
        if !cpu_supported() {
            return Err(Failure::CpuUnsupported);
        }
        // Declared first, removed last: after the process and the open models.
        let staging = Staging::create()?;
        let mut sandbox =
            AudioSandbox::new(&staging.name, &staging.path).map_err(|_| Failure::Unconfined)?;
        std::fs::copy(&settings.worker, staging.path.join(WORKER_EXE))
            .map_err(|_| Failure::Unconfined)?;
        let mut held = Vec::new();
        for model in MODELS {
            held.push(stage(model, &settings.models, &staging.path, cancelled)?);
        }
        let request = Request {
            schema: SCHEMA,
            audio_handle: 0,
            threads: settings.threads,
            vocabulary: settings.vocabulary.clone(),
        };
        if !request.is_valid() {
            return Err(Failure::Protocol);
        }
        let mut worker = sandbox
            .spawn(
                &staging.path,
                recording,
                |audio_handle| {
                    let mut frame = Vec::new();
                    // Writing to memory: the only failure is an oversized frame,
                    // which the check above excludes and the process refuses.
                    let _ = write_frame(
                        &mut frame,
                        &Request {
                            audio_handle,
                            ..request
                        },
                    );
                    frame
                },
                DEADLINE,
            )
            .map_err(|_| Failure::Unconfined)?;
        let output = worker.output().ok_or(Failure::Interrupted)?;
        let killer = worker.killer();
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
            let result = receive(
                output,
                || {
                    worker
                        .take()
                        .and_then(|worker| worker.wait(Duration::from_secs(30)).ok())
                        .is_some_and(|exit| exit.success)
                },
                cancelled,
                progress,
            );
            over.store(true, Ordering::Release);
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
}

#[cfg(test)]
mod tests;
