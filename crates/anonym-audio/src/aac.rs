//! The AAC configuration a container carries (AudioSpecificConfig).
//!
//! HE-AAC is a low-complexity core plus an extension (SBR, and PS above it)
//! which only rebuilds the higher frequencies and the second channel. The
//! reader skips that data: handed the configuration of the core, it reads the
//! core whole, at its own rate. Speech is recognised at 16 kHz, so nothing it
//! uses is lost.

use crate::Refusal;

const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];
const LOW_COMPLEXITY: u32 = 2;
const SPECTRAL_BAND_REPLICATION: u32 = 5;
const PARAMETRIC_STEREO: u32 = 29;

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Result<u32, Refusal> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.bytes.get(self.at / 8).ok_or(Refusal::Damaged)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Ok(value)
    }

    fn object_type(&mut self) -> Result<u32, Refusal> {
        Ok(match self.take(5)? {
            31 => 32 + self.take(6)?,
            kind => kind,
        })
    }

    /// The index of a standard rate, written as such or in full.
    fn rate(&mut self) -> Result<u32, Refusal> {
        let index = match self.take(4)? {
            15 => {
                let rate = self.take(24)?;
                RATES.iter().position(|&known| known == rate)
            }
            index => Some(index as usize).filter(|&index| index < RATES.len()),
        };
        index
            .map(|index| index as u32)
            .ok_or(Refusal::UnsupportedAac)
    }
}

/// The configuration of the low-complexity core which `config` describes, alone
/// or under an extension. Anything else is refused.
pub(crate) fn core(config: &[u8]) -> Result<[u8; 2], Refusal> {
    let mut bits = Bits {
        bytes: config,
        at: 0,
    };
    let mut kind = bits.object_type()?;
    let rate = bits.rate()?;
    let channels = bits.take(4)?;
    if matches!(kind, SPECTRAL_BAND_REPLICATION | PARAMETRIC_STEREO) {
        bits.rate()?;
        kind = bits.object_type()?;
    }
    // Blocks of 960 samples, a core coder under this one, scalable extensions.
    let frame_length = bits.take(1)?;
    let depends = bits.take(1)?;
    let extended = bits.take(1)?;
    if kind != LOW_COMPLEXITY
        || !(1..=2).contains(&channels)
        || frame_length | depends | extended != 0
    {
        return Err(Refusal::UnsupportedAac);
    }
    // What may follow only announces the extension.
    let word = LOW_COMPLEXITY << 11 | rate << 7 | channels << 3;
    Ok((word as u16).to_be_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(value, width)` fields, written one after the other.
    fn packed(fields: &[(u32, usize)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut at = 0;
        for &(value, width) in fields {
            for bit in (0..width).rev() {
                if at % 8 == 0 {
                    bytes.push(0);
                }
                bytes[at / 8] |= ((value >> bit & 1) as u8) << (7 - at % 8);
                at += 1;
            }
        }
        bytes
    }

    #[test]
    fn the_core_is_read_alone_or_under_an_extension() {
        let lc_24k_mono = [0x13, 0x08];
        for fields in [
            &[(2, 5), (6, 4), (1, 4), (0, 3)][..],
            &[(5, 5), (6, 4), (1, 4), (3, 4), (2, 5), (0, 3)],
            &[(29, 5), (6, 4), (1, 4), (3, 4), (2, 5), (0, 3)],
            &[
                (2, 5),
                (6, 4),
                (1, 4),
                (0, 3),
                (0x2b7, 11),
                (5, 5),
                (1, 1),
                (3, 4),
            ],
            &[(2, 5), (15, 4), (24_000, 24), (1, 4), (0, 3)],
        ] {
            assert_eq!(core(&packed(fields)), Ok(lc_24k_mono), "{fields:?}");
        }
    }

    #[test]
    fn what_is_no_low_complexity_core_is_refused() {
        for fields in [
            // Main, LTP, an escaped type, HE-AAC over a core which is not LC.
            &[(1, 5), (6, 4), (1, 4), (0, 3)][..],
            &[(4, 5), (6, 4), (1, 4), (0, 3)],
            &[(31, 5), (10, 6), (6, 4), (1, 4), (0, 3)],
            &[(5, 5), (6, 4), (1, 4), (3, 4), (1, 5), (0, 3)],
            // Blocks of 960, a dependent core, more than two channels, none.
            &[(2, 5), (6, 4), (1, 4), (4, 3)],
            &[(2, 5), (6, 4), (1, 4), (2, 3), (0, 14)],
            &[(2, 5), (6, 4), (6, 4), (0, 3)],
            &[(2, 5), (6, 4), (0, 4), (0, 3)],
            // No standard rate.
            &[(2, 5), (13, 4), (1, 4), (0, 3)],
            &[(2, 5), (15, 4), (12_345, 24), (1, 4), (0, 3)],
        ] {
            assert_eq!(
                core(&packed(fields)),
                Err(Refusal::UnsupportedAac),
                "{fields:?}"
            );
        }
        for cut in [&[][..], &[0x2b], &[0x2b, 0x09]] {
            assert_eq!(core(cut), Err(Refusal::Damaged), "{cut:?}");
        }
    }
}
