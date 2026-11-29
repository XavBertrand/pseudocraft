pub use anonym_core::inference::direct::Direct;
#[cfg(feature = "candidate-a")]
use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
#[cfg(feature = "candidate-a")]
use gliner::model::{GLiNER, input::text::TextInput, params::Parameters, pipeline::span::SpanMode};
#[cfg(feature = "candidate-a")]
use std::path::Path;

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

#[cfg(all(test, feature = "candidate-a"))]
mod tests {
    #[test]
    fn experimental_splitter_keeps_the_combining_mark_in_the_word() {
        use gliner::text::splitter::{RegexSplitter, Splitter};

        let words = RegexSplitter::default()
            .split("📎 E\u{301}lodie Jean-Noël d’Escambre", None)
            .unwrap();
        assert_eq!(words[1].text(), "E\u{301}lodie");
    }
}
