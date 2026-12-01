use super::*;
use crate::files;
use anonym_core::{
    inference::InferenceEngine,
    txt::{DetectionReport, TxtError, detect},
};
#[cfg(not(any(windows, test)))]
use std::path::Path;
use std::path::PathBuf;

#[cfg(any(windows, all(test, target_os = "linux")))]
mod protocol;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportError {
    Store(StoreError),
    File(files::Error),
    Txt(TxtError),
    SourceChanged,
    DestinationOccupied,
    NoSubstitutions,
    OperationNotFound,
    FileSystem,
    InterventionRequired,
}

impl From<StoreError> for ExportError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<rusqlite::Error> for ExportError {
    fn from(error: rusqlite::Error) -> Self {
        StoreError::from(error).into()
    }
}

impl From<files::Error> for ExportError {
    fn from(error: files::Error) -> Self {
        Self::File(error)
    }
}

impl From<TxtError> for ExportError {
    fn from(error: TxtError) -> Self {
        Self::Txt(error)
    }
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Use the sanitized TXT display for inference failures.
        match self {
            Self::Txt(error) => error.fmt(formatter),
            _ => write!(formatter, "{self:?}"),
        }
    }
}

impl std::error::Error for ExportError {}

pub struct TxtDraft {
    source: files::Source,
    digest: [u8; 32],
    report: DetectionReport,
}

impl TxtDraft {
    pub fn report(&self) -> &DetectionReport {
        &self.report
    }

    /// Edit the detected spans during review. The report remains bound to its source bytes.
    pub fn report_mut(&mut self) -> &mut DetectionReport {
        &mut self.report
    }
}

pub fn inspect_txt(path: &Path, model: &mut dyn InferenceEngine) -> Result<TxtDraft, ExportError> {
    let (source, bytes) = files::read_source(path)?;
    let bytes = Zeroizing::new(bytes);
    let report = detect(&bytes, model)?;
    Ok(TxtDraft {
        source,
        digest: Sha256::digest(bytes.as_slice()).into(),
        report,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportState {
    Pending,
    Ready,
    Published,
    Attention,
    Aborted,
}

#[cfg(any(windows, all(test, target_os = "linux")))]
impl ExportState {
    fn sql(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Ready => "ready",
            Self::Published => "published",
            Self::Attention => "attention",
            Self::Aborted => "aborted",
        }
    }
}

/// Sensitive metadata. Hosts should disclose fields only in the relevant document view.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentDetails {
    pub format: String,
    pub source_name: String,
    pub source_path: PathBuf,
    pub source_sha256: [u8; 32],
    pub source_size: u64,
    pub destination_name: String,
    pub destination_path: PathBuf,
    pub export_sha256: [u8; 32],
    pub export_size: u64,
    pub processed_at: i64,
    pub adapter_version: u32,
    pub engine_version: u32,
    pub statistics: std::collections::BTreeMap<String, u64>,
}

pub struct ExportRecord {
    pub id: String,
    pub case_id: String,
    pub document_id: String,
    pub revision_id: String,
    pub state: ExportState,
    pub document: DocumentDetails,
}

#[derive(Debug, Eq, PartialEq)]
pub struct RecoveryResult {
    pub operation_id: String,
    /// An error identifies unreadable or unverifiable data without disclosing file metadata.
    pub outcome: Result<ExportState, ExportError>,
}

pub(super) fn case_has_active_export(
    connection: &Connection,
    case_id: &str,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM documents d JOIN exports e ON e.document_id = d.id
           WHERE d.case_id = ?1 AND e.state IN ('pending', 'ready'))",
        [case_id],
        |row| row.get(0),
    )?)
}

pub(super) fn guard_case_deletion(
    connection: &Connection,
    protector: &dyn Protector,
    case_id: &str,
) -> Result<(), StoreError> {
    #[cfg(any(windows, all(test, target_os = "linux")))]
    protocol::guard_case_deletion(connection, protector, case_id)?;
    #[cfg(not(any(windows, all(test, target_os = "linux"))))]
    let _ = (connection, protector, case_id);
    Ok(())
}

#[cfg(not(any(windows, all(test, target_os = "linux"))))]
impl Store {
    pub fn export_txt(
        &mut self,
        _: &str,
        _: &str,
        draft: TxtDraft,
        _: &Path,
    ) -> Result<ExportRecord, ExportError> {
        drop((draft.source, draft.digest));
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn recover_exports(&mut self) -> Result<Vec<RecoveryResult>, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn export_record(&self, _: &str) -> Result<ExportRecord, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn list_exports(&self, _: &str) -> Result<Vec<String>, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn verify_export(&self, _: &str) -> Result<(), ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn use_verified_export<T>(
        &self,
        _: &str,
        _: impl FnOnce(&Path) -> Result<T, ExportError>,
    ) -> Result<T, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }
}
