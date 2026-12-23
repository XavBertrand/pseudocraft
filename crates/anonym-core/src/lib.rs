#![forbid(unsafe_code)]

#[cfg(feature = "nemo-c11")]
pub mod c11_trace;
pub mod inference;
#[cfg(feature = "nemo-c11")]
mod nemo_c11;
#[cfg(any(feature = "nemo-runtime", feature = "nemo-replay"))]
mod nemo_projection;
#[cfg(feature = "nemo-replay")]
pub mod nemo_replay;
#[cfg(feature = "nemo-runtime")]
pub mod nemo_runtime;
pub mod txt;

use std::{collections::BTreeMap, path::Path, sync::LazyLock};

use regex::Regex;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Docx,
    Xlsx,
    Pptx,
    Txt,
}

impl FileKind {
    pub fn from_filename(filename: &str) -> Result<Self, ServiceError> {
        let extension = Path::new(filename)
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        match extension.to_ascii_lowercase().as_str() {
            "docx" => Ok(Self::Docx),
            "xlsx" => Ok(Self::Xlsx),
            "pptx" => Ok(Self::Pptx),
            "txt" => Ok(Self::Txt),
            _ => Err(ServiceError::UnsupportedFile),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub original_filename: String,
    pub anonymized_filename: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub masked_count: usize,
    pub file_kind: FileKind,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DeanonymizeSegment {
    pub text: String,
    pub is_restored: bool,
    pub original_pseudonym: Option<String>,
    /// What the restored value is, when the dictionary knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<txt::Category>,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DeanonymizeResult {
    pub plain_text: String,
    pub segments: Vec<DeanonymizeSegment>,
    pub restored_count: usize,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendMode {
    BrowserPreview,
    NativeMock,
    NativeExperimental,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BackendInfo {
    pub mode: BackendMode,
    pub local_only: bool,
    pub real_document_processing: bool,
    pub reveal_mock_file: bool,
    pub copy_mock_file: bool,
    pub copy_text: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceError {
    UnsupportedFile,
    InvalidSelection,
    SessionNotFound,
    ProcessingFailed,
    ClipboardFailed,
    FolderUnavailable,
    OperationUnavailable,
}

pub trait WorkspaceService {
    fn list_sessions(&self) -> Vec<SessionSummary>;
    fn process_mock_file(
        &mut self,
        original_filename: &str,
    ) -> Result<SessionSummary, ServiceError>;
    fn deanonymize(&self, session_id: &str, text: &str) -> Result<DeanonymizeResult, ServiceError>;
    fn delete_session(&mut self, session_id: &str) -> Result<(), ServiceError>;
}

#[derive(Clone, Deserialize)]
struct MockSession {
    summary: SessionSummary,
    pseudonym_to_original: BTreeMap<String, String>,
}

static SAMPLES: LazyLock<Vec<MockSession>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../tests/fixtures/sessions.json"))
        .expect("valid synthetic session fixtures")
});

#[derive(Deserialize)]
struct SampleExamples {
    docx: String,
    xlsx: String,
    pptx: String,
    txt: String,
}

static EXAMPLES: LazyLock<SampleExamples> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../tests/fixtures/examples.json"))
        .expect("valid synthetic examples")
});

pub struct MockWorkspaceService {
    sessions: Vec<MockSession>,
    next_id: u64,
}

impl Default for MockWorkspaceService {
    fn default() -> Self {
        Self {
            sessions: SAMPLES.clone(),
            next_id: 1,
        }
    }
}

impl MockWorkspaceService {
    fn session(&self, id: &str) -> Result<&MockSession, ServiceError> {
        self.sessions
            .iter()
            .find(|session| session.summary.id == id)
            .ok_or(ServiceError::SessionNotFound)
    }

    pub fn synthetic_artifact(&self, id: &str) -> Result<(String, String), ServiceError> {
        let session = self.session(id)?;
        let example = match session.summary.file_kind {
            FileKind::Docx => &EXAMPLES.docx,
            FileKind::Xlsx => &EXAMPLES.xlsx,
            FileKind::Pptx => &EXAMPLES.pptx,
            FileKind::Txt => &EXAMPLES.txt,
        };
        Ok((
            session.summary.anonymized_filename.clone(),
            format!(
                "Mode démonstration — aucune anonymisation réelle\n\n{}\n",
                example
            ),
        ))
    }
}

impl WorkspaceService for MockWorkspaceService {
    fn list_sessions(&self) -> Vec<SessionSummary> {
        self.sessions
            .iter()
            .map(|session| session.summary.clone())
            .collect()
    }

    fn process_mock_file(&mut self, filename: &str) -> Result<SessionSummary, ServiceError> {
        if filename.contains(['/', '\\', '\0']) {
            return Err(ServiceError::InvalidSelection);
        }
        let file_kind = FileKind::from_filename(filename)?;
        let mut session = SAMPLES
            .iter()
            .find(|sample| sample.summary.file_kind == file_kind)
            .unwrap_or(&SAMPLES[0])
            .clone();
        let index = self.next_id;
        self.next_id += 1;
        session.summary = SessionSummary {
            id: format!("demo-{index}"),
            original_filename: filename.to_owned(),
            anonymized_filename: format!("DEMONSTRATION-{index}.txt"),
            created_at: OffsetDateTime::now_utc(),
            file_kind,
            ..session.summary
        };
        let summary = session.summary.clone();
        self.sessions.insert(0, session);
        Ok(summary)
    }

    fn deanonymize(&self, session_id: &str, text: &str) -> Result<DeanonymizeResult, ServiceError> {
        Ok(restore(
            text,
            &self.session(session_id)?.pseudonym_to_original,
        ))
    }

    fn delete_session(&mut self, session_id: &str) -> Result<(), ServiceError> {
        let index = self
            .sessions
            .iter()
            .position(|session| session.summary.id == session_id)
            .ok_or(ServiceError::SessionNotFound)?;
        self.sessions.remove(index);
        Ok(())
    }
}

fn restore(input: &str, dictionary: &BTreeMap<String, String>) -> DeanonymizeResult {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w$").expect("valid word regex"));
    let is_word = |character: char| WORD.is_match(character.encode_utf8(&mut [0; 4]));
    let mut segments = Vec::new();
    let mut restored_count = 0;
    let mut literal_start = 0;
    let mut cursor = 0;
    while cursor < input.len() {
        let rest = &input[cursor..];
        let matched = if input[..cursor].chars().next_back().is_some_and(is_word) {
            None
        } else {
            dictionary
                .iter()
                .filter(|(key, _)| {
                    rest.strip_prefix(key.as_str())
                        .is_some_and(|suffix| !suffix.chars().next().is_some_and(is_word))
                })
                .max_by_key(|(key, _)| key.len())
        };
        if let Some((pseudonym, original)) = matched {
            push_literal(&mut segments, &input[literal_start..cursor]);
            segments.push(DeanonymizeSegment {
                text: original.clone(),
                is_restored: true,
                original_pseudonym: Some(pseudonym.clone()),
                category: None,
            });
            restored_count += 1;
            cursor += pseudonym.len();
            literal_start = cursor;
        } else {
            cursor += rest.chars().next().expect("nonempty suffix").len_utf8();
        }
    }
    push_literal(&mut segments, &input[literal_start..]);
    DeanonymizeResult {
        plain_text: segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect(),
        segments,
        restored_count,
    }
}

fn push_literal(segments: &mut Vec<DeanonymizeSegment>, value: &str) {
    if !value.is_empty() {
        segments.push(DeanonymizeSegment {
            text: value.to_owned(),
            is_restored: false,
            original_pseudonym: None,
            category: None,
        });
    }
}
