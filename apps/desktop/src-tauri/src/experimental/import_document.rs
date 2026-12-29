//! Single native ingress for picker and drag-and-drop. Dispatches to a
//! verified native review or an OCR transcription that first requires manual review.
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anonym_core::nemo_runtime::{NemoBackend, NemoRetryReason};
use anonym_service::{document, ocr_preview};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Window, async_runtime};
use tauri_plugin_dialog::DialogExt;

use super::nemo_engine::InspectRoute;
use super::workspace::word_restore::{Answer, Saved, View};
use super::workspace::{Review, Selection};
use super::{Error, ModelStatus, OcrSession, State, binary_assets, exclusive, files, runtime_path};

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Imported {
    Review {
        review: Box<Review>,
    },
    Ocr {
        page: Box<super::ocr_review::Preview>,
    },
    /// A Word document whose real names may be put back.
    Restore {
        restore: Box<View>,
    },
    /// A Word document holding replacements of this dossier: what to do?
    Held {
        token: u32,
    },
    /// A recording: its transcription runs on and is announced by an event.
    #[cfg(feature = "audio")]
    Transcribing {
        import_id: u32,
    },
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Stage {
    Identify,
    #[cfg(feature = "audio")]
    AudioDecode,
    #[cfg(feature = "audio")]
    AudioVoices,
    #[cfg(feature = "audio")]
    AudioWords,
    Review,
    Ocr,
    Nemo,
    NemoDetect,
    NemoValidate,
    NemoAugment,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    selection: Selection,
    import_id: u32,
    stage: Stage,
    #[serde(skip_serializing_if = "Option::is_none")]
    completed: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backend: Option<NemoBackend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retries: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_reason: Option<NemoRetryReason>,
    elapsed_ms: u64,
}

pub(super) struct ActiveImport {
    selection: Selection,
    id: u32,
    cancelled: Arc<AtomicBool>,
}

pub(super) struct Job<'a> {
    state: &'a State,
    selection: &'a Selection,
    live: bool,
    started: std::time::Instant,
    id: u32,
    cancelled: Arc<AtomicBool>,
}

impl<'a> Job<'a> {
    pub(super) fn start(state: &'a State, selection: &'a Selection) -> Result<Self, Error> {
        let mut current = state
            .import_job
            .lock()
            .map_err(|_| Error::ProcessingFailed)?;
        if current.is_some() {
            return Err(Error::Busy);
        }
        let id = state
            .next_import_id
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| Error::ProcessingFailed)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        *current = Some(ActiveImport {
            selection: selection.clone(),
            id,
            cancelled: Arc::clone(&cancelled),
        });
        Ok(Self {
            state,
            selection,
            live: true,
            started: std::time::Instant::now(),
            id,
            cancelled,
        })
    }

    pub(super) fn check(&self) -> Result<(), Error> {
        let current = self
            .state
            .import_job
            .lock()
            .map_err(|_| Error::ProcessingFailed)?;
        match current.as_ref() {
            Some(job)
                if job.selection == *self.selection
                    && job.id == self.id
                    && !job.cancelled.load(Ordering::Acquire) =>
            {
                Ok(())
            }
            _ => Err(Error::ImportCancelled),
        }
    }

    /// Take the slot atomically with respect to cancellation before committing
    /// any review/session to case state. A late Cancel cannot cancel a later job.
    pub(super) fn finish(&mut self) -> Result<(), Error> {
        let mut current = self
            .state
            .import_job
            .lock()
            .map_err(|_| Error::ProcessingFailed)?;
        let result = match current.take() {
            Some(job)
                if job.selection == *self.selection
                    && job.id == self.id
                    && !job.cancelled.load(Ordering::Acquire) =>
            {
                Ok(())
            }
            _ => Err(Error::ImportCancelled),
        };
        self.live = false;
        result
    }

    fn stage(&self, window: &Window, stage: Stage) -> Result<(), Error> {
        self.progress(window, stage, None)
    }

    /// The reading of the pages left before the analysis. Refuses once
    /// cancelled, so no further page is read.
    pub(super) fn reading_page(
        &self,
        window: &Window,
        completed: usize,
        total: usize,
    ) -> Result<(), Error> {
        self.send(window, Stage::Ocr, None, Some((completed, total)))
    }

    /// Shown while the model opens, before it reports anything itself.
    pub(super) fn opening_model(&self, window: &Window) -> Result<(), Error> {
        self.stage(window, Stage::Nemo)
    }

    /// Hand the slot over to a thread which outlives this import: it stays
    /// taken, and `adopt` takes it back.
    #[cfg(feature = "audio")]
    pub(super) fn detach(&mut self) -> (u32, Arc<AtomicBool>) {
        self.live = false;
        (self.id, Arc::clone(&self.cancelled))
    }

    #[cfg(feature = "audio")]
    pub(super) fn adopt(
        state: &'a State,
        selection: &'a Selection,
        (id, cancelled): (u32, Arc<AtomicBool>),
    ) -> Self {
        Self {
            state,
            selection,
            live: true,
            started: std::time::Instant::now(),
            id,
            cancelled,
        }
    }

    /// Progress which counts milliseconds of sound.
    #[cfg(feature = "audio")]
    pub(super) fn sound_progress(
        &self,
        window: &Window,
        stage: Stage,
        done_ms: u64,
        total_ms: u64,
    ) -> Result<(), Error> {
        self.check()?;
        let _ = window.emit(
            "document-import-progress",
            Progress {
                selection: self.selection.clone(),
                import_id: self.id,
                stage,
                completed: usize::try_from(done_ms).ok(),
                total: usize::try_from(total_ms).ok(),
                backend: None,
                retries: None,
                retry_reason: None,
                elapsed_ms: self.started.elapsed().as_millis() as u64,
            },
        );
        Ok(())
    }

    pub(super) fn cancellation(&self) -> &AtomicBool {
        &self.cancelled
    }

    pub(super) fn permits_diagnostic(&self, revision: &str) -> bool {
        self.check().is_ok()
            && self.state.workspace().is_ok_and(|workspace| {
                workspace.import_revision_is_current(self.selection, revision)
            })
    }

    pub(super) fn nemo_progress(
        &self,
        window: &Window,
        event: anonym_core::nemo_runtime::NemoProgress,
    ) {
        use anonym_core::nemo_runtime::NemoStage;
        let stage = match event.stage {
            NemoStage::Preparing | NemoStage::Complete => Stage::Nemo,
            NemoStage::Detection => Stage::NemoDetect,
            NemoStage::Validation => Stage::NemoValidate,
            NemoStage::Augmentation => Stage::NemoAugment,
        };
        let _ = self.progress(window, stage, Some(event));
    }

    fn progress(
        &self,
        window: &Window,
        stage: Stage,
        event: Option<anonym_core::nemo_runtime::NemoProgress>,
    ) -> Result<(), Error> {
        let count = event.and_then(|e| e.total.map(|total| (e.completed, total)));
        self.send(window, stage, event, count)
    }

    fn send(
        &self,
        window: &Window,
        stage: Stage,
        event: Option<anonym_core::nemo_runtime::NemoProgress>,
        count: Option<(usize, usize)>,
    ) -> Result<(), Error> {
        self.check()?;
        let _ = window.emit(
            "document-import-progress",
            Progress {
                selection: self.selection.clone(),
                import_id: self.id,
                stage,
                completed: count
                    .map(|c| c.0)
                    .or_else(|| event.map(|event| event.completed)),
                total: count.map(|c| c.1),
                backend: event.and_then(|event| event.backend),
                retries: event.map(|event| event.retries),
                retry_reason: event.and_then(|event| event.retry_reason),
                elapsed_ms: self.started.elapsed().as_millis() as u64,
            },
        );
        Ok(())
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        if self.live
            && let Ok(mut current) = self.state.import_job.lock()
        {
            current.take();
        }
    }
}

fn cancel(state: &State, selection: &Selection, import_id: u32) -> Result<bool, Error> {
    let mut slot = state
        .import_job
        .lock()
        .map_err(|_| Error::ProcessingFailed)?;
    if let Some(active) = slot
        .as_mut()
        .filter(|active| active.selection == *selection && active.id == import_id)
    {
        active.cancelled.store(true, Ordering::Release);
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub(super) fn cancel_document_import(
    state: tauri::State<'_, State>,
    selection: Selection,
    import_id: u32,
) -> Result<bool, Error> {
    cancel(&state, &selection, import_id)
}

fn open_review(
    state: &State,
    window: &Window,
    selection: &Selection,
    path: &Path,
    ask: bool,
) -> Result<Imported, Error> {
    let inspection = state.workspace()?.import_revision(selection)?;
    if state
        .ocr
        .lock()
        .map_err(|_| Error::ProcessingFailed)?
        .is_some()
    {
        return Err(Error::ReviewPending);
    }
    let mut job = Job::start(state, selection)?;
    job.stage(window, Stage::Identify)?;
    let loaded = document::load(path).map_err(|error| match Error::from(error) {
        Error::UnsupportedFile if cfg!(feature = "names-dictionary") => Error::UnsupportedDocument,
        error => error,
    })?;
    match loaded {
        document::Loaded::Review(input) => {
            if ask && input.is_word() {
                let mut workspace = state.workspace()?;
                if workspace.holds_word(selection, path) {
                    let token = workspace.ask_about_word(selection, path)?;
                    return Ok(Imported::Held { token });
                }
            }
            // Refused before the model is loaded for nothing.
            if input.is_word() && !state.model_preferences().uses_names() {
                return Err(Error::WordNeedsNames);
            }
            job.stage(window, Stage::Review)?;
            let revision = inspection.revision_id().to_owned();
            let draft = super::nemo_engine::inspect(
                state,
                window,
                Some(&job),
                &revision,
                |model, route| match route {
                    InspectRoute::Standard => inspection.inspect_loaded(input, model),
                    InspectRoute::Names => {
                        #[cfg(feature = "names-dictionary")]
                        return inspection.inspect_loaded_names(input, model);
                        #[cfg(not(feature = "names-dictionary"))]
                        Err(anonym_service::ExportError::InterventionRequired)
                    }
                },
            )?;
            job.finish()?;
            let is_nemo = draft.report().nemo_profile().is_some();
            let review = state
                .workspace()?
                .begin(selection, revision, draft)
                .map_err(|error| super::nemo_engine::review_error(is_nemo, error))?;
            Ok(Imported::Review {
                review: Box::new(review),
            })
        }
        #[cfg(feature = "audio")]
        document::Loaded::Audio(input) => {
            let revision = inspection.revision_id().to_owned();
            Ok(Imported::Transcribing {
                import_id: super::audio::start(window, selection, revision, input, &mut job),
            })
        }
        document::Loaded::Ocr(input) => {
            job.stage(window, Stage::Ocr)?;
            let cache = state.ocr_cache()?;
            let assets = binary_assets()?;
            let (source, original) = input.open_for_review(&assets)?;
            job.check()?;
            let runtime = runtime_path(&assets);
            files::validate_local(&runtime, false).map_err(|_| Error::OcrAssetsMissing)?;
            if cfg!(windows) {
                files::validate_local(&assets.join("onnxruntime_providers_shared.dll"), false)
                    .map_err(|_| Error::OcrAssetsMissing)?;
            }
            let reader = ocr_preview::Reader::load(&cache, &runtime).map_err(|error| {
                let error = match error {
                    ocr_preview::Error::MissingAssets => Error::OcrModelMissing,
                    ocr_preview::Error::BadAssets => Error::OcrModelInvalid,
                    _ => return error.into(),
                };
                state.set_ocr_status(ModelStatus::Failed { error });
                error
            })?;
            job.check()?;
            let mut session = OcrSession::new(
                selection.clone(),
                job.id,
                inspection.revision_id().to_owned(),
                original,
                source,
                reader,
            );
            let page = session.preview(0, None, false)?;
            job.finish()?;
            let mut current = state.ocr.lock().map_err(|_| Error::ProcessingFailed)?;
            let id = session.id;
            *current = Some(session);
            drop(current);
            super::ocr_review::read_ahead(window.app_handle().clone(), id);
            Ok(Imported::Ocr {
                page: Box::new(page),
            })
        }
    }
}

#[tauri::command]
pub(super) async fn pick_document(
    app: AppHandle,
    window: Window,
    selection: Selection,
) -> Result<Option<Imported>, Error> {
    let handle = app.clone();
    exclusive(app, move |state| {
        let _ = state.workspace()?.import_revision(&selection)?;
        // Word is only reviewed by name, which not every build has.
        #[cfg_attr(not(feature = "audio"), allow(unused_mut))]
        let (label, mut extensions): (_, Vec<&str>) = if cfg!(feature = "names-dictionary") {
            ("Documents TXT, PDF et Word", vec!["txt", "pdf", "docx"])
        } else {
            ("Documents TXT et PDF", vec!["txt", "pdf"])
        };
        #[cfg(feature = "audio")]
        extensions.extend(anonym_service::audio::EXTENSIONS);
        let label = if cfg!(feature = "audio") {
            "Documents et enregistrements"
        } else {
            label
        };
        let Some(file) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choisir un document")
            .add_filter(label, &extensions)
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = file.into_path().map_err(|_| Error::InvalidSelection)?;
        open_review(state, &window, &selection, &path, true).map(Some)
    })
    .await
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum DropEvent<'a> {
    Started {
        selection: &'a Selection,
    },
    Finished {
        selection: &'a Selection,
        result: Result<Imported, Error>,
    },
}

fn emit(window: &Window, event: DropEvent<'_>) {
    if let Ok(value) = serde_json::to_value(event) {
        let _ = window.emit("document-file-dropped", value);
    }
}

fn is_word(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("docx"))
}

fn restoration(state: &State, selection: &Selection, path: &Path) -> Result<Imported, Error> {
    let restore = state.workspace()?.restore_word(selection, path)?;
    Ok(Imported::Restore {
        restore: Box::new(restore),
    })
}

#[tauri::command]
pub(super) async fn pick_word_restore(
    app: AppHandle,
    window: Window,
    selection: Selection,
) -> Result<Option<Imported>, Error> {
    let handle = app.clone();
    exclusive(app, move |state| {
        let _ = state.workspace()?.snapshot(&selection)?;
        let Some(file) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choisir un document Word")
            .add_filter("Document Word", &["docx"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = file.into_path().map_err(|_| Error::InvalidSelection)?;
        restoration(state, &selection, &path).map(Some)
    })
    .await
}

#[tauri::command]
pub(super) async fn set_word_drop(
    app: AppHandle,
    selection: Selection,
    on: bool,
) -> Result<(), Error> {
    super::worker(app, move |state| {
        state.workspace()?.set_word_drop(&selection, on)
    })
    .await
}

/// The answer to the question asked about a document given to the import.
#[tauri::command]
pub(super) async fn open_held_word(
    app: AppHandle,
    window: Window,
    selection: Selection,
    token: u32,
    restore: bool,
) -> Result<Imported, Error> {
    exclusive(app, move |state| {
        let path = state.workspace()?.asked_word(&selection, token)?;
        if restore {
            restoration(state, &selection, &path)
        } else {
            open_review(state, &window, &selection, &path, false)
        }
    })
    .await
}

#[tauri::command]
pub(super) async fn save_word_restore(
    app: AppHandle,
    window: Window,
    selection: Selection,
    token: u32,
    answers: Vec<Answer>,
) -> Result<Option<Saved>, Error> {
    let handle = app.clone();
    exclusive(app, move |state| {
        let (directory, filename) = state.workspace()?.word_destination(&selection, token)?;
        let Some(file) = handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Enregistrer le document")
            .set_directory(directory)
            .set_file_name(filename)
            .add_filter("Document Word", &["docx"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let file = file.into_path().map_err(|_| Error::InvalidSelection)?;
        // The Windows save dialog returns an existing name only after the user
        // confirmed, by name, that it is to be replaced.
        let replace = cfg!(windows) && file.exists();
        state
            .workspace()?
            .save_word(&selection, token, &file, &answers, replace)
            .map(Some)
    })
    .await
}

pub(super) fn file_drop(window: &Window, paths: Vec<PathBuf>) {
    let state = window.state::<State>();
    if state.operating.load(Ordering::Acquire) {
        return;
    }
    let Ok((selection, to_restore)) = state
        .workspace
        .try_lock()
        .map_err(|_| Error::Busy)
        .and_then(|workspace| {
            let selection = workspace.active()?;
            let to_restore = workspace.takes_word_drop(&selection);
            Ok((selection, to_restore))
        })
    else {
        return;
    };
    let window = window.clone();
    async_runtime::spawn(async move {
        let handle = window.clone();
        let result = exclusive(window.app_handle().clone(), move |state| {
            let result = match paths.as_slice() {
                [path] => {
                    emit(
                        &handle,
                        DropEvent::Started {
                            selection: &selection,
                        },
                    );
                    if to_restore && is_word(path) {
                        restoration(state, &selection, path)
                    } else {
                        open_review(state, &handle, &selection, path, true)
                    }
                }
                _ => Err(Error::InvalidSelection),
            };
            Ok((selection, result))
        })
        .await;
        if let Ok((selection, result)) = result {
            emit(
                &window,
                DropEvent::Finished {
                    selection: &selection,
                    result,
                },
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_cannot_commit_a_review_or_survive_into_the_next_job() {
        let state = State::default();
        let selection =
            serde_json::from_str::<Selection>(r#"{"caseId":"fixture","generation":1}"#).unwrap();
        let mut job = Job::start(&state, &selection).unwrap();
        assert_eq!(cancel(&state, &selection, job.id), Ok(true));
        assert_eq!(job.check(), Err(Error::ImportCancelled));
        assert_eq!(job.finish(), Err(Error::ImportCancelled));
        let mut next = Job::start(&state, &selection).unwrap();
        assert_eq!(cancel(&state, &selection, job.id), Ok(false));
        assert_eq!(next.finish(), Ok(()));
        assert!(state.import_job.lock().unwrap().is_none());
    }
}
