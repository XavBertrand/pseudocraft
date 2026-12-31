//! A recording: opened once, transcribed by the confined process, kept in memory
//! until it is accepted. Nothing of it is copied or written by the application,
//! and no message here carries its name or its words.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

mod review;

pub(crate) use review::check_recording;
pub use review::{AcceptRefusal, AudioReview, Recording};

pub use anonym_audio::Refusal;
pub use anonym_audio::Turn;
pub use anonym_audio::protocol::{Failure, Stage};

/// The worker this build was made with, as PDFium's: fixed at compile time.
#[cfg_attr(not(windows), allow(dead_code))]
const WORKER_SHA256: Option<&str> = option_env!("PSEUDOCRAFT_AUDIO_WORKER_SHA256");
pub use anonym_audio::Progress;
use anonym_audio::protocol::{MAX_VOCABULARY, MAX_VOCABULARY_BYTES};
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
    size: u64,
}

impl AudioInput {
    /// Whether the recording is still there, as it was when it was chosen.
    pub fn unchanged(&self) -> bool {
        Self::open(&self.source.path).is_ok_and(|now| now.digest == self.digest)
    }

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
            size: length,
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
    /// When each word starts, to cut the paragraph where the user says.
    pub words: Vec<Spoken>,
    /// Words which look like an expected name written otherwise.
    pub spellings: Vec<Spelled>,
}

/// One of them, in UTF-16 units of the text as the window counts them.
#[derive(Clone, Debug, Serialize)]
pub struct Spelled {
    pub start: usize,
    pub end: usize,
    pub name: String,
    /// No doubt: written so unless the user undoes it.
    pub certain: bool,
}

/// The expected names against the text of one paragraph.
fn spelled(text: &str, expected: &[String], known: &[String]) -> Vec<Spelled> {
    #[cfg(feature = "nominal-dictionary")]
    let (common, given) = {
        use anonym_core::txt::nominal_dictionary::lexicon;
        (lexicon::is_common_word, |word: &str| {
            lexicon::female_share(word).is_some()
        })
    };
    // Without the lists, nothing is certain.
    #[cfg(not(feature = "nominal-dictionary"))]
    let (common, given) = (|_: &str| true, |_: &str| true);
    let at = |byte: usize| text[..byte].encode_utf16().count();
    anonym_core::txt::spoken::spellings(text, expected, known, common, given)
        .into_iter()
        .map(|found| Spelled {
            start: at(found.span.start),
            end: at(found.span.end),
            name: found.name,
            certain: found.certain,
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spoken {
    pub start_ms: u64,
    pub text: String,
    /// The voices a doubtful word hesitates between: see [`Paragraph`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub between: Vec<u8>,
}

/// The sound of the transcript being read, decoded once and kept in memory
/// while it is read: at most 350 MB for three hours.
#[derive(Default)]
pub struct Listening {
    /// Raised to end what is being decoded, or waited for.
    stop: Mutex<Arc<AtomicBool>>,
    /// Held while decoding, so that there is never more than one process.
    sound: Mutex<Option<(u32, Arc<Vec<i16>>)>>,
}

impl Listening {
    /// The sound of transcript `id`, decoding it with `load` if it is not held.
    pub fn sound(
        &self,
        id: u32,
        load: impl FnOnce(&AtomicBool) -> Result<Vec<i16>, Failure>,
    ) -> Result<Arc<Vec<i16>>, Failure> {
        // Taken before waiting: a stop asked meanwhile reaches this request too.
        let stop = Arc::clone(&self.stop.lock().unwrap_or_else(PoisonError::into_inner));
        let mut sound = self.sound.lock().unwrap_or_else(PoisonError::into_inner);
        if stop.load(Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        if let Some((held, samples)) = &*sound
            && *held == id
        {
            return Ok(Arc::clone(samples));
        }
        *sound = None;
        let samples = Arc::new(load(&stop)?);
        if stop.load(Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        *sound = Some((id, Arc::clone(&samples)));
        Ok(samples)
    }

    /// Ends the decoding in progress, if any. Sound already held stays.
    pub fn stop(&self) {
        let mut stop = self.stop.lock().unwrap_or_else(PoisonError::into_inner);
        stop.store(true, Ordering::Release);
        *stop = Arc::default();
    }

    /// Ends the decoding and forgets the sound: the reading is over.
    pub fn release(&self) {
        self.stop();
        *self.sound.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub fn holds_sound(&self) -> bool {
        self.sound.try_lock().is_ok_and(|sound| sound.is_some())
    }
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
    size: u64,
    /// The names expected before transcribing.
    expected: Vec<String>,
    duration_ms: u64,
    transcript: Transcript,
}

impl AudioSession {
    fn new(input: AudioInput, expected: Vec<String>, output: &Output) -> Self {
        Self {
            source: input.source,
            digest: input.digest,
            size: input.size,
            expected,
            duration_ms: output.duration_ms,
            transcript: assemble(&output.words, &output.spans, Assembly::default()),
        }
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    /// An accepted transcript read back from its sealed text, to be corrected
    /// again, with the names of its voices. The recording is only its path and
    /// digest: it is checked when listened to. `None` when the text does not
    /// read back exactly.
    pub fn reread(
        approved: &str,
        source: Source,
        digest: [u8; 32],
        size: u64,
    ) -> Option<(Self, std::collections::HashMap<u8, String>)> {
        let (turns, names) = anonym_audio::parse_turns(approved)?;
        let duration_ms = anonym_audio::Limits::default().max_seconds * 1000;
        let paragraphs = turns
            .iter()
            .enumerate()
            .map(|(at, turn)| {
                // To the next turn; several may start within one second.
                let end_ms = turns
                    .get(at + 1)
                    .map_or(duration_ms, |next| next.start_ms)
                    .max(turn.start_ms + 1000);
                anonym_audio::Paragraph {
                    start_ms: turn.start_ms,
                    speaker: turn.voice.map_or(Speaker::Unknown, Speaker::Voice),
                    content: match &turn.text {
                        Some(text) => Content::Words(vec![anonym_audio::AssembledWord {
                            word: anonym_audio::Word {
                                text: text.clone(),
                                start_ms: turn.start_ms,
                                end_ms,
                            },
                            uncertain: false,
                            between: Vec::new(),
                        }]),
                        None => Content::NotTranscribed { end_ms },
                    },
                }
            })
            .collect();
        let session = Self {
            source,
            digest,
            size,
            expected: Vec::new(),
            duration_ms,
            transcript: Transcript { paragraphs },
        };
        Some((session, names))
    }

    /// The paragraphs to read, correct and listen to, held against the names
    /// expected and those the dossier `known`s.
    pub fn paragraphs(&self, known: &[String]) -> Vec<Paragraph> {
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
                let words = match &paragraph.content {
                    Content::Words(words) => words
                        .iter()
                        .map(|w| Spoken {
                            start_ms: w.word.start_ms,
                            text: w.word.text.trim().to_owned(),
                            between: w.between.clone(),
                        })
                        .collect(),
                    Content::NotTranscribed { .. } => Vec::new(),
                };
                Paragraph {
                    spellings: text
                        .as_deref()
                        .map_or_else(Vec::new, |text| spelled(text, &self.expected, known)),
                    words,
                    start_ms: paragraph.start_ms,
                    end_ms: end_ms.or(next).unwrap_or(self.duration_ms),
                    voice,
                    text,
                    uncertain,
                }
            })
            .collect()
    }

    /// The sound of the whole recording, decoded by the confined process. The
    /// recording must still be the one transcribed.
    pub fn sound(&self, settings: &Settings, cancelled: &AtomicBool) -> Result<Vec<i16>, Failure> {
        let gone = Failure::Recording(anonym_audio::Refusal::Unreadable);
        let mut input = AudioInput::open(&self.source.path).map_err(|_| gone)?;
        if input.digest != self.digest {
            return Err(gone);
        }
        input.file.seek(SeekFrom::Start(0)).map_err(|_| gone)?;
        confined::play(&input.file, settings, cancelled)
    }

    /// The recording it was made from, as it was then.
    pub fn source(&self) -> (&Source, [u8; 32]) {
        (&self.source, self.digest)
    }
}

/// A transcribed recording without the process which transcribes, for tests.
#[cfg(test)]
#[allow(dead_code)] // Used by the replays of the review by name.
pub(crate) fn transcribed(path: &Path, duration_ms: u64) -> AudioSession {
    let input = AudioInput::open(path).unwrap();
    let output = Output {
        duration_ms,
        words: Vec::new(),
        spans: Vec::new(),
    };
    AudioSession::new(input, Vec::new(), &output)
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
    Ok(AudioSession::new(
        input,
        settings.vocabulary.clone(),
        &output,
    ))
}

#[cfg(windows)]
mod confined {
    use super::*;
    use anonym_audio::models::{MODELS, stage};
    use anonym_audio::protocol::{Request, SCHEMA, write_frame};
    use anonym_audio::{SAMPLE_RATE, cpu_supported, receive, receive_sound};
    use pseudocraft_windows_sandbox_probe::{AudioSandbox, AudioWorker, Killer, WORKER_EXE};
    use std::sync::atomic::AtomicU32;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// Three hours of sound on a slow machine, with room to spare.
    const DEADLINE: Duration = Duration::from_secs(4 * 3600);
    /// Decoding a whole recording, to play a part of it.
    const PLAY_DEADLINE: Duration = Duration::from_secs(300);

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
            play: bool,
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
            if !play {
                for model in MODELS {
                    held.push(stage(model, &settings.models, &staging.path, cancelled)?);
                }
            }
            let request = Request {
                schema: SCHEMA,
                audio_handle: 0,
                threads: settings.threads,
                vocabulary: if play {
                    Vec::new()
                } else {
                    settings.vocabulary.clone()
                },
                play,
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
                    if play { PLAY_DEADLINE } else { DEADLINE },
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
        Run::start(recording, settings, false, cancelled)?.read(cancelled, |output, exited_well| {
            receive(output, exited_well, cancelled, progress)
        })
    }

    pub(super) fn play(
        recording: &File,
        settings: &Settings,
        cancelled: &AtomicBool,
    ) -> Result<Vec<i16>, Failure> {
        // The longest recording accepted, and a second of rounding.
        let longest = (Limits::default().max_seconds + 1) * u64::from(SAMPLE_RATE);
        Run::start(recording, settings, true, cancelled)?.read(cancelled, |output, exited_well| {
            receive_sound(output, exited_well, cancelled, longest)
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

    pub(super) fn play(_: &File, _: &Settings, _: &AtomicBool) -> Result<Vec<i16>, Failure> {
        Err(Failure::Unconfined)
    }
}

#[cfg(test)]
mod tests;
