#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use anonym_core::{
    BackendInfo, BackendMode, DeanonymizeResult, MockWorkspaceService, ServiceError,
    SessionSummary, WorkspaceService,
};
use tauri::{AppHandle, Emitter, Manager, WindowEvent, async_runtime};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
struct DesktopState {
    workspace: Mutex<MockWorkspaceService>,
    #[cfg(windows)]
    artifact_directory: Mutex<Option<tempfile::TempDir>>,
}

impl DesktopState {
    fn workspace(&self) -> Result<MutexGuard<'_, MockWorkspaceService>, ServiceError> {
        self.workspace
            .lock()
            .map_err(|_| ServiceError::ProcessingFailed)
    }

    #[cfg(windows)]
    fn artifact_path(&self, session_id: &str) -> Result<PathBuf, ServiceError> {
        let (filename, content) = self.workspace()?.synthetic_artifact(session_id)?;
        let mut directory = self
            .artifact_directory
            .lock()
            .map_err(|_| ServiceError::ProcessingFailed)?;
        if directory.is_none() {
            *directory = Some(
                tempfile::Builder::new()
                    .prefix("PseudoCraft-DEMONSTRATION-")
                    .tempdir()
                    .map_err(|_| ServiceError::ProcessingFailed)?,
            );
        }
        let path = directory
            .as_ref()
            .expect("initialized directory")
            .path()
            .join(filename);
        use std::io::Write;
        match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
        {
            Ok(mut file) => {
                if file.write_all(content.as_bytes()).is_err() {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(ServiceError::ProcessingFailed);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // Verify existing data before exposing this path again.
                if std::fs::symlink_metadata(&path).map_or(true, |meta| !meta.is_file())
                    || std::fs::read(&path).ok().as_deref() != Some(content.as_bytes())
                {
                    return Err(ServiceError::ProcessingFailed);
                }
            }
            Err(_) => return Err(ServiceError::ProcessingFailed),
        }
        Ok(path)
    }
}

async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ServiceError> + Send + 'static,
) -> Result<T, ServiceError> {
    async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| ServiceError::ProcessingFailed)?
}

#[tauri::command]
fn get_backend_info() -> BackendInfo {
    BackendInfo {
        mode: BackendMode::NativeMock,
        local_only: true,
        real_document_processing: false,
        reveal_mock_file: cfg!(windows),
        copy_mock_file: cfg!(windows),
        copy_text: cfg!(windows),
    }
}

#[tauri::command]
async fn list_sessions(app: AppHandle) -> Result<Vec<SessionSummary>, ServiceError> {
    off_thread(move || Ok(app.state::<DesktopState>().workspace()?.list_sessions())).await
}

fn process_selection(state: &DesktopState, path: &Path) -> Result<SessionSummary, ServiceError> {
    // Only a leaf name is used in M1. The source file is never opened.
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(ServiceError::InvalidSelection)?;
    let result = state.workspace()?.process_mock_file(filename)?;
    std::thread::sleep(Duration::from_millis(300));
    Ok(result)
}

#[tauri::command]
async fn anonymize_file(app: AppHandle) -> Result<Option<SessionSummary>, ServiceError> {
    off_thread(move || {
        let Some(selection) = app
            .dialog()
            .file()
            .set_title("Sélectionner un document pour la démonstration")
            .add_filter("Documents pris en charge", &["docx", "xlsx", "pptx", "txt"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = selection
            .into_path()
            .map_err(|_| ServiceError::InvalidSelection)?;
        process_selection(&app.state::<DesktopState>(), &path).map(Some)
    })
    .await
}

#[tauri::command]
async fn deanonymize_text(
    app: AppHandle,
    session_id: String,
    text: String,
) -> Result<DeanonymizeResult, ServiceError> {
    off_thread(move || {
        app.state::<DesktopState>()
            .workspace()?
            .deanonymize(&session_id, &text)
    })
    .await
}

#[tauri::command]
async fn delete_session(app: AppHandle, session_id: String) -> Result<(), ServiceError> {
    off_thread(move || {
        app.state::<DesktopState>()
            .workspace()?
            .delete_session(&session_id)
    })
    .await
}

#[tauri::command]
async fn reveal_in_folder(app: AppHandle, session_id: String) -> Result<(), ServiceError> {
    off_thread(move || {
        let state = app.state::<DesktopState>();
        #[cfg(windows)]
        {
            let path = state.artifact_path(&session_id)?;
            tauri_plugin_opener::reveal_item_in_dir(path)
                .map_err(|_| ServiceError::FolderUnavailable)
        }
        #[cfg(not(windows))]
        {
            state.workspace()?.synthetic_artifact(&session_id)?;
            Err(ServiceError::OperationUnavailable)
        }
    })
    .await
}

#[tauri::command]
async fn copy_file_to_clipboard(app: AppHandle, session_id: String) -> Result<(), ServiceError> {
    off_thread(move || {
        let state = app.state::<DesktopState>();
        #[cfg(windows)]
        {
            let path = state.artifact_path(&session_id)?;
            let path = path.to_str().ok_or(ServiceError::ClipboardFailed)?;
            use clipboard_win::Setter;
            let _clipboard = clipboard_win::Clipboard::new_attempts(10)
                .map_err(|_| ServiceError::ClipboardFailed)?;
            clipboard_win::formats::FileList
                .write_clipboard(&[path])
                .map_err(|_| ServiceError::ClipboardFailed)
        }
        #[cfg(not(windows))]
        {
            state.workspace()?.synthetic_artifact(&session_id)?;
            Err(ServiceError::OperationUnavailable)
        }
    })
    .await
}

#[tauri::command]
async fn copy_text_to_clipboard(
    app: AppHandle,
    session_id: String,
    text: String,
) -> Result<(), ServiceError> {
    off_thread(move || {
        let state = app.state::<DesktopState>();
        let workspace = state.workspace()?;
        let result = workspace.deanonymize(&session_id, &text)?;
        #[cfg(windows)]
        {
            if result.plain_text.contains('\0') {
                return Err(ServiceError::ClipboardFailed);
            }
            clipboard_win::set_clipboard_string(&result.plain_text)
                .map_err(|_| ServiceError::ClipboardFailed)
        }
        #[cfg(not(windows))]
        {
            let _ = result;
            Err(ServiceError::OperationUnavailable)
        }
    })
    .await
}

fn process_drop(state: &DesktopState, paths: &[PathBuf]) -> Result<SessionSummary, ServiceError> {
    let [path] = paths else {
        return Err(ServiceError::InvalidSelection);
    };
    process_selection(state, path)
}

#[derive(Clone, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum MockDropEvent {
    Started,
    Finished {
        result: Result<SessionSummary, ServiceError>,
    },
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(DesktopState::default())
        .invoke_handler(tauri::generate_handler![
            get_backend_info,
            list_sessions,
            anonymize_file,
            deanonymize_text,
            delete_session,
            reveal_in_folder,
            copy_file_to_clipboard,
            copy_text_to_clipboard,
        ])
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                let _ = window.emit("mock-file-dropped", MockDropEvent::Started);
                let paths = paths.clone();
                let window = window.clone();
                async_runtime::spawn(async move {
                    let app = window.app_handle().clone();
                    let result =
                        off_thread(move || process_drop(&app.state::<DesktopState>(), &paths))
                            .await;
                    let _ = window.emit("mock-file-dropped", MockDropEvent::Finished { result });
                });
            }
        })
        .run(tauri::generate_context!())
        .expect("PseudoCraft ne peut pas démarrer");
}
