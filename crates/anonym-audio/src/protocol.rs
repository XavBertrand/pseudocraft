//! What the application and the transcription process exchange: frames made of a
//! little-endian length and a JSON value.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::{Refusal, VoiceSpan, Word};

pub const SCHEMA: u8 = 1;
/// Largest frame in either direction.
pub const MAX_FRAME: usize = 1 << 20;
/// Largest number of bytes the application accepts from one run.
pub const MAX_OUTPUT: u64 = 64 << 20;
pub const MAX_WORDS: usize = 200_000;
pub const MAX_SPANS: usize = 100_000;
pub const MAX_WORD_BYTES: usize = 200;
pub const MAX_VOCABULARY: usize = 200;
pub const MAX_VOCABULARY_BYTES: usize = 80;
/// Voices the separation model can tell apart, with room to spare.
pub const MAX_VOICES: u32 = 16;
/// Items per `words` or `voices` frame.
pub const BATCH: usize = 1_000;
/// Longest stretch of sound handed back to be listened to.
pub const MAX_CLIP_MS: u64 = 120_000;
/// Samples per `sound` frame.
pub const SOUND_BATCH: usize = 8_000;

/// A stretch of the recording to hand back instead of transcribing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Sent once on the standard input. Context words travel here and nowhere else:
/// never on a command line, in the environment or in a log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub schema: u8,
    /// Read-only handle on the recording, inherited by the process.
    pub audio_handle: u64,
    pub threads: u8,
    pub vocabulary: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Clip>,
}

impl Request {
    pub fn is_valid(&self) -> bool {
        self.schema == SCHEMA
            && self.clip.is_none_or(|clip| {
                clip.start_ms < clip.end_ms && clip.end_ms - clip.start_ms <= MAX_CLIP_MS
            })
            && (1..=64).contains(&self.threads)
            && self.vocabulary.len() <= MAX_VOCABULARY
            && self.vocabulary.iter().all(|word| {
                !word.trim().is_empty()
                    && word.len() <= MAX_VOCABULARY_BYTES
                    && !word.chars().any(char::is_control)
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Decoding,
    Voices,
    Words,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    Progress {
        stage: Stage,
        done_ms: u64,
        total_ms: u64,
    },
    Words {
        words: Vec<Word>,
    },
    Voices {
        spans: Vec<VoiceSpan>,
    },
    /// Sound asked for by a `clip`, mono at 16 kHz.
    Sound {
        samples: Vec<i16>,
    },
    /// Last frame of a success: what was sent is now complete.
    Done {
        duration_ms: u64,
        words: usize,
        spans: usize,
    },
    /// Last frame of a failure: what was sent is to be thrown away.
    Refused {
        code: String,
    },
}

/// Why there is no transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Recording(Refusal),
    CpuUnsupported,
    Unconfined,
    /// The process to run is not the one the application was built with.
    WorkerUnverified,
    ModelUnavailable,
    Engine,
    /// The process stopped before the end: crash, kill, memory limit.
    Interrupted,
    /// The process sent something the application does not accept.
    Protocol,
    Cancelled,
}

impl Failure {
    const OWN: [Self; 8] = [
        Self::CpuUnsupported,
        Self::Unconfined,
        Self::WorkerUnverified,
        Self::ModelUnavailable,
        Self::Engine,
        Self::Interrupted,
        Self::Protocol,
        Self::Cancelled,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Recording(refusal) => refusal.code(),
            Self::CpuUnsupported => "cpu_unsupported",
            Self::Unconfined => "unconfined",
            Self::WorkerUnverified => "worker_unverified",
            Self::ModelUnavailable => "model_unavailable",
            Self::Engine => "engine",
            Self::Interrupted => "interrupted",
            Self::Protocol => "protocol",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Refusal::ALL
            .into_iter()
            .map(Self::Recording)
            .chain(Self::OWN)
            .find(|failure| failure.code() == code)
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Recording(refusal) => refusal.message(),
            Self::CpuUnsupported => {
                "Le processeur de cet ordinateur est trop ancien pour la transcription (AVX2 requis)."
            }
            Self::Unconfined => {
                "La transcription ne peut pas être isolée sur cet ordinateur : elle n'est pas lancée."
            }
            Self::WorkerUnverified => "Le composant de transcription est absent ou modifié.",
            Self::ModelUnavailable => "Les modèles de transcription sont absents ou modifiés.",
            Self::Engine | Self::Interrupted | Self::Protocol => {
                "La transcription a échoué. Aucun résultat n'est conservé."
            }
            Self::Cancelled => "Traitement annulé.",
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for Failure {}

pub fn write_frame(mut out: impl Write, value: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(value).map_err(io::Error::other)?;
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err(io::Error::other("frame size"));
    }
    out.write_all(&(body.len() as u32).to_le_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

/// `Ok(None)` when the stream ends between two frames; a stream cut inside a
/// frame is `Interrupted`.
pub fn read_frame(mut input: impl Read) -> Result<Option<Vec<u8>>, Failure> {
    let mut length = [0u8; 4];
    let mut filled = 0;
    while filled < 4 {
        match input.read(&mut length[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(Failure::Interrupted),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Failure::Interrupted),
        }
    }
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(Failure::Protocol);
    }
    let mut body = vec![0; length];
    input
        .read_exact(&mut body)
        .map_err(|_| Failure::Interrupted)?;
    Ok(Some(body))
}
