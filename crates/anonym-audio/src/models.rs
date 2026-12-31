//! The pinned models, verified while they are copied into the private directory
//! the transcription process is allowed to read.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::protocol::Failure;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// The file of handy-computer/parakeet-ultra-gguf @
/// a1539be1b849ea7463b88343e5277b373d0c4ea9, unchanged.
pub const PARAKEET: Pinned = Pinned {
    file: "parakeet-ultra-Q8_0.gguf",
    bytes: 740_363_168,
    sha256: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
};

/// The file of handy-computer/Nemotron-3-Diarization-gguf @
/// dfb4385f5adcd8a108821404b787dbf3835b4590, unchanged.
pub const NEMOTRON: Pinned = Pinned {
    file: "Nemotron-3-Diarization-Q8_0.gguf",
    bytes: 108_664_384,
    sha256: "8bb6dbb3de10c94f2b413e83e0219f6a7c4a86e3a9be3074e2b46e17b9770028",
};

pub const MODELS: [Pinned; 2] = [PARAKEET, NEMOTRON];

/// Which models wrote a transcript, as its dossier records it: change it with
/// any of the pinned files above. 1 is the pair above.
pub const SET: u64 = 1;

/// Copies `model` from `source` into `stage`, hashing what is written, and
/// returns the staged file open. Keep it open until the process has loaded it:
/// on Windows nothing can then write to it or remove it. `cancelled` is read
/// between blocks: a model takes seconds to copy from a slow disk.
pub fn stage(
    model: Pinned,
    source: &Path,
    stage: &Path,
    cancelled: &AtomicBool,
) -> Result<File, Failure> {
    let refuse = |_| Failure::ModelUnavailable;
    let mut input = File::open(source.join(model.file)).map_err(refuse)?;
    let metadata = input.metadata().map_err(refuse)?;
    if !metadata.is_file() || metadata.len() != model.bytes {
        return Err(Failure::ModelUnavailable);
    }
    let destination = stage.join(model.file);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&destination)
        .map_err(refuse)?;
    let mut hash = Sha256::new();
    let mut block = vec![0; 1 << 20];
    let mut copied = 0u64;
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        let read = input.read(&mut block).map_err(refuse)?;
        if read == 0 {
            break;
        }
        copied += read as u64;
        if copied > model.bytes {
            return Err(Failure::ModelUnavailable);
        }
        hash.update(&block[..read]);
        output.write_all(&block[..read]).map_err(refuse)?;
    }
    output.flush().map_err(refuse)?;
    drop(output);
    let digest: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if copied != model.bytes || digest != model.sha256 {
        return Err(Failure::ModelUnavailable);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    options.open(destination).map_err(refuse)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Pinned = Pinned {
        file: "model.gguf",
        bytes: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    fn run(content: Option<&[u8]>, cancelled: bool) -> Result<(), Failure> {
        let root = std::env::temp_dir().join(format!(
            "anonym-audio-model-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let (source, staged) = (root.join("source"), root.join("stage"));
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(&staged).unwrap();
        if let Some(content) = content {
            std::fs::write(source.join(SMALL.file), content).unwrap();
        }
        let result = stage(SMALL, &source, &staged, &AtomicBool::new(cancelled)).map(drop);
        std::fs::remove_dir_all(root).unwrap();
        result
    }

    #[test]
    fn only_the_pinned_bytes_are_staged() {
        assert_eq!(run(Some(b"abc"), false), Ok(()));
        assert_eq!(run(Some(b"abc"), true), Err(Failure::Cancelled));
        for wrong in [None, Some(&b"abd"[..]), Some(b"ab"), Some(b"abcd")] {
            assert_eq!(
                run(wrong, false),
                Err(Failure::ModelUnavailable),
                "{wrong:?}"
            );
        }
    }
}
