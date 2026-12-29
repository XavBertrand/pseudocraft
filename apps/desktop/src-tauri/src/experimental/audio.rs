//! A recording given to the import: transcribed outside the exclusive lock, so
//! that the application stays usable, then held in memory to be read.

use std::sync::atomic::Ordering;

use anonym_service::audio::{self, AudioInput, AudioSession, Failure, Settings, Stage, Transcript};
use serde::Serialize;
use tauri::{Emitter, Manager, Window};

use super::import_document::{Job, Stage as ImportStage};
use super::workspace::Selection;
use super::{State, binary_assets, model_cache};

const WORKER: &str = "pseudocraft-audio-worker.exe";
/// The threads measured for one hour under ten minutes on six cores.
const THREADS: usize = 6;
const FINISHED: &str = "audio-transcription-finished";

/// The transcription waiting to be accepted, and what it belongs to. One at a
/// time: a later one replaces it.
#[allow(dead_code)] // Read by the review of the transcript, not built yet.
pub(super) struct Held {
    pub selection: Selection,
    pub revision: String,
    pub session: AudioSession,
}

#[derive(Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Outcome {
    Ready {
        duration_ms: u64,
        transcript: Transcript,
    },
    /// A fixed code and sentence: no name, no content.
    Refused {
        code: &'static str,
        message: &'static str,
    },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Finished {
    selection: Selection,
    import_id: u32,
    #[serde(flatten)]
    outcome: Outcome,
}

/// Keeps the import slot, so that one recording is transcribed at a time, and
/// returns at once.
pub(super) fn start(
    window: &Window,
    selection: &Selection,
    revision: String,
    input: AudioInput,
    job: &mut Job<'_>,
) -> u32 {
    let (import_id, cancelled) = job.detach();
    let window = window.clone();
    let selection = selection.clone();
    std::thread::spawn(move || {
        let state = window.state::<State>();
        let job = Job::adopt(&state, &selection, (import_id, cancelled));
        let outcome = run(&state, &window, &selection, revision, input, job);
        let _ = window.emit(
            FINISHED,
            Finished {
                selection: selection.clone(),
                import_id,
                outcome,
            },
        );
    });
    import_id
}

fn refused(failure: Failure) -> Outcome {
    Outcome::Refused {
        code: failure.code(),
        message: failure.message(),
    }
}

fn run(
    state: &State,
    window: &Window,
    selection: &Selection,
    revision: String,
    input: AudioInput,
    mut job: Job<'_>,
) -> Outcome {
    let current = || {
        state
            .workspace()
            .is_ok_and(|workspace| workspace.import_revision_is_current(selection, &revision))
    };
    let (Ok(assets), Ok(models)) = (binary_assets(), model_cache::directory("audio")) else {
        return refused(Failure::ModelUnavailable);
    };
    let settings = Settings {
        worker: assets.join(WORKER),
        models,
        // The names the dossier knows come with the review of the transcript.
        vocabulary: Vec::new(),
        threads: std::thread::available_parallelism()
            .map_or(THREADS, |cores| cores.get().min(THREADS)) as u8,
    };
    let result = audio::transcribe(input, &settings, job.cancellation(), |progress| {
        let stage = match progress.stage {
            Stage::Decoding => ImportStage::AudioDecode,
            Stage::Voices => ImportStage::AudioVoices,
            Stage::Words => ImportStage::AudioWords,
        };
        // Another dossier or revision: the result would be thrown away.
        if !current()
            || job
                .sound_progress(window, stage, progress.done_ms, progress.total_ms)
                .is_err()
        {
            job.cancellation().store(true, Ordering::Release);
        }
    });
    let session = match result {
        Ok(session) => session,
        Err(failure) => return refused(failure),
    };
    if job.finish().is_err() || !current() {
        return refused(Failure::Cancelled);
    }
    let ready = Outcome::Ready {
        duration_ms: session.duration_ms(),
        transcript: session.transcript().clone(),
    };
    let Ok(mut held) = state.audio.lock() else {
        return refused(Failure::Interrupted);
    };
    *held = Some(Held {
        selection: selection.clone(),
        revision,
        session,
    });
    ready
}
