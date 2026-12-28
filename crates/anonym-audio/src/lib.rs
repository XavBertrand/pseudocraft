//! Audio recordings: bounded decoding to mono 16 kHz.
//!
//! No file system, network, database or interface, and no dependency on the
//! transcription engine.

mod decode;
mod error;
mod preflight;
mod resample;

pub use decode::{Decoded, Limits, SAMPLE_RATE, decode};
pub use error::Refusal;
