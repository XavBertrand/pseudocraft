//! Headless persistence and durable export for pseudonymization cases.
pub mod files;
pub mod pdf;
mod storage;

pub use storage::exports::{
    DocumentDetails, ExportError, ExportRecord, ExportState, PdfDraft, PdfEvidence,
    PdfInspectionError, RecoveryResult, TxtDraft, TxtInspection, TxtPreview,
};
pub use storage::{
    Case, CaseDetails, LoadedCase, Revision, STORAGE_SCHEMA_VERSION, Store, StoreError,
};
