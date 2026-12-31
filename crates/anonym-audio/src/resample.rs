//! Streaming polyphase resampler (windowed sinc) towards 16 kHz.

use std::f64::consts::PI;

use crate::SAMPLE_RATE;

/// Input rates recorders actually write.
const RATES: [u32; 11] = [
    8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 88_200, 96_000,
];
/// Zero crossings kept on each side of the filter.
const ZEROS: f64 = 24.0;

pub(crate) struct Resampler {
    up: u64,
    down: u64,
    half: usize,
    /// One filter of `2 * half` taps for each of the `up` phases.
    taps: Vec<f32>,
    /// Input not yet consumed, preceded by the history the filter needs.
    buffer: Vec<f32>,
    /// Index in the whole input (history included) of `buffer[0]`.
    start: u64,
    received: u64,
    produced: u64,
}

impl Resampler {
    pub(crate) fn new(rate: u32) -> Option<Self> {
        if !RATES.contains(&rate) {
            return None;
        }
        let common = gcd(SAMPLE_RATE, rate);
        let (up, down) = (u64::from(SAMPLE_RATE / common), u64::from(rate / common));
        // Cut-off as a fraction of the input Nyquist frequency.
        let cutoff = (f64::from(SAMPLE_RATE) / f64::from(rate)).min(1.0) * 0.94;
        let half = (ZEROS / cutoff).ceil() as usize;
        let mut taps = Vec::new();
        if up != down {
            taps.reserve(up as usize * 2 * half);
            for phase in 0..up {
                let fraction = phase as f64 / up as f64;
                let filter: Vec<f64> = (0..2 * half)
                    .map(|tap| {
                        let x = tap as f64 - (half - 1) as f64 - fraction;
                        let y = PI * cutoff * x;
                        let sinc = if y == 0.0 { 1.0 } else { y.sin() / y };
                        let w = PI * x / half as f64;
                        // Blackman window.
                        sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
                    })
                    .collect();
                let sum: f64 = filter.iter().sum();
                taps.extend(filter.iter().map(|value| (value / sum) as f32));
            }
        }
        Some(Self {
            up,
            down,
            half,
            taps,
            buffer: vec![0.0; half - 1],
            start: 0,
            received: 0,
            produced: 0,
        })
    }

    pub(crate) fn push(&mut self, input: &[f32], output: &mut Vec<f32>) {
        self.received += input.len() as u64;
        if self.up == self.down {
            output.extend_from_slice(input);
            return;
        }
        self.buffer.extend_from_slice(input);
        self.run(output);
    }

    pub(crate) fn finish(&mut self, output: &mut Vec<f32>) {
        if self.up != self.down {
            self.buffer.resize(self.buffer.len() + self.half, 0.0);
            self.run(output);
        }
    }

    fn run(&mut self, output: &mut Vec<f32>) {
        let width = 2 * self.half;
        loop {
            let position = self.produced * self.down;
            let index = position / self.up;
            if index >= self.received {
                break;
            }
            let first = (index - self.start) as usize;
            let Some(window) = self.buffer.get(first..first + width) else {
                break;
            };
            let phase = (position % self.up) as usize;
            output.push(dot(window, &self.taps[phase * width..(phase + 1) * width]));
            self.produced += 1;
        }
        let consumed = (self.produced * self.down / self.up).saturating_sub(self.start);
        let consumed = (consumed as usize).min(self.buffer.len());
        self.buffer.drain(..consumed);
        self.start += consumed as u64;
    }
}

/// Dot product in eight lanes so that the compiler can vectorise it.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 8];
    let (a_chunks, b_chunks) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = a_chunks
        .remainder()
        .iter()
        .zip(b_chunks.remainder())
        .map(|(x, y)| x * y)
        .sum();
    for (x, y) in a_chunks.zip(b_chunks) {
        for lane in 0..8 {
            lanes[lane] += x[lane] * y[lane];
        }
    }
    lanes.iter().sum::<f32>() + tail
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f64, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|i| (2.0 * PI * hertz * i as f64 / f64::from(rate)).sin() as f32 * 0.5)
            .collect()
    }

    fn run(rate: u32, input: &[f32], chunk: usize) -> Vec<f32> {
        let mut resampler = Resampler::new(rate).unwrap();
        let mut output = Vec::new();
        for piece in input.chunks(chunk) {
            resampler.push(piece, &mut output);
        }
        resampler.finish(&mut output);
        output
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn keeps_length_and_tone_at_every_rate_whatever_the_chunks() {
        for rate in RATES {
            let input = tone(rate, 1_000.0, rate as usize);
            let whole = run(rate, &input, input.len());
            assert_eq!(whole.len(), SAMPLE_RATE as usize, "{rate}");
            for chunk in [1, 7, 1152, 4096] {
                assert_eq!(run(rate, &input, chunk), whole, "{rate} by {chunk}");
            }
            let expected = tone(SAMPLE_RATE, 1_000.0, whole.len());
            let error: Vec<f32> = whole.iter().zip(&expected).map(|(a, b)| a - b).collect();
            assert!(rms(&error[200..error.len() - 200]) < 0.002, "{rate}");
        }
    }

    #[test]
    fn removes_what_sixteen_kilohertz_cannot_carry() {
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let output = run(rate, &tone(rate, 9_500.0, rate as usize), 4096);
            assert!(rms(&output[200..output.len() - 200]) < 0.002, "{rate}");
        }
    }

    #[test]
    fn refuses_unknown_rates() {
        assert!(Resampler::new(44_101).is_none());
        assert!(Resampler::new(0).is_none());
    }
}
