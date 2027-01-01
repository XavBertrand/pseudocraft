//! Recording to mono 16 kHz, chunk by chunk, without any temporary file.

use std::io::{Read, Seek, SeekFrom};
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use crate::preflight::{self, Kind};
use crate::resample::Resampler;
use crate::{Refusal, aac};

/// Rate of the samples handed to the caller.
pub const SAMPLE_RATE: u32 = 16_000;

/// Samples per chunk handed to the caller (one second); the last one is shorter.
const CHUNK: usize = SAMPLE_RATE as usize;
/// A decoded duration may miss this much of the declared one (encoder padding).
const TOLERANCE_SECONDS: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bytes: u64,
    pub max_seconds: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 2 << 30,
            max_seconds: 3 * 3600,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// Mono samples handed to the caller, at [`SAMPLE_RATE`].
    pub samples: u64,
}

impl Decoded {
    pub fn duration_ms(self) -> u64 {
        self.samples * 1000 / u64::from(SAMPLE_RATE)
    }
}

/// Decodes `source`, whose type is recognised from its content.
///
/// `sink` receives the sound as it is decoded, so that transcription can start
/// before the end. **What it received is valid only if this returns `Ok`**: a
/// defect found late refuses the whole recording. Returning `Break` cancels.
pub fn decode<S: MediaSource + 'static>(
    mut source: S,
    limits: Limits,
    mut sink: impl FnMut(&[f32]) -> ControlFlow<()>,
) -> Result<Decoded, Refusal> {
    let length = source
        .seek(SeekFrom::End(0))
        .map_err(|_| Refusal::Unreadable)?;
    if length == 0 {
        return Err(Refusal::Empty);
    }
    if length > limits.max_bytes {
        return Err(Refusal::TooLarge);
    }
    let checked = preflight::inspect(&mut Borrowed(&mut source), length)?;
    let max_seconds = limits.max_seconds as f64;
    if checked
        .declared_seconds
        .is_some_and(|seconds| seconds > max_seconds + TOLERANCE_SECONDS)
    {
        return Err(Refusal::TooLong);
    }
    source
        .seek(SeekFrom::Start(0))
        .map_err(|_| Refusal::Unreadable)?;

    let mut hint = Hint::new();
    hint.with_extension(match checked.kind {
        Kind::Wav => "wav",
        Kind::Mp4 => "m4a",
        Kind::Mp3 => "mp3",
        Kind::Adts => "aac",
    });
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut format = guard(|| {
        symphonia::default::get_probe().probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
    })?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Refusal::NoAudio)?;
    let id = track.id;
    let parameters = track
        .codec_params
        .as_ref()
        .and_then(|parameters| parameters.audio())
        .ok_or(Refusal::UnsupportedFormat)?;
    // AAC: a low-complexity core only, alone or under HE-AAC. The reader is
    // given the core's configuration, and reads what that says.
    let mut parameters = parameters.clone();
    if parameters.codec == CODEC_ID_AAC
        && let Some(config) = &parameters.extra_data
    {
        parameters.extra_data = Some(Box::new(aac::core(config)?));
        parameters.sample_rate = None;
        parameters.channels = None;
    }
    let mut decoder = guard(|| {
        symphonia::default::get_codecs()
            .make_audio_decoder(&parameters, &AudioDecoderOptions::default())
    })?;

    let mut shape: Option<(u32, usize)> = None; // rate, channels
    let mut resampler: Option<Resampler> = None;
    let mut interleaved: Vec<f32> = Vec::new();
    let mut mono: Vec<f32> = Vec::new();
    let mut pending: Vec<f32> = Vec::new();
    let mut frames = 0u64;
    let mut handed = 0u64;
    while let Some(packet) = guard(|| format.next_packet())? {
        if packet.track_id != id {
            continue;
        }
        let audio = guard(|| decoder.decode(&packet))?;
        if audio.frames() == 0 {
            continue;
        }
        let rate = audio.spec().rate();
        let channels = audio.spec().channels().count();
        match shape {
            None => {
                shape = Some((rate, channels));
                resampler = Some(Resampler::new(rate).ok_or(Refusal::UnsupportedFormat)?);
            }
            Some(known) if known != (rate, channels) => return Err(Refusal::Damaged),
            Some(_) => {}
        }
        frames += audio.frames() as u64;
        if frames as f64 > (max_seconds + TOLERANCE_SECONDS) * f64::from(rate) {
            return Err(Refusal::TooLong);
        }
        audio.copy_to_vec_interleaved(&mut interleaved);
        mono.clear();
        mono.extend(interleaved.chunks_exact(channels.max(1)).map(|frame| {
            let value = frame.iter().sum::<f32>() / frame.len() as f32;
            if value.is_finite() { value } else { 0.0 }
        }));
        if let Some(resampler) = resampler.as_mut() {
            resampler.push(&mono, &mut pending);
        }
        while pending.len() >= CHUNK {
            if sink(&pending[..CHUNK]).is_break() {
                return Err(Refusal::Cancelled);
            }
            handed += CHUNK as u64;
            pending.drain(..CHUNK);
        }
    }

    let (Some((rate, _)), Some(mut resampler)) = (shape, resampler) else {
        return Err(Refusal::NoAudio);
    };
    let seconds = frames as f64 / f64::from(rate);
    if checked
        .declared_seconds
        .is_some_and(|declared| seconds + TOLERANCE_SECONDS < declared)
    {
        return Err(Refusal::Truncated);
    }
    resampler.finish(&mut pending);
    for chunk in pending.chunks(CHUNK) {
        if sink(chunk).is_break() {
            return Err(Refusal::Cancelled);
        }
        handed += chunk.len() as u64;
    }
    Ok(Decoded { samples: handed })
}

/// The reader is not proof against every malformed header: its panics refuse the
/// recording like its errors.
fn guard<T>(call: impl FnOnce() -> Result<T, Error>) -> Result<T, Refusal> {
    catch_unwind(AssertUnwindSafe(call))
        .map_err(|_| Refusal::Damaged)?
        .map_err(refusal)
}

fn refusal(error: Error) -> Refusal {
    match error {
        Error::IoError(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            Refusal::Truncated
        }
        Error::IoError(_) => Refusal::Unreadable,
        Error::Unsupported(_) => Refusal::UnsupportedFormat,
        _ => Refusal::Damaged,
    }
}

/// Lets the preflight read the source without taking it.
struct Borrowed<'a, S>(&'a mut S);

impl<S: Read> Read for Borrowed<'_, S> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl<S: Seek> Seek for Borrowed<'_, S> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(position)
    }
}
