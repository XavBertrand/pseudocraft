//! An accepted transcript, on its way to the review by name. Its labels and
//! timestamps are outside every passage: no proposal or selection touches them.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

use anonym_audio::{Limits, Turn, render_turns};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::files::{self, Source};

use super::{AudioSession, EXTENSIONS};

/// Far above three hours of speech cut into turns.
const MAX_TURNS: usize = 20_000;
/// A voice name is a label, not a text.
const MAX_NAME: usize = 120;
/// Nothing anybody types is a voice beyond this.
const MAX_VOICE: u8 = 99;

/// What the user accepted: the only text the review, the dossier and the copy
/// ever hold.
// Read by the review by name alone.
#[cfg_attr(not(feature = "nominal-dictionary"), allow(dead_code))]
pub struct AudioReview {
    pub(crate) source: Source,
    pub(crate) digest: [u8; 32],
    pub(crate) size: u64,
    pub(crate) text: Zeroizing<Vec<u8>>,
    pub(crate) passages: Vec<Range<usize>>,
    /// The voice names the user typed, and the words expected beforehand.
    pub(crate) typed_names: Vec<String>,
    /// Where those stand as the labels of the paragraphs.
    pub(crate) labels: Vec<Range<usize>>,
    pub(crate) expected: Vec<String>,
}

/// An acceptance refused; no message carries the text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcceptRefusal {
    /// Nothing is left to review.
    Empty,
    /// Not the turns of this recording, or too long, or a name unfit for a label.
    Invalid,
}

impl AudioSession {
    /// Checks the corrected `turns` against this recording and renders them.
    pub fn accept(
        &self,
        turns: &[Turn],
        names: &HashMap<u8, String>,
    ) -> Result<AudioReview, AcceptRefusal> {
        let invalid = AcceptRefusal::Invalid;
        if turns.len() > MAX_TURNS
            || turns.iter().any(|turn| {
                turn.start_ms > self.duration_ms
                    || turn
                        .voice
                        .is_some_and(|voice| voice == 0 || voice > MAX_VOICE)
                    || turn.text.as_ref().is_some_and(|text| {
                        text.len() > files::MAX_INPUT || text.contains('\u{feff}')
                    })
            })
        {
            return Err(invalid);
        }
        let names: HashMap<u8, String> = names
            .iter()
            .map(|(&voice, name)| {
                let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                (voice, name)
            })
            .filter(|(_, name)| !name.is_empty())
            .collect();
        // A colon ends the label of a turn: a name cannot hold one.
        if names.values().any(|name| {
            name.len() > MAX_NAME
                || name
                    .chars()
                    .any(|c| c == ':' || c.is_control() || c == '\u{feff}')
        }) {
            return Err(invalid);
        }
        if turns
            .iter()
            .all(|turn| turn.text.as_ref().is_none_or(|text| text.trim().is_empty()))
        {
            return Err(AcceptRefusal::Empty);
        }
        let rendered = render_turns(turns, &names);
        if rendered.text.len() > files::MAX_INPUT {
            return Err(invalid);
        }
        let mut typed_names: Vec<String> = rendered
            .names
            .iter()
            .map(|name| rendered.text[name.clone()].to_owned())
            .collect();
        typed_names.sort();
        typed_names.dedup();
        Ok(AudioReview {
            source: self.source.clone(),
            digest: self.digest,
            size: self.size,
            text: Zeroizing::new(rendered.text.into_bytes()),
            passages: rendered.passages,
            typed_names,
            labels: rendered.names,
            expected: self.expected.clone(),
        })
    }
}

/// What became of the recording a transcript was made from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Recording {
    Present,
    /// Nothing is there any more.
    Missing,
    /// Another file, or the same one rewritten.
    Changed,
}

/// Reads the whole recording again, as it was read at first.
pub(crate) fn check_recording(
    source_path: &std::path::Path,
    digest: [u8; 32],
) -> Result<(Source, u64), Recording> {
    if matches!(
        std::fs::symlink_metadata(source_path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    ) {
        return Err(Recording::Missing);
    }
    let limit = Limits::default().max_bytes;
    let (source, mut file) =
        files::open_recording(source_path, &EXTENSIONS, limit).map_err(|_| Recording::Changed)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|_| Recording::Changed)?;
    let mut hash = Sha256::new();
    let mut block = vec![0; 1 << 20];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut block).map_err(|_| Recording::Changed)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > limit {
            return Err(Recording::Changed);
        }
        hash.update(&block[..read]);
    }
    if <[u8; 32]>::from(hash.finalize()) != digest {
        return Err(Recording::Changed);
    }
    Ok((source, size))
}
