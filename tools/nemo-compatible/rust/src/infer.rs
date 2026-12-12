#[cfg(feature = "detector-proof")]
use crate::prepare::Batch;
use crate::prepare::{Result, Row, Window};
use ort::execution_providers::CPUExecutionProvider;
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::Tensor;
use serde::Serialize;
#[cfg(any(test, feature = "detector-proof"))]
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub const THRESHOLD: f32 = 0.30;

#[cfg(any(test, feature = "detector-proof"))]
#[derive(Debug, Serialize)]
pub struct TensorProof {
    shape: Vec<i64>,
    sha256_f32le: String,
    nonfinite: [usize; 3],
}

#[cfg(any(test, feature = "detector-proof"))]
fn proof(shape: &[i64], data: &[f32]) -> TensorProof {
    let mut sha = Sha256::new();
    let mut nonfinite = [0; 3]; // NaN, -inf, +inf
    for &value in data {
        sha.update(value.to_le_bytes());
        if value.is_nan() {
            nonfinite[0] += 1;
        } else if value == f32::NEG_INFINITY {
            nonfinite[1] += 1;
        } else if value == f32::INFINITY {
            nonfinite[2] += 1;
        }
    }
    TensorProof {
        shape: shape.to_vec(),
        sha256_f32le: format!("{:x}", sha.finalize()),
        nonfinite,
    }
}

pub struct Runtime {
    encoder: Session,
    head: Session,
}

#[cfg(feature = "detector-proof")]
#[derive(Debug, Serialize)]
pub struct HeadEvidence {
    pub count: usize,
    pub count_logits: TensorProof,
    pub span_logits: TensorProof,
    pub threshold_bytes_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entity {
    pub label: String,
    pub char: [usize; 2],
    pub utf8: [usize; 2],
    pub score: f32,
}

pub type EntityMap = BTreeMap<([usize; 2], String), Entity>;

impl Runtime {
    #[cfg(feature = "detector-proof")]
    pub fn from_paths(dir: &str, library: &str) -> Result<Self> {
        ort::init_from(library)
            .with_name("nemo-qualification-cpu")
            .with_telemetry(false)
            .commit()?;
        Self::from_initialized_cpu_reference(Path::new(dir))
    }

    #[cfg(feature = "detector-proof")]
    pub fn from_initialized_cpu_reference(dir: &Path) -> Result<Self> {
        Self::cpu(dir, 1, false)
    }

    #[cfg(feature = "experimental-capture")]
    pub(crate) fn from_paths_for_capture(dir: &str, library: &str) -> Result<Self> {
        ort::init_from(library)
            .with_name("nemo-experimental-capture-cpu")
            .with_telemetry(false)
            .commit()?;
        Self::from_initialized_path(Path::new(dir))
    }

    /// Reuse the application's verified, process-global ORT runtime.
    pub fn from_initialized_path(dir: &Path) -> Result<Self> {
        Self::cpu(dir, cpu_threads(), true)
    }

    fn cpu(dir: &Path, threads: usize, optimized: bool) -> Result<Self> {
        let open = |name| -> Result<_> {
            Ok(Session::builder()?
                .with_execution_providers([CPUExecutionProvider::default().build()])?
                .with_intra_threads(threads)?
                .with_inter_threads(1)?
                .with_optimization_level(graph_level(optimized))?
                .commit_from_file(dir.join(name))?)
        };
        Ok(Self {
            encoder: open("encoder.onnx")?,
            head: open("head.onnx")?,
        })
    }

    #[cfg(feature = "cuda")]
    pub fn from_initialized_cuda_path(dir: &Path, device: i32, cap: usize) -> Result<Self> {
        use ort::execution_providers::{
            ArenaExtendStrategy, CUDAExecutionProvider,
            cuda::CUDAExecutionProviderCuDNNConvAlgoSearch,
        };
        // One caller reservation covers both arenas. Keep the comparatively
        // small span head bounded without starving the encoder.
        let head_cap = cap / 4;
        let open = |name, limit| -> Result<_> {
            Ok(Session::builder()?
                .with_execution_providers([CUDAExecutionProvider::default()
                    .with_device_id(device)
                    .with_memory_limit(limit)
                    .with_arena_extend_strategy(ArenaExtendStrategy::SameAsRequested)
                    .with_conv_algorithm_search(CUDAExecutionProviderCuDNNConvAlgoSearch::Heuristic)
                    .with_conv_max_workspace(false)
                    .with_tf32(false)
                    .build()
                    .error_on_failure()])?
                .with_intra_threads(cpu_threads())?
                .with_inter_threads(1)?
                .with_optimization_level(GraphOptimizationLevel::Level1)?
                .commit_from_file(dir.join(name))?)
        };
        Ok(Self {
            encoder: open("encoder.onnx", cap - head_cap)?,
            head: open("head.onnx", head_cap)?,
        })
    }

    pub fn detect(
        &self,
        rows: &[Row],
        windows: &[Window],
        labels: &[(String, Vec<String>)],
        entities: &mut [EntityMap],
    ) -> Result<()> {
        self.detect_with_heads(rows, windows, labels, entities, |_, _, _, _, _| Ok(()))
    }

    pub(crate) fn detect_with_heads(
        &self,
        rows: &[Row],
        windows: &[Window],
        labels: &[(String, Vec<String>)],
        entities: &mut [EntityMap],
        head: impl FnMut(usize, &[i64], &[f32], &[i64], &[f32]) -> Result<()>,
    ) -> Result<()> {
        self.detect_configured(rows, windows, labels, entities, None, head)
    }

    pub(crate) fn detect_configured(
        &self,
        rows: &[Row],
        windows: &[Window],
        labels: &[(String, Vec<String>)],
        entities: &mut [EntityMap],
        overrides: Option<&BTreeMap<String, f32>>,
        head: impl FnMut(usize, &[i64], &[f32], &[i64], &[f32]) -> Result<()>,
    ) -> Result<()> {
        let width = rows
            .iter()
            .map(|row| row.ids.len())
            .max()
            .ok_or("empty batch")?;
        let mut ids = vec![0; rows.len() * width];
        let mut mask = vec![0; ids.len()];
        for (i, row) in rows.iter().enumerate() {
            let start = i * width;
            let end = start + row.ids.len();
            ids[start..end].copy_from_slice(&row.ids);
            mask[start..end].fill(1);
        }
        let shape = [rows.len(), width];
        self.run(
            Tensor::from_array((shape, ids))?,
            Tensor::from_array((shape, mask))?,
            width,
            rows,
            windows,
            labels,
            entities,
            |_, _| {},
            head,
            overrides,
        )
    }

    #[cfg(feature = "detector-proof")]
    pub fn execute(
        &self,
        trace: &Batch,
        rows: &[Row],
        windows: &[Window],
        labels: &[(String, Vec<String>)],
        entities: &mut [EntityMap],
    ) -> Result<(TensorProof, Vec<HeadEvidence>)> {
        let width = trace.ids.first().ok_or("unexpected empty batch")?.len();
        let shape = [rows.len(), width];
        let ids = Tensor::from_array((
            shape,
            trace.ids.iter().flatten().copied().collect::<Vec<_>>(),
        ))?;
        let mask = Tensor::from_array((
            shape,
            trace.mask.iter().flatten().copied().collect::<Vec<_>>(),
        ))?;
        let mut encoder = None;
        let mut heads = Vec::new();
        self.run(
            ids,
            mask,
            width,
            rows,
            windows,
            labels,
            entities,
            |shape, hidden| encoder = Some(proof(shape, hidden)),
            |count, count_shape, scores, span_shape, raw| {
                let mut selected = Sha256::new();
                for &logit in raw {
                    selected.update([u8::from(span_score(logit) >= THRESHOLD)]);
                }
                heads.push(HeadEvidence {
                    count,
                    count_logits: proof(count_shape, scores),
                    span_logits: proof(span_shape, raw),
                    threshold_bytes_sha256: format!("{:x}", selected.finalize()),
                });
                Ok(())
            },
            None,
        )?;
        Ok((encoder.ok_or("missing encoder proof")?, heads))
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        ids: Tensor<i64>,
        mask: Tensor<i64>,
        width: usize,
        rows: &[Row],
        windows: &[Window],
        labels: &[(String, Vec<String>)],
        entities: &mut [EntityMap],
        mut encoder_evidence: impl FnMut(&[i64], &[f32]),
        mut head_evidence: impl FnMut(usize, &[i64], &[f32], &[i64], &[f32]) -> Result<()>,
        overrides: Option<&BTreeMap<String, f32>>,
    ) -> Result<()> {
        let outputs = self
            .encoder
            .run(ort::inputs! { "ids" => ids, "mask" => mask }?)?;
        let (shape, hidden) = outputs["hidden"].try_extract_raw_tensor::<f32>()?;
        let [b, w, h] = *shape else {
            return Err("invalid encoder rank".into());
        };
        let features = usize::try_from(h)?;
        if b != i64::try_from(rows.len())?
            || w != i64::try_from(width)?
            || features == 0
            || b.checked_mul(w).and_then(|x| x.checked_mul(h)) != Some(i64::try_from(hidden.len())?)
        {
            return Err("invalid encoder dimensions".into());
        }
        encoder_evidence(shape, hidden);
        for (i, (row, window)) in rows.iter().zip(windows).enumerate() {
            let gather = |indices: &[usize]| -> Result<Tensor<f32>> {
                let mut data = Vec::with_capacity(indices.len() * features);
                for &j in indices {
                    if j >= width {
                        return Err("encoder gather outside batch width".into());
                    }
                    let offset = (i * width + j) * features;
                    data.extend_from_slice(&hidden[offset..offset + features]);
                }
                Ok(Tensor::from_array(([indices.len(), features], data))?)
            };
            let tokens = gather(&row.text_indices)?;
            let schema = gather(&row.markers)?;
            let outputs = self
                .head
                .run(ort::inputs! { "tokens" => tokens, "schema" => schema }?)?;
            let (count_shape, scores) = outputs["count_logits"].try_extract_raw_tensor::<f32>()?;
            let (span_shape, raw) = outputs["span_logits"].try_extract_raw_tensor::<f32>()?;
            let count = validate_heads(row, labels, count_shape, scores, span_shape, raw)?;
            head_evidence(count, count_shape, scores, span_shape, raw)?;
            let entities = &mut entities[window.document];
            if let Some(overrides) = overrides {
                decode_heads_configured(row, window, labels, count, raw, entities, overrides)?;
            } else {
                decode_heads(row, window, labels, count, raw, entities)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn validate_heads(
    row: &Row,
    labels: &[(String, Vec<String>)],
    count_shape: &[i64],
    scores: &[f32],
    span_shape: &[i64],
    raw: &[f32],
) -> Result<usize> {
    if !matches!(count_shape, [1, _])
        || scores.is_empty()
        || scores.iter().any(|score| !score.is_finite())
    {
        return Err("invalid count logits".into());
    }
    if span_shape
        != [
            i64::try_from(labels.len())?,
            i64::try_from(row.words.len())?,
            8,
        ]
        || raw.len() != labels.len() * row.words.len() * 8
    {
        return Err("invalid span logits".into());
    }
    Ok(scores
        .iter()
        .enumerate()
        .fold(0, |best, (i, &v)| if v > scores[best] { i } else { best }))
}

pub(crate) fn decode_heads(
    row: &Row,
    window: &Window,
    labels: &[(String, Vec<String>)],
    count: usize,
    raw: &[f32],
    entities: &mut EntityMap,
) -> Result<()> {
    decode_heads_filtered(row, window, labels, count, raw, entities, |_| THRESHOLD)
}

fn decode_heads_configured(
    row: &Row,
    window: &Window,
    labels: &[(String, Vec<String>)],
    count: usize,
    raw: &[f32],
    entities: &mut EntityMap,
    overrides: &BTreeMap<String, f32>,
) -> Result<()> {
    decode_heads_filtered(row, window, labels, count, raw, entities, |label| {
        overrides.get(label).copied().unwrap_or(THRESHOLD)
    })
}

fn decode_heads_filtered(
    row: &Row,
    window: &Window,
    labels: &[(String, Vec<String>)],
    count: usize,
    raw: &[f32],
    entities: &mut EntityMap,
    threshold: impl Fn(&str) -> f32,
) -> Result<()> {
    if count == 0 {
        return Ok(());
    }
    let word_width = row.words.len() * 8;
    for (index, &logit) in raw.iter().enumerate() {
        let score = span_score(logit);
        if score.is_nan() {
            continue;
        }
        let label_index = index / word_width;
        let outputs = &labels[label_index].1;
        if !outputs.iter().any(|label| score >= threshold(label)) {
            continue;
        }
        let start = (index % word_width) / 8;
        let end = start + (index % 8);
        if let Some((char, utf8)) = grounded(row, window, start, end)? {
            for label in outputs.iter().filter(|label| score >= threshold(label)) {
                use std::collections::btree_map::Entry;
                let entry = entities.entry((char, label.clone()));
                let entity = || Entity {
                    char,
                    utf8,
                    label: label.clone(),
                    score,
                };
                match entry {
                    Entry::Vacant(slot) => {
                        slot.insert(entity());
                    }
                    Entry::Occupied(mut slot) if score > slot.get().score => {
                        slot.insert(entity());
                    }
                    Entry::Occupied(_) => {}
                }
            }
        }
    }
    Ok(())
}

/// ORT's CUDA arena and device allocation failures can carry the same
/// generic ORT status code. Inspect the provider message locally only.
#[cfg(any(test, feature = "cuda"))]
pub(crate) fn is_out_of_memory(error: &(dyn std::error::Error + 'static)) -> bool {
    let Some(error) = error.downcast_ref::<ort::Error>() else {
        return false;
    };
    let message = error.to_string().to_ascii_lowercase();
    [
        "out of memory",
        "failed to allocate memory",
        "cuda_error_out_of_memory",
        "cudaerrormemoryallocation",
        "cudnn_status_alloc_failed",
        "cublas_status_alloc_failed",
    ]
    .iter()
    .any(|marker| message.contains(marker))
}

fn graph_level(optimized: bool) -> GraphOptimizationLevel {
    if optimized {
        GraphOptimizationLevel::Level1
    } else {
        GraphOptimizationLevel::Disable
    }
}

fn cpu_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |threads| threads.get().min(4))
}

pub(crate) fn span_score(logit: f32) -> f32 {
    1.0 / (1.0 + (-logit).exp())
}

type Ground = ([usize; 2], [usize; 2]);

pub(crate) fn grounded(
    row: &Row,
    window: &Window,
    start: usize,
    end: usize,
) -> Result<Option<Ground>> {
    if end >= row.words.len() {
        return Ok(None);
    }
    let byte_len = window.byte[1] - window.byte[0];
    let char_len = window.char[1] - window.char[0];
    let first = row.byte_spans[start][0];
    let last = row.byte_spans[end][1];
    let mut char_end = row.ends[end];
    let mut byte_end = last;
    if last > byte_len {
        if row.model_text.len() != byte_len + 1
            || last != byte_len + 1
            || !row.model_text.ends_with('.')
        {
            return Err("span extends beyond source other than synthetic terminal period".into());
        }
        if first == byte_len {
            return Ok(None);
        }
        char_end = char_len;
        byte_end = byte_len;
    }
    Ok(Some((
        [
            window.char[0] + row.starts[start],
            window.char[0] + char_end,
        ],
        [window.byte[0] + first, window.byte[0] + byte_end],
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepare::Row;
    #[test]
    fn keeps_overlaps_and_trims_only_the_synthetic_terminal_period() {
        let row = Row::fixture_for_offsets();
        let window = Window {
            document: 0,
            byte: [5, 9],
            char: [4, 7],
        };
        assert_eq!(
            grounded(&row, &window, 0, 0).unwrap(),
            Some(([4, 6], [5, 8]))
        );
        assert_eq!(
            grounded(&row, &window, 0, 2).unwrap(),
            Some(([4, 7], [5, 9]))
        );
        assert_eq!(grounded(&row, &window, 2, 2).unwrap(), None);
        assert_eq!(grounded(&row, &window, 0, 3).unwrap(), None);
    }

    #[test]
    fn only_ort_allocation_failures_trigger_smaller_batches() {
        let failed_arena: crate::prepare::Error =
            ort::Error::new("Failed to allocate memory for requested buffer").into();
        let failed_operator: crate::prepare::Error = ort::Error::new("Invalid input shape").into();
        assert!(is_out_of_memory(failed_arena.as_ref()));
        assert!(!is_out_of_memory(failed_operator.as_ref()));
        assert!(!is_out_of_memory(&std::io::Error::other("out of memory")));
    }

    #[test]
    fn fingerprint_preserves_distinct_nonfinite_classes() {
        let proof = proof(&[4], &[f32::NAN, f32::NEG_INFINITY, f32::INFINITY, 0.0]);
        assert_eq!(proof.shape, [4]);
        assert_eq!(proof.nonfinite, [1, 1, 1]);
    }
}
