use crate::prepare::{Batch, Result, Row, Window};
use ort::execution_providers::CPUExecutionProvider;
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::Tensor;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub const THRESHOLD: f32 = 0.30;

#[derive(Debug, Serialize)]
pub struct TensorProof {
    shape: Vec<i64>,
    sha256_f32le: String,
    nonfinite: [usize; 3],
}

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
    pub fn from_paths(dir: &str, library: &str) -> Result<Self> {
        ort::init_from(library)
            .with_name("nemo-qualification-cpu")
            .with_telemetry(false)
            .commit()?;
        Self::from_initialized_path(Path::new(dir))
    }

    /// Reuse the application's verified, process-global ORT runtime.
    pub fn from_initialized_path(dir: &Path) -> Result<Self> {
        let open = |name| -> Result<_> {
            Ok(Session::builder()?
                .with_execution_providers([CPUExecutionProvider::default().build()])?
                .with_intra_threads(1)?
                .with_inter_threads(1)?
                .with_optimization_level(GraphOptimizationLevel::Disable)?
                .commit_from_file(dir.join(name))?)
        };
        Ok(Self {
            encoder: open("encoder.onnx")?,
            head: open("head.onnx")?,
        })
    }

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
                .with_intra_threads(1)?
                .with_inter_threads(1)?
                .with_optimization_level(GraphOptimizationLevel::Disable)?
                .commit_from_file(dir.join(name))?)
        };
        Ok(Self {
            encoder: open("encoder.onnx", cap - head_cap)?,
            head: open("head.onnx", head_cap)?,
        })
    }

    pub fn execute(
        &self,
        trace: &Batch,
        rows: &[Row],
        windows: &[Window],
        labels: &[(String, Vec<String>)],
        entities: &mut [EntityMap],
    ) -> Result<(TensorProof, Vec<HeadEvidence>)> {
        let n = rows.len();
        let width = trace.ids.first().ok_or("unexpected empty batch")?.len();
        let ids = Tensor::from_array((
            [n, width],
            trace.ids.iter().flatten().copied().collect::<Vec<_>>(),
        ))?;
        let mask = Tensor::from_array((
            [n, width],
            trace.mask.iter().flatten().copied().collect::<Vec<_>>(),
        ))?;
        let outputs = self
            .encoder
            .run(ort::inputs! { "ids" => ids, "mask" => mask }?)?;
        let (shape, hidden) = outputs["hidden"].try_extract_raw_tensor::<f32>()?;
        let [b, w, h] = *shape else {
            return Err("invalid encoder rank".into());
        };
        let features = usize::try_from(h)?;
        if b != i64::try_from(n)?
            || w != i64::try_from(width)?
            || features == 0
            || b.checked_mul(w).and_then(|x| x.checked_mul(h)) != Some(i64::try_from(hidden.len())?)
        {
            return Err("invalid encoder dimensions".into());
        }
        let encoder = proof(shape, hidden);
        let mut heads = Vec::new();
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
            if !matches!(count_shape, [1, _])
                || scores.is_empty()
                || scores.iter().any(|score| !score.is_finite())
            {
                return Err("invalid count logits".into());
            }
            let count = scores
                .iter()
                .enumerate()
                .fold(0, |best, (i, &v)| if v > scores[best] { i } else { best });
            let (span_shape, raw) = outputs["span_logits"].try_extract_raw_tensor::<f32>()?;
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
            let mut selected = Sha256::new();
            for (index, &logit) in raw.iter().enumerate() {
                let score = 1.0 / (1.0 + (-logit).exp());
                let passes = score >= THRESHOLD;
                selected.update([u8::from(passes)]);
                if count == 0 || !passes {
                    continue;
                }
                let word_width = row.words.len() * 8;
                let label_index = index / word_width;
                let start = (index % word_width) / 8;
                let end = start + (index % 8);
                if let Some((char, utf8)) = grounded(row, window, start, end)? {
                    for label in &labels[label_index].1 {
                        let entity = Entity {
                            char,
                            utf8,
                            label: label.clone(),
                            score,
                        };
                        let entries = &mut entities[window.document];
                        let key = (char, label.clone());
                        if entries.get(&key).is_none_or(|old| score > old.score) {
                            entries.insert(key, entity);
                        }
                    }
                }
            }
            heads.push(HeadEvidence {
                count,
                count_logits: proof(count_shape, scores),
                span_logits: proof(span_shape, raw),
                threshold_bytes_sha256: format!("{:x}", selected.finalize()),
            });
        }
        Ok((encoder, heads))
    }
}

type Ground = ([usize; 2], [usize; 2]);

fn grounded(row: &Row, window: &Window, start: usize, end: usize) -> Result<Option<Ground>> {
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
    fn fingerprint_preserves_distinct_nonfinite_classes() {
        let proof = proof(&[4], &[f32::NAN, f32::NEG_INFINITY, f32::INFINITY, 0.0]);
        assert_eq!(proof.shape, [4]);
        assert_eq!(proof.nonfinite, [1, 1, 1]);
    }
}
