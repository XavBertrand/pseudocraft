//! Headless persistence and durable export for pseudonymization cases.
#[cfg(feature = "ocr-preview")]
pub mod base_pack;
pub mod document;
pub mod document_geometry;
pub mod files;
#[cfg(feature = "ocr-preview")]
pub mod model_install;
#[cfg(feature = "ocr-preview")]
pub mod model_store;
#[cfg(feature = "ocr-preview")]
pub mod ocr_preview;
pub mod pdf;
mod word;

#[cfg(feature = "audio")]
pub mod audio;
// Installed as the other packs, which come with the reading of scans.
#[cfg(all(feature = "audio", feature = "ocr-preview"))]
pub mod audio_pack;

pub use anonym_docx::DocxError;
pub use anonym_docx::{Doubt, Leftover, Untreated};
pub use word::WordWarning;
#[cfg(any(windows, all(test, target_os = "linux")))]
mod pdf_output;
mod storage;

#[cfg(feature = "nominal-dictionary")]
pub use storage::exports::message::{Message, MessageAnswer, MessageQuestion, message_suspects};
#[cfg(feature = "nominal-dictionary")]
pub use storage::exports::names::{
    ChosenCategory, KeptValue, LeftValue, NameAction, NameCandidate, NameEntry, NameMap,
    NamesReview, RejectedName, ReplacedValue, VoiceName, WordKind, carry_decisions,
};
#[cfg(all(feature = "audio", feature = "nominal-dictionary"))]
pub use storage::exports::{Carried, Choices};
pub use storage::exports::{
    DocumentDetails, ExportError, ExportRecord, ExportState, PdfDraft, PdfEvidence,
    PdfInspectionError, PdfOutputError, RecoveryResult, TxtDraft, TxtInspection, TxtPreview,
    WordRestoreDraft, WordRestoreReport,
};
#[cfg(feature = "ocr-preview")]
pub use storage::exports::{MAX_OCR_REVIEW_TEXT, OcrReviewedPage};
pub use storage::{
    Case, CaseDetails, LoadedCase, Revision, STORAGE_SCHEMA_VERSION, Store, StoreError,
};

#[cfg(all(windows, feature = "neural-replay"))]
pub use storage::experimental_capture::{
    ProtectedCapture, read_experimental_capture, write_experimental_capture,
};
