mod files;
mod model_cache;
mod workspace;

use anonym_core::{
    BackendInfo, BackendMode, DeanonymizeResult,
    inference::{InferenceError, direct::ProductionModel},
    txt::TxtError,
};
use anonym_service::{
    ExportError, PdfInspectionError, StoreError, TxtInspection, ocr_preview, pdf::Refusal,
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{AppHandle, Emitter, Manager, Window, WindowEvent, async_runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use workspace::{
    Approval, CaseView, DocumentView, RestoreTarget, Review, ReviewEdits, Selection, Startup,
    Workspace,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Error {
    UnsupportedFile,
    PdfImageContent,
    PdfEncrypted,
    PdfUnreliableText,
    PdfUnsupported,
    PdfInvalid,
    PdfLimit,
    PdfOcrPreviewAvailable,
    OcrAssetsMissing,
    OcrModelDownload,
    OcrModelInvalid,
    OcrModelCache,
    OcrPreviewFailed,
    InvalidSelection,
    CaseNotFound,
    RevisionNotFound,
    StorageUnavailable,
    StorageSchema,
    ProtectionUnavailable,
    ProtectedDataUnreadable,
    InvalidName,
    StaleRevision,
    StaleRestoreRevision,
    SourceChanged,
    DestinationOccupied,
    InterventionRequired,
    RecoveryRequired,
    ProcessingFailed,
    ClipboardFailed,
    FolderUnavailable,
    #[cfg(not(windows))]
    OperationUnavailable,
    ModelLoading,
    ModelMissing,
    ModelInvalid,
    ModelInitialization,
    ModelDownload,
    ModelCache,
    InferenceFailed,
    InputLimit,
    Busy,
    ReviewPending,
    ReviewExpired,
    InvalidReview,
    IdentifierReviewRequired,
    IdentityConflict,
    PseudonymCollision,
    NoSubstitutions,
    InvalidEncoding,
    Integrity,
    ReadFailed,
    FileTooLarge,
    TextTooLarge,
    LocalPathRequired,
    StaleSelection,
    ExportFailed,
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
            TxtError::ReviewRequired => Self::IdentifierReviewRequired,
            TxtError::IdentityConflict => Self::IdentityConflict,
            TxtError::PseudonymCollision => Self::PseudonymCollision,
            TxtError::StaleReport | TxtError::Integrity => Self::Integrity,
            TxtError::Inference(InferenceError::InputLimit) => Self::InputLimit,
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
}

#[derive(Default)]
struct State {
    model: OnceLock<Mutex<ProductionModel>>,
    gliner_cache: OnceLock<PathBuf>,
    model_status: Mutex<ModelStatus>,
    workspace: Mutex<Workspace>,
    operating: AtomicBool,
    ocr: Mutex<Option<OcrSession>>,
    ocr_status: Mutex<ModelStatus>,
}

struct OcrSession {
    selection: Selection,
    source: ocr_preview::Document,
    reader: ocr_preview::Reader,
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

    fn provision_gliner(&self) -> Result<(), Error> {
        let result = model_cache::prepare(|received, total| {
            self.set_model_status(ModelStatus::Downloading { received, total });
        });
        match result {
            Ok(cache) => {
                let _ = self.gliner_cache.set(cache);
                self.set_model_status(ModelStatus::Idle);
                Ok(())
            }
            Err(error) => {
                self.set_model_status(ModelStatus::Failed { error });
                Err(error)
            }
        }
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

    fn provision_ocr(&self) -> Result<(), Error> {
        let result = prepare_ocr_assets();
        self.set_ocr_status(match result {
            Ok(()) => ModelStatus::Ready,
            Err(error) => ModelStatus::Failed { error },
        });
        // The optional, pinned classifier must not disable base OCR for an
        // existing offline installation. Cache publication is atomic.
        if result.is_ok()
            && let Ok(cache) = model_cache::directory("ocr")
            && let Ok(_lock) = model_cache::lock(&cache)
        {
            let _ = ocr_preview::cache::prepare_orientation(&cache);
        }
        result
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

    fn detect_path(
        &self,
        selection: &Selection,
        inspection: TxtInspection,
        path: &Path,
    ) -> Result<Review, Error> {
        if self
            .ocr
            .lock()
            .map_err(|_| Error::ProcessingFailed)?
            .is_some()
        {
            return Err(Error::ReviewPending);
        }
        match self.status() {
            ModelStatus::Idle => self.prepare_model()?,
            ModelStatus::Failed { error } => return Err(error),
            ModelStatus::Loading | ModelStatus::Downloading { .. } => {
                return Err(Error::ModelLoading);
            }
            ModelStatus::Ready => {}
        }
        let model = self.model.get().ok_or(Error::ModelLoading)?;
        let revision = inspection.revision_id().to_owned();
        let draft = {
            let mut model = model.lock().map_err(|_| Error::InferenceFailed)?;
            inspection
                .inspect_document(path, &mut *model)
                .map_err(Error::from)
        };
        let draft = match draft {
            Err(
                Error::PdfInvalid
                | Error::PdfUnsupported
                | Error::PdfImageContent
                | Error::PdfUnreliableText,
            ) if binary_assets().ok().is_some_and(|assets| {
                ocr_preview::Document::open_desktop(path, &assets).is_ok()
            }) =>
            {
                return Err(Error::PdfOcrPreviewAvailable);
            }
            other => other?,
        };
        self.workspace()?.begin(selection, revision, draft)
    }
}

fn prepare_ocr_assets() -> Result<(), Error> {
    let cache = model_cache::directory("ocr").map_err(|_| Error::OcrModelCache)?;
    let _lock = model_cache::lock(&cache).map_err(|_| Error::OcrModelCache)?;
    let legacy = binary_assets().ok().map(|assets| assets.join("ocr"));
    ocr_preview::cache::prepare(&cache, legacy.as_deref()).map_err(|error| match error {
        ocr_preview::cache::Error::Download => Error::OcrModelDownload,
        ocr_preview::cache::Error::Integrity => Error::OcrModelInvalid,
        ocr_preview::cache::Error::Local => Error::OcrModelCache,
    })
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
async fn retry_model(app: AppHandle) -> Result<(), Error> {
    exclusive(app, |state| {
        let gliner = if matches!(state.status(), ModelStatus::Failed { .. }) {
            let reload = state.gliner_cache.get().is_some();
            state.set_model_status(ModelStatus::Loading);
            state.provision_gliner().and_then(|()| {
                if reload {
                    state.prepare_model()
                } else {
                    Ok(())
                }
            })
        } else {
            Ok(())
        };
        let ocr = if matches!(state.ocr_status(), ModelStatus::Failed { .. }) {
            state.set_ocr_status(ModelStatus::Loading);
            state.provision_ocr()
        } else {
            Ok(())
        };
        gliner.and(ocr)
    })
    .await
}

#[tauri::command]
async fn initialize_cases(app: AppHandle, recover: bool) -> Result<Startup, Error> {
    exclusive(app, move |state| state.workspace()?.initialize(recover)).await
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
        state.workspace()?.delete(&case_id)
    })
    .await
}

#[tauri::command]
async fn case_history(app: AppHandle, selection: Selection) -> Result<CaseView, Error> {
    worker(app, move |state| state.workspace()?.snapshot(&selection)).await
}

#[tauri::command]
async fn pick_ocr_preview(
    app: AppHandle,
    window: Window,
    selection: Selection,
) -> Result<Option<ocr_preview::Page>, Error> {
    let handle = app.clone();
    exclusive(app, move |state| {
        let cache = state.ocr_cache()?;
        // Respect case scope and do not interrupt a pseudonymization review.
        let _ = state.workspace()?.import_revision(&selection)?;
        let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
        current.take();
        let Some(file) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choisir un PDF pour l’aperçu OCR")
            .add_filter("PDF", &["pdf"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = file.into_path().map_err(|_| Error::InvalidSelection)?;
        let assets = binary_assets()?;
        let mut source = ocr_preview::Document::open_desktop(&path, &assets)?;
        let runtime = runtime_path(&assets);
        files::validate_local(&runtime, false).map_err(|_| Error::OcrAssetsMissing)?;
        if cfg!(windows) {
            files::validate_local(&assets.join("onnxruntime_providers_shared.dll"), false)
                .map_err(|_| Error::OcrAssetsMissing)?;
        }
        let mut reader = ocr_preview::Reader::load(&cache, &runtime).map_err(|error| {
            if matches!(
                error,
                ocr_preview::Error::MissingAssets | ocr_preview::Error::BadAssets
            ) {
                state.set_ocr_status(ModelStatus::Failed {
                    error: Error::OcrModelInvalid,
                });
                Error::OcrModelInvalid
            } else {
                error.into()
            }
        })?;
        let page = source.preview(&mut reader, 0)?;
        *current = Some(OcrSession {
            selection,
            source,
            reader,
        });
        Ok(Some(page))
    })
    .await
}

#[tauri::command]
async fn get_ocr_preview_page(
    app: AppHandle,
    selection: Selection,
    page: usize,
    rotation: Option<u16>,
) -> Result<ocr_preview::Page, Error> {
    exclusive(app, move |state| {
        let _ = state.workspace()?.import_revision(&selection)?;
        let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
        let session = current
            .as_mut()
            .filter(|s| s.selection == selection)
            .ok_or(Error::ReviewExpired)?;
        let rotation = rotation
            .map(ocr_preview::orientation::QuarterTurn::try_from)
            .transpose()
            .map_err(|_| Error::InvalidSelection)?;
        Ok(session
            .source
            .preview_with_rotation(&mut session.reader, page, rotation)?)
    })
    .await
}

#[tauri::command]
async fn close_ocr_preview(app: AppHandle, selection: Selection) -> Result<(), Error> {
    exclusive(app, move |state| {
        let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
        if current.as_ref().is_some_and(|s| s.selection == selection) {
            current.take();
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn pick_txt_review(
    app: AppHandle,
    window: Window,
    selection: Selection,
) -> Result<Option<Review>, Error> {
    let handle = app.clone();
    exclusive(app, move |state| {
        let revision = state.workspace()?.import_revision(&selection)?;
        let Some(file) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choisir un fichier TXT ou PDF")
            .add_filter("TXT UTF-8 et PDF", &["txt", "pdf"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = file.into_path().map_err(|_| Error::InvalidSelection)?;
        state.detect_path(&selection, revision, &path).map(Some)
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
async fn approve_txt_review(
    app: AppHandle,
    selection: Selection,
    token: String,
    edits: ReviewEdits,
) -> Result<Approval, Error> {
    exclusive(app, move |state| {
        state.workspace()?.approve_review(&selection, &token, edits)
    })
    .await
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
    target: RestoreTarget,
    text: String,
) -> Result<DeanonymizeResult, Error> {
    worker(app, move |state| {
        state.workspace()?.restore(&selection, &target, &text)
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
        let directory = state.workspace()?.export_directory(&selection, &token)?;
        let Some(folder) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choisir le dossier de destination du TXT")
            .set_directory(directory)
            .blocking_pick_folder()
        else {
            return Ok(None);
        };
        let directory = folder.into_path().map_err(|_| Error::InvalidSelection)?;
        state
            .workspace()?
            .export(&selection, &token, &directory, &filename)
            .map(Some)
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
    target: RestoreTarget,
    text: String,
) -> Result<(), Error> {
    exclusive(app, move |state| {
        let restored = state.workspace()?.restore(&selection, &target, &text)?;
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

#[derive(Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum DropEvent {
    Started {
        selection: Selection,
    },
    Finished {
        selection: Selection,
        result: Result<String, Error>,
    },
}

fn file_drop(window: &Window, paths: Vec<PathBuf>) {
    let state = window.state::<State>();
    if state.operating.load(Ordering::Acquire) {
        return;
    }
    let Ok(selection) = state
        .workspace
        .try_lock()
        .map_err(|_| Error::Busy)
        .and_then(|workspace| workspace.active())
    else {
        return;
    };
    let window = window.clone();
    async_runtime::spawn(async move {
        let handle = window.clone();
        let _ = exclusive(window.app_handle().clone(), move |state| {
            let result = (|| {
                let [path] = paths.as_slice() else {
                    return Err(Error::InvalidSelection);
                };
                let revision = state.workspace()?.import_revision(&selection)?;
                let _ = handle.emit(
                    "txt-file-dropped",
                    DropEvent::Started {
                        selection: selection.clone(),
                    },
                );
                state
                    .detect_path(&selection, revision, path)
                    .map(|review| review.token)
            })();
            // The operation guard stays held until the worker returns. The event is emitted afterward.
            Ok((selection, result))
        })
        .await
        .map(|(selection, result)| {
            let _ = window.emit(
                "txt-file-dropped",
                DropEvent::Finished { selection, result },
            );
        });
    });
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
        .unwrap_or(true);
    if !confirm {
        let _ = window.destroy();
        return;
    }
    // Prevent new writes while the native confirmation is open.
    std::mem::forget(operation);
    let handle = window.clone();
    window.dialog()
        .message("La revue du document en cours sera perdue. Vos dossiers et vos exports enregistrés seront conservés.")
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
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(State::default())
        .setup(|app| {
            let state = app.state::<State>();
            state.set_model_status(ModelStatus::Loading);
            state.set_ocr_status(ModelStatus::Loading);
            let handle = app.handle().clone();
            let _gliner = async_runtime::spawn_blocking(move || {
                let _ = handle.state::<State>().provision_gliner();
            });
            let handle = app.handle().clone();
            let _ocr = async_runtime::spawn_blocking(move || {
                let _ = handle.state::<State>().provision_ocr();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_backend_info,
            get_model_status,
            retry_model,
            initialize_cases,
            create_case,
            open_case,
            rename_case,
            delete_case,
            case_history,
            pick_txt_review,
            pick_ocr_preview,
            get_ocr_preview_page,
            close_ocr_preview,
            get_txt_review,
            approve_txt_review,
            resume_txt_review,
            cancel_txt_review,
            export_txt,
            verify_case_export,
            deanonymize_text,
            reveal_in_folder,
            copy_file_to_clipboard,
            copy_text_to_clipboard,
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
        };
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({
                "state": "downloading",
                "received": 10,
                "total": 40,
                "ocr": { "state": "failed", "error": "ocr_model_download" }
            })
        );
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
