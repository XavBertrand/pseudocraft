//! Headless persistence and durable export for pseudonymization cases.
pub mod document;
pub mod files;
#[cfg(feature = "ocr-preview")]
pub mod ocr_preview;
pub mod pdf;
#[cfg(any(windows, all(test, target_os = "linux")))]
mod pdf_output;
mod storage;

pub use storage::exports::{
    DocumentDetails, ExportError, ExportRecord, ExportState, PdfDraft, PdfEvidence,
    PdfInspectionError, PdfOutputError, RecoveryResult, TxtDraft, TxtInspection, TxtPreview,
};
pub use storage::{
    Case, CaseDetails, LoadedCase, Revision, STORAGE_SCHEMA_VERSION, Store, StoreError,
};
