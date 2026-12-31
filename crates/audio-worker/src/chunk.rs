//! Cuts a long recording into pieces for the word model, in the quietest places.

use std::ops::Range;

/// Width over which quietness is judged, and step between two candidates, in
/// samples at 16 kHz.
const WINDOW: usize = 4_800;
const STEP: usize = 160;

/// Consecutive ranges covering `samples` exactly, none longer than `longest`.
/// Each cut is the middle of the quietest window found in the last `search`
/// samples before the limit.
pub fn chunks(samples: &[i16], longest: usize, search: usize) -> Vec<Range<usize>> {
    let longest = longest.max(2 * WINDOW);
    let search = search.clamp(WINDOW, longest / 2);
    let mut ranges = Vec::new();
    let mut start = 0;
    while samples.len() - start > longest {
        let from = start + longest - search;
        let cut = quietest(&samples[from..start + longest]) + from;
        ranges.push(start..cut);
        start = cut;
    }
    if start < samples.len() {
        ranges.push(start..samples.len());
    }
    ranges
}

/// Middle of the window of least energy; the latest one among equals.
fn quietest(samples: &[i16]) -> usize {
    let energy: Vec<u64> = samples
        .chunks(STEP)
        .map(|step| {
            step.iter()
                .map(|&s| u64::from(s.unsigned_abs()).pow(2))
                .sum()
        })
        .collect();
    let width = (WINDOW / STEP).min(energy.len()).max(1);
    let best = energy
        .windows(width)
        .map(|window| window.iter().sum::<u64>())
        .enumerate()
        .min_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map_or(0, |(index, _)| index);
    ((best + width / 2) * STEP).clamp(1, samples.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = 16_000;

    #[test]
    fn ranges_cover_everything_once_and_respect_the_limit() {
        let mut state = 1u64;
        let mut next = move |limit: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % limit
        };
        for _ in 0..300 {
            let length = next(40 * SECOND as u64) as usize;
            let samples: Vec<i16> = (0..length).map(|_| next(2_000) as i16).collect();
            let longest = 2 * WINDOW + next(10 * SECOND as u64) as usize;
            let ranges = chunks(&samples, longest, next(5 * SECOND as u64) as usize);
            let mut at = 0;
            for range in &ranges {
                assert_eq!(range.start, at);
                assert!(!range.is_empty() && range.len() <= longest);
                at = range.end;
            }
            assert_eq!(at, length);
        }
    }

    #[test]
    fn cuts_fall_in_the_silence() {
        let mut samples = vec![8_000i16; 50 * SECOND];
        for silence in [18, 37] {
            samples[silence * SECOND..silence * SECOND + SECOND / 2].fill(0);
        }
        let ranges = chunks(&samples, 20 * SECOND, 5 * SECOND);
        for (range, silence) in ranges.iter().zip([18, 37]) {
            assert!((silence * SECOND..silence * SECOND + SECOND / 2).contains(&range.end));
        }
    }
}
