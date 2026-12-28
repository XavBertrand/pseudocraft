//! Audio recordings: bounded decoding to mono 16 kHz, then assembly of the words
//! and voices into a readable transcript.
//!
//! No file system, network, database or interface, and no dependency on the
//! transcription engine.

mod decode;
mod error;
mod preflight;
mod render;
mod resample;
mod transcript;

pub use decode::{Decoded, Limits, SAMPLE_RATE, decode};
pub use error::Refusal;
pub use render::{Format, Rendered, render};
pub use transcript::{
    AssembledWord, Assembly, Content, Paragraph, Speaker, Transcript, VoiceSpan, Word, assemble,
};
