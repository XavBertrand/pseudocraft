//! The transcription pack: the two audio models and their licences, at one
//! commit of two repositories, installed as every other pack.
//!
//! Both repositories name their licence and notice alike, and the transcription
//! process reads both models from one folder: here those four files are told
//! apart by a prefix.
use crate::model_store::{self, Asset, Error, Install};
use anonym_audio::models::{NEMOTRON, PARAKEET};
use std::path::Path;

const LOCK: &str = ".download.lock";

macro_rules! parakeet {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/XB82/parakeet-ultra-gguf/resolve/",
            "4ad33538f55fbeee1ccb0f02acebf6ad0fce43e3/",
            $file
        )
    };
}

macro_rules! nemotron {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/XB82/nemotron-3-diarization-gguf/resolve/",
            "34b2ef0db8952bc1ed72f16802d3a09c85413219/",
            $file
        )
    };
}

/// Whether both models are on disk, sizes only: the licences beside them are
/// installed with them but not read to transcribe.
pub fn models_present(dir: &Path) -> bool {
    [PARAKEET, NEMOTRON].iter().all(|model| {
        std::fs::metadata(dir.join(model.file))
            .is_ok_and(|meta| meta.is_file() && meta.len() == model.bytes)
    })
}

pub const FILES: [Asset<'static>; 6] = [
    Asset {
        name: "parakeet-ultra.LICENSE",
        bytes: 18_657,
        sha256: "9ba9550ad48438d0836ddab3da480b3b69ffa0aac7b7878b5a0039e7ab429411",
        url: parakeet!("LICENSE"),
    },
    Asset {
        name: "parakeet-ultra.NOTICE",
        bytes: 1_288,
        sha256: "82f9f02797f256faf38131d12883fc569bd73c2301425c4f4263523b33e555a8",
        url: parakeet!("NOTICE"),
    },
    Asset {
        name: PARAKEET.file,
        bytes: PARAKEET.bytes,
        sha256: PARAKEET.sha256,
        url: parakeet!("parakeet-ultra-Q8_0.gguf"),
    },
    Asset {
        name: "nemotron-diarization.LICENSE",
        bytes: 2_629,
        sha256: "be21b29b1c69af5b4a4e60a6bd7bc933eec374e52be29d1ebb9e6a17a6588491",
        url: nemotron!("LICENSE"),
    },
    Asset {
        name: "nemotron-diarization.NOTICE",
        bytes: 907,
        sha256: "40cd5fd8f351543973831155b467621eb25d490ecc3d0f09f921e5b3043420ae",
        url: nemotron!("NOTICE"),
    },
    Asset {
        name: NEMOTRON.file,
        bytes: NEMOTRON.bytes,
        sha256: NEMOTRON.sha256,
        url: nemotron!("Nemotron-3-Diarization-Q8_0.gguf"),
    },
];

/// The size of the whole pack.
pub fn bytes() -> u64 {
    FILES.iter().map(|file| file.bytes).sum()
}

/// Makes the pack of `dir` complete and verified. Nothing is fetched unless
/// `allowed`, which also cancels a running transfer.
pub fn prepare(
    dir: &Path,
    allowed: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    install(dir, None, allowed, progress)
}

/// Copies the pack from a folder, each file checked as a downloaded one.
pub fn import(dir: &Path, source: &Path) -> Result<(), Error> {
    install(dir, Some(source), || false, |_, _| {}).map_err(|error| match error {
        // A folder without every file is not this pack.
        Error::Missing => Error::Integrity,
        other => other,
    })
}

fn install(
    dir: &Path,
    previous: Option<&Path>,
    allowed: impl Fn() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    Install {
        dir,
        lock: LOCK,
        previous,
        origin: model_store::PUBLIC,
    }
    .run(&FILES, allowed, progress)
}
