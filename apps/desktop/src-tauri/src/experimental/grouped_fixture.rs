//! Hosted synthetic WebView2-only observation source. Not an IPC command.
use super::Error;
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput, NemoProfile,
    nemo_evidence::NemoEvidence,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const CAPTURE_SHA256: &str = "b8e4672d3e22eb3a78e7119e6cae9535619528e780e89aa506bb5db091b3855a";
const UI1_SHA256: &str = "b60315ffe2d2e74d8f649f4dd62b81c2d75fa8ff7ff5faf3de5b893777ae8d2a";
const UI2_SHA256: &str = "d67b29b27aeac7995d38757b6cf198918a8a19e9156b0ade447c689570556346";

#[derive(Deserialize)]
struct Capture {
    documents: Vec<Document>,
}

#[derive(Deserialize)]
struct Document {
    id: String,
    source_sha256: String,
    entities: Vec<Entity>,
    observations: NemoEvidence,
}

#[derive(Deserialize)]
struct Entity {
    start: usize,
    end: usize,
    label: String,
    source: String,
    score: Option<f64>,
}

pub(super) struct Replay {
    exact_source: String,
    observations: Option<NemoOutput>,
}

impl InferenceEngine for Replay {
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        if self.exact_source != text {
            return Err(InferenceError::InvalidInput);
        }
        self.observations
            .take()
            .map(Some)
            .ok_or(InferenceError::IncompleteAnalysis)
    }

    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Err(InferenceError::IncompleteAnalysis)
    }
}

fn read_pinned(path: &Path, digest: &str, max_bytes: u64) -> Result<Vec<u8>, Error> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|_| Error::InvalidSelection)?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::InvalidSelection)?;
    if bytes.len() as u64 > max_bytes || format!("{:x}", Sha256::digest(&bytes)) != digest {
        return Err(Error::Integrity);
    }
    Ok(bytes)
}

fn hosted_root() -> Result<Option<PathBuf>, Error> {
    let Some(mode) = env::var_os("PC57_GROUPED_FIXTURE") else {
        return Ok(None);
    };
    if mode != "1"
        || env::var("GITHUB_ACTIONS").ok().as_deref() != Some("true")
        || env::var("RUNNER_ENVIRONMENT").ok().as_deref() != Some("github-hosted")
    {
        return Err(Error::OperationUnavailable);
    }
    let temp = PathBuf::from(env::var_os("RUNNER_TEMP").ok_or(Error::InvalidSelection)?)
        .canonicalize()
        .map_err(|_| Error::InvalidSelection)?;
    let root = temp
        .join("pc57-grouped-fixture")
        .canonicalize()
        .map_err(|_| Error::InvalidSelection)?;
    if root.parent() != Some(temp.as_path()) {
        return Err(Error::InvalidSelection);
    }
    Ok(Some(root))
}

pub(in super::super) fn open_store() -> Result<Option<anonym_service::Store>, Error> {
    let Some(root) = hosted_root()? else { return Ok(None); };
    let mode = env::var("PC57_GROUPED_STORE").map_err(|_| Error::InvalidSelection)?;
    let segment = match mode.as_str() {
        "U0" => "store-U0",
        "U1" => "store-U1",
        "U2" => "store-U2",
        _ => return Err(Error::InvalidSelection),
    };
    let store = root.join(segment).canonicalize().map_err(|_| Error::InvalidSelection)?;
    if store.parent() != Some(root.as_path()) || store.file_name().and_then(|n| n.to_str()) != Some(segment) {
        return Err(Error::InvalidSelection);
    }
    Ok(Some(anonym_service::Store::open_test_native(&store.join("cases.sqlite3"))?))
}

pub(super) fn for_path(path: &Path) -> Result<Option<Replay>, Error> {
    let Some(root) = hosted_root()? else { return Ok(None); };
    let text_dir = root
        .join("texts")
        .canonicalize()
        .map_err(|_| Error::InvalidSelection)?;
    if text_dir.parent() != Some(root.as_path()) {
        return Err(Error::InvalidSelection);
    }
    let picked = path.canonicalize().map_err(|_| Error::InvalidSelection)?;
    let (id, known_sha) = match picked.file_name().and_then(|n| n.to_str()) {
        Some("UI-1.txt") => ("UI-1", UI1_SHA256),
        Some("UI-2.txt") => ("UI-2", UI2_SHA256),
        _ => return Err(Error::InvalidSelection),
    };
    if picked.parent() != Some(text_dir.as_path()) {
        return Err(Error::InvalidSelection);
    }
    let source = read_pinned(&picked, known_sha, 256 * 1024)?;
    let capture = root
        .join("capture.json")
        .canonicalize()
        .map_err(|_| Error::InvalidSelection)?;
    if capture.parent() != Some(root.as_path()) {
        return Err(Error::InvalidSelection);
    }
    let pinned = read_pinned(&capture, CAPTURE_SHA256, 4 * 1024 * 1024)?;
    let data: Capture = serde_json::from_slice(&pinned).map_err(|_| Error::Integrity)?;
    if data.documents.len() != 2 {
        return Err(Error::Integrity);
    }
    let doc = data
        .documents
        .into_iter()
        .find(|doc| doc.id == id && doc.source_sha256 == known_sha)
        .ok_or(Error::Integrity)?;
    let exact_source = String::from_utf8(source).map_err(|_| Error::InvalidEncoding)?;
    let entities = doc
        .entities
        .into_iter()
        .map(|r| NemoEntity {
            start: r.start,
            end: r.end,
            label: r.label,
            source: r.source,
            score: r.score,
        })
        .collect();
    Ok(Some(Replay {
        exact_source,
        observations: Some(NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            evidence: doc.observations,
            entities,
        }),
    }))
}
