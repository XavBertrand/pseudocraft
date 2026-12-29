//! A recording given to the import. Its transcription belongs to its dossier,
//! not to the screen or to a revision: the user may work elsewhere meanwhile,
//! and it waits in that dossier until read. In memory only. The interface asks
//! about the dossier which is open here, and is never told of another's words.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anonym_service::audio::{
    self, AudioInput, AudioSession, Failure, Paragraph, Progress, Settings, Stage,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State as Tauri, Window, async_runtime, ipc::Response};

use super::workspace::Selection;
use super::{Error, State, binary_assets, model_cache};

const WORKER: &str = "pseudocraft-audio-worker.exe";
/// The threads measured for one hour under ten minutes on six cores.
const THREADS: usize = 6;
/// Sent whenever `audio_status` would now answer something else.
const CHANGED: &str = "audio-changed";

#[derive(Default)]
pub(super) struct Audio {
    /// A recording chosen, waiting for the expected names.
    chosen: Option<Chosen>,
    running: Option<Running>,
    /// What waits in each dossier.
    waiting: BTreeMap<String, Waiting>,
    next_id: u32,
}

#[derive(Clone)]
struct Dossier {
    id: String,
    name: String,
}

struct Chosen {
    dossier: Dossier,
    input: AudioInput,
}

struct Running {
    id: u32,
    dossier: Dossier,
    cancelled: Arc<AtomicBool>,
    progress: Option<Progress>,
    started: Instant,
    stage_started: Instant,
}

enum Waiting {
    Ready {
        id: u32,
        dossier: Dossier,
        session: Arc<AudioSession>,
    },
    Refused {
        dossier: Dossier,
        failure: Failure,
    },
}

impl Waiting {
    fn dossier(&self) -> &Dossier {
        match self {
            Self::Ready { dossier, .. } | Self::Refused { dossier, .. } => dossier,
        }
    }
}

impl Audio {
    /// Something which closing the application would lose.
    pub(super) fn would_lose(&self) -> bool {
        self.running.is_some()
            || self
                .waiting
                .values()
                .any(|waiting| matches!(waiting, Waiting::Ready { .. }))
    }

    pub(super) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Whether a recording may be chosen for this dossier. A transcript which
    /// waits to be read cost minutes: only the user gives it up.
    fn accepts(&self, case_id: &str) -> Result<(), Error> {
        if self.is_running() {
            return Err(Error::TranscriptionRunning);
        }
        if matches!(self.waiting.get(case_id), Some(Waiting::Ready { .. })) {
            return Err(Error::TranscriptionWaiting);
        }
        Ok(())
    }

    /// The dossier is deleted: its transcription stops and nothing of it stays.
    fn forget(&mut self, case_id: &str) {
        if self
            .chosen
            .as_ref()
            .is_some_and(|chosen| chosen.dossier.id == case_id)
        {
            self.chosen = None;
        }
        if let Some(running) = &self.running
            && running.dossier.id == case_id
        {
            running.cancelled.store(true, Ordering::Release);
        }
        self.waiting.remove(case_id);
    }

    /// The single place where a run ends, whatever happened to it.
    fn finish(&mut self, id: u32, result: Result<AudioSession, Failure>) {
        let Some(running) = self.running.take_if(|running| running.id == id) else {
            return;
        };
        // Cancelled, or its dossier deleted: there is nothing to say.
        if running.cancelled.load(Ordering::Acquire) {
            return;
        }
        let dossier = running.dossier;
        let waiting = match result {
            Ok(session) => Waiting::Ready {
                id,
                dossier,
                session: Arc::new(session),
            },
            Err(failure) => Waiting::Refused { dossier, failure },
        };
        self.waiting.insert(waiting.dossier().id.clone(), waiting);
    }
}

fn locked(state: &State) -> Result<std::sync::MutexGuard<'_, Audio>, Error> {
    state.audio.lock().map_err(|_| Error::ProcessingFailed)
}

fn open_dossier(state: &State) -> Result<Option<Dossier>, Error> {
    Ok(state
        .workspace()?
        .open_dossier()
        .map(|(id, name)| Dossier { id, name }))
}

/// `case_id` must be the dossier which is open: the interface only acts on it.
fn here(state: &State, case_id: &str) -> Result<Dossier, Error> {
    open_dossier(state)?
        .filter(|dossier| dossier.id == case_id)
        .ok_or(Error::StaleSelection)
}

fn changed(app: &AppHandle) {
    let _ = app.emit(CHANGED, ());
}

/// The import chose a recording: it waits for the expected names.
pub(super) fn offer(
    window: &Window,
    selection: &Selection,
    input: AudioInput,
) -> Result<(), Error> {
    let state = window.state::<State>();
    let dossier = here(&state, &selection.case_id)?;
    let mut audio = locked(&state)?;
    audio.accepts(&dossier.id)?;
    // A refusal shown here has been seen.
    audio.waiting.remove(&dossier.id);
    audio.chosen = Some(Chosen { dossier, input });
    drop(audio);
    changed(window.app_handle());
    Ok(())
}

pub(super) fn forget(state: &State, case_id: &str) {
    if let Ok(mut audio) = state.audio.lock() {
        audio.forget(case_id);
    }
}

fn settings(names: Vec<String>) -> Result<Settings, Failure> {
    let assets: PathBuf = binary_assets().map_err(|_| Failure::WorkerUnverified)?;
    let models = model_cache::directory("audio").map_err(|_| Failure::ModelUnavailable)?;
    Ok(Settings {
        worker: assets.join(WORKER),
        models,
        vocabulary: audio::vocabulary(names),
        threads: std::thread::available_parallelism()
            .map_or(THREADS, |cores| cores.get().min(THREADS)) as u8,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    /// The dossier which is open.
    case_id: Option<String>,
    /// What this dossier holds.
    here: Option<Here>,
    running: Option<RunningStatus>,
    /// Other dossiers where a transcription waits, by name.
    ready_elsewhere: Vec<String>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Here {
    Chosen,
    Ready {
        id: u32,
    },
    Refused {
        code: &'static str,
        message: &'static str,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RunningStatus {
    here: bool,
    case_name: String,
    /// `None` while the models are checked and loaded.
    stage: Option<Stage>,
    done_ms: u64,
    total_ms: u64,
    elapsed_ms: u64,
    stage_elapsed_ms: u64,
}

fn status_of(audio: &Audio, open: Option<&Dossier>) -> Status {
    let id = open.map(|dossier| dossier.id.as_str());
    let chosen = audio
        .chosen
        .as_ref()
        .filter(|chosen| Some(chosen.dossier.id.as_str()) == id)
        .map(|_| Here::Chosen);
    let here = chosen.or_else(|| {
        Some(match audio.waiting.get(id?)? {
            Waiting::Ready { id, .. } => Here::Ready { id: *id },
            Waiting::Refused { failure, .. } => Here::Refused {
                code: failure.code(),
                message: failure.message(),
            },
        })
    });
    Status {
        case_id: id.map(str::to_owned),
        here,
        running: audio.running.as_ref().map(|running| {
            let progress = running.progress;
            RunningStatus {
                here: Some(running.dossier.id.as_str()) == id,
                case_name: running.dossier.name.clone(),
                stage: progress.map(|p| p.stage),
                done_ms: progress.map_or(0, |p| p.done_ms),
                total_ms: progress.map_or(0, |p| p.total_ms),
                elapsed_ms: running.started.elapsed().as_millis() as u64,
                stage_elapsed_ms: running.stage_started.elapsed().as_millis() as u64,
            }
        }),
        ready_elsewhere: audio
            .waiting
            .iter()
            .filter(|(case, waiting)| {
                Some(case.as_str()) != id && matches!(waiting, Waiting::Ready { .. })
            })
            .map(|(_, waiting)| waiting.dossier().name.clone())
            .collect(),
    }
}

#[tauri::command]
pub(super) async fn audio_status(app: AppHandle) -> Result<Status, Error> {
    super::worker(app, |state| {
        let open = open_dossier(state)?;
        Ok(status_of(&*locked(state)?, open.as_ref()))
    })
    .await
}

/// The names the open dossier already knows, proposed before transcribing.
#[tauri::command]
pub(super) async fn audio_known_names(
    app: AppHandle,
    case_id: String,
) -> Result<Vec<String>, Error> {
    super::worker(app, move |state| {
        here(state, &case_id)?;
        Ok(state.workspace()?.known_names())
    })
    .await
}

#[tauri::command]
pub(super) async fn start_audio_transcription(
    app: AppHandle,
    case_id: String,
    names: Vec<String>,
) -> Result<(), Error> {
    let handle = app.clone();
    super::worker(app, move |state| {
        here(state, &case_id)?;
        let mut audio = locked(state)?;
        if audio.is_running() {
            return Err(Error::TranscriptionRunning);
        }
        let chosen = audio
            .chosen
            .take_if(|chosen| chosen.dossier.id == case_id)
            .ok_or(Error::ReviewExpired)?;
        audio.next_id += 1;
        let id = audio.next_id;
        let cancelled = Arc::new(AtomicBool::new(false));
        audio.running = Some(Running {
            id,
            dossier: chosen.dossier,
            cancelled: Arc::clone(&cancelled),
            progress: None,
            started: Instant::now(),
            stage_started: Instant::now(),
        });
        drop(audio);
        let app = handle.clone();
        let input = chosen.input;
        std::thread::spawn(move || {
            let state = app.state::<State>();
            // Whatever breaks, the run ends and the screen is told.
            let result = catch_unwind(AssertUnwindSafe(|| {
                run(&state, id, input, names, &cancelled)
            }))
            .unwrap_or(Err(Failure::Interrupted));
            if let Ok(mut audio) = state.audio.lock() {
                audio.finish(id, result);
            }
            changed(&app);
        });
        changed(&handle);
        Ok(())
    })
    .await
}

fn run(
    state: &State,
    id: u32,
    input: AudioInput,
    names: Vec<String>,
    cancelled: &AtomicBool,
) -> Result<AudioSession, Failure> {
    let settings = settings(names)?;
    audio::transcribe(input, &settings, cancelled, |progress| {
        if let Ok(mut audio) = state.audio.lock()
            && let Some(running) = audio.running.as_mut().filter(|running| running.id == id)
        {
            if running
                .progress
                .is_none_or(|last| last.stage != progress.stage)
            {
                running.stage_started = Instant::now();
            }
            running.progress = Some(progress);
        }
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    id: u32,
    duration_ms: u64,
    paragraphs: Vec<Paragraph>,
}

fn waiting_session(state: &State, case_id: &str) -> Result<(u32, Arc<AudioSession>), Error> {
    match locked(state)?.waiting.get(case_id) {
        Some(Waiting::Ready { id, session, .. }) => Ok((*id, Arc::clone(session))),
        _ => Err(Error::ReviewExpired),
    }
}

#[tauri::command]
pub(super) async fn audio_transcript(app: AppHandle, case_id: String) -> Result<View, Error> {
    super::worker(app, move |state| {
        here(state, &case_id)?;
        let (id, session) = waiting_session(state, &case_id)?;
        Ok(View {
            id,
            duration_ms: session.duration_ms(),
            paragraphs: session.paragraphs(),
        })
    })
    .await
}

/// The sound of a stretch of the recording: little-endian 16-bit samples, mono
/// at 16 kHz, for this window only.
#[tauri::command]
pub(super) async fn play_audio(
    app: AppHandle,
    case_id: String,
    start_ms: u64,
    end_ms: u64,
) -> Result<Response, Error> {
    async_runtime::spawn_blocking(move || {
        let state = app.state::<State>();
        here(&state, &case_id)?;
        let (_, session) = waiting_session(&state, &case_id)?;
        let sound = settings(Vec::new())
            .and_then(|settings| session.play(start_ms, end_ms, &settings, &AtomicBool::new(false)))
            .map_err(|_| Error::PlaybackFailed)?;
        Ok(Response::new(
            sound
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect::<Vec<u8>>(),
        ))
    })
    .await
    .map_err(|_| Error::ProcessingFailed)?
}

#[tauri::command]
pub(super) fn cancel_audio_transcription(app: AppHandle, state: Tauri<'_, State>) {
    if let Ok(audio) = state.audio.lock()
        && let Some(running) = &audio.running
    {
        running.cancelled.store(true, Ordering::Release);
    }
    changed(&app);
}

/// Give up what the open dossier holds: the chosen recording, the transcription
/// or the refusal.
#[tauri::command]
pub(super) async fn discard_audio(app: AppHandle, case_id: String) -> Result<(), Error> {
    let handle = app.clone();
    super::worker(app, move |state| {
        here(state, &case_id)?;
        let mut audio = locked(state)?;
        if audio
            .chosen
            .as_ref()
            .is_some_and(|chosen| chosen.dossier.id == case_id)
        {
            audio.chosen = None;
        }
        audio.waiting.remove(&case_id);
        drop(audio);
        changed(&handle);
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests;
