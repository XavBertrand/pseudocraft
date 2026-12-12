//! Experimental raw-head capture. This module has no storage or product UI.
//! Callers must authenticate and encrypt returned bytes before writing them.
use crate::Result;
use crate::infer::{
    Entity, EntityMap, Runtime, THRESHOLD, decode_heads, grounded, span_score, validate_heads,
};
use crate::prepare::{Processor, Window, geometry_row, windows};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::{collections::BTreeMap, io::Read};

const MAGIC: &[u8; 8] = b"PCG2RAW1";
pub const MAX_CAPTURE_BYTES: usize = 60 * 1024 * 1024;
const MAX_SOURCE_BYTES: usize = 2 * 1024 * 1024;
const MAX_HEADER: usize = 2 * 1024 * 1024;
const MAX_WINDOWS: usize = 4096;
const MAX_LABELS: usize = 128;
const MAX_COUNT_LOGITS: usize = 1024;
const MAX_WORDS: usize = 129;
const MAX_ROW_TOKENS: usize = 4096;
const BATCH_SIZE: usize = 32;
const MAX_ENTITIES: usize = 200_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeadIndex {
    window: Window,
    words: usize,
    row_tokens: usize,
    batch_width: usize,
    count_len: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format_version: u32,
    source_bytes: usize,
    source_sha256: String,
    encoder_sha256: String,
    head_sha256: String,
    tokenizer_sha256: String,
    runtime_sha256: String,
    implementation_git: String,
    backend: String,
    threshold_bits: u32,
    batch_size: usize,
    labels: Vec<(String, Vec<String>)>,
    rows: Vec<HeadIndex>,
}

/// This view borrows the raw captured F32 bits; it does not initialize ORT,
/// load the tokenizer, or own a second copy of the complete capture.
pub struct Capture<'a> {
    header: Header,
    payload: &'a [u8],
}

impl<'a> Capture<'a> {
    /// Decode authenticated plaintext from a local protected store.
    /// The embedded digest checks corruption; it is not authentication.
    pub fn decode(bytes: &'a [u8]) -> Result<Self> {
        if bytes.len() < 44 || bytes.len() > MAX_CAPTURE_BYTES || !bytes.starts_with(MAGIC) {
            return Err("unsupported capture envelope".into());
        }
        let (body, digest) = bytes.split_at(bytes.len() - 32);
        if Sha256::digest(body)[..] != *digest {
            return Err("invalid capture checksum".into());
        }
        let meta = u32::from_le_bytes(body[8..12].try_into()?) as usize;
        if meta > MAX_HEADER || meta + 12 > body.len() {
            return Err("invalid capture header size".into());
        }
        let header: Header = serde_json::from_slice(&body[12..12 + meta])?;
        let payload = &body[12 + meta..];
        validate(&header, payload.len())?;
        Ok(Self { header, payload })
    }

    /// The exact same count/sigmoid/threshold/grounding/dedup path as detect.
    /// No outcome of user review is inferred or supplied by this function.
    pub fn replay(&self, source: &str) -> Result<EntityMap> {
        self.replay_configured(source, THRESHOLD, &BTreeMap::new(), true)
    }

    /// Shadow decode only. Overrides use final exposed neural labels.
    pub fn replay_configured(
        &self,
        source: &str,
        default_threshold: f32,
        overrides: &BTreeMap<String, f32>,
        count_gate: bool,
    ) -> Result<EntityMap> {
        let valid = |t: f32| (0.0..=1.0).contains(&t);
        if !valid(default_threshold)
            || overrides.iter().any(|(label, t)| {
                !valid(*t)
                    || !self
                        .header
                        .labels
                        .iter()
                        .any(|(_, outputs)| outputs.contains(label))
            })
        {
            return Err("unsupported experimental threshold policy".into());
        }
        if source.len() != self.header.source_bytes
            || hex_digest(source.as_bytes()) != self.header.source_sha256
        {
            return Err("source does not match capture".into());
        }
        let source = source.to_owned();
        let geometry = windows(std::slice::from_ref(&source));
        if geometry.len() != self.header.rows.len() {
            return Err("capture does not cover every source window".into());
        }
        let labels = self.header.labels.as_slice();
        let mut offset = 0;
        let mut entities = EntityMap::new();
        for (window, head) in geometry.iter().zip(&self.header.rows) {
            if window != &head.window {
                return Err("window geometry does not match capture".into());
            }
            let row = geometry_row(&source[window.byte[0]..window.byte[1]]);
            if row.words.len() != head.words {
                return Err("word geometry does not match capture".into());
            }
            let (ncount, nspan) = tensor_words(head, labels.len())?;
            let count = read_words(self.payload, &mut offset, ncount)?;
            let spans = read_words(self.payload, &mut offset, nspan)?;
            let count = validate_heads(
                &row,
                labels,
                &[1, i64::try_from(ncount)?],
                &count,
                &[i64::try_from(labels.len())?, i64::try_from(head.words)?, 8],
                &spans,
            )?;
            if count_gate
                && default_threshold.to_bits() == THRESHOLD.to_bits()
                && overrides.is_empty()
            {
                decode_heads(&row, window, labels, count, &spans, &mut entities)?;
            } else if count != 0 || !count_gate {
                let width = row.words.len() * 8;
                for (i, &logit) in spans.iter().enumerate() {
                    let score = span_score(logit);
                    let (_, outputs) = &labels[i / width];
                    let eligible = |name: &str| {
                        score >= overrides.get(name).copied().unwrap_or(default_threshold)
                    };
                    if !outputs.iter().any(|name| eligible(name)) {
                        continue;
                    }
                    let start = (i % width) / 8;
                    if let Some((char, utf8)) = grounded(&row, window, start, start + i % 8)? {
                        for label in outputs.iter().filter(|name| eligible(name)) {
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
                }
            }
            if entities.len() > MAX_ENTITIES {
                return Err("capture replay entity limit exceeded".into());
            }
        }
        Ok(entities)
    }

    /// Match an arm by its ordered effective queries, not a filename.
    pub fn matches_labels(&self, expected: &[(String, Vec<String>)]) -> bool {
        self.header.labels == expected
    }

    /// Verify the provenance recorded in the authenticated capture without opening
    /// any model asset. Hash order: encoder, heads, tokenizer, ORT.
    pub fn matches_provenance(&self, git: &str, hashes: [&str; 4]) -> bool {
        self.header.implementation_git == git
            && [
                self.header.encoder_sha256.as_str(),
                self.header.head_sha256.as_str(),
                self.header.tokenizer_sha256.as_str(),
                self.header.runtime_sha256.as_str(),
            ] == hashes
    }

    /// Aggregate count decisions; no model, tokenizer, or document fields.
    pub fn count_gate_summary(&self) -> Result<(usize, usize)> {
        let mut offset = 0;
        let mut zero = 0;
        let mut total = 0;
        for head in &self.header.rows {
            let (ncount, nspan) = tensor_words(head, self.header.labels.len())?;
            let logits = read_words(self.payload, &mut offset, ncount)?;
            if logits.iter().any(|x| !x.is_finite()) {
                return Err("invalid count logits".into());
            }
            // Exact tie order of validate_heads: first maximum.
            zero += usize::from(logits.iter().skip(1).all(|x| *x <= logits[0]));
            total += 1;
            offset += nspan * size_of::<f32>();
        }
        Ok((total, zero))
    }

    /// Number of above-threshold head positions with an impossible source
    /// range. Counts positions, not deduplicated occurrences.
    pub fn grounding_diagnostic(&self, source: &str) -> Result<(usize, usize)> {
        if source.len() != self.header.source_bytes
            || hex_digest(source.as_bytes()) != self.header.source_sha256
        {
            return Err("source does not match capture".into());
        }
        let source = source.to_owned();
        let geometry = windows(std::slice::from_ref(&source));
        if geometry.len() != self.header.rows.len() {
            return Err("capture does not cover every source window".into());
        }
        let mut offset = 0;
        let mut invalid_all = 0;
        let mut invalid_gate = 0;
        for (window, head) in geometry.iter().zip(&self.header.rows) {
            if window != &head.window {
                return Err("window geometry does not match capture".into());
            }
            let row = geometry_row(&source[window.byte[0]..window.byte[1]]);
            let (ncount, nspan) = tensor_words(head, self.header.labels.len())?;
            let counts = read_words(self.payload, &mut offset, ncount)?;
            let raw = read_words(self.payload, &mut offset, nspan)?;
            let count = validate_heads(
                &row,
                &self.header.labels,
                &[1, i64::try_from(ncount)?],
                &counts,
                &[
                    i64::try_from(self.header.labels.len())?,
                    i64::try_from(head.words)?,
                    8,
                ],
                &raw,
            )?;
            let width = row.words.len() * 8;
            for (i, &v) in raw.iter().enumerate() {
                let score = span_score(v);
                if score.is_nan() || score < THRESHOLD {
                    continue;
                }
                let start = (i % width) / 8;
                if grounded(&row, window, start, start + i % 8)?.is_none() {
                    invalid_all += 1;
                    invalid_gate += usize::from(count > 0);
                }
            }
        }
        Ok((invalid_all, invalid_gate))
    }

    pub fn window_count(&self) -> usize {
        self.header.rows.len()
    }
}

/// Explicit experimental CPU-only run. This does not save anything, fall
/// back to another provider, or allow partially completed batches to escape.
/// The caller controls cancellation between batches and process confinement.
pub fn capture_cpu(
    source: &str,
    graph_dir: &Path,
    tokenizer: &Path,
    runtime_library: &Path,
    labels: &[(String, Vec<String>)],
    implementation_git: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u8>> {
    CpuCapture::open(graph_dir, tokenizer, runtime_library)?.capture(
        source,
        labels,
        implementation_git,
        cancelled,
    )
}

/// Reuses pinned CPU sessions for a fixed synthetic campaign. The caller must
/// keep the same verified file handles open for the entire campaign.
pub struct CpuCapture {
    runtime: Runtime,
    processor: Processor,
    hashes: [String; 4],
}

impl CpuCapture {
    pub fn open(graph_dir: &Path, tokenizer: &Path, runtime_library: &Path) -> Result<Self> {
        let hashes = [
            file_digest(&graph_dir.join("encoder.onnx"))?,
            file_digest(&graph_dir.join("head.onnx"))?,
            file_digest(tokenizer)?,
            file_digest(runtime_library)?,
        ];
        let runtime = Runtime::from_paths_for_capture(
            graph_dir.to_str().ok_or("non-UTF8 graph path")?,
            runtime_library.to_str().ok_or("non-UTF8 runtime path")?,
        )?;
        let processor = Processor::from_path(tokenizer)?;
        Ok(Self {
            runtime,
            processor,
            hashes,
        })
    }

    pub fn capture(
        &mut self,
        source: &str,
        labels: &[(String, Vec<String>)],
        implementation_git: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>> {
        if source.len() > MAX_SOURCE_BYTES
            || !valid_hex(implementation_git, 40)
            || !valid_labels(labels)
            || cancelled()
        {
            return Err("invalid or cancelled capture request".into());
        }
        let source = source.to_owned();
        let geometry = windows(std::slice::from_ref(&source));
        if geometry.len() > MAX_WINDOWS {
            return Err("too many capture windows".into());
        }
        let mut header = Header {
            format_version: 1,
            source_bytes: source.len(),
            source_sha256: hex_digest(source.as_bytes()),
            encoder_sha256: self.hashes[0].clone(),
            head_sha256: self.hashes[1].clone(),
            tokenizer_sha256: self.hashes[2].clone(),
            runtime_sha256: self.hashes[3].clone(),
            implementation_git: implementation_git.to_owned(),
            backend: "cpu".to_owned(),
            threshold_bits: THRESHOLD.to_bits(),
            batch_size: BATCH_SIZE,
            labels: labels.to_vec(),
            rows: Vec::with_capacity(geometry.len()),
        };
        let mut payload = Vec::new();
        for group in geometry.chunks(BATCH_SIZE) {
            if cancelled() {
                return Err("capture cancelled".into());
            }
            let mut rows = Vec::with_capacity(group.len());
            for w in group {
                rows.push(self.processor.row(&source[w.byte[0]..w.byte[1]], labels)?);
            }
            let batch_width = rows.iter().map(|r| r.ids.len()).max().unwrap_or(0);
            if !(1..=MAX_ROW_TOKENS).contains(&batch_width) {
                return Err("unsupported capture row width".into());
            }
            let mut position = 0;
            let mut entities = [EntityMap::new()];
            self.runtime.detect_with_heads(
                &rows,
                group,
                labels,
                &mut entities,
                |_, _, count, _, spans| {
                    let w = &group[position];
                    let row = &rows[position];
                    if row.words.len() > MAX_WORDS || count.len() > MAX_COUNT_LOGITS {
                        return Err("unsupported capture head dimensions".into());
                    }
                    let extra = (count.len() + spans.len()) * size_of::<f32>();
                    if payload.len() + extra > MAX_CAPTURE_BYTES - 44 {
                        return Err("capture size limit exceeded".into());
                    }
                    for &x in count.iter().chain(spans) {
                        payload.extend_from_slice(&x.to_bits().to_le_bytes());
                    }
                    header.rows.push(HeadIndex {
                        window: w.clone(),
                        words: row.words.len(),
                        row_tokens: row.ids.len(),
                        batch_width,
                        count_len: count.len(),
                    });
                    position += 1;
                    Ok(())
                },
            )?;
            if position != group.len() {
                return Err("incomplete raw heads".into());
            }
        }
        if cancelled() {
            return Err("capture cancelled".into());
        }
        encode(&header, &payload)
    }
}

fn valid_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|c| c.is_ascii_hexdigit())
}

fn valid_labels(labels: &[(String, Vec<String>)]) -> bool {
    let sane = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    };
    !labels.is_empty()
        && labels.len() <= MAX_LABELS
        && labels
            .iter()
            .try_fold(0usize, |n, (_, aliases)| n.checked_add(aliases.len()))
            .is_some_and(|alias_count| alias_count <= MAX_LABELS)
        && labels.iter().all(|(model, outputs)| {
            sane(model)
                && !outputs.is_empty()
                && outputs.len() <= MAX_LABELS
                && outputs.iter().all(|s| sane(s))
        })
}

fn validate(header: &Header, payload_len: usize) -> Result<()> {
    if header.format_version != 1
        || header.source_bytes > MAX_SOURCE_BYTES
        || header.backend != "cpu"
        || header.threshold_bits != THRESHOLD.to_bits()
        || header.batch_size != BATCH_SIZE
        || !valid_labels(&header.labels)
        || !valid_hex(&header.implementation_git, 40)
        || header.rows.len() > MAX_WINDOWS
        || [
            &header.source_sha256,
            &header.encoder_sha256,
            &header.head_sha256,
            &header.tokenizer_sha256,
            &header.runtime_sha256,
        ]
        .iter()
        .any(|digest| !valid_hex(digest, 64))
    {
        return Err("unsupported capture metadata".into());
    }
    let mut total = 0usize;
    for batch in header.rows.chunks(BATCH_SIZE) {
        let width = batch.iter().map(|h| h.row_tokens).max().unwrap_or(0);
        for head in batch {
            let w = &head.window;
            if w.document != 0
                || w.byte[0] >= w.byte[1]
                || w.byte[1] > header.source_bytes
                || w.char[0] >= w.char[1]
                || w.char[1] > header.source_bytes
                || head.row_tokens == 0
                || head.batch_width != width
                || width > MAX_ROW_TOKENS
            {
                return Err("invalid capture window metadata".into());
            }
            let (count, span) = tensor_words(head, header.labels.len())?;
            total = total
                .checked_add((count + span) * size_of::<f32>())
                .ok_or("capture tensor length overflow")?;
        }
    }
    if total != payload_len {
        return Err("capture tensor length mismatch".into());
    }
    Ok(())
}

fn tensor_words(head: &HeadIndex, labels: usize) -> Result<(usize, usize)> {
    if !(1..=MAX_COUNT_LOGITS).contains(&head.count_len)
        || !(1..=MAX_WORDS).contains(&head.words)
        || !(1..=MAX_LABELS).contains(&labels)
    {
        return Err("invalid raw head dimensions".into());
    }
    Ok((head.count_len, head.words * labels * 8))
}

fn read_words(bytes: &[u8], offset: &mut usize, n: usize) -> Result<Vec<f32>> {
    let end = offset.checked_add(n * 4).ok_or("tensor offset overflow")?;
    let wanted = bytes.get(*offset..end).ok_or("short tensor payload")?;
    *offset = end;
    Ok(wanted
        .chunks_exact(4)
        .map(|w| f32::from_bits(u32::from_le_bytes([w[0], w[1], w[2], w[3]])))
        .collect())
}

fn encode(header: &Header, payload: &[u8]) -> Result<Vec<u8>> {
    validate(header, payload.len())?;
    let meta = serde_json::to_vec(header)?;
    if meta.len() > MAX_HEADER || 44 + meta.len() + payload.len() > MAX_CAPTURE_BYTES {
        return Err("capture size limit exceeded".into());
    }
    let mut body = Vec::with_capacity(44 + meta.len() + payload.len());
    body.extend(MAGIC);
    body.extend(u32::try_from(meta.len())?.to_le_bytes());
    body.extend(meta);
    body.extend(payload);
    body.extend(Sha256::digest(&body));
    Ok(body)
}

fn hex_digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn file_digest(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = f.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        h.update(&buffer[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (String, Header, Vec<u8>) {
        // More than one overlapping window; second uses count 0 despite
        // a positive span logit. First spans use Unicode offsets.
        let source = format!("Émile {}", "mot ".repeat(140));
        let geometry = windows(std::slice::from_ref(&source));
        assert_eq!(geometry.len(), 2);
        let fingerprint = "a".repeat(64);
        let mut payload = Vec::new();
        let rows = geometry
            .into_iter()
            .enumerate()
            .map(|(i, window)| {
                let row = geometry_row(&source[window.byte[0]..window.byte[1]]);
                let count = if i == 0 { [0.0f32, 1.0] } else { [1.0, 0.0] };
                let mut raw = vec![f32::NEG_INFINITY; row.words.len() * 8];
                raw[0] = 4.0;
                raw[1] = -0.0;
                raw[2] = f32::from_bits(0x7fc0_0004);
                for f in count.into_iter().chain(raw) {
                    payload.extend(f.to_bits().to_le_bytes());
                }
                HeadIndex {
                    window,
                    words: row.words.len(),
                    row_tokens: 300,
                    batch_width: 300,
                    count_len: 2,
                }
            })
            .collect();
        let header = Header {
            format_version: 1,
            source_bytes: source.len(),
            source_sha256: hex_digest(source.as_bytes()),
            encoder_sha256: fingerprint.clone(),
            head_sha256: fingerprint.clone(),
            tokenizer_sha256: fingerprint.clone(),
            runtime_sha256: fingerprint,
            implementation_git: "b".repeat(40),
            backend: "cpu".into(),
            threshold_bits: THRESHOLD.to_bits(),
            batch_size: BATCH_SIZE,
            labels: vec![("person".into(), vec!["person".into()])],
            rows,
        };
        (source, header, payload)
    }

    #[test]
    fn exact_raw_bits_and_shared_replay() -> Result<()> {
        let (source, header, payload) = fixture();
        let encoded = encode(&header, &payload)?;
        let capture = Capture::decode(&encoded)?;
        assert_eq!(capture.window_count(), 2);
        assert_eq!(capture.payload, payload);
        let raw = read_words(capture.payload, &mut 8, 3)?;
        assert_eq!(raw[1].to_bits(), 0x8000_0000);
        assert_eq!(raw[2].to_bits(), 0x7fc0_0004);
        let result = capture.replay(&source)?;
        assert_eq!(result.len(), 2);
        assert_eq!(result[&([0, 5], "person".to_owned())].utf8, [0, 6]);
        assert_eq!(
            result[&([0, 9], "person".to_owned())].score.to_bits(),
            0.5f32.to_bits()
        );
        assert!(capture.replay(&source.replace("Émile", "Amélie")).is_err());
        Ok(())
    }

    #[test]
    fn threshold_overrides_and_count_gate_have_separate_effects() -> Result<()> {
        let (source, header, payload) = fixture();
        let encoded = encode(&header, &payload)?;
        let capture = Capture::decode(&encoded)?;
        assert_eq!(capture.count_gate_summary()?, (2, 1));
        assert!(capture.matches_labels(&header.labels));
        let hash = "a".repeat(64);
        let pinned = [hash.as_str(); 4];
        assert!(capture.matches_provenance(&header.implementation_git, pinned));
        assert!(!capture.matches_provenance(&"c".repeat(40), pinned));
        let mut wrong = pinned;
        wrong[3] = "";
        assert!(!capture.matches_provenance(&header.implementation_git, wrong));
        let same = capture.replay_configured(
            &source,
            0.9,
            &BTreeMap::from([("person".into(), THRESHOLD)]),
            true,
        )?;
        let native = capture.replay(&source)?;
        assert_eq!(
            serde_json::to_value(same.values().collect::<Vec<_>>())?,
            serde_json::to_value(native.values().collect::<Vec<_>>())?
        );
        assert_eq!(
            capture
                .replay_configured(&source, 0.9, &BTreeMap::new(), true)?
                .len(),
            1
        );
        assert_eq!(
            capture
                .replay_configured(&source, 0.9, &BTreeMap::new(), false)?
                .len(),
            2
        );
        assert!(
            capture
                .replay_configured(&source, f32::NAN, &BTreeMap::new(), true)
                .is_err()
        );
        assert!(
            capture
                .replay_configured(
                    &source,
                    0.3,
                    &BTreeMap::from([("unknown".into(), 0.5)]),
                    true
                )
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn refuses_tampered_truncated_or_incomplete_capture() -> Result<()> {
        let (source, mut header, payload) = fixture();
        let mut encoded = encode(&header, &payload)?;
        encoded[17] ^= 0x10;
        assert!(Capture::decode(&encoded).is_err());
        assert!(Capture::decode(&encoded[..43]).is_err());
        assert!(encode(&header, &payload[1..]).is_err());
        header.rows[0].words = MAX_WORDS + 1;
        assert!(encode(&header, &payload).is_err());
        let (_, mut header, _) = fixture();
        let (count, span) = tensor_words(&header.rows[0], 1)?;
        header.rows.pop();
        let incomplete = encode(&header, &payload[..(count + span) * 4])?;
        assert!(Capture::decode(&incomplete)?.replay(&source).is_err());
        Ok(())
    }
}
