use regex::Regex;
use std::{ops::Range, sync::LazyLock};

/// Contiguous, non-overlapping byte ranges matching the Python wrapper's chunking.
pub fn chunks(text: &str, max_characters: usize) -> Vec<Range<usize>> {
    static SPEAKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"SPEAKER_\d+\s*:").unwrap());
    static SENTENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?]\s+").unwrap());

    if text.chars().count() <= max_characters {
        return std::iter::once(0..text.len()).collect();
    }
    let mut result = Vec::new();
    for range in pack(text, &SPEAKER, max_characters) {
        let chunk = &text[range.clone()];
        if chunk.chars().count() <= max_characters {
            result.push(range);
        } else {
            result.extend(
                pack(chunk, &SENTENCE, max_characters)
                    .into_iter()
                    .map(|inner| (range.start + inner.start)..(range.start + inner.end)),
            );
        }
    }
    result
}

fn pack(text: &str, boundary: &Regex, limit: usize) -> Vec<Range<usize>> {
    let cuts = std::iter::once(0)
        .chain(boundary.find_iter(text).flat_map(|m| [m.start(), m.end()]))
        .chain(std::iter::once(text.len()));
    let mut result = Vec::new();
    let mut start = 0;
    let mut end = 0;
    let mut size = 0;
    for cut in cuts {
        let part_size = text[end..cut].chars().count();
        if size + part_size > limit && start < end {
            result.push(start..end);
            start = end;
            size = 0;
        }
        end = cut;
        size += part_size;
    }
    if start < end {
        result.push(start..end);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_preserve_unicode_and_contiguity() {
        let text = "Éé. 📎 Deux. SPEAKER_01 : Ça va.";
        let result: Vec<_> = chunks(text, 9).into_iter().map(|r| &text[r]).collect();
        assert_eq!(result.concat(), text);
        assert_eq!(result, ["Éé. ", "📎 Deux. ", "SPEAKER_01 :", " Ça va."]);
    }

    #[test]
    fn unbroken_fragments_keep_the_reference_behavior() {
        let text = "é😀éé";
        let ranges = chunks(text, 2);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 0..text.len());
    }
}
