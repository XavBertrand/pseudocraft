use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
#[cfg(feature = "candidate-a")]
use gliner::model::{GLiNER, input::text::TextInput, params::Parameters, pipeline::span::SpanMode};
use ort::{
    session::{Session, builder::GraphOptimizationLevel},
    value::Tensor,
};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{ops::Range, path::Path, sync::LazyLock};
use tokenizers::Tokenizer;

static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+(?:[-_][\p{L}\p{N}_]+)*|[^\s\x1c-\x1f]").unwrap());

#[cfg(feature = "candidate-a")]
pub struct Gline {
    engine: GLiNER<SpanMode>,
    threshold: f32,
    max_words: usize,
    splitter: gliner::text::splitter::RegexSplitter,
}

#[cfg(feature = "candidate-a")]
impl Gline {
    pub fn load(
        root: &Path,
        threads: usize,
        max_words: usize,
        width: usize,
        threshold: f32,
    ) -> Result<Self, InferenceError> {
        let engine = GLiNER::<SpanMode>::new(
            Parameters::new(threshold, width, Some(max_words), true, false, false),
            orp::params::RuntimeParameters::new(threads, []),
            root.join("tokenizer.json"),
            root.join("model.onnx"),
        )
        .map_err(|_| InferenceError::Initialization)?;
        Ok(Self {
            engine,
            threshold,
            max_words,
            splitter: gliner::text::splitter::RegexSplitter::default(),
        })
    }
}

#[cfg(feature = "candidate-a")]
impl InferenceEngine for Gline {
    fn infer(&mut self, request: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        use gliner::text::splitter::Splitter;
        let words = self
            .splitter
            .split(request.text, Some(self.max_words + 1))
            .map_err(|_| InferenceError::InvalidInput)?;
        if !request.threshold.is_finite()
            || (request.threshold - self.threshold).abs() > f32::EPSILON
            || words.len() > self.max_words
        {
            return Err(InferenceError::InvalidInput);
        }
        if request.text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let labels: Vec<_> = request.labels.iter().map(String::as_str).collect();
        let input = TextInput::from_str(&[request.text], &labels)
            .map_err(|_| InferenceError::InvalidInput)?;
        self.engine
            .inference(input)
            .map_err(|_| InferenceError::Execution)?
            .spans
            .into_iter()
            .flatten()
            .map(|raw| {
                let (start, end) = raw.offsets();
                let span = EntitySpan {
                    start,
                    end,
                    label: raw.class().to_owned(),
                    score: raw.probability(),
                };
                if span.surface(request.text)? != raw.text() {
                    return Err(InferenceError::InvalidOutput);
                }
                Ok(span)
            })
            .collect()
    }
}

pub struct Direct {
    session: Session,
    tokenizer: Tokenizer,
    max_words: usize,
    width: usize,
}

impl Direct {
    pub fn load(
        root: &Path,
        threads: usize,
        max_words: usize,
        width: usize,
    ) -> Result<Self, InferenceError> {
        let session = Session::builder()
            .and_then(|builder| builder.with_intra_threads(threads))
            .and_then(|builder| builder.with_inter_threads(1))
            .and_then(|builder| builder.with_optimization_level(GraphOptimizationLevel::Level3))
            .and_then(|builder| builder.commit_from_file(root.join("model.onnx")))
            .map_err(|_| InferenceError::Initialization)?;
        let tokenizer = Tokenizer::from_file(root.join("tokenizer.json"))
            .map_err(|_| InferenceError::InvalidAsset)?;
        if tokenizer.token_to_id("<<ENT>>") != Some(250103)
            || tokenizer.token_to_id("<<SEP>>") != Some(250104)
        {
            return Err(InferenceError::InvalidAsset);
        }
        Ok(Self {
            session,
            tokenizer,
            max_words,
            width,
        })
    }
}

pub struct Scan {
    words: Vec<Range<usize>>,
    candidates: Vec<(usize, usize, usize, f32)>,
    pub subtokens: usize,
    pub input_sha256: Option<[String; 6]>,
}

impl Scan {
    pub fn candidates<'a>(&'a self, labels: &'a [String]) -> impl Iterator<Item = EntitySpan> + 'a {
        self.candidates
            .iter()
            .map(move |&(a, b, label, score)| EntitySpan {
                start: self.words[a].start,
                end: self.words[b].end,
                label: labels[label].clone(),
                score,
            })
    }

    pub fn word_count(&self) -> usize {
        self.words.len()
    }
}

impl Direct {
    /// Score all valid candidates above the requested floor, before overlap resolution.
    pub fn scan(
        &mut self,
        request: InferenceInput<'_>,
        fingerprint_inputs: bool,
    ) -> Result<Scan, InferenceError> {
        if request.labels.is_empty() || !(0.0..=1.0).contains(&request.threshold) {
            return Err(InferenceError::InvalidInput);
        }
        let words: Vec<_> = WORDS.find_iter(request.text).collect();
        if words.is_empty() {
            return Ok(Scan {
                words: Vec::new(),
                candidates: Vec::new(),
                subtokens: 0,
                input_sha256: None,
            });
        }
        if words.len() > self.max_words {
            return Err(InferenceError::InvalidInput);
        }
        let mut prompt = Vec::with_capacity(2 * request.labels.len() + 1 + words.len());
        for label in request.labels {
            prompt.extend(["<<ENT>>", label.as_str()]);
        }
        prompt.push("<<SEP>>");
        let prefix_len = prompt.len();
        prompt.extend(words.iter().map(|word| word.as_str()));
        let encoded = self
            .tokenizer
            .encode(prompt, true)
            .map_err(|_| InferenceError::InvalidInput)?;
        let mut previous = None;
        let mut seen = 0usize;
        let words_mask: Vec<i64> = encoded
            .get_word_ids()
            .iter()
            .map(|&word| {
                if word.is_none() || word == previous {
                    return 0;
                }
                previous = word;
                seen += 1;
                seen.saturating_sub(prefix_len) as i64
            })
            .collect();
        if seen != prefix_len + words.len() {
            return Err(InferenceError::InvalidInput);
        }
        let ids = encode_ints(encoded.get_ids());
        let ids_len = ids.len();
        let mask = encode_ints(encoded.get_attention_mask());
        let count = words.len();
        let mut span_mask = Vec::with_capacity(count * self.width);
        let mut indices = Vec::with_capacity(count * self.width * 2);
        for start in 0..count {
            for width in 0..self.width {
                let end = start + width;
                span_mask.push(end < count);
                if end < count {
                    indices.extend([start as i64, end as i64]);
                } else {
                    indices.extend([0, 0]);
                }
            }
        }
        let input_sha256 = fingerprint_inputs.then(|| {
            [
                digest_ints(ids.iter().copied()),
                digest_ints(mask.iter().copied()),
                digest_ints(words_mask.iter().copied()),
                digest_ints(std::iter::once(count as i64)),
                digest_ints(indices.iter().copied()),
                digest_ints(span_mask.iter().copied().map(i64::from)),
            ]
        });
        let input = ort::inputs! {
            "input_ids" => Tensor::from_array(([1, ids.len()], ids))?,
            "attention_mask" => Tensor::from_array(([1, mask.len()], mask))?,
            "words_mask" => Tensor::from_array(([1, words_mask.len()], words_mask))?,
            "text_lengths" => Tensor::from_array(([1, 1], vec![count as i64]))?,
            "span_idx" => Tensor::from_array(([1, count * self.width, 2], indices))?,
            "span_mask" => Tensor::from_array(([1, count * self.width], span_mask))?,
        }
        .map_err(|_| InferenceError::InvalidInput)?;
        let outputs = self
            .session
            .run(input)
            .map_err(|_| InferenceError::Execution)?;
        let logits = outputs
            .get("logits")
            .ok_or(InferenceError::InvalidOutput)?
            .try_extract_tensor::<f32>()
            .map_err(|_| InferenceError::InvalidOutput)?;
        if logits.shape() != [1, count, self.width, request.labels.len()] {
            return Err(InferenceError::InvalidOutput);
        }
        let mut candidates = Vec::new();
        for start in 0..count {
            for width in 0..self.width.min(count - start) {
                for label in 0..request.labels.len() {
                    let value = logits[[0, start, width, label]];
                    if !value.is_finite() {
                        return Err(InferenceError::InvalidOutput);
                    }
                    let score = 1.0 / (1.0 + (-value).exp());
                    if score > request.threshold {
                        candidates.push((start, start + width, label, score));
                    }
                }
            }
        }
        candidates.sort_by(|a, b| b.3.total_cmp(&a.3));
        Ok(Scan {
            words: words.into_iter().map(|word| word.range()).collect(),
            candidates,
            subtokens: ids_len,
            input_sha256,
        })
    }
}

impl InferenceEngine for Direct {
    fn infer(&mut self, request: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        let labels = request.labels;
        let scan = self.scan(request, false)?;
        let mut occupied = vec![false; scan.words.len()];
        let spans = scan.candidates.iter().filter_map(|&(a, b, label, score)| {
            if occupied[a..=b].contains(&true) {
                return None;
            }
            occupied[a..=b].fill(true);
            Some(EntitySpan {
                start: scan.words[a].start,
                end: scan.words[b].end,
                label: labels[label].clone(),
                score,
            })
        });
        Ok(spans.collect())
    }
}

fn digest_ints(values: impl Iterator<Item = i64>) -> String {
    let mut digest = Sha256::new();
    for value in values {
        digest.update(value.to_le_bytes());
    }
    format!("{:x}", digest.finalize())
}

fn encode_ints(values: &[u32]) -> Vec<i64> {
    values.iter().map(|&value| i64::from(value)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_style_word_split_preserves_nfd_and_punctuation_byte_offsets() {
        let text = "📎 E\u{301}lodie Jean-Noël d’Escambre";
        let parts: Vec<_> = WORDS
            .find_iter(text)
            .map(|m| (m.start(), m.end(), m.as_str()))
            .collect();
        let surfaces: Vec<_> = parts.iter().map(|p| p.2).collect();
        assert_eq!(
            surfaces,
            [
                "📎",
                "E",
                "\u{301}",
                "lodie",
                "Jean-Noël",
                "d",
                "’",
                "Escambre"
            ]
        );
        assert_eq!(parts[1], (5, 6, "E"));
        assert_eq!(parts[2], (6, 8, "\u{301}"));
        #[cfg(feature = "candidate-a")]
        {
            use gliner::text::splitter::{RegexSplitter, Splitter};
            let words = RegexSplitter::default().split(text, None).unwrap();
            assert_eq!(words[1].text(), "E\u{301}lodie");
        }
    }
}
