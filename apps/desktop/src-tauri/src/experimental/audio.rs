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

#[cfg(feature = "names-dictionary")]
use anonym_service::audio::Recording;
use anonym_service::audio::Refusal;
use anonym_service::audio::{
    self, AudioInput, AudioSession, Failure, Listening, Paragraph, Progress, Settings, Stage, Turn,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State as Tauri, Window, async_runtime, ipc::Response};

#[cfg(feature = "names-dictionary")]
use anonym_service::Choices;

use super::import_document::{Job, Stage as ImportStage};
use super::workspace::{Review, Selection};
use super::{Error, State, binary_assets, model_cache, model_commands, nemo_engine};

/// Nothing is carried where no review by name exists.
#[cfg(not(feature = "names-dictionary"))]
type Choices = std::convert::Infallible;

const WORKER: &str = "pseudocraft-audio-worker.exe";
/// The threads measured for one hour under ten minutes on six cores.
const THREADS: usize = 6;
/// Samples of sound per millisecond.
const PER_MS: u64 = 16;
/// Longest stretch handed to the window at once; it asks for the next one.
const MAX_STRETCH_MS: u64 = 120_000;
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
    /// The sound of the transcript being read.
    listening: Arc<Listening>,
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
        /// The names of its voices, when read back from an accepted text.
        names: std::collections::HashMap<u8, String>,
        /// Read back from an open review, and gone with it.
        reopened: bool,
        /// The text last accepted from it, or the one it was read from.
        #[cfg_attr(not(feature = "names-dictionary"), allow(dead_code))]
        accepted: Option<String>,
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
                names: Default::default(),
                reopened: false,
                accepted: None,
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
    let listening = state.audio.lock().ok().map(|mut audio| {
        audio.forget(case_id);
        Arc::clone(&audio.listening)
    });
    // Whatever was being heard: the user is deleting, not listening.
    if let Some(listening) = listening {
        listening.release();
    }
}

fn listening(state: &State) -> Result<Arc<Listening>, Error> {
    Ok(Arc::clone(&locked(state)?.listening))
}

/// The sound of the transcript waiting in `case_id`, decoded once by the
/// confined process and held until the reading ends.
fn sound(state: &State, case_id: &str) -> Result<Arc<Vec<i16>>, Error> {
    let (id, session) = waiting_session(state, case_id)?;
    listening(state)?
        .sound(id, |stop| session.sound(&settings(Vec::new())?, stop))
        .map_err(|failure| match failure {
            Failure::Cancelled => Error::ImportCancelled,
            _ => Error::PlaybackFailed,
        })
}

/// The samples from `start_ms`, up to `end_ms` or the longest stretch.
fn stretch(sound: &[i16], start_ms: u64, end_ms: u64) -> Vec<u8> {
    let at = |ms: u64| {
        usize::try_from(ms.saturating_mul(PER_MS)).map_or(sound.len(), |n| n.min(sound.len()))
    };
    let from = at(start_ms);
    let to = at(end_ms.min(start_ms.saturating_add(MAX_STRETCH_MS))).max(from);
    sound[from..to]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect()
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
    /// A review is open: the transcript waits behind it.
    reviewing: bool,
    /// The installation of models in progress.
    #[serde(skip_serializing_if = "Option::is_none")]
    installing: Option<model_commands::InstallProgress>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Here {
    Chosen {
        /// Bytes to install before this recording can be transcribed.
        #[serde(skip_serializing_if = "Option::is_none")]
        install: Option<u64>,
    },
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
        .map(|_| Here::Chosen { install: None });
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
        reviewing: false,
        installing: None,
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
        let reviewing = state.workspace()?.is_reviewing();
        if !reviewing && let Some(open) = &open {
            locked(state)?.waiting.retain(|case, waiting| {
                *case != open.id || !matches!(waiting, Waiting::Ready { reopened: true, .. })
            });
        }
        let mut status = status_of(&*locked(state)?, open.as_ref());
        status.reviewing = reviewing;
        status.installing = state.installation_progress();
        if let Some(Here::Chosen { install }) = &mut status.here {
            *install = state.transcription_missing();
        }
        Ok(status)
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
    // Installing may have taken a while since the recording was chosen.
    if !input.unchanged() {
        return Err(Failure::Recording(Refusal::Changed));
    }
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
    /// Voice names already given, of a transcript read back.
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty")]
    names: std::collections::HashMap<u8, String>,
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
        let known = state.workspace()?.known_names();
        let names = match locked(state)?.waiting.get(&case_id) {
            Some(Waiting::Ready { names, .. }) => names.clone(),
            _ => Default::default(),
        };
        Ok(View {
            names,
            id,
            duration_ms: session.duration_ms(),
            paragraphs: session.paragraphs(&known),
        })
    })
    .await
}

/// The transcript of the open review, made ready to be read again.
#[derive(Serialize)]
pub(super) struct Reopened {
    id: u32,
    /// "present", "missing" or "changed": only the first can be listened to.
    recording: &'static str,
}

#[tauri::command]
pub(super) async fn edit_transcript(
    app: AppHandle,
    case_id: String,
    token: String,
) -> Result<Reopened, Error> {
    #[cfg(feature = "names-dictionary")]
    return super::worker(app, move |state| reopen(state, case_id, &token)).await;
    #[cfg(not(feature = "names-dictionary"))]
    {
        let _ = (app, case_id, token);
        Err(Error::TranscriptNeedsNames)
    }
}

#[cfg(feature = "names-dictionary")]
fn reopen(state: &State, case_id: String, token: &str) -> Result<Reopened, Error> {
    let dossier = here(state, &case_id)?;
    let ((session, names, recording), text) = {
        let mut workspace = state.workspace()?;
        let selection = workspace.open_selection().ok_or(Error::StaleSelection)?;
        (
            workspace.audio_transcript_of(&selection, token)?,
            workspace.review_text(&selection, token)?,
        )
    };
    let recording = match recording {
        Recording::Present => "present",
        Recording::Missing => "missing",
        Recording::Changed => "changed",
    };
    let mut audio = locked(state)?;
    // The one this very text was accepted from keeps what was typed since,
    // and its word times; never one of another copy of the same recording.
    if let Some(Waiting::Ready {
        id,
        session: held,
        accepted,
        ..
    }) = audio.waiting.get(&case_id)
        && held.source().1 == session.source().1
        && accepted.as_deref() == Some(text.as_str())
    {
        return Ok(Reopened { id: *id, recording });
    }
    audio.next_id += 1;
    let id = audio.next_id;
    audio.waiting.insert(
        case_id,
        Waiting::Ready {
            id,
            dossier,
            session: Arc::new(session),
            names,
            reopened: true,
            accepted: Some(text),
        },
    );
    Ok(Reopened { id, recording })
}

/// Decode the sound before it is asked for, so that listening starts at once.
#[tauri::command]
pub(super) async fn prepare_listening(app: AppHandle, case_id: String) -> Result<(), Error> {
    async_runtime::spawn_blocking(move || {
        let state = app.state::<State>();
        here(&state, &case_id)?;
        sound(&state, &case_id).map(drop)
    })
    .await
    .map_err(|_| Error::ProcessingFailed)?
}

/// The sound of a stretch of the recording: little-endian 16-bit samples, mono
/// at 16 kHz, for this window only. At most two minutes at once.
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
        let sound = sound(&state, &case_id)?;
        Ok(Response::new(stretch(&sound, start_ms, end_ms)))
    })
    .await
    .map_err(|_| Error::ProcessingFailed)?
}

/// Stop: end the decoding in progress. Sound already held stays.
#[tauri::command]
pub(super) async fn stop_listening(app: AppHandle) -> Result<(), Error> {
    super::worker(app, |state| {
        listening(state)?.stop();
        Ok(())
    })
    .await
}

/// The reading is closed: end the decoding and forget the sound.
#[tauri::command]
pub(super) async fn close_listening(app: AppHandle) -> Result<(), Error> {
    super::worker(app, |state| {
        listening(state)?.release();
        Ok(())
    })
    .await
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
        let listening = Arc::clone(&audio.listening);
        drop(audio);
        listening.release();
        changed(&handle);
        Ok(())
    })
    .await
}

/// One paragraph as the user left it.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Accepted {
    start_ms: u64,
    voice: Option<u8>,
    text: Option<String>,
}

/// The review whose transcript is being corrected, with the standard answers
/// given in it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Previous {
    token: String,
    #[serde(default)]
    decisions: Vec<anonym_core::txt::ReviewDecision>,
}

/// The single action which accepts the transcript and the corrections made to
/// it: the usual review by name opens on it. The transcript stays in its
/// dossier until a copy is saved.
#[tauri::command]
pub(super) async fn accept_audio(
    window: Window,
    case_id: String,
    id: u32,
    paragraphs: Vec<Accepted>,
    names: std::collections::HashMap<u8, String>,
    previous: Option<Previous>,
) -> Result<Review, Error> {
    let app = window.app_handle().clone();
    super::exclusive(app, move |state| {
        here(state, &case_id)?;
        let (waiting, session) = waiting_session(state, &case_id)?;
        if waiting != id {
            return Err(Error::ReviewExpired);
        }
        // Refused before any model is loaded for nothing.
        if !state.model_preferences().uses_names() {
            return Err(Error::TranscriptNeedsNames);
        }
        let turns: Vec<Turn> = paragraphs
            .into_iter()
            .map(|p| Turn {
                start_ms: p.start_ms,
                voice: p.voice,
                text: p.text,
            })
            .collect();
        let reviewed = session
            .accept(&turns, &names)
            .map_err(|_| Error::TranscriptInvalid)?;
        let (selection, choices, inspection) = {
            #[cfg_attr(not(feature = "names-dictionary"), allow(unused_mut))]
            let mut workspace = state.workspace()?;
            let selection = workspace.open_selection().ok_or(Error::StaleSelection)?;
            match &previous {
                #[cfg(feature = "names-dictionary")]
                Some(previous) => {
                    let (choices, inspection, _) = workspace.audio_choices(
                        &selection,
                        &previous.token,
                        &previous.decisions,
                    )?;
                    (selection, Some(choices), inspection)
                }
                #[cfg(not(feature = "names-dictionary"))]
                Some(previous) => {
                    let _ = (&previous.token, &previous.decisions);
                    return Err(Error::TranscriptNeedsNames);
                }
                None => {
                    let inspection = workspace.import_revision(&selection)?;
                    (selection, None::<Choices>, inspection)
                }
            }
        };
        let revision = inspection.revision_id().to_owned();
        let mut job = Job::start(state, &selection)?;
        job.stage(&window, ImportStage::Review)?;
        let draft =
            nemo_engine::inspect(
                state,
                &window,
                Some(&job),
                &revision,
                |model, route| match route {
                    nemo_engine::InspectRoute::Names => {
                        #[cfg(feature = "names-dictionary")]
                        return inspection.inspect_audio(reviewed, model);
                        #[cfg(not(feature = "names-dictionary"))]
                        {
                            let _ = (model, reviewed);
                            Err(anonym_service::ExportError::InterventionRequired)
                        }
                    }
                    nemo_engine::InspectRoute::Standard => {
                        Err(anonym_service::ExportError::InterventionRequired)
                    }
                },
            )?;
        job.finish()?;
        let review = match (&previous, &choices) {
            #[cfg(feature = "names-dictionary")]
            (Some(previous), Some(choices)) => state.workspace()?.replace_transcript(
                &selection,
                &previous.token,
                revision,
                draft,
                choices,
            )?,
            _ => state.workspace()?.begin(&selection, revision, draft)?,
        };
        #[cfg(feature = "names-dictionary")]
        {
            let text = state.workspace()?.review_text(&selection, &review.token)?;
            if let Some(Waiting::Ready { accepted, .. }) = locked(state)?.waiting.get_mut(&case_id)
            {
                *accepted = Some(text);
            }
        }
        listening(state)?.release();
        Ok(review)
    })
    .await
}

#[cfg(test)]
mod tests;
