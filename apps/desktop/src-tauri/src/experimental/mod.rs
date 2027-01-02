mod accelerators;
#[cfg(feature = "audio")]
mod audio;
mod cuda_driver;
mod files;
mod import_document;
mod llm_assistance;
mod message;
use import_document::file_drop;
mod model_cache;
mod model_commands;
mod model_preferences;
mod model_registry;
mod nemo_engine;
mod ocr_review;
mod theme;
mod update;
use ocr_review::OcrSession;
mod workspace;

use anonym_core::{
    BackendInfo, BackendMode, DeanonymizeResult,
    inference::{InferenceError, direct::ProductionModel},
    txt::TxtError,
};
use anonym_service::{
    DocxError, ExportError, PdfInspectionError, StoreError, ocr_preview, pdf::Refusal,
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};
use tauri::{AppHandle, Manager, Window, WindowEvent, async_runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use workspace::{
    Approval, CaseView, DocumentView, Review, ReviewEdits, Selection, Startup, Workspace,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Error {
    UnsupportedFile,
    /// As `UnsupportedFile`, from a build which also opens Word.
    UnsupportedDocument,
    WordNotDocx,
    WordLegacy,
    WordEncrypted,
    WordMacros,
    WordDamaged,
    WordTooLarge,
    WordUnsupported,
    WordNeedsNames,
    SelectionAcrossPassages,
    WordReimport,
    #[cfg(feature = "audio")]
    TranscriptionRunning,
    #[cfg(feature = "audio")]
    TranscriptionWaiting,
    #[cfg(feature = "audio")]
    PlaybackFailed,
    #[cfg(feature = "audio")]
    TranscriptNeedsNames,
    #[cfg(feature = "audio")]
    TranscriptInvalid,
    PdfImageContent,
    PdfEncrypted,
    PdfUnreliableText,
    PdfUnsupported,
    PdfInvalid,
    PdfLimit,
    ImportCancelled,
    /// A new version could not be confirmed: the cases stay closed.
    UpdateUnconfirmed,
    OcrAssetsMissing,
    OcrModelMissing,
    OcrModelDownload,
    OcrModelInvalid,
    OcrModelCache,
    OcrPreviewFailed,
    OcrUnresolved,
    OcrPageBlocked {
        page: usize,
    },
    InvalidSelection,
    CaseNotFound,
    RevisionNotFound,
    StorageUnavailable,
    StorageSchema,
    ProtectionUnavailable,
    ProtectedDataUnreadable,
    InvalidName,
    StaleRevision,
    SourceChanged,
    DestinationOccupied,
    InterventionRequired,
    RecoveryRequired,
    ProcessingFailed,
    ClipboardFailed,
    FolderUnavailable,
    OperationUnavailable,
    ModelLoading,
    ModelMissing,
    ModelInvalid,
    ModelInitialization,
    ModelDownload,
    ModelInstallBusy,
    ModelInstallCancelled,
    ModelDiskFull,
    ModelPackUnpublished,
    ModelCache,
    InferenceFailed,
    NemoAnalysisIncomplete,
    DetectorUnavailable,
    NemoFailure(nemo_engine::Diagnostic),
    NemoModelMissing,
    InputLimit,
    Busy,
    ReviewPending,
    ReviewExpired,
    HistoricalReviewConflict,
    HistoricalReviewUnavailable,
    InvalidReview,
    IdentifierReviewRequired,
    UnmaskedSensitive,
    UnmaskedCritical,
    IdentityConflict,
    PseudonymCollision,
    ReplacementUnavailable,
    NoSubstitutions,
    InvalidEncoding,
    Integrity,
    /// An integrity check of the copy, with its fixed code.
    CheckFailed(&'static str),
    ReadFailed,
    FileTooLarge,
    TextTooLarge,
    LocalPathRequired,
    StaleSelection,
    ExportFailed,
    ExportFormatMismatch,
    DestinationChanged,
    OriginalDestination,
    NotExported,
    ArtifactChanged,
    ArtifactMissing,
}

impl From<TxtError> for Error {
    fn from(error: TxtError) -> Self {
        match error {
            TxtError::InvalidEncoding => Self::InvalidEncoding,
            TxtError::InvalidSpan => Self::InvalidReview,
            TxtError::UnmaskedCritical => Self::UnmaskedCritical,
            TxtError::UnmaskedSensitive => Self::UnmaskedSensitive,
            TxtError::ReviewRequired => Self::IdentifierReviewRequired,
            TxtError::IdentityConflict => Self::IdentityConflict,
            TxtError::PseudonymCollision => Self::PseudonymCollision,
            TxtError::InvalidPseudonymSurface | TxtError::PseudonymExhausted => {
                Self::ReplacementUnavailable
            }
            TxtError::IntegrityAt(origin) if origin.code().starts_with("preview.") => {
                Self::CheckFailed(origin.code())
            }
            TxtError::StaleReport | TxtError::Integrity | TxtError::IntegrityAt(_) => {
                Self::Integrity
            }
            TxtError::Inference(InferenceError::InputLimit) => Self::InputLimit,
            TxtError::Inference(InferenceError::IncompleteAnalysis) => Self::NemoAnalysisIncomplete,
            TxtError::Inference(InferenceError::Cancelled) => Self::ImportCancelled,
            TxtError::Inference(_) => Self::InferenceFailed,
            _ => Self::ProcessingFailed,
        }
    }
}

#[derive(Clone, Copy, Default, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum ModelStatus {
    #[default]
    Idle,
    Loading,
    Downloading {
        received: u64,
        total: u64,
    },
    Ready,
    Failed {
        error: Error,
    },
}

#[derive(Serialize)]
struct ModelsStatus {
    #[serde(flatten)]
    gliner: ModelStatus,
    ocr: ModelStatus,
    orientation: ModelStatus,
    slanet: ModelStatus,
    contextual: model_commands::ContextualStatus,
    cuda_compiled: bool,
    accelerator_probe: cuda_driver::ProbeStatus,
    inference_devices: [anonym_core::inference::device::DeviceStatus; 5],
    nemo_inference_device: anonym_core::inference::device::DeviceStatus,
    nemo: ModelStatus,
    #[cfg(feature = "audio")]
    transcription: ModelStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    installation: Option<model_commands::InstallProgress>,
}

#[derive(Default)]
struct State {
    model: OnceLock<Mutex<ProductionModel>>,
    gliner_cache: OnceLock<PathBuf>,
    model_status: Mutex<ModelStatus>,
    installation: Mutex<Option<model_commands::InstallProgress>>,
    installation_cancelled: std::sync::atomic::AtomicBool,
    installing: AtomicBool,
    #[cfg(feature = "audio")]
    transcription_status: Mutex<ModelStatus>,
    workspace: Mutex<Workspace>,
    operating: AtomicBool,
    /// A typed message was not copied: closing says so.
    message_unsaved: AtomicBool,
    import_job: Mutex<Option<import_document::ActiveImport>>,
    next_import_id: AtomicU32,
    ocr: Mutex<Option<OcrSession>>,
    #[cfg(feature = "audio")]
    audio: Mutex<audio::Audio>,
    ocr_status: Mutex<ModelStatus>,
    orientation_status: Mutex<ModelStatus>,
    slanet_status: Mutex<ModelStatus>,
    contextual_model: Mutex<model_commands::ContextualModel>,
    accelerator_probe: OnceLock<cuda_driver::ProbeStatus>,
    accelerators: OnceLock<accelerators::Runtime>,
    nemo_qwen_device: Mutex<Option<anonym_core::inference::device::DeviceStatus>>,
    #[cfg(feature = "local-llm")]
    assistance: llm_assistance::Assistance,
    #[cfg(feature = "local-llm")]
    contextual_validator: Mutex<Option<anonym_core::txt::contextual::LocalContextualValidator>>,
}

impl From<ocr_preview::Error> for Error {
    fn from(error: ocr_preview::Error) -> Self {
        match error {
            ocr_preview::Error::File(error) => error.into(),
            ocr_preview::Error::Pdf(reason) => PdfInspectionError::Refused(reason).into(),
            ocr_preview::Error::MissingAssets => Self::OcrAssetsMissing,
            ocr_preview::Error::Limit => Self::PdfLimit,
            ocr_preview::Error::OutOfRange => Self::InvalidSelection,
            _ => Self::OcrPreviewFailed,
        }
    }
}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::ProtectionUnavailable | StoreError::ProtectionFailed => {
                Self::ProtectionUnavailable
            }
            StoreError::DecryptionFailed
            | StoreError::Integrity
            | StoreError::UnsupportedPayload => Self::ProtectedDataUnreadable,
            StoreError::UnsupportedSchema => Self::StorageSchema,
            StoreError::Storage | StoreError::LocalEnvironment => Self::StorageUnavailable,
            StoreError::Busy => Self::Busy,
            StoreError::Conflict => Self::StaleRevision,
            StoreError::CaseNotFound => Self::CaseNotFound,
            StoreError::RevisionNotFound => Self::RevisionNotFound,
            StoreError::InvalidName => Self::InvalidName,
            StoreError::ExportPending => Self::InterventionRequired,
        }
    }
}

impl From<ExportError> for Error {
    fn from(error: ExportError) -> Self {
        match error {
            ExportError::Store(error) => error.into(),
            ExportError::File(error) => error.into(),
            ExportError::Txt(error) => error.into(),
            ExportError::SourceChanged => Self::SourceChanged,
            ExportError::Word(reason) => match reason {
                DocxError::NotDocx => Self::WordNotDocx,
                DocxError::LegacyFormat => Self::WordLegacy,
                DocxError::Encrypted => Self::WordEncrypted,
                DocxError::Macros => Self::WordMacros,
                DocxError::Damaged | DocxError::Malformed => Self::WordDamaged,
                DocxError::TooLarge => Self::WordTooLarge,
                DocxError::ExternalContent | DocxError::Unsupported | DocxError::Uncovered => {
                    Self::WordUnsupported
                }
            },
            ExportError::WordNeedsNames => Self::WordNeedsNames,
            ExportError::AcrossPassages => Self::SelectionAcrossPassages,
            ExportError::ReimportRequired => Self::WordReimport,
            ExportError::DestinationOccupied => Self::DestinationOccupied,
            ExportError::NoSubstitutions => Self::NoSubstitutions,
            ExportError::OperationNotFound => Self::NotExported,
            ExportError::FileSystem | ExportError::PdfOutput(_) => Self::ExportFailed,
            ExportError::InterventionRequired => Self::InterventionRequired,
            ExportError::ArtifactMissing => Self::ArtifactMissing,
            ExportError::ArtifactChanged => Self::ArtifactChanged,
        }
    }
}

impl From<PdfInspectionError> for Error {
    fn from(error: PdfInspectionError) -> Self {
        match error {
            PdfInspectionError::Export(error) => error.into(),
            PdfInspectionError::Refused(reason) => match reason {
                Refusal::ImageContent { .. } | Refusal::NoNativeText { .. } => {
                    Self::PdfImageContent
                }
                Refusal::Encrypted => Self::PdfEncrypted,
                Refusal::UnreliableMapping { .. } | Refusal::IncompleteExtraction { .. } => {
                    Self::PdfUnreliableText
                }
                Refusal::UnsupportedProfile { .. } => Self::PdfUnsupported,
                Refusal::InvalidPdf => Self::PdfInvalid,
                Refusal::InputTooLarge
                | Refusal::TooManyPages
                | Refusal::StructureLimit
                | Refusal::DecodedResourceLimit { .. }
                | Refusal::WorkLimit { .. }
                | Refusal::TextLimit { .. } => Self::PdfLimit,
            },
        }
    }
}

impl State {
    fn status(&self) -> ModelStatus {
        *self.model_status.lock().expect("model status mutex")
    }

    fn set_model_status(&self, status: ModelStatus) {
        *self.model_status.lock().expect("model status mutex") = status;
    }

    fn prepare_model(&self) -> Result<(), Error> {
        self.set_model_status(ModelStatus::Loading);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let cache = self.gliner_cache.get().ok_or(Error::ModelMissing)?;
            load_model(cache, &binary_assets()?)
        }))
        .map_err(|_| Error::ModelInitialization)
        .and_then(|result| result);
        match result {
            Ok(model) => {
                let _ = self.model.set(Mutex::new(model));
                self.set_model_status(ModelStatus::Ready);
                Ok(())
            }
            Err(error) => {
                self.set_model_status(ModelStatus::Failed { error });
                Err(error)
            }
        }
    }

    fn workspace(&self) -> Result<MutexGuard<'_, Workspace>, Error> {
        self.workspace.lock().map_err(|_| Error::ProcessingFailed)
    }

    fn ocr_status(&self) -> ModelStatus {
        *self.ocr_status.lock().expect("OCR status mutex")
    }

    fn set_ocr_status(&self, status: ModelStatus) {
        *self.ocr_status.lock().expect("OCR status mutex") = status;
    }

    fn ocr_cache(&self) -> Result<PathBuf, Error> {
        match self.ocr_status() {
            ModelStatus::Ready => model_cache::directory("ocr").map_err(|_| Error::OcrModelCache),
            ModelStatus::Failed { error } => Err(error),
            _ => Err(Error::ModelLoading),
        }
    }

    fn start_exclusive(&self) -> Result<Operation<'_>, Error> {
        if self.operating.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        Ok(Operation(&self.operating))
    }
}

impl State {
    /// One installation at a time, whether or not it holds everything else.
    fn start_installation(&self) -> Result<Operation<'_>, Error> {
        if self.installing.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        Ok(Operation(&self.installing))
    }
}

struct Operation<'a>(&'a AtomicBool);
impl Drop for Operation<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

async fn worker<T: Send + 'static>(
    app: AppHandle,
    task: impl FnOnce(&State) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    async_runtime::spawn_blocking(move || task(&app.state::<State>()))
        .await
        .map_err(|_| Error::ProcessingFailed)?
}

async fn exclusive<T: Send + 'static>(
    app: AppHandle,
    task: impl FnOnce(&State) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    worker(app, move |state| {
        let _operation = state.start_exclusive()?;
        task(state)
    })
    .await
}

#[tauri::command]
fn get_backend_info() -> BackendInfo {
    BackendInfo {
        mode: BackendMode::NativeExperimental,
        local_only: true,
        real_document_processing: true,
        reveal_mock_file: false,
        copy_mock_file: false,
        copy_text: cfg!(windows),
    }
}

#[tauri::command]
fn get_model_status(state: tauri::State<'_, State>) -> ModelsStatus {
    ModelsStatus {
        gliner: state.status(),
        ocr: state.ocr_status(),
        orientation: state.orientation_status(),
        slanet: state.slanet_status(),
        #[cfg(feature = "audio")]
        transcription: state.transcription_status(),
        contextual: state.contextual_status(),
        cuda_compiled: cfg!(all(feature = "cuda", windows, target_arch = "x86_64")),
        accelerator_probe: state.accelerator_probe.get().copied().unwrap_or_default(),
        inference_devices: state.device_reports(),
        nemo_inference_device: anonym_core::inference::ort_session::nemo_device_status(),
        nemo: state.nemo_status(),
        installation: state
            .installation
            .lock()
            .ok()
            .and_then(|progress| *progress),
    }
}

fn runtime_path(assets: &Path) -> PathBuf {
    assets.join(if cfg!(windows) {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so.1.24.3"
    })
}

fn load_model(cache: &Path, assets: &Path) -> Result<ProductionModel, Error> {
    let runtime = runtime_path(assets);
    let mut runtime_files = vec![runtime.clone()];
    if cfg!(windows) {
        runtime_files.push(assets.join("onnxruntime_providers_shared.dll"));
    }
    for path in runtime_files {
        files::validate_local(&path, false).map_err(|error| match error {
            Error::ReadFailed => Error::ModelMissing,
            _ => Error::ModelInvalid,
        })?;
        if !path.is_file() {
            return Err(Error::ModelInvalid);
        }
    }
    ProductionModel::load(cache, &runtime).map_err(|error| match error {
        InferenceError::MissingAsset => Error::ModelMissing,
        InferenceError::InvalidAsset => Error::ModelInvalid,
        _ => Error::ModelInitialization,
    })
}

fn binary_assets() -> Result<PathBuf, Error> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|directory| directory.join("assets")))
        .ok_or(Error::ModelMissing)
}

#[tauri::command]
async fn initialize_cases(app: AppHandle, recover: bool) -> Result<Startup, Error> {
    let version = app.package_info().version.to_string();
    exclusive(app, move |state| {
        // Before the database is opened, which may migrate it: after that,
        // going back to the previous version would not be safe.
        update::confirm_start(&version).map_err(|_| Error::UpdateUnconfirmed)?;
        state.workspace()?.initialize(recover)
    })
    .await
}

#[tauri::command]
async fn create_case(app: AppHandle, name: String) -> Result<CaseView, Error> {
    exclusive(app, move |state| {
        state
            .ocr
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .take();
        state.workspace()?.create(&name)
    })
    .await
}

#[tauri::command]
async fn open_case(app: AppHandle, case_id: Option<String>) -> Result<Option<CaseView>, Error> {
    exclusive(app, move |state| {
        state
            .ocr
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .take();
        state.workspace()?.open(case_id)
    })
    .await
}

#[tauri::command]
async fn rename_case(
    app: AppHandle,
    selection: Selection,
    name: String,
) -> Result<anonym_service::Case, Error> {
    exclusive(app, move |state| {
        state.workspace()?.rename(&selection, &name)
    })
    .await
}

#[tauri::command]
async fn delete_case(app: AppHandle, case_id: String) -> Result<(), Error> {
    exclusive(app, move |state| {
        state
            .ocr
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .take();
        state.workspace()?.delete(&case_id)?;
        #[cfg(feature = "audio")]
        audio::forget(state, &case_id);
        Ok(())
    })
    .await
}

// Each argument is a field of the command the interface sends.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn suggest_group_alias(
    app: AppHandle,
    selection: Selection,
    token: String,
    group_id: usize,
    spans: Vec<anonym_core::txt::ByteSpan>,
    detached: bool,
    current_aliases: Vec<String>,
    expected_alias: Option<String>,
) -> Result<anonym_core::txt::SuggestedReviewAlias, Error> {
    exclusive(app, move |state| {
        state.workspace()?.suggest_group_alias(
            &selection,
            &token,
            group_id,
            &spans,
            detached,
            &current_aliases,
            expected_alias.as_deref(),
        )
    })
    .await
}

#[tauri::command]
async fn confirm_candidate_group(
    app: AppHandle,
    selection: Selection,
    token: String,
    group_id: usize,
    spans: Vec<anonym_core::txt::ByteSpan>,
    edits: workspace::ReviewEdits,
) -> Result<Vec<anonym_core::txt::nemo_exact_group_research::CandidateGroupMember>, Error> {
    exclusive(app, move |state| {
        state
            .workspace()?
            .confirm_candidate_group(&selection, &token, group_id, &spans, edits)
    })
    .await
}

#[tauri::command]
async fn confirm_draft_identity_group(
    app: AppHandle,
    selection: Selection,
    token: String,
    group_id: usize,
    spans: Vec<anonym_core::txt::ByteSpan>,
    edits: workspace::ReviewEdits,
) -> Result<Vec<anonym_core::txt::MappingEdit>, Error> {
    exclusive(app, move |state| {
        state
            .workspace()?
            .confirm_draft_identity_group(&selection, &token, group_id, &spans, edits)
    })
    .await
}

#[tauri::command]
async fn suggest_mapping_alias(
    app: AppHandle,
    selection: Selection,
    token: String,
    span: anonym_core::txt::ByteSpan,
    category: anonym_core::txt::Category,
    current_aliases: Vec<String>,
) -> Result<anonym_core::txt::SuggestedReviewAlias, Error> {
    exclusive(app, move |state| {
        state.workspace()?.suggest_mapping_alias(
            &selection,
            &token,
            span,
            category,
            &current_aliases,
        )
    })
    .await
}

#[tauri::command]
async fn reopen_case_mappings(
    app: AppHandle,
    selection: Selection,
    operation_id: String,
) -> Result<workspace::Review, Error> {
    exclusive(app, move |state| {
        if state
            .ocr
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .is_some()
        {
            return Err(Error::ReviewPending);
        }
        state
            .workspace()?
            .reopen_mappings(&selection, &operation_id)
    })
    .await
}

#[tauri::command]
async fn case_history(app: AppHandle, selection: Selection) -> Result<CaseView, Error> {
    worker(app, move |state| state.workspace()?.snapshot(&selection)).await
}

#[tauri::command]
async fn get_ocr_preview_page(
    app: AppHandle,
    selection: Selection,
    page: usize,
    rotation: Option<u16>,
    session_id: u32,
    reset_rotation: Option<bool>,
) -> Result<ocr_review::Preview, Error> {
    exclusive(app, move |state| {
        let inspection = state.workspace()?.import_revision(&selection)?;
        let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
        let session = current
            .as_mut()
            .filter(|s| s.selection == selection && session_id == s.id)
            .ok_or(Error::ReviewExpired)?;
        if session.revision != inspection.revision_id() {
            return Err(Error::StaleRevision);
        }
        session.preview(page, rotation, reset_rotation.unwrap_or(false))
    })
    .await
}

#[tauri::command]
async fn close_ocr_preview(
    app: AppHandle,
    selection: Selection,
    session_id: u32,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
        if current
            .as_ref()
            .is_some_and(|s| s.selection == selection && session_id == s.id)
        {
            current.take();
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn get_txt_review(
    app: AppHandle,
    selection: Selection,
    token: Option<String>,
) -> Result<Option<Review>, Error> {
    worker(app, move |state| {
        state.workspace()?.review(&selection, token.as_deref())
    })
    .await
}

#[tauri::command]
async fn advise_txt_review(
    app: AppHandle,
    selection: Selection,
    token: String,
) -> Result<Vec<anonym_core::txt::contextual::ReviewAdvisory>, Error> {
    #[cfg(feature = "local-llm")]
    {
        worker(app, move |state| {
            use anonym_core::txt::contextual::advise_review;

            let (generation, path) = state
                .assistance_model(false)
                .ok_or(Error::OperationUnavailable)?;
            let request = state.workspace()?.assistance_request(&selection, &token)?;
            // Keep inference outside the Workspace lock. Review/edit/export
            // remain available while this optional advisory is computed.
            let mut slot = state
                .contextual_validator
                .try_lock()
                .map_err(|_| Error::Busy)?;
            if slot.is_none() {
                *slot = Some(
                    state
                        .load_contextual_model(&path)
                        .map_err(|_| Error::OperationUnavailable)?,
                );
            }
            let hints = advise_review(
                slot.as_ref().expect("local model loaded"),
                &request.source,
                &request.plan,
            );
            // Do not return old suggestions to a closed or approved review.
            if state.workspace()?.assistance_stamp(&selection, &token)? != request.stamp {
                return Err(Error::ReviewExpired);
            }
            if state
                .assistance_model(false)
                .is_none_or(|(current, _)| current != generation)
            {
                return Err(Error::OperationUnavailable);
            }
            Ok(hints)
        })
        .await
    }
    #[cfg(not(feature = "local-llm"))]
    {
        let _ = (app, selection, token);
        Err(Error::OperationUnavailable)
    }
}

#[tauri::command]
async fn approve_txt_review(
    app: AppHandle,
    selection: Selection,
    token: String,
    edits: ReviewEdits,
    prepare_only: Option<bool>,
    expected_stamp: Option<String>,
) -> Result<Approval, Error> {
    let prepare_only = prepare_only.unwrap_or(false);
    if !prepare_only
        && expected_stamp
            .as_ref()
            .is_none_or(|stamp| stamp.len() != 64)
    {
        return Err(Error::InvalidReview);
    }
    exclusive(app, move |state| {
        state.workspace()?.approve_review(
            &selection,
            &token,
            edits,
            prepare_only,
            expected_stamp.as_deref(),
        )
    })
    .await
}

/// One response carries the name map and the standard review it implies.
#[cfg(feature = "names-dictionary")]
#[tauri::command]
async fn decide_txt_names(
    app: AppHandle,
    selection: Selection,
    token: String,
    revision: String,
    name_decisions: Vec<anonym_service::NameAction>,
    decisions: Vec<anonym_core::txt::ReviewDecision>,
) -> Result<workspace::names::Decided, Error> {
    exclusive(app, move |state| {
        state
            .workspace()?
            .decide_names(&selection, &token, &revision, name_decisions, &decisions)
    })
    .await
}

#[cfg(not(feature = "names-dictionary"))]
#[tauri::command]
async fn decide_txt_names() -> Result<(), Error> {
    Err(Error::OperationUnavailable)
}

#[cfg(feature = "names-dictionary")]
#[tauri::command]
async fn preview_hidden_passage(
    app: AppHandle,
    selection: Selection,
    token: String,
    revision: String,
    name_decisions: Vec<anonym_service::NameAction>,
    start: usize,
    end: usize,
) -> Result<Vec<workspace::names::Passage>, Error> {
    exclusive(app, move |state| {
        state.workspace()?.hidden_passage(
            &selection,
            &token,
            &revision,
            &name_decisions,
            start,
            end,
        )
    })
    .await
}

#[cfg(not(feature = "names-dictionary"))]
#[tauri::command]
async fn preview_hidden_passage() -> Result<(), Error> {
    Err(Error::OperationUnavailable)
}

#[cfg(feature = "names-dictionary")]
#[tauri::command]
async fn preview_left_value(
    app: AppHandle,
    selection: Selection,
    token: String,
    revision: String,
    name_decisions: Vec<anonym_service::NameAction>,
    start: usize,
    end: usize,
) -> Result<workspace::names::Left, Error> {
    exclusive(app, move |state| {
        state
            .workspace()?
            .left_value(&selection, &token, &revision, &name_decisions, start, end)
    })
    .await
}

#[cfg(not(feature = "names-dictionary"))]
#[tauri::command]
async fn preview_left_value() -> Result<(), Error> {
    Err(Error::OperationUnavailable)
}

#[tauri::command]
async fn resume_txt_review(
    app: AppHandle,
    selection: Selection,
    token: String,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        state.workspace()?.resume_review(&selection, &token)
    })
    .await
}

#[tauri::command]
async fn cancel_txt_review(
    app: AppHandle,
    selection: Selection,
    token: String,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        state.workspace()?.cancel(&selection, &token)
    })
    .await
}

#[tauri::command]
async fn deanonymize_text(
    app: AppHandle,
    selection: Selection,
    text: String,
) -> Result<DeanonymizeResult, Error> {
    worker(app, move |state| {
        state.workspace()?.restore(&selection, &text)
    })
    .await
}

mod diagnostic_projection;

#[tauri::command]
async fn save_txt_review_diagnostic(
    app: AppHandle,
    window: Window,
    selection: Selection,
    token: String,
    advanced: Option<bool>,
    client_projection: Option<diagnostic_projection::FrontendGroupProjection>,
) -> Result<bool, Error> {
    let handle = app.clone();
    exclusive(app, move |state| {
        let advanced = advanced.unwrap_or(false);
        let bytes = state
            .workspace()?
            .review_diagnostic(&selection, &token, advanced)?;
        let bytes = if advanced {
            bytes
        } else {
            diagnostic_projection::append_aggregate(bytes, client_projection)?
        };
        let Some(file) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Enregistrer le diagnostic local / Save local diagnostic")
            .set_file_name(if advanced {
                "pseudocraft-trace-revue-locale.json"
            } else {
                "pseudocraft-diagnostic-revue.json"
            })
            .add_filter("JSON", &["json"])
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = file.into_path().map_err(|_| Error::InvalidSelection)?;
        workspace::review_diagnostic::write_new(&path, &bytes)?;
        Ok(true)
    })
    .await
}

#[tauri::command]
async fn export_txt(
    app: AppHandle,
    window: Window,
    selection: Selection,
    token: String,
    filename: String,
) -> Result<Option<DocumentView>, Error> {
    let handle = app.clone();
    exclusive(app, move |state| {
        let (directory, extension) = state
            .workspace()?
            .export_dialog_options(&selection, &token, &filename)?;
        // A correction suggests the copy it corrects.
        let (directory, filename) = state
            .workspace()?
            .corrected_destination(&selection, &token, extension)
            .unwrap_or((directory, filename));
        let filter = match extension {
            "pdf" => "PDF",
            "md" => "Markdown",
            _ => "TXT",
        };
        let Some(file) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Enregistrer le document pseudonymisé / Save pseudonymized document")
            .set_directory(directory)
            .set_file_name(filename)
            .add_filter(filter, &[extension])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let file = file.into_path().map_err(|_| Error::InvalidSelection)?;
        if !file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            return Err(Error::ExportFormatMismatch);
        }
        let directory = file.parent().ok_or(Error::InvalidSelection)?;
        let filename = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Error::InvalidSelection)?;
        let mut workspace = state.workspace()?;
        #[cfg(feature = "audio")]
        let transcript = workspace.is_reviewing_audio();
        // The Windows save dialog returns an existing name only after the user
        // confirmed, by name, that it is to be replaced.
        let written = if cfg!(windows) && directory.join(filename).exists() {
            workspace.export_replacing(&selection, &token, directory, filename)
        } else {
            workspace.export(&selection, &token, directory, filename)
        }?;
        drop(workspace);
        // The copy is saved: its dossier holds what was accepted.
        #[cfg(feature = "audio")]
        if transcript {
            audio::forget(state, &selection.case_id);
        }
        Ok(Some(written))
    })
    .await
}

#[tauri::command]
async fn set_experimental_export_history_hidden(
    app: AppHandle,
    selection: Selection,
    operation_id: String,
    hidden: bool,
) -> Result<CaseView, Error> {
    exclusive(app, move |state| {
        state
            .workspace()?
            .set_export_history_hidden(&selection, &operation_id, hidden)
    })
    .await
}

#[tauri::command]
async fn verify_case_export(
    app: AppHandle,
    selection: Selection,
    operation_id: String,
) -> Result<(), Error> {
    worker(app, move |state| {
        state.workspace()?.verify(&selection, &operation_id)
    })
    .await
}

#[tauri::command]
async fn reveal_in_folder(
    app: AppHandle,
    selection: Selection,
    operation_id: String,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        state
            .workspace()?
            .use_export(&selection, &operation_id, reveal_path)
    })
    .await
}

#[tauri::command]
async fn reveal_word_restore(
    app: AppHandle,
    selection: workspace::Selection,
    token: u32,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        let path = state.workspace()?.saved_word(&selection, token)?;
        reveal_path(&path)
    })
    .await
}

#[tauri::command]
async fn copy_file_to_clipboard(
    app: AppHandle,
    window: Window,
    selection: Selection,
    operation_id: String,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        state
            .workspace()?
            .use_export(&selection, &operation_id, |path| copy_path(&window, path))
    })
    .await
}

#[tauri::command]
async fn copy_text_to_clipboard(
    app: AppHandle,
    window: Window,
    selection: Selection,
    text: String,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        let restored = state.workspace()?.restore(&selection, &text)?;
        copy_text(&window, &restored.plain_text)
    })
    .await
}

#[cfg(windows)]
fn reveal_path(path: &Path) -> Result<(), Error> {
    tauri_plugin_opener::reveal_item_in_dir(shell_path(path)?).map_err(|_| Error::FolderUnavailable)
}

#[cfg(windows)]
fn shell_path(path: &Path) -> Result<&str, Error> {
    let path = path.to_str().ok_or(Error::InvalidSelection)?;
    Ok(path.strip_prefix(r"\\?\").unwrap_or(path))
}

#[cfg(windows)]
fn copy_path(window: &Window, path: &Path) -> Result<(), Error> {
    let path = shell_path(path)?;
    private_clipboard(window, || {
        clipboard_win::raw::set_file_list_with(&[path], clipboard_win::options::NoClear)
    })
}

#[cfg(windows)]
fn copy_text(window: &Window, text: &str) -> Result<(), Error> {
    if text.contains('\0') {
        return Err(Error::ClipboardFailed);
    }
    private_clipboard(window, || {
        clipboard_win::raw::set_string_with(text, clipboard_win::options::NoClear)
    })
}

#[cfg(windows)]
fn private_clipboard<E>(
    window: &Window,
    write: impl FnOnce() -> Result<(), E>,
) -> Result<(), Error> {
    use clipboard_win::{Clipboard, empty, raw::set_without_clear, register_format};
    let formats = [
        "ExcludeClipboardContentFromMonitorProcessing",
        "CanIncludeInClipboardHistory",
        "CanUploadToCloudClipboard",
    ]
    .map(register_format);
    let owner = window.hwnd().map_err(|_| Error::ClipboardFailed)?.0;
    let _clipboard =
        Clipboard::new_attempts_for(owner.cast(), 10).map_err(|_| Error::ClipboardFailed)?;
    empty().map_err(|_| Error::ClipboardFailed)?;
    for format in formats {
        let format = format.ok_or(Error::ClipboardFailed)?;
        set_without_clear(format.get(), &0u32.to_le_bytes()).map_err(|_| Error::ClipboardFailed)?;
    }
    write().map_err(|_| Error::ClipboardFailed)
}

#[cfg(not(windows))]
fn reveal_path(_: &Path) -> Result<(), Error> {
    Err(Error::FolderUnavailable)
}
#[cfg(not(windows))]
fn copy_path(_: &Window, _: &Path) -> Result<(), Error> {
    Err(Error::ClipboardFailed)
}
#[cfg(not(windows))]
fn copy_text(_: &Window, _: &str) -> Result<(), Error> {
    Err(Error::OperationUnavailable)
}

fn request_close(window: &Window) {
    let state = window.state::<State>();
    let Ok(operation) = state.start_exclusive() else {
        return;
    };
    let confirm = state
        .workspace
        .try_lock()
        .map(|workspace| workspace.needs_close_confirmation())
        .unwrap_or(true)
        || state
            .ocr
            .try_lock()
            .map(|session| session.is_some())
            .unwrap_or(true);
    #[cfg(feature = "audio")]
    let transcription = state
        .audio
        .try_lock()
        .map(|audio| audio.would_lose())
        .unwrap_or(true);
    #[cfg(not(feature = "audio"))]
    let transcription = false;
    let message = state.message_unsaved.load(Ordering::Acquire);
    if !confirm && !transcription && !message {
        let _ = window.destroy();
        return;
    }
    // Prevent new writes while the native confirmation is open.
    std::mem::forget(operation);
    let handle = window.clone();
    window.dialog()
        .message(if transcription {
            "Le travail en cours, dont la transcription non acceptée, sera perdu. Vos dossiers et vos exports enregistrés seront conservés."
        } else if confirm {
            "La revue du document en cours sera perdue. Vos dossiers et vos exports enregistrés seront conservés."
        } else {
            "Votre message n’est pas enregistré : il sera perdu."
        })
        .title("Fermer PseudoCraft ?")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom("Fermer".into(), "Rester".into()))
        .show(move |confirmed| {
            if confirmed {
                let _ = handle.destroy();
            }
            handle.state::<State>().operating.store(false, Ordering::Release);
        });
}

pub fn run() {
    if update::handed_over() {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(State::default())
        .setup(|app| {
            app.manage(update::Updates::start(
                &app.package_info().version.to_string(),
            ));
            let state = app.state::<State>();
            state.set_model_status(ModelStatus::Loading);
            state.set_ocr_status(ModelStatus::Loading);
            state.set_slanet_status(ModelStatus::Loading);
            let handle = app.handle().clone();
            let _models = async_runtime::spawn_blocking(move || {
                model_commands::initialize_models(handle);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_backend_info,
            get_model_status,
            theme::get_theme,
            theme::set_theme,
            update::service::get_update_status,
            update::service::check_for_update,
            update::service::start_update,
            update::service::cancel_update,
            update::service::set_update_check,
            model_commands::download_models,
            model_commands::set_model_preferences,
            model_commands::import_model_pack,
            model_commands::get_model_installation,
            model_commands::install_models,
            model_commands::cancel_model_installation,
            model_commands::import_models_folder,
            initialize_cases,
            create_case,
            open_case,
            rename_case,
            delete_case,
            case_history,
            reopen_case_mappings,
            suggest_mapping_alias,
            suggest_group_alias,
            confirm_candidate_group,
            confirm_draft_identity_group,
            import_document::pick_document,
            import_document::cancel_document_import,
            get_ocr_preview_page,
            close_ocr_preview,
            ocr_review::approve_ocr_review,
            get_txt_review,
            approve_txt_review,
            decide_txt_names,
            preview_hidden_passage,
            preview_left_value,
            advise_txt_review,
            llm_assistance::start_txt_assistance,
            llm_assistance::poll_txt_assistance,
            llm_assistance::cancel_txt_assistance,
            resume_txt_review,
            cancel_txt_review,
            save_txt_review_diagnostic,
            export_txt,
            verify_case_export,
            set_experimental_export_history_hidden,
            deanonymize_text,
            import_document::pick_word_restore,
            import_document::set_word_drop,
            import_document::open_held_word,
            import_document::save_word_restore,
            reveal_word_restore,
            reveal_in_folder,
            copy_file_to_clipboard,
            copy_text_to_clipboard,
            message::prepare_message,
            message::copy_message,
            message::set_message_unsaved,
            #[cfg(feature = "audio")]
            audio::audio_status,
            #[cfg(feature = "audio")]
            audio::audio_known_names,
            #[cfg(feature = "audio")]
            audio::start_audio_transcription,
            #[cfg(feature = "audio")]
            audio::audio_transcript,
            #[cfg(feature = "audio")]
            audio::prepare_listening,
            #[cfg(feature = "audio")]
            audio::play_audio,
            #[cfg(feature = "audio")]
            audio::stop_listening,
            #[cfg(feature = "audio")]
            audio::close_listening,
            #[cfg(feature = "audio")]
            audio::cancel_audio_transcription,
            #[cfg(feature = "audio")]
            audio::discard_audio,
            #[cfg(feature = "audio")]
            audio::accept_audio,
            #[cfg(feature = "audio")]
            audio::edit_transcript,
        ])
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
                    file_drop(window, paths.clone())
                }
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    request_close(window);
                }
                _ => {}
            }
        })
        .run(tauri::generate_context!())
        .expect("PseudoCraft ne peut pas démarrer");
}

#[cfg(test)]
mod window_rights;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_status_exposes_independent_startup_results() {
        let status = ModelsStatus {
            gliner: ModelStatus::Downloading {
                received: 10,
                total: 40,
            },
            ocr: ModelStatus::Failed {
                error: Error::OcrModelDownload,
            },
            orientation: ModelStatus::Idle,
            slanet: ModelStatus::Failed {
                error: Error::ModelMissing,
            },
            contextual: State::default().contextual_status(),
            cuda_compiled: cfg!(all(feature = "cuda", windows, target_arch = "x86_64")),
            accelerator_probe: cuda_driver::ProbeStatus::Checking,
            inference_devices: State::default().device_reports(),
            nemo_inference_device: anonym_core::inference::device::DeviceStatus::waiting(
                anonym_core::inference::device::DevicePreference::Cpu,
            ),
            nemo: ModelStatus::Idle,
            #[cfg(feature = "audio")]
            transcription: ModelStatus::Idle,
            installation: None,
        };
        let mut expected = serde_json::json!({
            "state": "downloading",
            "received": 10,
            "total": 40,
            "ocr": { "state": "failed", "error": "ocr_model_download" },
            "orientation": { "state": "idle" },
            "slanet": { "state": "failed", "error": "model_missing" },
            "cuda_compiled": cfg!(all(feature = "cuda", windows, target_arch = "x86_64")),
            "accelerator_probe": { "state": "checking" },
            "inference_devices": [
                {"requested":"cpu", "used":null, "fallback":null},
                {"requested":"cpu", "used":null, "fallback":null},
                {"requested":"cpu", "used":null, "fallback":null},
                {"requested":"cpu", "used":null, "fallback":null},
                {"requested":if cfg!(feature = "cuda") { "auto" } else { "cpu" }, "used":null, "fallback":null}
            ],
            "nemo": { "state": "idle" },
            "nemo_inference_device": {"requested":"cpu", "used":null, "fallback":null},
            "contextual": if cfg!(feature = "s2-portable") {
                serde_json::json!({
                    "contextual_enabled": false,
                    "augmentation_enabled": false,
                    "automatic_downloads": false,
                    "provision_orientation": false,
                    "provision_tables": false,
                    "inference_device": "cpu",
                    "detection_engine": "nemo",
                    "nemo_profile": "experimental_s2",
                    "nemo_llm": "qwen_2_5_1_5b",
                    "nemo_llm_enabled": false,
                    "qwen3_cache": {"state":"idle"},
                    "runtime_available": false,
                    "s2_portable": true,
                    "cache": {"state":"loading"}
                })
            } else {
                serde_json::json!({ "contextual_enabled": false, "augmentation_enabled": false, "automatic_downloads": false, "provision_orientation": false, "provision_tables": false, "inference_device": "auto", "detection_engine": "m8", "nemo_profile": "reference", "nemo_llm": "qwen_2_5_1_5b", "qwen3_cache": {"state":"idle"}, "runtime_available": cfg!(feature = "local-llm"), "cache": { "state": "loading" } })
            }
        });
        #[cfg(feature = "audio")]
        {
            expected["transcription"] = serde_json::json!({ "state": "idle" });
        }
        // The screen is always told which detector is used.
        expected["contextual"]["nemo_detector"] = if cfg!(feature = "names-dictionary") {
            "gliner25_c11_names"
        } else {
            "n0"
        }
        .into();
        #[cfg(feature = "names-dictionary")]
        {
            expected["contextual"]["namesDictionaryAvailable"] = true.into();
        }
        assert_eq!(serde_json::to_value(status).unwrap(), expected);
    }

    #[test]
    fn idle_model_and_exclusive_guard_gate_mutations_and_import() {
        let state = State::default();
        assert!(matches!(state.status(), ModelStatus::Idle));
        assert!(state.model.get().is_none());
        let guard = state.start_exclusive().unwrap();
        assert!(matches!(state.start_exclusive(), Err(Error::Busy)));
        assert!(matches!(
            state.workspace().unwrap().create("A"),
            Err(Error::StorageUnavailable)
        ));
        drop(guard);
        assert!(state.start_exclusive().is_ok());
        assert!(state.model.get().is_none());
    }

    #[test]
    fn maps_storage_failures_to_code_only_ipc_errors() {
        for (error, code) in [
            (StoreError::ProtectionUnavailable, "protection_unavailable"),
            (StoreError::ProtectionFailed, "protection_unavailable"),
            (StoreError::DecryptionFailed, "protected_data_unreadable"),
            (StoreError::UnsupportedSchema, "storage_schema"),
            (StoreError::Storage, "storage_unavailable"),
        ] {
            assert_eq!(serde_json::to_value(Error::from(error)).unwrap(), code);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn startup_never_falls_back_to_unprotected_storage() {
        let state = State::default();
        let mut workspace = state.workspace().unwrap();
        assert!(matches!(
            workspace.initialize(false),
            Err(Error::ProtectionUnavailable)
        ));
        assert!(matches!(
            workspace.create("A"),
            Err(Error::StorageUnavailable)
        ));
        assert!(matches!(state.status(), ModelStatus::Idle));
    }
}
