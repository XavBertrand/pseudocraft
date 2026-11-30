mod files;
mod model_cache;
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
    ModelDownload,
    ModelCache,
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
    DestinationChanged,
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

#[derive(Clone, Copy, Default, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum ModelStatus {
    #[default]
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

#[derive(Default)]
struct State {
    model: OnceLock<Mutex<ProductionModel>>,
    model_status: Mutex<ModelStatus>,
    workspace: Mutex<Workspace>,
    operating: AtomicBool,
    closing: AtomicBool,
}

impl State {
    fn status(&self) -> ModelStatus {
        *self.model_status.lock().expect("model status mutex")
    }

    fn set_model_status(&self, status: ModelStatus) {
        *self.model_status.lock().expect("model status mutex") = status;
    }

    fn begin_retry(&self) -> bool {
        let mut status = self.model_status.lock().expect("model status mutex");
        if !matches!(*status, ModelStatus::Failed { .. }) {
            return false;
        }
        *status = ModelStatus::Loading;
        true
    }

    fn initialize(&self, load: impl FnOnce() -> Result<ProductionModel, Error>) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(load))
            .map_err(|_| Error::ModelInitialization)
            .and_then(|result| result);
        match result {
            Ok(model) => {
                let _ = self.model.set(Mutex::new(model));
                self.set_model_status(ModelStatus::Ready);
            }
            Err(error) => self.set_model_status(ModelStatus::Failed { error }),
        }
    }

    fn workspace(&self) -> Result<MutexGuard<'_, Workspace>, Error> {
        self.workspace.lock().map_err(|_| Error::ProcessingFailed)
    }

    fn start_import(&self) -> Result<Operation<'_>, Error> {
        match self.status() {
            ModelStatus::Loading | ModelStatus::Downloading { .. } => {
                return Err(Error::ModelLoading);
            }
            ModelStatus::Failed { error } => return Err(error),
            ModelStatus::Ready => {}
        }
        self.start_exclusive()
    }

    fn start_exclusive(&self) -> Result<Operation<'_>, Error> {
        if self.operating.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        let guard = Operation(&self.operating);
        self.workspace()?.ensure_available()?;
        Ok(guard)
    }

    fn detect_path(&self, path: &Path) -> Result<String, Error> {
        let Some(model) = self.model.get() else {
            return Err(Error::ModelLoading);
        };
        let draft = {
            let mut model = model.lock().map_err(|_| Error::InferenceFailed)?;
            Draft::detect(path, &mut *model)?
        };
        self.workspace()?.begin(draft)
    }

    fn export_with_destination(
        &self,
        session_id: &str,
        selection: u32,
        choose_destination: impl FnOnce(PathBuf, String) -> Result<Option<PathBuf>, Error>,
        confirm_replacement: impl FnOnce() -> bool,
    ) -> Result<Option<SessionView>, Error> {
        let _operation = self.start_exclusive()?;
        let (directory, filename) = self.workspace()?.export_proposal(session_id, selection)?;
        let Some(path) = choose_destination(directory, filename)? else {
            return Ok(None);
        };
        let destination = self
            .workspace()?
            .export_destination(session_id, selection, &path)?;
        if destination.exists() && !confirm_replacement() {
            return Ok(None);
        }
        self.workspace()?
            .export(session_id, selection, destination)
            .map(Some)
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

fn runtime_path(assets: &Path) -> PathBuf {
    assets.join(if cfg!(windows) {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so.1.24.3"
    })
}

fn load_model(cache: &Path, assets: &Path) -> Result<ProductionModel, Error> {
    ProductionModel::load(cache, &runtime_path(assets)).map_err(|error| match error {
        InferenceError::MissingAsset => Error::ModelMissing,
        InferenceError::InvalidAsset => Error::ModelInvalid,
        _ => Error::ModelInitialization,
    })
}

fn start_model(app: AppHandle) {
    async_runtime::spawn_blocking(move || {
        let state = app.state::<State>();
        state.initialize(|| {
            let assets = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|directory| directory.join("assets")))
                .ok_or(Error::ModelMissing)?;
            let mut runtime_files = vec![runtime_path(&assets)];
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
            let cache = model_cache::prepare(|received, total| {
                state.set_model_status(ModelStatus::Downloading { received, total });
            })?;
            state.set_model_status(ModelStatus::Loading);
            load_model(&cache, &assets)
        });
    });
}

#[tauri::command]
fn retry_model(app: AppHandle) {
    if app.state::<State>().begin_retry() {
        start_model(app);
    }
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
    worker(app, move |state| {
        let _operation = state.start_exclusive()?;
        state.workspace()?.delete(&session_id)
    })
    .await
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
    window: Window,
    session_id: String,
    selection: u32,
) -> Result<Option<SessionView>, Error> {
    let handle = app.clone();
    worker(app, move |state| {
        state.export_with_destination(&session_id, selection, |directory, filename| {
            handle
                .dialog()
                .file()
                .set_parent(&window)
                .set_title("Exporter le TXT pseudonymisé")
                .set_directory(directory)
                .set_file_name(filename)
                .add_filter("Texte UTF-8", &["txt"])
                .blocking_save_file()
                .map(|destination| destination.into_path().map_err(|_| Error::InvalidSelection))
                .transpose()
        }, || {
            handle.dialog()
                .message("Le fichier TXT de destination existe déjà. Son contenu sera écrasé par le texte pseudonymisé.")
                .title("Remplacer le fichier TXT ?")
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom("Remplacer".into(), "Annuler".into()))
                .blocking_show()
        })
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
            Ok(state.operating.load(Ordering::Acquire)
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
            start_model(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_backend_info,
            get_model_status,
            retry_model,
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
    use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceInput};
    use std::fs;

    struct Fixture;

    impl InferenceEngine for Fixture {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(vec![])
        }
    }

    fn approve_fixture(state: &State, input: &Path) -> (String, u32) {
        let draft = Draft::detect(input, &mut Fixture).unwrap();
        let mut workspace = state.workspace().unwrap();
        let id = workspace.begin(draft).unwrap();
        workspace.approve(&id, ReviewEdits::default()).unwrap();
        let selection = workspace.select(Some(id.clone())).unwrap();
        (id, selection)
    }

    #[test]
    fn export_uses_one_guard_and_retries_after_cancel_and_error() {
        let state = State::default();
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Dossier Éloïse.v2.TXT");
        let original = b"Contact : premier@bureau.invalid.\r\n";
        fs::write(&source, original).unwrap();
        let (id, selection) = approve_fixture(&state, &source);
        let output = root.path().join("Dossier Éloïse.v2.anon.txt");

        let cancelled = state.export_with_destination(
            &id,
            selection,
            |directory, name| {
                assert_eq!(directory, root.path().canonicalize().unwrap());
                assert_eq!(name, "Dossier Éloïse.v2.anon.txt");
                assert!(matches!(state.start_exclusive(), Err(Error::Busy)));
                Ok(None)
            },
            || panic!("cancelled picker must not ask about replacement"),
        );
        assert!(matches!(cancelled, Ok(None)));
        assert!(!output.exists());
        assert!(matches!(
            state
                .workspace()
                .unwrap()
                .use_export(&id, selection, |_| Ok(())),
            Err(Error::NotExported)
        ));
        assert!(matches!(
            state.export_with_destination(
                &id,
                selection,
                |_, _| Ok(Some(source.clone())),
                || panic!("cannot replace the source")
            ),
            Err(Error::OriginalDestination)
        ));
        assert!(matches!(
            state.export_with_destination(
                &id,
                selection,
                |directory, name| Ok(Some(directory.join(name))),
                || panic!("new destination needs no confirmation")
            ),
            Ok(Some(_))
        ));
        let pseudonymized = fs::read_to_string(&output).unwrap();
        assert!(!pseudonymized.contains("premier@bureau.invalid"));
        assert_eq!(
            state
                .workspace()
                .unwrap()
                .restore(&id, selection, &pseudonymized)
                .unwrap()
                .plain_text
                .as_bytes(),
            original
        );
        assert_eq!(fs::read(&source).unwrap(), original);

        {
            let _operation = state.start_exclusive().unwrap();
            state.workspace().unwrap().delete(&id).unwrap();
        }
        let other_source = root.path().join("Second.txt");
        fs::write(&other_source, "Contact : second@autre.invalid.").unwrap();
        let (other, current) = approve_fixture(&state, &other_source);
        assert_ne!(id, other);
        let workspace = state.workspace().unwrap();
        assert!(matches!(
            workspace.restore(&id, selection, &pseudonymized),
            Err(Error::StaleSelection)
        ));
        assert_eq!(
            workspace
                .restore(&other, current, &pseudonymized)
                .unwrap()
                .restored_count,
            0
        );
        assert!(output.exists());
    }

    #[test]
    fn existing_txt_requires_confirmation_and_source_aliases_stay_protected() {
        let state = State::default();
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.txt");
        let other_source = root.path().join("other.txt");
        let output = root.path().join("existing.txt");
        let alias = root.path().join("alias.txt");
        fs::write(&source, b"Contact : premier@bureau.invalid.").unwrap();
        fs::write(&other_source, b"Contact : second@autre.invalid.").unwrap();
        fs::hard_link(&source, &alias).unwrap();
        fs::write(&output, b"Unrelated existing TXT").unwrap();
        approve_fixture(&state, &other_source);
        let (id, selection) = approve_fixture(&state, &source);
        let export = |confirm: fn() -> bool| {
            state.export_with_destination(&id, selection, |_, _| Ok(Some(output.clone())), confirm)
        };
        assert!(matches!(export(|| false), Ok(None)));
        assert_eq!(fs::read(&output).unwrap(), b"Unrelated existing TXT");
        for path in [&source, &alias, &other_source] {
            assert!(matches!(
                state.export_with_destination(
                    &id,
                    selection,
                    |_, _| Ok(Some(path.clone())),
                    || panic!("originals cannot be offered for replacement")
                ),
                Err(Error::OriginalDestination)
            ));
        }
        assert!(matches!(
            state.export_with_destination(
                &id,
                selection,
                |_, _| Ok(Some(output.clone())),
                || {
                    fs::write(&output, b"Changed while waiting").unwrap();
                    true
                }
            ),
            Err(Error::DestinationChanged)
        ));
        assert_eq!(fs::read(&output).unwrap(), b"Changed while waiting");
        assert!(matches!(export(|| true), Ok(Some(_))));
        let result = fs::read_to_string(&output).unwrap();
        assert!(!result.contains("premier@bureau.invalid"));
        let workspace = state.workspace().unwrap();
        workspace.use_export(&id, selection, |_| Ok(())).unwrap();
        assert_eq!(
            workspace
                .restore(&id, selection, &result)
                .unwrap()
                .plain_text,
            "Contact : premier@bureau.invalid."
        );
        assert_eq!(
            fs::read(&source).unwrap(),
            b"Contact : premier@bureau.invalid."
        );
        assert_eq!(
            fs::read(&alias).unwrap(),
            b"Contact : premier@bureau.invalid."
        );
        assert_eq!(
            fs::read(&other_source).unwrap(),
            b"Contact : second@autre.invalid."
        );
    }

    #[test]
    fn export_revalidates_selection_after_save_as() {
        let state = State::default();
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("synthetic.txt");
        fs::write(&source, "Contact : test@bureau.invalid.").unwrap();
        let (id, selection) = approve_fixture(&state, &source);
        let output = root.path().join("synthetic.anon.txt");
        assert!(matches!(
            state.export_with_destination(
                &id,
                selection,
                |_, _| {
                    state.workspace()?.select(None)?;
                    Ok(Some(output.clone()))
                },
                || panic!("stale selection cannot confirm replacement")
            ),
            Err(Error::StaleSelection)
        ));
        assert!(!output.exists());
        assert!(state.start_exclusive().is_ok());
    }

    #[test]
    #[ignore = "requires an assembled experimental assets directory"]
    fn pinned_model_detects_reviews_exports_and_restores_a_real_txt() {
        let assets = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ASSETS_TEST").unwrap());
        let state = State::default();
        state.initialize(|| load_model(&assets, &assets));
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
        let selection = {
            let mut workspace = state.workspace().unwrap();
            let report = workspace.review(Some(&token)).unwrap().unwrap();
            let edits = workspace::ReviewEdits::unmodified(&report);
            workspace.approve(&token, edits).unwrap();
            workspace.select(Some(token.clone())).unwrap()
        };
        assert!(matches!(
            state.export_with_destination(
                &token,
                selection,
                |_, _| Ok(Some(output.clone())),
                || panic!("new destination needs no confirmation")
            ),
            Ok(Some(_))
        ));
        let text = std::fs::read_to_string(&output).unwrap();
        assert!(!text.contains("test@bureau.invalid"));
        assert_eq!(
            state
                .workspace()
                .unwrap()
                .restore(&token, selection, &text)
                .unwrap()
                .plain_text,
            input
        );
        assert_eq!(std::fs::read_to_string(original).unwrap(), input);
    }

    #[test]
    fn experimental_startup_blocks_import_and_retry_only_starts_after_failure() {
        let state = State::default();
        assert!(matches!(
            get_backend_info().mode,
            BackendMode::NativeExperimental
        ));
        assert!(state.workspace().unwrap().sessions().is_empty());
        assert!(matches!(state.status(), ModelStatus::Loading));
        assert!(matches!(state.start_import(), Err(Error::ModelLoading)));
        assert!(!state.begin_retry());
        let root = tempfile::tempdir().unwrap();
        state.initialize(|| load_model(root.path(), root.path()));
        assert!(matches!(
            state.status(),
            ModelStatus::Failed {
                error: Error::ModelMissing
            }
        ));
        assert!(matches!(state.start_import(), Err(Error::ModelMissing)));
        assert!(state.begin_retry());
        assert!(!state.begin_retry());
        state.set_model_status(ModelStatus::Downloading {
            received: 10,
            total: 20,
        });
        assert!(matches!(state.start_import(), Err(Error::ModelLoading)));
        assert!(!state.begin_retry());
        std::fs::write(root.path().join("model.onnx"), b"corrupt").unwrap();
        state.initialize(|| load_model(root.path(), root.path()));
        assert!(matches!(
            state.status(),
            ModelStatus::Failed {
                error: Error::ModelInvalid
            }
        ));
    }
}
