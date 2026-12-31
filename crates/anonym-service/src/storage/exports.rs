use super::*;
use crate::{
    document::{ReviewInput, ReviewText},
    document_geometry as geometry, files, pdf, word,
};
use anonym_core::{
    inference::InferenceEngine,
    txt::{ByteSpan, DetectionReport, Origin, ReviewDecision, ReviewPlan, TxtError},
};
#[cfg(not(any(windows, test)))]
use std::path::Path;
use std::{path::PathBuf, sync::Arc};

#[cfg(any(windows, all(test, target_os = "linux")))]
mod markdown;
#[cfg(any(windows, all(test, target_os = "linux")))]
mod word_copy;
mod word_restore;
mod word_review;
pub use word_restore::{WordRestoreDraft, WordRestoreReport};
#[cfg(all(test, feature = "pdf-compat-research"))]
pub(crate) fn markdown_shape_for_research(
    document: &crate::document_geometry::Document,
    text: &str,
) -> (usize, usize) {
    // No output text is returned or written by this test harness.
    let rendered = markdown::render(Some(document), text, text, &[]);
    (
        rendered.matches("<table>").count(),
        rendered.matches("<tr>").count(),
    )
}

#[cfg(feature = "nominal-dictionary")]
pub(crate) mod message;
#[cfg(feature = "nominal-dictionary")]
pub(crate) mod names;
#[cfg(all(
    test,
    target_os = "linux",
    feature = "nominal-dictionary",
    feature = "neural-replay"
))]
mod names_service_replay;
#[cfg(all(
    test,
    target_os = "linux",
    feature = "nominal-dictionary",
    feature = "neural-replay"
))]
mod names_speed;
#[cfg(any(windows, all(test, target_os = "linux")))]
mod protocol;
#[cfg(any(windows, all(test, target_os = "linux")))]
mod review_snapshot;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportError {
    Store(StoreError),
    File(files::Error),
    Txt(TxtError),
    SourceChanged,
    /// The Word document was refused by its reader.
    Word(anonym_docx::DocxError),
    /// A Word document has no other review than the one by name.
    WordNeedsNames,
    /// A selection or a replacement runs from one Word passage into another.
    AcrossPassages,
    /// The Word document no longer reads as the text which was reviewed.
    ReimportRequired,
    DestinationOccupied,
    NoSubstitutions,
    OperationNotFound,
    FileSystem,
    InterventionRequired,
    ArtifactMissing,
    ArtifactChanged,
    PdfOutput(PdfOutputError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfOutputError {
    FontUnavailable,
    UnsupportedText,
    LayoutLimit,
    Serialization,
    TextIntegrity,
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

#[derive(Debug)]
pub enum PdfInspectionError {
    Export(ExportError),
    Refused(pdf::Refusal),
}

impl From<ExportError> for PdfInspectionError {
    fn from(error: ExportError) -> Self {
        Self::Export(error)
    }
}

impl std::fmt::Display for PdfInspectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Export(error) => error.fmt(formatter),
            Self::Refused(reason) => write!(formatter, "{reason:?}"),
        }
    }
}

impl std::error::Error for PdfInspectionError {}

/// Metadata for the exact PDF projection used by the text review.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PdfEvidence {
    pub projection_sha256: [u8; 32],
    pub spans: Vec<pdf::Span>,
    pub warnings: Vec<pdf::Warning>,
    // Set only for a human-reviewed OCR projection, never for native extraction.
    ocr_pages: Option<(usize, usize)>,
    geometry: Option<geometry::Document>,
}

#[cfg(feature = "ocr-preview")]
pub enum OcrReviewedPage {
    Generated(geometry::GeneratedPage),
    Corrected {
        text: String,
        frame: geometry::Frame,
    },
    Transcribed(String),
    Omitted,
}

#[cfg(feature = "ocr-preview")]
impl OcrReviewedPage {
    pub fn transcription(&self) -> Option<&str> {
        match self {
            Self::Generated(page) => Some(&page.text),
            Self::Transcribed(text) | Self::Corrected { text, .. } => Some(text),
            Self::Omitted => None,
        }
    }
}

/// Limit edited OCR projections to the same budget as verified native text.
#[cfg(feature = "ocr-preview")]
pub const MAX_OCR_REVIEW_TEXT: usize = 128 * 1024;

#[cfg(all(test, feature = "ocr-preview"))]
use anonym_core::txt::MANUSCRIPT_NOTE as OCR_MANUSCRIPT;
use anonym_core::txt::PAGE_NOTES as OCR_MARKERS;
#[cfg(feature = "ocr-preview")]
use anonym_core::txt::PAGE_OMITTED_NOTE as OCR_OMITTED_PAGE;
#[cfg(all(test, feature = "nominal-dictionary", feature = "ocr-preview"))]
use anonym_core::txt::UNREADABLE_NOTE as OCR_UNREADABLE;

/// How a draft was inspected, hence how it may be reviewed and exported.
#[derive(Clone, Copy, Eq, PartialEq)]
#[allow(dead_code)]
enum Route {
    Standard,
    Names,
}

#[cfg(feature = "audio")]
mod audio;
#[cfg(all(feature = "audio", feature = "nominal-dictionary"))]
pub use audio::{Carried, Choices};

#[derive(Clone)]
pub struct TxtDraft {
    source: files::Source,
    pdf: Option<Arc<PdfEvidence>>,
    /// Set for a Word document, whose text `input` holds.
    word: Option<Arc<word::Layout>>,
    /// Set for an accepted transcript, whose text `input` holds.
    #[cfg(feature = "audio")]
    audio: Option<audio::Recorded>,
    case_id: String,
    revision_id: String,
    operation_id: String,
    digest: [u8; 32],
    input: Arc<Zeroizing<Vec<u8>>>,
    report: DetectionReport,
    /// Inspected for the name dictionary: its own review and export route.
    #[cfg(feature = "nominal-dictionary")]
    names: bool,
    /// The plan without decisions, kept while this review is open so that each
    /// choice is computed once. Document text: memory only, dropped with the
    /// draft. No export reads it.
    #[cfg(feature = "nominal-dictionary")]
    analysis: std::sync::OnceLock<Arc<anonym_core::txt::nominal_dictionary::NamesAnalysis>>,
    preview_digest: Option<[u8; 32]>,
    // Ephemeral: never included in an export or a stored review.
    #[cfg(feature = "c11-review-evidence")]
    c11_review_evidence: Option<Arc<anonym_core::c11_trace::C11NominalLedger>>,
    #[cfg(any(windows, all(test, target_os = "linux")))]
    review_snapshot: Option<Arc<review_snapshot::ReviewSnapshot>>,
    /// The file the user agreed to replace, as it was then.
    replacing: Option<Arc<files::Destination>>,
    /// The destination of the copy being corrected, only to suggest it again.
    corrects: Option<PathBuf>,
    /// Typed by the user and held in memory only: see `message`.
    message: bool,
}

impl TxtDraft {
    /// A message typed by the user: it can be copied, never exported.
    pub fn is_message(&self) -> bool {
        self.message
    }

    #[cfg(feature = "c11-review-evidence")]
    pub fn set_c11_review_evidence(&mut self, evidence: anonym_core::c11_trace::C11NominalLedger) {
        self.c11_review_evidence = Some(Arc::new(evidence));
    }

    #[cfg(feature = "c11-review-evidence")]
    pub fn c11_review_evidence(&self) -> Option<&anonym_core::c11_trace::C11NominalLedger> {
        self.c11_review_evidence.as_deref()
    }

    #[cfg(not(any(windows, all(test, target_os = "linux"))))]
    pub fn record_review(
        &mut self,
        _: anonym_core::txt::ReviewBasis,
        _: Zeroizing<String>,
    ) -> Result<(), ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }

    /// The user agreed to replace the file now at `destination`. Without this,
    /// an existing file is never written over.
    pub fn confirm_replacement(&mut self, destination: &Path) -> Result<(), ExportError> {
        let extension = destination
            .extension()
            .and_then(|extension| extension.to_str())
            .ok_or(files::Error::UnsupportedFile)?
            .to_ascii_lowercase();
        let confirmed = files::inspect_destination_with_extension(
            destination,
            std::iter::once(&self.source),
            &extension,
        )?;
        self.replacing = confirmed.exists().then(|| Arc::new(confirmed));
        Ok(())
    }

    /// Where the copy this review corrects was saved.
    pub fn corrects(&self) -> Option<&Path> {
        self.corrects.as_deref()
    }

    pub fn path(&self) -> &std::path::Path {
        &self.source.path
    }

    pub fn text(&self) -> &str {
        let bytes = self
            .input
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(&self.input);
        std::str::from_utf8(bytes).expect("TXT detection validated UTF-8")
    }

    pub fn report(&self) -> &DetectionReport {
        &self.report
    }

    /// Geometry is tied to this draft's exact projection and inspecting revision.
    /// No source text, digest or geometry is copied to logs or the UI.
    pub fn document_geometry(&self) -> Option<&geometry::Document> {
        self.pdf.as_ref()?.geometry.as_ref()
    }

    pub fn pdf_evidence(&self) -> Option<&PdfEvidence> {
        self.pdf.as_deref()
    }

    /// The source is a PDF, whether its text or an OCR review of it is used.
    pub fn is_pdf(&self) -> bool {
        self.pdf.is_some()
    }

    /// True only for a human-reviewed OCR projection with the original PDF bound by digest.
    pub fn is_ocr(&self) -> bool {
        self.pdf.as_ref().is_some_and(|pdf| pdf.ocr_pages.is_some())
    }

    pub fn is_word(&self) -> bool {
        self.word.is_some()
    }

    /// What the Word reader left out. Kinds and counts, never text.
    pub fn word_warnings(&self) -> &[crate::WordWarning] {
        self.word.as_deref().map_or(&[], |word| &word.warnings)
    }

    /// An accepted transcript of a recording.
    pub fn is_audio(&self) -> bool {
        #[cfg(feature = "audio")]
        {
            self.audio.is_some()
        }
        #[cfg(not(feature = "audio"))]
        {
            false
        }
    }

    /// The correction of a copy whose recording is no longer there, or is no
    /// longer the one transcribed: the sealed transcript stands for it.
    #[cfg(feature = "audio")]
    pub fn recording_lost(&self) -> Option<crate::audio::Recording> {
        let recorded = self.audio.as_ref()?;
        (recorded.correction && recorded.recording != crate::audio::Recording::Present)
            .then_some(recorded.recording)
    }

    #[cfg(any(windows, all(test, target_os = "linux")))]
    fn is_recording_lost(&self) -> bool {
        #[cfg(feature = "audio")]
        {
            self.recording_lost().is_some()
        }
        #[cfg(not(feature = "audio"))]
        {
            false
        }
    }

    pub fn is_names(&self) -> bool {
        #[cfg(feature = "nominal-dictionary")]
        {
            self.names
        }
        #[cfg(not(feature = "nominal-dictionary"))]
        {
            false
        }
    }

    /// The name map of a names inspection. It approves nothing.
    #[cfg(feature = "nominal-dictionary")]
    pub fn names_plan(
        &self,
    ) -> Result<anonym_core::txt::nominal_dictionary::NamePlan, ExportError> {
        let analysis = self.analysis()?;
        analysis.under(&self.input, &self.report, &[])?;
        Ok(analysis.base(&self.input)?.clone())
    }

    #[cfg(feature = "nominal-dictionary")]
    fn analysis(
        &self,
    ) -> Result<&anonym_core::txt::nominal_dictionary::NamesAnalysis, ExportError> {
        if !self.names {
            return Err(TxtError::StaleReport.into());
        }
        if let Some(kept) = self.analysis.get() {
            return Ok(kept);
        }
        let analysis =
            anonym_core::txt::nominal_dictionary::analyze_names(&self.input, &self.report)?;
        Ok(self.analysis.get_or_init(|| Arc::new(analysis)))
    }

    /// Reconcile local suggestions without editing the report or dictionary.
    pub fn advise_local_augmentation(
        &self,
        proposals: &anonym_core::txt::augmentation::Augmentation,
    ) -> Result<anonym_core::txt::augmentation::AugmentationAdvice, TxtError> {
        self.report
            .advise_local_augmentation(&self.input, proposals)
    }

    /// Edit the detected spans during review. The report remains bound to its source bytes.
    pub fn report_mut(&mut self) -> &mut DetectionReport {
        self.preview_digest = None;
        #[cfg(feature = "nominal-dictionary")]
        {
            self.analysis = Default::default();
        }
        &mut self.report
    }
}

/// An inspected PDF with review decisions tied to this operation's projection.
#[derive(Clone)]
pub struct PdfDraft {
    draft: TxtDraft,
    review: Option<ReviewPlan>,
}

impl PdfDraft {
    pub fn text(&self) -> &str {
        self.draft.text()
    }

    pub fn report(&self) -> &DetectionReport {
        self.draft.report()
    }

    pub fn evidence(&self) -> &PdfEvidence {
        self.draft
            .pdf
            .as_deref()
            .expect("PDF draft has extraction evidence")
    }

    pub fn operation_id(&self) -> &str {
        self.draft.operation_id()
    }
}

pub struct TxtInspection {
    case_id: String,
    revision: Revision,
}

impl TxtInspection {
    /// The names of people and organizations this dossier already replaces, to
    /// be expected in a recording before it is transcribed.
    #[cfg(feature = "audio")]
    pub fn known_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .revision
            .dictionary
            .mappings()
            .filter(|mapping| {
                matches!(
                    mapping.category,
                    anonym_core::txt::Category::Person | anonym_core::txt::Category::Organization
                )
            })
            .map(|mapping| mapping.original)
            .collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn revision_id(&self) -> &str {
        &self.revision.id
    }

    pub fn inspect_txt(
        self,
        path: &Path,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        let (source, bytes) = files::read_source(path)?;
        let digest = Sha256::digest(&bytes).into();
        self.inspect_projection(source, digest, bytes, None, model)
    }

    /// Build a draft from the exact previously routed snapshot without
    /// reopening the path or reparsing the PDF. Export-time source identity
    /// and digest checks remain unchanged.
    pub fn inspect_loaded(
        self,
        input: ReviewInput,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        self.inspect_loaded_mode(input, model, Route::Standard)
    }

    /// C11 detection with its temporal policy, reviewed as a name map.
    #[cfg(feature = "nominal-dictionary")]
    pub fn inspect_loaded_names(
        self,
        input: ReviewInput,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        self.inspect_loaded_mode(input, model, Route::Names)
    }

    fn inspect_loaded_mode(
        self,
        input: ReviewInput,
        model: &mut dyn InferenceEngine,
        route: Route,
    ) -> Result<TxtDraft, ExportError> {
        let mut layout = None;
        let (bytes, evidence) = match input.text {
            ReviewText::Txt(bytes) => (bytes, None),
            ReviewText::Word(mut read) => {
                if route != Route::Names {
                    return Err(ExportError::WordNeedsNames);
                }
                layout = Some(Arc::new(read.layout));
                (std::mem::take(&mut *read.text), None)
            }
            ReviewText::Pdf(pdf::Projection {
                text,
                spans,
                warnings,
                viewports,
                native_rules,
            }) => {
                let evidence = PdfEvidence {
                    projection_sha256: Sha256::digest(text.as_bytes()).into(),
                    geometry: geometry::Document::native(
                        &text,
                        &spans,
                        &warnings,
                        &viewports,
                        &native_rules,
                    )
                    .ok(),
                    spans,
                    warnings,
                    ocr_pages: None,
                };
                (text.into_bytes(), Some(Arc::new(evidence)))
            }
        };
        let mut draft = self.inspect_projection_mode(
            input.source,
            input.digest,
            bytes,
            evidence,
            model,
            route,
        )?;
        if let Some(layout) = &layout {
            draft
                .report
                .split_at_passages(&draft.input, &layout.passages)?;
        }
        draft.word = layout;
        Ok(draft)
    }

    /// Bind the explicitly reviewed transcription to the same original PDF
    /// that was rendered. Neither original PDF objects nor images enter the
    /// draft or the export encoder.
    #[cfg(feature = "ocr-preview")]
    pub fn inspect_ocr(
        self,
        original: crate::document::OcrReviewSource,
        pages: Vec<OcrReviewedPage>,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        self.inspect_ocr_mode(original, pages, model, Route::Standard)
    }

    /// The same transcription, reviewed as a name map.
    #[cfg(all(feature = "ocr-preview", feature = "nominal-dictionary"))]
    pub fn inspect_ocr_names(
        self,
        original: crate::document::OcrReviewSource,
        pages: Vec<OcrReviewedPage>,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        self.inspect_ocr_mode(original, pages, model, Route::Names)
    }

    #[cfg(feature = "ocr-preview")]
    fn inspect_ocr_mode(
        self,
        original: crate::document::OcrReviewSource,
        pages: Vec<OcrReviewedPage>,
        model: &mut dyn InferenceEngine,
        route: Route,
    ) -> Result<TxtDraft, ExportError> {
        if pages.is_empty() || pages.len() != original.page_count {
            return Err(TxtError::ReviewRequired.into());
        }
        let count = pages.len();
        let mut omitted = 0;
        let mut text = Zeroizing::new(String::new());
        let mut spans = Vec::new();
        let mut geometry_pages = Vec::with_capacity(count);
        let mut geometry_elements = Vec::new();
        for (page, review) in pages.into_iter().enumerate() {
            if page != 0 {
                let start = text.len();
                text.push_str("\n\n");
                geometry_elements.push(geometry::Element {
                    bytes: ByteSpan {
                        start,
                        end: text.len(),
                    },
                    page,
                    origin: geometry::Origin::Separator(geometry::Separator::Page),
                    shape: None,
                });
                spans.push(pdf::Span {
                    start,
                    end: text.len(),
                    page: page - 1,
                    origin: pdf::Origin::PageBreak,
                });
            }
            let mut retained_frame = geometry::Frame::default();
            let (value, evidence, origin, anomaly) = match review {
                OcrReviewedPage::Generated(generated) => (
                    generated.text,
                    Some((generated.page, generated.elements)),
                    geometry::Origin::Unassociated,
                    geometry::Anomaly::GeometryUnavailable,
                ),
                OcrReviewedPage::Corrected { text, frame } => {
                    retained_frame = frame;
                    (
                        Zeroizing::new(text),
                        None,
                        geometry::Origin::UserCorrection,
                        geometry::Anomaly::UserEdited,
                    )
                }
                OcrReviewedPage::Transcribed(value) => (
                    Zeroizing::new(value),
                    None,
                    geometry::Origin::UserCorrection,
                    geometry::Anomaly::UserEdited,
                ),
                OcrReviewedPage::Omitted => {
                    omitted += 1;
                    (
                        Zeroizing::new(OCR_OMITTED_PAGE.to_owned()),
                        None,
                        geometry::Origin::Omitted,
                        geometry::Anomaly::PageOmitted,
                    )
                }
            };
            if value.trim().is_empty()
                || value
                    .chars()
                    .any(|c| (c.is_control() && c != '\n' && c != '\t') || c == '\u{feff}')
            {
                return Err(TxtError::InvalidEncoding.into());
            }
            if value.len() > MAX_OCR_REVIEW_TEXT.saturating_sub(text.len()) {
                return Err(TxtError::Inference(
                    anonym_core::inference::InferenceError::InputLimit,
                )
                .into());
            }
            let start = text.len();
            text.push_str(&value);
            if let Some((mut frame, elements)) = evidence {
                let base = geometry_elements.len();
                for table in &mut frame.tables {
                    for cell in &mut table.cells {
                        if let geometry::CellContent::Elements(ids) = &mut cell.content {
                            for id in ids {
                                *id = id.checked_add(base).ok_or(TxtError::Integrity)?;
                            }
                        }
                    }
                }
                geometry_pages.push(frame);
                geometry_elements.extend(elements.into_iter().map(|mut element| {
                    element.page = page;
                    element.bytes.start += start;
                    element.bytes.end += start;
                    element
                }));
            } else {
                geometry_pages.push(geometry::Page {
                    frame: retained_frame,
                    anomalies: vec![anomaly],
                    ..geometry::Page::default()
                });
                geometry_elements.push(geometry::Element {
                    bytes: ByteSpan {
                        start,
                        end: text.len(),
                    },
                    page,
                    origin,
                    shape: None,
                });
            }
            if text.len() > MAX_OCR_REVIEW_TEXT {
                return Err(TxtError::Inference(
                    anonym_core::inference::InferenceError::InputLimit,
                )
                .into());
            }
        }
        if omitted == count {
            return Err(TxtError::ReviewRequired.into());
        }
        let current = files::read_ocr_pdf_source(&original.source.path)
            .map_err(|_| ExportError::SourceChanged)?;
        verify_snapshot(&original.source, original.digest, current)?;
        let evidence = Arc::new(PdfEvidence {
            projection_sha256: Sha256::digest(text.as_bytes()).into(),
            spans,
            warnings: Vec::new(),
            ocr_pages: Some((count, omitted)),
            geometry: geometry::Document::new(&text, geometry_pages, geometry_elements).ok(),
        });
        self.inspect_projection_mode(
            original.source,
            original.digest,
            std::mem::take(&mut *text).into_bytes(),
            Some(evidence),
            model,
            route,
        )
    }

    /// Inspect a supported local document for the desktop text review.
    pub fn inspect_document(
        self,
        path: &Path,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, PdfInspectionError> {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            return self.inspect_pdf(path, model).map(|pdf| pdf.draft);
        }
        let (source, bytes) = files::read_source(path).map_err(ExportError::from)?;
        if bytes.starts_with(b"%PDF-") {
            return Err(PdfInspectionError::Refused(pdf::Refusal::InvalidPdf));
        }
        let digest = Sha256::digest(&bytes).into();
        Ok(self.inspect_projection(source, digest, bytes, None, model)?)
    }

    /// Inspect a local PDF and use its projection as the input to the TXT review and export.
    pub fn inspect_pdf(
        self,
        path: &Path,
        model: &mut dyn InferenceEngine,
    ) -> Result<PdfDraft, PdfInspectionError> {
        let (source, bytes) = files::read_pdf_source(path).map_err(|error| {
            if error == files::Error::FileTooLarge {
                PdfInspectionError::Refused(pdf::Refusal::InputTooLarge)
            } else {
                ExportError::from(error).into()
            }
        })?;
        let digest = Sha256::digest(&bytes).into();
        let pdf::Projection {
            text,
            spans,
            warnings,
            viewports,
            native_rules,
        } = pdf::extract(bytes).map_err(PdfInspectionError::Refused)?;
        let evidence = Arc::new(PdfEvidence {
            projection_sha256: Sha256::digest(text.as_bytes()).into(),
            geometry: geometry::Document::native(
                &text,
                &spans,
                &warnings,
                &viewports,
                &native_rules,
            )
            .ok(),
            spans,
            warnings,
            ocr_pages: None,
        });
        let draft =
            self.inspect_projection(source, digest, text.into_bytes(), Some(evidence), model)?;
        Ok(PdfDraft {
            draft,
            review: None,
        })
    }

    fn inspect_projection(
        self,
        source: files::Source,
        digest: [u8; 32],
        bytes: Vec<u8>,
        pdf: Option<Arc<PdfEvidence>>,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        self.inspect_projection_mode(source, digest, bytes, pdf, model, Route::Standard)
    }

    fn inspect_projection_mode(
        self,
        source: files::Source,
        digest: [u8; 32],
        bytes: Vec<u8>,
        pdf: Option<Arc<PdfEvidence>>,
        model: &mut dyn InferenceEngine,
        #[allow(unused_variables)] route: Route,
    ) -> Result<TxtDraft, ExportError> {
        let bytes = Zeroizing::new(bytes);
        #[cfg(feature = "ocr-preview")]
        let fields = pdf
            .as_ref()
            .filter(|evidence| evidence.ocr_pages.is_some())
            .and_then(|evidence| evidence.geometry.as_ref())
            .and_then(|geometry| {
                std::str::from_utf8(&bytes)
                    .ok()
                    .map(|text| geometry::ocr_nir_fields(geometry, text))
            })
            .unwrap_or_default();
        #[cfg(not(feature = "ocr-preview"))]
        let fields = [];
        let mut report = if route != Route::Standard {
            #[cfg(feature = "nominal-dictionary")]
            {
                self.revision
                    .dictionary
                    .detect_c11_hybrid(&bytes, model, &fields)?
            }
            #[cfg(not(feature = "nominal-dictionary"))]
            {
                return Err(TxtError::StaleReport.into());
            }
        } else if fields.is_empty() {
            self.revision.dictionary.detect(&bytes, model)?
        } else {
            self.revision
                .dictionary
                .detect_ocr_nir(&bytes, model, &fields)?
        };

        if pdf
            .as_ref()
            .is_some_and(|evidence| evidence.ocr_pages.is_some())
        {
            let text = std::str::from_utf8(&bytes).map_err(|_| TxtError::InvalidEncoding)?;
            let marker_spans: Vec<_> = OCR_MARKERS
                .iter()
                .flat_map(|marker| text.match_indices(marker))
                .map(|(start, marker)| start..start + marker.len())
                .collect();
            report.entities.retain(|detection| {
                let span = detection.span();
                !marker_spans
                    .iter()
                    .any(|marker| marker.start <= span.start && span.end <= marker.end)
            });
        }

        Ok(TxtDraft {
            source,
            pdf,
            word: None,
            #[cfg(feature = "audio")]
            audio: None,
            case_id: self.case_id,
            revision_id: self.revision.id,
            operation_id: random_id()?,
            digest,
            input: Arc::new(bytes),
            report,
            #[cfg(feature = "nominal-dictionary")]
            names: route == Route::Names,
            #[cfg(feature = "nominal-dictionary")]
            analysis: Default::default(),
            preview_digest: None,
            #[cfg(feature = "c11-review-evidence")]
            c11_review_evidence: None,
            #[cfg(any(windows, all(test, target_os = "linux")))]
            review_snapshot: None,
            replacing: None,
            corrects: None,
            message: false,
        })
    }
}

pub struct TxtPreview {
    pub substitutions: usize,
    pub text: String,
    geometry_placements: Option<Vec<geometry::Placement>>,
    replacement_spans: Vec<anonym_core::txt::ReplacementSpan>,
}

impl TxtPreview {
    pub fn rendered_replacement(&self, source: ByteSpan) -> Option<&str> {
        let spans = &self.replacement_spans;
        let found = spans.get(
            spans
                .binary_search_by_key(&source, |item| item.source)
                .ok()?,
        )?;
        let body = self.text.strip_prefix('\u{feff}').unwrap_or(&self.text);
        body.get(found.output.start..found.output.end)
    }

    pub fn geometry_placements(&self) -> Option<&[geometry::Placement]> {
        self.geometry_placements.as_deref()
    }
}

impl Store {
    pub fn prepare_pdf_review(
        &self,
        case_id: &str,
        expected: &str,
        pdf: &mut PdfDraft,
    ) -> Result<ReviewPlan, ExportError> {
        pdf.review = None;
        let plan = self.prepare_txt_review(case_id, expected, &mut pdf.draft)?;
        pdf.review = Some(plan.clone());
        Ok(plan)
    }

    pub fn resolve_pdf_review(
        &self,
        case_id: &str,
        expected: &str,
        pdf: &mut PdfDraft,
        decisions: &[ReviewDecision],
    ) -> Result<(), ExportError> {
        self.inspected_txt_dictionary(case_id, expected, &pdf.draft)?;
        pdf.draft.verify_source()?;
        let review = pdf.review.as_ref().ok_or(TxtError::ReviewRequired)?;
        pdf.draft.preview_digest = None;
        pdf.draft.report.resolve_review(review, decisions)?;
        pdf.review = None;
        Ok(())
    }

    pub fn preview_pdf_txt(
        &self,
        case_id: &str,
        expected: &str,
        pdf: &mut PdfDraft,
    ) -> Result<TxtPreview, ExportError> {
        self.preview_txt(case_id, expected, &mut pdf.draft)
    }

    pub fn export_pdf_txt(
        &mut self,
        case_id: &str,
        expected: &str,
        pdf: PdfDraft,
        destination: &Path,
    ) -> Result<ExportRecord, ExportError> {
        self.export_txt(case_id, expected, pdf.draft, destination)
    }

    pub fn txt_inspection(
        &self,
        case_id: &str,
        expected: &str,
    ) -> Result<TxtInspection, ExportError> {
        Ok(TxtInspection {
            case_id: case_id.into(),
            revision: self.active_txt_revision(case_id, expected)?,
        })
    }

    fn active_txt_revision(&self, case_id: &str, expected: &str) -> Result<Revision, StoreError> {
        if self.case(case_id)?.active_revision != expected {
            return Err(StoreError::Conflict);
        }
        self.revision(case_id, expected)
    }

    /// Validate the edited replacement plan against the expected head without writing anything.
    pub fn preview_txt(
        &self,
        case_id: &str,
        expected: &str,
        draft: &mut TxtDraft,
    ) -> Result<TxtPreview, ExportError> {
        self.preview_txt_with_conflict(case_id, expected, draft, &mut None)
    }

    /// Suggest a candidate alias for a live review without allocating a mapping.
    pub fn suggest_review_alias(
        &self,
        draft: &TxtDraft,
        span: ByteSpan,
        category: anonym_core::txt::Category,
        current_aliases: &[String],
    ) -> Result<anonym_core::txt::SuggestedReviewAlias, ExportError> {
        let dictionary =
            self.inspected_txt_dictionary(&draft.case_id, &draft.revision_id, draft)?;
        Ok(dictionary.suggest_review_alias(
            &draft.input,
            &draft.report,
            span,
            category,
            current_aliases,
        )?)
    }

    /// Stage suggestions and expose the ranges requiring a decision in this case.
    pub fn prepare_txt_review(
        &self,
        case_id: &str,
        expected: &str,
        draft: &mut TxtDraft,
    ) -> Result<ReviewPlan, ExportError> {
        let dictionary = self.inspected_txt_dictionary(case_id, expected, draft)?;
        draft.preview_digest = None;
        if draft.pdf.is_some() {
            draft.verify_source()?;
        }
        Ok(dictionary.prepare_review(&draft.input, &mut draft.report)?)
    }

    /// The review of everything but names, under the current name decisions.
    #[cfg(feature = "nominal-dictionary")]
    pub fn inspect_names_standard_review(
        &self,
        draft: &TxtDraft,
        names: &[anonym_core::txt::nominal_dictionary::Decision],
    ) -> Result<(DetectionReport, ReviewPlan), ExportError> {
        let dictionary = self.names_dictionary(draft)?;
        Ok(
            anonym_core::txt::nominal_dictionary::inspect_standard_review(
                &dictionary,
                &draft.input,
                &draft.report,
                names,
            )?,
        )
    }

    /// Seal explicit decisions into the report `preview_txt` and `export_txt`
    /// accept. Nothing is written and no answer is guessed.
    #[cfg(feature = "nominal-dictionary")]
    pub fn prepare_names_export(
        &self,
        draft: &TxtDraft,
        names: &[anonym_core::txt::nominal_dictionary::Decision],
        decisions: &[ReviewDecision],
    ) -> Result<DetectionReport, ExportError> {
        if decisions
            .iter()
            .any(|d| matches!(d, ReviewDecision::Automatic))
        {
            return Err(TxtError::ReviewRequired.into());
        }
        let dictionary = self.names_dictionary(draft)?;
        Ok(anonym_core::txt::nominal_dictionary::prepare_export(
            &dictionary,
            &draft.input,
            &draft.report,
            names,
            decisions,
        )?)
    }

    #[cfg(feature = "nominal-dictionary")]
    fn names_dictionary(&self, draft: &TxtDraft) -> Result<TxtSession, ExportError> {
        if !draft.names {
            return Err(TxtError::StaleReport.into());
        }
        let dictionary =
            self.inspected_txt_dictionary(&draft.case_id, &draft.revision_id, draft)?;
        draft.verify_source()?;
        Ok(dictionary)
    }

    pub fn preview_txt_with_conflict(
        &self,
        case_id: &str,
        expected: &str,
        draft: &mut TxtDraft,
        conflict: &mut Option<ByteSpan>,
    ) -> Result<TxtPreview, ExportError> {
        *conflict = None;
        let dictionary = self.inspected_txt_dictionary(case_id, expected, draft)?;
        draft.verify_source()?;
        let (_, output) = draft.rewrite_txt_at(dictionary, conflict)?;
        if let Some(span) =
            draft.across_passages(output.replacement_spans().iter().map(|r| r.source))
        {
            *conflict = Some(span);
            return Err(ExportError::AcrossPassages);
        }
        let geometry_placements = draft.document_geometry().and_then(|document| {
            let output_body = std::str::from_utf8(&output.bytes).ok()?;
            geometry::map_replacements(
                document,
                draft.text(),
                output_body,
                output.replacement_spans(),
            )
            .ok()
        });
        let replacement_spans = output.replacement_spans().to_vec();
        let text = String::from_utf8(output.bytes)
            .map_err(|_| TxtError::IntegrityAt(Origin::CopyEncoding))?;
        draft.preview_digest = Some(Sha256::digest(text.as_bytes()).into());
        Ok(TxtPreview {
            substitutions: output.substitution_count,
            text,
            geometry_placements,
            replacement_spans,
        })
    }

    fn inspected_txt_dictionary(
        &self,
        case_id: &str,
        expected: &str,
        draft: &TxtDraft,
    ) -> Result<TxtSession, ExportError> {
        draft.check_scope(case_id, expected)?;
        let mut dictionary = self.active_txt_revision(case_id, expected)?.dictionary;
        if let Some(pdf) = &draft.pdf
            && <[u8; 32]>::from(Sha256::digest(draft.input.as_slice())) != pdf.projection_sha256
        {
            return Err(TxtError::IntegrityAt(Origin::CopyProjection).into());
        }
        dictionary.check_inspection(&draft.report)?;
        if draft.message {
            let text = draft.text();
            let read = draft.report.entities.iter();
            dictionary.read_as_message(
                read.filter_map(|item| text.get(item.span().start..item.span().end)),
                text,
            );
        }
        Ok(dictionary)
    }
}

impl TxtDraft {
    /// Resolve the optional desktop review against the pinned source bytes.
    pub fn resolve_safe_export_review(
        &self,
        edited: &mut DetectionReport,
        plan: &ReviewPlan,
        decisions: &[ReviewDecision],
    ) -> Result<usize, ExportError> {
        Ok(edited.resolve_export_review(&self.input, plan, decisions, &self.report)?)
    }

    #[cfg(any(windows, all(test, target_os = "linux")))]
    fn rewrite_txt(
        &self,
        dictionary: TxtSession,
    ) -> Result<(TxtSession, anonym_core::txt::ProcessingResult), ExportError> {
        self.rewrite_txt_at(dictionary, &mut None)
    }

    fn rewrite_txt_at(
        &self,
        mut dictionary: TxtSession,
        conflict: &mut Option<ByteSpan>,
    ) -> Result<(TxtSession, anonym_core::txt::ProcessingResult), ExportError> {
        let output = dictionary
            .rewrite_with_conflict(&self.input, self.report.clone(), conflict)
            .map_err(|error| error.or_at(Origin::CopyStep))?;
        if self.is_ocr() {
            let output_text = std::str::from_utf8(&output.bytes)
                .map_err(|_| TxtError::IntegrityAt(Origin::CopyEncoding))?;
            if OCR_MARKERS.into_iter().any(|marker| {
                self.text().matches(marker).count() != output_text.matches(marker).count()
            }) {
                // Refuse rather than publish an OCR omission label that was lost
                // through a manual or automatically propagated substitution.
                return Err(TxtError::IntegrityAt(Origin::CopyNote).into());
            }
        }
        // A message with nothing to hide may still be copied.
        if output.substitution_count == 0 && !self.message {
            return Err(ExportError::NoSubstitutions);
        }
        Ok((dictionary, output))
    }

    pub fn check_scope(&self, case_id: &str, expected: &str) -> Result<(), ExportError> {
        if self.case_id != case_id || self.revision_id != expected {
            return Err(StoreError::Conflict.into());
        }
        Ok(())
    }

    fn verify_source(&self) -> Result<(files::Source, u64), ExportError> {
        // A typed message has no file to check.
        if self.message {
            return Ok((self.source.clone(), self.input.len() as u64));
        }
        #[cfg(feature = "audio")]
        if let Some(recorded) = &self.audio {
            // Read again each time: a copy is only as good as its recording.
            return match crate::audio::check_recording(&self.source.path, self.digest) {
                Ok((source, size)) if source.identity == self.source.identity => Ok((source, size)),
                // Correcting a copy does not take the recording.
                Ok((_, size)) if recorded.correction => Ok((self.source.clone(), size)),
                _ if recorded.correction => Ok((self.source.clone(), recorded.size)),
                _ => Err(ExportError::SourceChanged),
            };
        }
        #[cfg(feature = "ocr-preview")]
        if self.is_ocr() {
            return verify_snapshot(
                &self.source,
                self.digest,
                files::read_ocr_pdf_source(&self.source.path)
                    .map_err(|_| ExportError::SourceChanged)?,
            );
        }
        let snapshot = if self.is_word() {
            files::read_docx_source(&self.source.path).map_err(|_| ExportError::SourceChanged)?
        } else if self.pdf.is_some() {
            files::read_pdf_source(&self.source.path).map_err(|_| ExportError::SourceChanged)?
        } else {
            files::read_source(&self.source.path)?
        };
        verify_snapshot(&self.source, self.digest, snapshot)
    }
}

fn verify_snapshot(
    expected: &files::Source,
    digest: [u8; 32],
    (source, bytes): (files::Source, Vec<u8>),
) -> Result<(files::Source, u64), ExportError> {
    let bytes = Zeroizing::new(bytes);
    if source.identity != expected.identity
        || <[u8; 32]>::from(Sha256::digest(bytes.as_slice())) != digest
    {
        return Err(ExportError::SourceChanged);
    }
    Ok((source, bytes.len() as u64))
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
    /// Source format. Older records implicitly produced TXT.
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_sha256: Option<[u8; 32]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    markdown_snapshot: Option<MarkdownSnapshot>,
    pub source_name: String,
    pub source_path: PathBuf,
    pub source_sha256: [u8; 32],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection_sha256: Option<[u8; 32]>,
    pub source_size: u64,
    pub destination_name: String,
    pub destination_path: PathBuf,
    pub export_sha256: [u8; 32],
    pub export_size: u64,
    pub processed_at: i64,
    pub adapter_version: u32,
    pub engine_version: u32,
    /// The model which read the text; none for an analysis made before it
    /// was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detector: Option<anonym_core::inference::Detector>,
    pub statistics: std::collections::BTreeMap<String, u64>,
}

/// Exact approved pseudonymized transcript, only inside the protected journal.
/// The version is independent of the envelope and of the source geometry.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkdownSnapshot {
    version: u8,
    transcript: String,
}

impl Drop for MarkdownSnapshot {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.transcript);
    }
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
    pub fn has_review_snapshot(&self, _: &str) -> Result<bool, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn replaced_exports(
        &self,
        _: &str,
    ) -> Result<std::collections::BTreeMap<String, Option<String>>, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    #[cfg(feature = "nominal-dictionary")]
    pub fn readable_since(&self, _: &str, _: &str) -> Result<Vec<String>, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn review_snapshot_too_large(&self, _: &str) -> Result<bool, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn reopen_review(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<(TxtDraft, anonym_core::txt::ReviewBasis, Zeroizing<String>), ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn prepare_reopened_review(
        &self,
        _: &str,
        _: &str,
        _: &mut TxtDraft,
    ) -> Result<ReviewPlan, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn export_pdf(
        &mut self,
        _: &str,
        _: &str,
        _: PdfDraft,
        _: &Path,
    ) -> Result<ExportRecord, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    /// Publish an OCR review using the same fail-closed platform export boundary.
    pub fn export_ocr_pdf(
        &mut self,
        _: &str,
        _: &str,
        _: TxtDraft,
        _: &Path,
    ) -> Result<ExportRecord, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn read_pdf_export(&self, _: &str) -> Result<String, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn export_ocr_markdown(
        &mut self,
        _: &str,
        _: &str,
        _: TxtDraft,
        _: &Path,
    ) -> Result<ExportRecord, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn restore_pasted(
        &self,
        _: &str,
        _: &str,
    ) -> Result<anonym_core::DeanonymizeResult, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn original_markdown_projection(
        &self,
        _: &ExportRecord,
        _: &str,
    ) -> Result<Option<Zeroizing<String>>, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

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

    pub fn export_record_with_history(&self, _: &str) -> Result<(ExportRecord, bool), ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn set_export_history_hidden(
        &mut self,
        _: &str,
        _: &str,
        _: bool,
    ) -> Result<(), ExportError> {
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
