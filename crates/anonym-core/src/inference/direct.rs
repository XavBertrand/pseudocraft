use super::ort_session::ModelSession;
use super::{DetectionInference, EntitySpan, InferenceEngine, InferenceError, InferenceInput};
#[cfg(feature = "identity-diagnostics")]
use crate::txt::identity_diagnostics::{Reason, Stage, raw as diagnostics};
use ort::value::Tensor;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range, path::Path, sync::LazyLock};
use tokenizers::Tokenizer;

static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+(?:[-_][\p{L}\p{N}_]+)*|[^\s\x1c-\x1f]").unwrap());

pub struct Direct {
    session: ModelSession,
    tokenizer: Tokenizer,
    max_words: usize,
    width: usize,
    max_subtokens: Option<usize>,
}

impl Direct {
    pub fn load(
        root: &Path,
        threads: usize,
        max_words: usize,
        width: usize,
    ) -> Result<Self, InferenceError> {
        Self::load_model(root, threads, max_words, width, None)
    }

    fn load_model(
        root: &Path,
        threads: usize,
        max_words: usize,
        width: usize,
        sha256: Option<&'static str>,
    ) -> Result<Self, InferenceError> {
        let session = ModelSession::gliner(root.join("model.onnx"), sha256, threads)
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
            max_subtokens: None,
        })
    }
}

const RECOVERY_SCORE_FLOOR: f32 = 0.45;
const RECOVERY_PER_WINDOW: usize = 12;
const RECOVERY_REGIONS: usize = 8;
const RECOVERY_PER_REGION: usize = 128;

type ScoredSpan = (usize, usize, usize, f32);

pub struct Scan {
    words: Vec<Range<usize>>,
    candidates: Vec<ScoredSpan>,
    weaker_people: Vec<ScoredSpan>,
    recovery_limited: bool,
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
        self.scan_window_input(
            request,
            fingerprint_inputs,
            false,
            #[cfg(feature = "identity-diagnostics")]
            0,
        )
    }

    fn scan_window_input(
        &mut self,
        request: InferenceInput<'_>,
        fingerprint_inputs: bool,
        collect_recovery: bool,
        #[cfg(feature = "identity-diagnostics")] window_start: usize,
    ) -> Result<Scan, InferenceError> {
        if request.labels.is_empty() || !(0.0..=1.0).contains(&request.threshold) {
            return Err(InferenceError::InvalidInput);
        }
        let words: Vec<_> = WORDS.find_iter(request.text).collect();
        if words.is_empty() {
            return Ok(Scan {
                words: Vec::new(),
                candidates: Vec::new(),
                weaker_people: Vec::new(),
                recovery_limited: false,
                subtokens: 0,
                input_sha256: None,
            });
        }
        if words.len() > self.max_words {
            return Err(if self.max_subtokens.is_some() {
                InferenceError::InputLimit
            } else {
                InferenceError::InvalidInput
            });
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
        if self
            .max_subtokens
            .is_some_and(|limit| encoded.len() > limit)
        {
            return Err(InferenceError::InputLimit);
        }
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
        let logits = self.session.execute(InferenceError::Execution, |session| {
            let inputs = input
                .iter()
                .map(|(name, value)| (name.clone(), value.view()))
                .collect::<Vec<_>>();
            session
                .run(inputs)
                .map_err(|_| InferenceError::Execution)?
                .remove("logits")
                .ok_or(InferenceError::InvalidOutput)
        })?;
        let logits = logits
            .try_extract_tensor::<f32>()
            .map_err(|_| InferenceError::InvalidOutput)?;
        if logits.shape() != [1, count, self.width, request.labels.len()] {
            return Err(InferenceError::InvalidOutput);
        }
        let mut candidates = Vec::new();
        let mut weaker_people = Vec::new();
        let person = collect_recovery
            .then(|| request.labels.iter().position(|label| label == "person"))
            .flatten();
        #[cfg(feature = "identity-diagnostics")]
        let trace_context = diagnostics::context();
        for start in 0..count {
            for width in 0..self.width.min(count - start) {
                for label in 0..request.labels.len() {
                    let value = logits[[0, start, width, label]];
                    if !value.is_finite() {
                        return Err(InferenceError::InvalidOutput);
                    }
                    let score = 1.0 / (1.0 + (-value).exp());
                    #[cfg(feature = "identity-diagnostics")]
                    if let Some(context) = trace_context {
                        diagnostics::score(
                            context,
                            window_start..window_start + request.text.len(),
                            (window_start + words[start].start())
                                ..(window_start + words[start + width].end()),
                            &request.labels[label],
                            score,
                            request.threshold,
                        );
                    }
                    if score > request.threshold {
                        candidates.push((start, start + width, label, score));
                    } else if person == Some(label) && score >= RECOVERY_SCORE_FLOOR {
                        weaker_people.push((start, start + width, label, score));
                    }
                }
            }
        }
        candidates.sort_by(|a, b| b.3.total_cmp(&a.3));
        let recovery_limited = weaker_people.len() > RECOVERY_PER_WINDOW;
        weaker_people.sort_unstable_by(|a, b| {
            b.3.total_cmp(&a.3)
                .then_with(|| (a.0, a.1).cmp(&(b.0, b.1)))
        });
        weaker_people.truncate(RECOVERY_PER_WINDOW);
        Ok(Scan {
            words: words.into_iter().map(|word| word.range()).collect(),
            candidates,
            weaker_people,
            recovery_limited,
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

/// Initialize the shared offline CPU runtime without loading a GLiNER model.
pub fn initialize_pinned_runtime(runtime: &Path) -> Result<(), InferenceError> {
    use std::{path::PathBuf, sync::OnceLock};
    let runtime = runtime.canonicalize().map_err(asset_error)?;
    let runtime_manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tools/m2/runtime-assets.json"))
            .expect("embedded M2 runtime manifest");
    let runtime_hash = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        let shared = runtime.with_file_name("onnxruntime_providers_shared.dll");
        let files = &runtime_manifest["windows"]["files"];
        verify(
            &shared,
            files["onnxruntime/capi/onnxruntime_providers_shared.dll"]
                .as_str()
                .ok_or(InferenceError::InvalidAsset)?,
        )?;
        &files["onnxruntime/capi/onnxruntime.dll"]
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        &runtime_manifest["wsl"]["sha256"]
    } else {
        return Err(InferenceError::InvalidAsset);
    };
    verify(
        &runtime,
        runtime_hash.as_str().ok_or(InferenceError::InvalidAsset)?,
    )?;

    // ORT's loader and environment are process-global.
    static RUNTIME: OnceLock<Result<PathBuf, InferenceError>> = OnceLock::new();
    let loaded = RUNTIME.get_or_init(|| {
        std::panic::catch_unwind(|| {
            let selected = super::ort_session::select_runtime(&runtime);
            ort::init_from(selected.to_str().ok_or(InferenceError::InvalidAsset)?)
                .with_telemetry(false)
                .commit()
                .map_err(|_| InferenceError::Initialization)?;
            Ok(runtime.clone())
        })
        .unwrap_or(Err(InferenceError::Initialization))
    });
    if *loaded.as_ref().map_err(|error| *error)? != runtime {
        return Err(InferenceError::Initialization);
    }
    Ok(())
}

// Independent region quotas avoid using the entire discovery budget on an
// early portion of a long document. Never compare scores across sources.
struct RecoveryPool {
    width: usize,
    regions: [BTreeMap<(usize, usize), EntitySpan>; RECOVERY_REGIONS],
    limited: bool,
}

impl RecoveryPool {
    fn new(len: usize) -> Self {
        Self {
            width: len.div_ceil(RECOVERY_REGIONS).max(1),
            regions: Default::default(),
            limited: false,
        }
    }

    fn add(&mut self, span: EntitySpan) {
        let region = &mut self.regions[(span.start / self.width).min(RECOVERY_REGIONS - 1)];
        let key = (span.start, span.end);
        if let Some(previous) = region.get_mut(&key) {
            if span.score > previous.score {
                *previous = span;
            }
            return;
        }
        if region.len() == RECOVERY_PER_REGION {
            self.limited = true;
            let (&lowest_key, lowest) = region
                .iter()
                .min_by(|(a, x), (b, y)| x.score.total_cmp(&y.score).then_with(|| b.cmp(a)))
                .expect("a full region is not empty");
            if span.score < lowest.score || (span.score == lowest.score && key >= lowest_key) {
                return;
            }
            region.remove(&lowest_key);
        }
        region.insert(key, span);
    }
}

/// Pinned, offline CPU detector with document-wide byte offsets.
pub struct ProductionModel(Direct);

impl ProductionModel {
    pub fn load(root: &Path, runtime: &Path) -> Result<Self, InferenceError> {
        verify(&root.join("model.onnx"), pinned_model_hash("model.onnx"))?;
        verify(
            &root.join("tokenizer.json"),
            pinned_model_hash("tokenizer.json"),
        )?;
        initialize_pinned_runtime(runtime)?;
        let mut direct =
            Direct::load_model(root, 4, 384, 12, Some(pinned_model_hash("model.onnx")))?;
        direct.max_subtokens = Some(512);
        Ok(Self(direct))
    }

    fn scan_window(
        &mut self,
        request: &InferenceInput<'_>,
        window: Range<usize>,
        output: &mut Vec<EntitySpan>,
        mut recovery: Option<&mut RecoveryPool>,
    ) -> Result<(), InferenceError> {
        let text = &request.text[window.clone()];
        #[cfg(feature = "identity-diagnostics")]
        diagnostics::window(
            Stage::ModelWindow,
            Reason::WindowOpened,
            window.clone(),
            None,
            request.threshold,
            None,
        );
        let scanned = self.0.scan_window_input(
            InferenceInput {
                text,
                labels: request.labels,
                threshold: request.threshold,
            },
            false,
            recovery.is_some(),
            #[cfg(feature = "identity-diagnostics")]
            window.start,
        );
        match scanned {
            Ok(scan) => {
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::window(
                    Stage::ModelWindow,
                    Reason::WindowScored,
                    window.clone(),
                    None,
                    request.threshold,
                    Some((scan.word_count(), scan.subtokens, scan.candidates.len())),
                );
                output.extend(scan.candidates(request.labels).map(|mut span| {
                    span.start += window.start;
                    span.end += window.start;
                    span
                }));
                if let Some(pool) = recovery {
                    pool.limited |= scan.recovery_limited;
                    for (a, b, label, score) in scan.weaker_people {
                        pool.add(EntitySpan {
                            start: window.start + scan.words[a].start,
                            end: window.start + scan.words[b].end,
                            label: request.labels[label].clone(),
                            score,
                        });
                    }
                }
            }
            Err(InferenceError::InputLimit) => {
                let words: Vec<_> = WORDS.find_iter(text).collect();
                // A single oversized token cannot be interpreted with the pinned tokenizer.
                if words.len() < 2 {
                    #[cfg(feature = "identity-diagnostics")]
                    diagnostics::window(
                        Stage::ModelWindow,
                        Reason::WindowFailed,
                        window,
                        None,
                        request.threshold,
                        None,
                    );
                    return Err(InferenceError::InputLimit);
                }
                let mid = words.len() / 2;
                let overlap = 11.min((words.len() - 2) / 4);
                let left = window.start + words[mid + overlap - 1].end();
                let right = window.start + words[mid - overlap].start();
                #[cfg(feature = "identity-diagnostics")]
                for child in [window.start..left, right..window.end] {
                    diagnostics::window(
                        Stage::ModelWindow,
                        Reason::WindowSplitForTokenBudget,
                        window.clone(),
                        Some(child),
                        request.threshold,
                        None,
                    );
                }
                self.scan_window(request, window.start..left, output, recovery.as_deref_mut())?;
                self.scan_window(request, right..window.end, output, recovery)?;
            }
            Err(error) => {
                #[cfg(feature = "identity-diagnostics")]
                diagnostics::window(
                    Stage::ModelWindow,
                    Reason::WindowFailed,
                    window,
                    None,
                    request.threshold,
                    None,
                );
                return Err(error);
            }
        }
        Ok(())
    }
}

impl InferenceEngine for ProductionModel {
    fn reread_people(
        &mut self,
        excerpt: &str,
        threshold: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        self.infer(InferenceInput {
            text: excerpt,
            labels: &["person".to_owned()],
            threshold,
        })
        .map(Some)
    }

    fn infer(&mut self, request: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        self.infer_document(request, None)
    }

    fn infer_for_detection(
        &mut self,
        request: InferenceInput<'_>,
    ) -> Result<DetectionInference, InferenceError> {
        let mut pool = RecoveryPool::new(request.text.len());
        let spans = self.infer_document(request, Some(&mut pool))?;
        Ok(DetectionInference {
            spans,
            recovery_observations: pool
                .regions
                .into_iter()
                .flat_map(BTreeMap::into_values)
                .collect(),
            recovery_observations_limited: pool.limited,
        })
    }
}

impl ProductionModel {
    fn infer_document(
        &mut self,
        request: InferenceInput<'_>,
        mut recovery: Option<&mut RecoveryPool>,
    ) -> Result<Vec<EntitySpan>, InferenceError> {
        let mut output = Vec::new();
        let chunks = super::chunks::chunks(request.text, 800);
        let words: Vec<_> = WORDS.find_iter(request.text).collect();
        let mut previous = None;
        // Keep the M2 sentence/speaker cuts and add 11 words of context around each seam.
        // Read neighboring words from the whole document, including across small chunks.
        for chunk in chunks {
            let left = words.partition_point(|word| word.end() <= chunk.start);
            let right = words.partition_point(|word| word.start() < chunk.end);
            let start = words
                .get(left.saturating_sub(11))
                .map_or(chunk.start, |word| chunk.start.min(word.start()));
            let end = right
                .checked_add(10)
                .and_then(|i| words.get(i))
                .or(words.last())
                .map_or(chunk.end, |word| chunk.end.max(word.end()));
            #[cfg(feature = "identity-diagnostics")]
            diagnostics::window(
                Stage::Chunk,
                if previous.as_ref() != Some(&(start..end)) {
                    Reason::WindowOpened
                } else {
                    Reason::DuplicateWindow
                },
                chunk.clone(),
                Some(start..end),
                request.threshold,
                None,
            );
            if previous.as_ref() != Some(&(start..end)) {
                self.scan_window(&request, start..end, &mut output, recovery.as_deref_mut())?;
                previous = Some(start..end);
            }
        }
        Ok(output)
    }
}

fn pinned_model_hash(name: &str) -> &'static str {
    include_str!("../../../../tools/m2/local-model.sha256")
        .lines()
        .filter_map(|line| line.split_once("  "))
        .find_map(|(hash, file)| (file == name).then_some(hash))
        .expect("embedded M2 model manifest")
}

fn asset_error(error: std::io::Error) -> InferenceError {
    if error.kind() == std::io::ErrorKind::NotFound {
        InferenceError::MissingAsset
    } else {
        InferenceError::InvalidAsset
    }
}

pub(super) fn verify(path: &Path, expected: &str) -> Result<(), InferenceError> {
    let mut file = std::fs::File::open(path).map_err(asset_error)?;
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest).map_err(asset_error)?;
    if format!("{:x}", digest.finalize()) != expected {
        return Err(InferenceError::InvalidAsset);
    }
    Ok(())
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
    }
}
