mod files;
mod workspace;

use anonym_core::{
    BackendInfo, BackendMode, DeanonymizeResult,
    inference::{InferenceError, direct::ProductionModel},
    txt::TxtError,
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
use workspace::{Draft, Review, ReviewEdits, SessionView, Workspace};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Error {
    UnsupportedFile,
    InvalidSelection,
    SessionNotFound,
    ProcessingFailed,
    ClipboardFailed,
    FolderUnavailable,
    #[cfg(not(windows))]
    OperationUnavailable,
    ModelLoading,
    ModelMissing,
    ModelInvalid,
    ModelInitialization,
    InferenceFailed,
    InputLimit,
    Busy,
    ReviewPending,
    ReviewExpired,
    InvalidReview,
    NoSubstitutions,
    InvalidEncoding,
    Integrity,
    ReadFailed,
    FileTooLarge,
    TextTooLarge,
    LocalPathRequired,
    StaleSelection,
    ExportFailed,
    DestinationExists,
    OriginalDestination,
    NotExported,
    ArtifactChanged,
}

impl From<TxtError> for Error {
    fn from(error: TxtError) -> Self {
        match error {
            TxtError::InvalidEncoding => Self::InvalidEncoding,
            TxtError::InvalidSpan => Self::InvalidReview,
            TxtError::StaleReport | TxtError::Integrity => Self::Integrity,
            TxtError::Inference(InferenceError::InputLimit) => Self::InputLimit,
            TxtError::Inference(_) => Self::InferenceFailed,
            _ => Self::ProcessingFailed,
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum ModelStatus {
    Loading,
    Ready,
    Failed { error: Error },
}

#[derive(Default)]
struct State {
    model: OnceLock<Result<Mutex<ProductionModel>, Error>>,
    workspace: Mutex<Workspace>,
    importing: AtomicBool,
    closing: AtomicBool,
}

impl State {
    fn status(&self) -> ModelStatus {
        match self.model.get() {
            None => ModelStatus::Loading,
            Some(Ok(_)) => ModelStatus::Ready,
            Some(Err(error)) => ModelStatus::Failed { error: *error },
        }
    }

    fn initialize(&self, assets: &Path) {
        self.model.get_or_init(|| {
            let runtime = if cfg!(windows) {
                "onnxruntime.dll"
            } else {
                "libonnxruntime.so.1.24.3"
            };
            // Reject network and reparse paths before opening any inference resources.
            let mut files = vec!["model.onnx", "tokenizer.json", runtime];
            if cfg!(windows) {
                files.push("onnxruntime_providers_shared.dll");
            }
            for name in files {
                match files::validate_local(&assets.join(name), false) {
                    Ok(()) | Err(Error::ReadFailed) => {} // the model loader classifies missing files
                    Err(_) => return Err(Error::ModelInvalid),
                }
            }
            std::panic::catch_unwind(|| ProductionModel::load(assets, &assets.join(runtime)))
                .map_err(|_| Error::ModelInitialization)?
                .map(Mutex::new)
                .map_err(|error| match error {
                    InferenceError::MissingAsset => Error::ModelMissing,
                    InferenceError::InvalidAsset => Error::ModelInvalid,
                    _ => Error::ModelInitialization,
                })
        });
    }

    fn workspace(&self) -> Result<MutexGuard<'_, Workspace>, Error> {
        self.workspace.lock().map_err(|_| Error::ProcessingFailed)
    }

    fn start_import(&self) -> Result<Import<'_>, Error> {
        match self.status() {
            ModelStatus::Loading => return Err(Error::ModelLoading),
            ModelStatus::Failed { error } => return Err(error),
            ModelStatus::Ready => {}
        }
        self.start_exclusive()
    }

    fn start_exclusive(&self) -> Result<Import<'_>, Error> {
        if self.importing.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        let guard = Import(&self.importing);
        self.workspace()?.ensure_available()?;
        Ok(guard)
    }

    fn detect_path(&self, path: &Path) -> Result<String, Error> {
        let Some(Ok(model)) = self.model.get() else {
            return Err(Error::ModelLoading);
        };
        let draft = {
            let mut model = model.lock().map_err(|_| Error::InferenceFailed)?;
            Draft::detect(path, &mut *model)?
        };
        self.workspace()?.begin(draft)
    }
}

struct Import<'a>(&'a AtomicBool);
impl Drop for Import<'_> {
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
fn get_model_status(state: tauri::State<'_, State>) -> ModelStatus {
    state.status()
}

#[tauri::command]
async fn list_sessions(app: AppHandle) -> Result<Vec<SessionView>, Error> {
    worker(app, |state| Ok(state.workspace()?.sessions())).await
}

#[tauri::command]
async fn pick_txt_review(app: AppHandle) -> Result<Option<String>, Error> {
    let handle = app.clone();
    worker(app, move |state| {
        let _import = state.start_import()?;
        let Some(selection) = handle
            .dialog()
            .file()
            .set_title("Choisir un fichier TXT")
            .add_filter("Texte UTF-8", &["txt"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = selection.into_path().map_err(|_| Error::InvalidSelection)?;
        state.detect_path(&path).map(Some)
    })
    .await
}

#[tauri::command]
async fn get_txt_review(app: AppHandle, token: Option<String>) -> Result<Option<Review>, Error> {
    worker(app, move |state| {
        state.workspace()?.review(token.as_deref())
    })
    .await
}

#[tauri::command]
async fn approve_txt_review(
    app: AppHandle,
    token: String,
    edits: ReviewEdits,
) -> Result<SessionView, Error> {
    worker(app, move |state| state.workspace()?.approve(&token, edits)).await
}

#[tauri::command]
async fn cancel_txt_review(app: AppHandle, token: String) -> Result<(), Error> {
    worker(app, move |state| state.workspace()?.cancel(&token)).await
}

#[tauri::command]
async fn select_txt_session(app: AppHandle, session_id: Option<String>) -> Result<u32, Error> {
    worker(app, move |state| state.workspace()?.select(session_id)).await
}

#[tauri::command]
async fn delete_session(app: AppHandle, session_id: String) -> Result<(), Error> {
    worker(app, move |state| state.workspace()?.delete(&session_id)).await
}

#[tauri::command]
async fn deanonymize_text(
    app: AppHandle,
    session_id: String,
    selection: u32,
    text: String,
) -> Result<DeanonymizeResult, Error> {
    worker(app, move |state| {
        state.workspace()?.restore(&session_id, selection, &text)
    })
    .await
}

#[tauri::command]
async fn export_txt(
    app: AppHandle,
    session_id: String,
    selection: u32,
) -> Result<Option<SessionView>, Error> {
    let handle = app.clone();
    worker(app, move |state| {
        let _operation = state.start_exclusive()?;
        let filename = state.workspace()?.export_name(&session_id, selection)?;
        let Some(destination) = handle
            .dialog()
            .file()
            .set_title("Exporter le TXT pseudonymisé")
            .set_file_name(filename)
            .add_filter("Texte UTF-8", &["txt"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = destination
            .into_path()
            .map_err(|_| Error::InvalidSelection)?;
        let _operation = state.start_exclusive()?;
        state
            .workspace()?
            .export(&session_id, selection, &path)
            .map(Some)
    })
    .await
}

#[tauri::command]
async fn reveal_in_folder(app: AppHandle, session_id: String, selection: u32) -> Result<(), Error> {
    worker(app, move |state| {
        let _operation = state.start_exclusive()?;
        state
            .workspace()?
            .use_export(&session_id, selection, reveal_path)
    })
    .await
}

#[tauri::command]
async fn copy_file_to_clipboard(
    app: AppHandle,
    window: Window,
    session_id: String,
    selection: u32,
) -> Result<(), Error> {
    worker(app, move |state| {
        let _operation = state.start_exclusive()?;
        state
            .workspace()?
            .use_export(&session_id, selection, |path| copy_path(&window, path))
    })
    .await
}

#[tauri::command]
async fn copy_text_to_clipboard(
    app: AppHandle,
    window: Window,
    session_id: String,
    selection: u32,
    text: String,
) -> Result<(), Error> {
    worker(app, move |state| {
        let _operation = state.start_exclusive()?;
        let workspace = state.workspace()?;
        workspace.ensure_available()?;
        let restored = workspace.restore(&session_id, selection, &text)?;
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
    Started,
    Finished { result: Result<String, Error> },
}

fn file_drop(window: &Window, paths: Vec<PathBuf>) {
    let _ = window.emit("txt-file-dropped", DropEvent::Started);
    let window = window.clone();
    async_runtime::spawn(async move {
        let result = worker(window.app_handle().clone(), move |state| {
            let _import = state.start_import()?;
            let [path] = paths.as_slice() else {
                return Err(Error::InvalidSelection);
            };
            state.detect_path(path)
        })
        .await;
        let _ = window.emit("txt-file-dropped", DropEvent::Finished { result });
    });
}

fn request_close(window: &Window) {
    let app = window.app_handle().clone();
    let window = window.clone();
    if app.state::<State>().closing.swap(true, Ordering::AcqRel) {
        return;
    }
    async_runtime::spawn(async move {
        let confirm = worker(app.clone(), |state| {
            Ok(state.importing.load(Ordering::Acquire)
                || state.workspace()?.needs_close_confirmation())
        })
        .await
        .unwrap_or(true);
        if !confirm {
            let _ = window.destroy();
            return;
        }
        app.dialog()
            .message("La fermeture supprime définitivement l’accès aux dictionnaires en mémoire. Les fichiers TXT déjà exportés seront conservés.")
            .title("Fermer PseudoCraft ?")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom("Fermer".into(), "Rester".into()))
            .show(move |confirmed| {
                if confirmed {
                    let _ = window.destroy();
                } else {
                    window.state::<State>().closing.store(false, Ordering::Release);
                }
            });
    });
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(State::default())
        .setup(|app| {
            let app = app.handle().clone();
            async_runtime::spawn_blocking(move || {
                let state = app.state::<State>();
                match std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|dir| dir.join("assets")))
                {
                    Some(assets) => state.initialize(&assets),
                    None => {
                        let _ = state.model.set(Err(Error::ModelMissing));
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_backend_info,
            get_model_status,
            list_sessions,
            pick_txt_review,
            get_txt_review,
            approve_txt_review,
            cancel_txt_review,
            select_txt_session,
            delete_session,
            export_txt,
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
    #[ignore = "requires an assembled experimental assets directory"]
    fn pinned_model_detects_reviews_exports_and_restores_a_real_txt() {
        let assets = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ASSETS_TEST").unwrap());
        let state = State::default();
        state.initialize(&assets);
        assert!(matches!(state.status(), ModelStatus::Ready));
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("synthetic.txt");
        let output = root.path().join("protected.txt");
        let input =
            "Mme Élise d’Aubrecourt a écrit à Mme Zoé Vandel.\r\nContact : test@bureau.invalid.";
        std::fs::write(&original, input.as_bytes()).unwrap();
        let token = {
            let _operation = state.start_import().unwrap();
            assert!(matches!(state.start_import(), Err(Error::Busy)));
            state.detect_path(&original).unwrap()
        };
        assert!(matches!(state.start_import(), Err(Error::ReviewPending)));
        let mut workspace = state.workspace().unwrap();
        let report = workspace.review(Some(&token)).unwrap().unwrap();
        let edits = workspace::ReviewEdits::unmodified(&report);
        workspace.approve(&token, edits).unwrap();
        let selection = workspace.select(Some(token.clone())).unwrap();
        workspace.export(&token, selection, &output).unwrap();
        let text = std::fs::read_to_string(&output).unwrap();
        assert!(!text.contains("test@bureau.invalid"));
        assert_eq!(
            workspace
                .restore(&token, selection, &text)
                .unwrap()
                .plain_text,
            input
        );
        assert_eq!(std::fs::read_to_string(original).unwrap(), input);
    }

    #[test]
    fn experimental_startup_is_empty_and_missing_assets_stay_failed() {
        let state = State::default();
        assert!(matches!(
            get_backend_info().mode,
            BackendMode::NativeExperimental
        ));
        assert!(state.workspace().unwrap().sessions().is_empty());
        assert!(matches!(state.status(), ModelStatus::Loading));
        assert!(matches!(state.start_import(), Err(Error::ModelLoading)));
        let root = tempfile::tempdir().unwrap();
        state.initialize(root.path());
        assert!(matches!(
            state.status(),
            ModelStatus::Failed {
                error: Error::ModelMissing
            }
        ));
        assert!(matches!(state.start_import(), Err(Error::ModelMissing)));
        std::fs::write(root.path().join("model.onnx"), b"corrupt").unwrap();
        state.initialize(root.path());
        assert!(matches!(
            state.status(),
            ModelStatus::Failed {
                error: Error::ModelMissing
            }
        ));
        let fresh = State::default();
        fresh.initialize(root.path());
        assert!(matches!(
            fresh.status(),
            ModelStatus::Failed {
                error: Error::ModelInvalid
            }
        ));
    }
}
