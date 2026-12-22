//! Experimental C11 boundary CPU adapter. Separate from the N0 span runtime.
use crate::{
    infer::{Entity, EntityMap},
    prepare::{Processor, Result},
};
use ort::{execution_providers::CPUExecutionProvider, session::Session, value::Tensor};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Deserialize)]
struct Manifest {
    architecture: String,
    hidden_size: usize,
    pool_size: usize,
    length_buckets: Vec<usize>,
    enable_abstention: bool,
    abstention_threshold: f32,
    pair_temperature: f32,
    adaptive_threshold: bool,
    token_pooling: String,
    max_position_embeddings: usize,
}

pub struct BoundaryRuntime {
    encoder: Session,
    heads: BTreeMap<usize, Session>,
    processor: Processor,
    manifest: Manifest,
}

fn session(path: &Path) -> Result<Session> {
    Ok(Session::builder()?
        .with_execution_providers([CPUExecutionProvider::default().build()])?
        .with_intra_threads(1)?
        .with_inter_threads(1)?
        .commit_from_file(path)?)
}

fn shape(dims: &[i64], expected: &[usize]) -> bool {
    dims.len() == expected.len()
        && dims
            .iter()
            .zip(expected)
            .all(|(&x, &y)| usize::try_from(x).ok() == Some(y))
}

impl BoundaryRuntime {
    pub fn from_initialized_path(dir: &Path) -> Result<Self> {
        let manifest: Manifest =
            serde_json::from_slice(&fs::read(dir.join("boundary_manifest.json"))?)?;
        if manifest.architecture != "boundary"
            || !(1..=1536).contains(&manifest.hidden_size)
            || !(1..=1024).contains(&manifest.pool_size)
            || manifest.length_buckets.is_empty()
            || manifest.length_buckets.windows(2).any(|p| p[0] >= p[1])
            || manifest
                .length_buckets
                .iter()
                .any(|b| !(1..=512).contains(b))
            || manifest.max_position_embeddings < 128
            || manifest.token_pooling != "first"
            || !(0.0..=1.0).contains(&manifest.abstention_threshold)
            || !manifest.pair_temperature.is_finite()
            || manifest.pair_temperature <= 0.0
        {
            return Err("unsupported C11 boundary graph manifest".into());
        }
        let processor = Processor::from_path(dir.join("tokenizer.json"))?;
        let encoder = session(&dir.join("encoder_fp32.onnx"))?;
        let heads = manifest
            .length_buckets
            .iter()
            .map(|&len| {
                Ok((
                    len,
                    session(&dir.join(format!("boundary_head_L{len}_fp32.onnx")))?,
                ))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            encoder,
            heads,
            processor,
            manifest,
        })
    }

    /// Check the full text plus query prefix before choosing a document-wide
    /// window size. A capacity failure is never interpreted as an empty result.
    pub fn window_fits(&self, source: &str, labels: &[String]) -> Result<bool> {
        let queries: Vec<_> = labels
            .iter()
            .map(|s| (s.clone(), vec![s.clone()]))
            .collect();
        let row = self.processor.row_shared(source, &queries)?;
        Ok(
            row.ids.len() <= self.manifest.max_position_embeddings.min(512)
                && self.heads.range(row.words.len()..).next().is_some(),
        )
    }

    /// One already bounded text window, with explicit ordered native queries.
    /// No implicit truncation, no label mapping, no fallback on failure.
    pub fn extract(
        &self,
        source: &str,
        labels: &[String],
        threshold: f32,
    ) -> Result<EntityMap> {
        if source.is_empty()
            || source.contains('\0')
            || labels.is_empty()
            || labels.len() > 54
            || labels.iter().any(|s| s.is_empty() || s.len() > 100)
            || labels.iter().collect::<BTreeSet<_>>().len() != labels.len()
            || !threshold.is_finite()
            || !(0.0..=1.0).contains(&threshold)
        {
            return Err("invalid C11 query or window".into());
        }
        let queries: Vec<_> = labels
            .iter()
            .map(|s| (s.clone(), vec![s.clone()]))
            .collect();
        let row = self.processor.row_shared(source, &queries)?;
        let seq = row.ids.len();
        let count = row.words.len();
        let q = labels.len();
        let h = self.manifest.hidden_size;
        if seq == 0
            || seq > self.manifest.max_position_embeddings.min(512)
            || row.markers.len() != q + 1
            || row.text_indices.len() != count
        {
            return Err("C11 tokenizer capacity or routing contract".into());
        }
        let (bucket, head) = self
            .heads
            .range(count..)
            .next()
            .ok_or("C11 word window too long")?;
        let bucket = *bucket;
        let ids = Tensor::from_array(([1, seq], row.ids.clone()))?;
        let mask = Tensor::from_array(([1, seq], vec![1_i64; seq]))?;
        let enc = self
            .encoder
            .run(ort::inputs! { "input_ids" => ids, "attention_mask" => mask }?)?;
        let (dims, hidden) = enc
            .get("last_hidden_state")
            .ok_or("missing C11 encoder output")?
            .try_extract_raw_tensor::<f32>()?;
        if !shape(dims, &[1, seq, h])
            || hidden.len() != seq * h
            || hidden.iter().any(|x| !x.is_finite())
        {
            return Err("invalid C11 encoder output".into());
        }
        let gather = |slots: &[usize], width: usize| -> Result<_> {
            let mut out = vec![0.0_f32; width * h];
            for (i, &j) in slots.iter().enumerate() {
                if j >= seq || i >= width {
                    return Err("invalid C11 gather index".into());
                }
                out[i * h..(i + 1) * h].copy_from_slice(&hidden[j * h..(j + 1) * h]);
            }
            Ok(Tensor::from_array(([1, width, h], out))?)
        };
        let text_states = gather(&row.text_indices, bucket)?;
        let query_states = gather(&row.markers[1..], q)?;
        let text_mask = Tensor::from_array((
            [1, bucket],
            (0..bucket)
                .map(|i| i64::from(i < count))
                .collect::<Vec<_>>(),
        ))?;
        let query_mask = Tensor::from_array(([1, q], vec![1_i64; q]))?;
        let out = head.run(ort::inputs! {
            "text_states" => text_states,
            "text_mask" => text_mask,
            "query_states" => query_states,
            "query_mask" => query_mask
        }?)?;
        let pool = self.manifest.pool_size;
        let (ix, indices) = out
            .get("cand_indices")
            .ok_or("missing C11 indices")?
            .try_extract_raw_tensor::<i64>()?;
        let (lx, logits) = out
            .get("pair_logits")
            .ok_or("missing C11 logits")?
            .try_extract_raw_tensor::<f32>()?;
        let (vx, valid) = out
            .get("cand_valid")
            .ok_or("missing C11 validity mask")?
            .try_extract_raw_tensor::<bool>()?;
        let (nx, nulls) = out
            .get("null_logits")
            .ok_or("missing C11 abstention")?
            .try_extract_raw_tensor::<f32>()?;
        let (cx, counts) = out
            .get("count_log_rates")
            .ok_or("missing C11 count head")?
            .try_extract_raw_tensor::<f32>()?;
        if !shape(cx, &[1, q])
            || counts.len() != q
            || !shape(ix, &[1, q, pool, 2])
            || !shape(lx, &[1, q, pool])
            || !shape(vx, &[1, q, pool])
            || !shape(nx, &[1, q])
            || [indices.len(), logits.len(), valid.len(), nulls.len()]
                != [q * pool * 2, q * pool, q * pool, q]
        {
            return Err("C11 boundary output shape mismatch".into());
        }
        let predictions = BoundaryPrediction {
            indices,
            logits,
            valid,
            nulls,
            pool,
            abstention: self
                .manifest
                .enable_abstention
                .then_some(self.manifest.abstention_threshold),
            temperature: self.manifest.pair_temperature,
            adaptive_log_rates: self.manifest.adaptive_threshold.then_some(counts),
        };
        decode(source, &row.byte_spans, labels, threshold, predictions)
    }
}

struct BoundaryPrediction<'a> {
    indices: &'a [i64],
    logits: &'a [f32],
    valid: &'a [bool],
    nulls: &'a [f32],
    pool: usize,
    abstention: Option<f32>,
    temperature: f32,
    adaptive_log_rates: Option<&'a [f32]>,
}

fn decode(
    source: &str,
    words: &[[usize; 2]],
    labels: &[String],
    threshold: f32,
    batch: BoundaryPrediction<'_>,
) -> Result<EntityMap> {
    let offsets: BTreeMap<_, _> = source
        .char_indices()
        .map(|(byte, _)| byte)
        .chain([source.len()])
        .enumerate()
        .map(|(c, b)| (b, c))
        .collect();
    let mut entities = EntityMap::new();
    for (q, label) in labels.iter().enumerate() {
        let r = q * batch.pool..(q + 1) * batch.pool;
        let sigmoid = |v: f32| 1.0 / (1.0 + (-v).exp());
        if batch.abstention.is_some() && !batch.nulls[q].is_finite()
            || r.clone()
                .any(|p| batch.valid[p] && !batch.logits[p].is_finite())
        {
            return Err("non-finite C11 score".into());
        }
        // Match gliner2 2.2.0: the null probability is compared to the
        // checkpoint's absolute threshold, never to the best pair logit.
        if batch
            .abstention
            .is_some_and(|t| sigmoid(batch.nulls[q]) > t)
        {
            continue;
        }
        let score = |p: usize| sigmoid(batch.logits[p] / batch.temperature);
        let mut fill = BTreeSet::new();
        if let Some(log_rates) = batch.adaptive_log_rates {
            if !log_rates[q].is_finite() {
                return Err("non-finite C11 count guidance".into());
            }
            let n = log_rates[q]
                .exp()
                .round_ties_even()
                .clamp(0.0, batch.pool as f32) as usize;
            let mut ranked: Vec<_> = r.clone().filter(|&p| batch.valid[p]).collect();
            ranked.sort_by(|&a, &b| score(b).total_cmp(&score(a)).then(a.cmp(&b)));
            fill.extend(ranked.into_iter().take(n));
        }
        for p in r.filter(|&p| batch.valid[p]) {
            let score = score(p);
            if score < threshold && !fill.contains(&p) {
                continue;
            }
            let start = usize::try_from(batch.indices[2 * p])?;
            let end = usize::try_from(batch.indices[2 * p + 1])?;
            if !(start < end && end <= words.len()) {
                return Err("out-of-window C11 boundary".into());
            }
            // The native processor also appends punctuation without
            // extending the caller's end-offset map beyond the source.
            let utf8 = [words[start][0], words[end - 1][1].min(source.len())];
            if utf8[0] >= utf8[1] {
                continue;
            }
            let (Some(a), Some(b)) = (offsets.get(&utf8[0]), offsets.get(&utf8[1])) else {
                return Err("C11 span has invalid UTF-8 boundaries".into());
            };
            let char = [*a, *b];
            let key = (char, label.clone());
            if entities.get(&key).is_none_or(|old| score > old.score) {
                entities.insert(
                    key,
                    Entity {
                        label: label.clone(),
                        char,
                        utf8,
                        score,
                    },
                );
            }
        }
    }
    Ok(entities)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// One runtime is shared by the window threads: no `&mut` path is left.
    #[test]
    fn a_shared_runtime_runs_windows() {
        fn sync<T: Send + Sync>() {}
        sync::<BoundaryRuntime>();
        let _: fn(&BoundaryRuntime, &str, &[String]) -> Result<bool> = BoundaryRuntime::window_fits;
        let _: fn(&BoundaryRuntime, &str, &[String], f32) -> Result<EntityMap> =
            BoundaryRuntime::extract;
    }

    #[test]
    fn boundary_is_half_open_and_keeps_unicode_source_offsets() {
        let words = [[0, 2], [3, 8], [9, 10]];
        let rows = decode(
            "É Noël !",
            &words,
            &["person".to_owned()],
            0.2,
            BoundaryPrediction {
                indices: &[1, 2, 1, 3],
                logits: &[3.0, 2.0],
                valid: &[true, true],
                nulls: &[0.0],
                pool: 2,
                abstention: Some(0.5),
                adaptive_log_rates: None,
                temperature: 1.0,
            },
        )
        .unwrap();
        let mention = rows.values().next().unwrap();
        assert_eq!(mention.char, [2, 6]);
        assert_eq!(mention.utf8, [3, 8]);
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn abstention_vetoes_and_invalid_boundaries_error() {
        let labels = ["person".to_owned()];
        fn pred<'a>(nulls: &'a [f32], indices: &'a [i64]) -> BoundaryPrediction<'a> {
            BoundaryPrediction {
                indices,
                logits: &[2.0],
                valid: &[true],
                nulls,
                pool: 1,
                abstention: Some(0.5),
                adaptive_log_rates: None,
                temperature: 1.0,
            }
        }
        assert!(
            decode("Louis", &[[0, 5]], &labels, 0.2, pred(&[3.0], &[0, 1]))
                .unwrap()
                .is_empty()
        );
        assert!(decode("Louis", &[[0, 5]], &labels, 0.2, pred(&[-1.0], &[0, 5])).is_err());
    }
}
