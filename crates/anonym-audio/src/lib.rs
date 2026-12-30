//! Audio recordings: bounded decoding to mono 16 kHz, then assembly of the words
//! and voices into a readable transcript.
//!
//! No file system, network, database or interface, and no dependency on the
//! transcription engine.

mod aac;
mod cpu;
mod decode;
mod error;
pub mod models;
mod preflight;
pub mod protocol;
mod receive;
mod render;
mod resample;
mod transcript;

pub use cpu::cpu_supported;
pub use decode::{Decoded, Limits, SAMPLE_RATE, decode};
pub use error::Refusal;
pub use receive::{Output, Progress, receive, receive_sound};
pub use render::{Format, Rendered, Turn, markdown, render, parse_turns, render_turns};
/// What `decode` reads from.
pub use symphonia::core::io::MediaSource;
pub use transcript::{
    AssembledWord, Assembly, Content, Paragraph, Speaker, Transcript, VoiceSpan, Word, assemble,
};
