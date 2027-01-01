//! Model provisioning isolated from document import and analysis.
use super::{
    Error, ModelStatus, State, binary_assets, exclusive, model_cache,
    model_preferences::{ModelPreferences, NemoDetector},
    model_registry::{self, ModelKind},
};
use anonym_service::{files, model_install, model_store, ocr_preview::cache};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};
use tauri::{AppHandle, Manager, WebviewWindow, async_runtime};
use tauri_plugin_dialog::DialogExt;

impl State {
    pub(super) fn orientation_status(&self) -> ModelStatus {
        *self
            .orientation_status
            .lock()
            .expect("orientation status mutex")
    }

    pub(super) fn slanet_status(&self) -> ModelStatus {
        *self.slanet_status.lock().expect("slanet status mutex")
    }

    pub(super) fn set_slanet_status(&self, status: ModelStatus) {
        *self.slanet_status.lock().expect("slanet status mutex") = status;
    }

    fn package_status(&self, kind: ModelKind) -> ModelStatus {
        match kind {
            ModelKind::Gliner => self.status(),
            ModelKind::Ocr => self.ocr_status(),
            ModelKind::Orientation => self.orientation_status(),
            ModelKind::Slanet => self.slanet_status(),
            ModelKind::Contextual => self.contextual_status().cache,
            ModelKind::Gliner2 => self.nemo_status(),
            ModelKind::Qwen3 => self.contextual_status().qwen3_cache,
        }
    }

    fn set_package_status(&self, kind: ModelKind, status: ModelStatus) {
        match kind {
            ModelKind::Gliner => self.set_model_status(status),
            ModelKind::Ocr => self.set_ocr_status(status),
            ModelKind::Orientation => {
                *self
                    .orientation_status
                    .lock()
                    .expect("orientation status mutex") = status;
            }
            ModelKind::Slanet => self.set_slanet_status(status),
            ModelKind::Contextual | ModelKind::Gliner2 | ModelKind::Qwen3 => {
                unreachable!("assistance provisioning is independent")
            }
        }
    }

    fn finish_package(
        &self,
        kind: ModelKind,
        result: Result<Option<PathBuf>, Error>,
        previous: Option<ModelStatus>,
    ) -> Result<(), Error> {
        match result {
            Ok(path) => {
                if let Some(path) = path {
                    let _ = self.gliner_cache.set(path);
                }
                let status = if matches!(kind, ModelKind::Gliner) && self.model.get().is_none() {
                    ModelStatus::Idle
                } else {
                    ModelStatus::Ready
                };
                self.set_package_status(kind, status);
                Ok(())
            }
            Err(error) => {
                let preserved = previous.filter(|status| {
                    matches!(status, ModelStatus::Ready)
                        || (matches!(kind, ModelKind::Gliner)
                            && matches!(status, ModelStatus::Idle))
                });
                self.set_package_status(kind, preserved.unwrap_or(ModelStatus::Failed { error }));
                Err(error)
            }
        }
    }
}

fn ocr_cache() -> Result<PathBuf, Error> {
    model_cache::directory("ocr").map_err(|_| Error::OcrModelCache)
}

fn ocr_lock(path: &Path, kind: ModelKind) -> Result<anonym_service::model_store::FileLock, Error> {
    let name = match kind {
        ModelKind::Ocr => ".install.lock",
        ModelKind::Orientation => ".install-orientation.lock",
        ModelKind::Slanet => ".install-slanet.lock",
        _ => return Err(Error::OperationUnavailable),
    };
    model_cache::lock_named(path, name).map_err(|_| Error::OcrModelCache)
}

fn cache_error(error: cache::Error) -> Error {
    match error {
        cache::Error::Download => Error::OcrModelDownload,
        cache::Error::Integrity => Error::OcrModelInvalid,
        cache::Error::Local => Error::OcrModelCache,
        cache::Error::Missing => Error::ModelMissing,
        cache::Error::Busy => Error::ModelInstallBusy,
        cache::Error::Cancelled => Error::ModelInstallCancelled,
        cache::Error::DiskFull => Error::ModelDiskFull,
    }
}

/// Read preferences once, then verify each model independently.
pub(super) fn initialize_models(app: AppHandle) {
    let generation = {
        let state = app.state::<State>();
        let mut model = state
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        match ModelPreferences::read() {
            Ok(preferences) => model.preferences = preferences,
            Err(error) => {
                model.preferences.inference_device =
                    anonym_core::inference::device::DevicePreference::Cpu;
                model.status = ModelStatus::Failed { error };
            }
        }
        reset_generation(&mut model)
    };
    #[cfg(feature = "cuda")]
    {
        let state = app.state::<State>();
        let preferences = state.model_preferences();
        let probe = super::cuda_driver::probe(preferences.inference_device);
        let _ = state.accelerator_probe.set(probe);
        let _ = state
            .accelerators
            .set(super::accelerators::Runtime::select(probe, preferences));
    }
    #[cfg(not(feature = "cuda"))]
    {
        let _ = app
            .state::<State>()
            .accelerator_probe
            .set(super::cuda_driver::ProbeStatus::ForcedCpu);
        anonym_core::inference::ort_session::configure_cpu(
            anonym_core::inference::device::DevicePreference::Cpu,
            None,
        );
    }
    check_caches(&app, generation);
    #[cfg(feature = "audio")]
    {
        let handle = app.clone();
        let _task = async_runtime::spawn_blocking(move || {
            handle.state::<State>().verify_transcription();
        });
    }
}

/// Checks what is already on this computer. Start-up and preference changes
/// come here: neither may open a connection, so nothing is ever allowed to fetch.
fn check_caches(app: &AppHandle, generation: u64) {
    for entry in model_registry::entries() {
        let handle = app.clone();
        let kind = entry.kind;
        let _task = async_runtime::spawn_blocking(move || {
            let state = handle.state::<State>();
            if kind == ModelKind::Contextual {
                refresh_contextual(&state, generation, false);
            } else if kind == ModelKind::Qwen3 {
                refresh_qwen3(&state, generation, false);
            } else if kind == ModelKind::Gliner2 {
                let _ = refresh_nemo(&state, generation, false);
            } else {
                let previous = state.package_status(kind);
                if matches!(previous, ModelStatus::Ready)
                    || (kind == ModelKind::Gliner && matches!(previous, ModelStatus::Idle))
                {
                    return;
                }
                state.set_package_status(kind, ModelStatus::Loading);
                let result = fetch_selected(&state, kind, || false);
                let _ = state.finish_package(kind, result, Some(previous));
            }
        });
    }
}

/// The accelerator packs are used from the next start on.
#[cfg(feature = "cuda")]
fn provision_accelerators(app: &AppHandle) {
    let Some(&probe) = app.state::<State>().accelerator_probe.get() else {
        return;
    };
    for role in [
        model_cache::AcceleratorPack::CudaOnnx,
        model_cache::AcceleratorPack::CudaQwen,
    ] {
        let handle = app.clone();
        let _task = async_runtime::spawn_blocking(move || {
            super::accelerators::Runtime::provision(&handle.state::<State>(), probe, role);
        });
    }
}

fn install_local(kind: ModelKind, source: &Path) -> Result<Option<PathBuf>, Error> {
    let install: fn(&Path, &Path) -> Result<(), cache::Error> = match kind {
        ModelKind::Gliner => return model_cache::import_pack(source).map(Some),
        ModelKind::Ocr => cache::import_base,
        ModelKind::Orientation => cache::import_orientation,
        ModelKind::Slanet => cache::import_slanet,
        ModelKind::Contextual | ModelKind::Gliner2 | ModelKind::Qwen3 => {
            unreachable!("assistance provisioning is independent")
        }
    };
    let path = ocr_cache()?;
    let _lock = ocr_lock(&path, kind)?;
    install(&path, source).map_err(cache_error)?;
    Ok(None)
}

fn fetch_selected(
    state: &State,
    kind: ModelKind,
    allow_fetch: impl Fn() -> bool,
) -> Result<Option<PathBuf>, Error> {
    let progress = |received, total| {
        state.set_package_status(kind, ModelStatus::Downloading { received, total });
    };
    match kind {
        // The names version does not use this model: a check which may not
        // fetch leaves no empty folder behind.
        ModelKind::Gliner
            if cfg!(feature = "names-dictionary")
                && !allow_fetch()
                && !model_cache::present("gliner") =>
        {
            Err(Error::ModelMissing)
        }
        ModelKind::Gliner => model_cache::prepare(allow_fetch, progress).map(Some),
        ModelKind::Contextual | ModelKind::Gliner2 | ModelKind::Qwen3 => {
            Err(Error::OperationUnavailable)
        }
        ModelKind::Ocr | ModelKind::Orientation | ModelKind::Slanet => {
            // The store takes its own lock, and says when it is taken.
            let path = ocr_cache()?;
            let (pack, legacy) = match kind {
                ModelKind::Ocr => (
                    cache::Pack::Base,
                    binary_assets().ok().map(|assets| assets.join("ocr")),
                ),
                ModelKind::Orientation => (cache::Pack::Orientation, None),
                ModelKind::Slanet => (cache::Pack::Slanet, None),
                _ => unreachable!("not an OCR pack"),
            };
            cache::prepare_pack(&path, legacy.as_deref(), pack, allow_fetch, progress).map_err(
                |error| {
                    if error == cache::Error::Missing && kind == ModelKind::Ocr {
                        Error::OcrModelMissing
                    } else {
                        cache_error(error)
                    }
                },
            )?;
            Ok(None)
        }
    }
}

#[tauri::command]
pub(super) async fn download_models(app: AppHandle, kind: ModelKind) -> Result<(), Error> {
    #[cfg(feature = "cuda")]
    provision_accelerators(&app);
    exclusive(app, move |state| {
        if kind == ModelKind::Gliner2 {
            return refresh_nemo(state, state.model_generation(), true);
        }
        if matches!(kind, ModelKind::Contextual | ModelKind::Qwen3) {
            return state.download_language_model(kind);
        }
        let previous = state.package_status(kind);
        state.set_package_status(kind, ModelStatus::Loading);
        let result = fetch_selected(state, kind, || true);
        state.finish_package(kind, result, Some(previous))
    })
    .await
}

#[tauri::command]
pub(super) async fn import_model_pack(
    app: AppHandle,
    window: WebviewWindow,
    kind: ModelKind,
) -> Result<bool, Error> {
    exclusive(app, move |state| {
        if matches!(kind, ModelKind::Contextual | ModelKind::Qwen3)
            && !contextual_runtime_available()
        {
            return Err(Error::OperationUnavailable);
        }
        let dialog = window.dialog().file().set_parent(&window);
        let source = match kind {
            ModelKind::Gliner2 if state.model_preferences().uses_c11() => dialog
                .set_title("Choisir le dossier du modèle Base")
                .blocking_pick_folder(),
            ModelKind::Gliner2 => dialog
                .set_title("Choisir le dossier du pack GLiNER2 vérifié")
                .blocking_pick_folder(),
            ModelKind::Gliner => dialog
                .set_title("Choisir le pack officiel GLiNER")
                .add_filter("Pack GLiNER", &["zip"])
                .blocking_pick_file(),
            ModelKind::Ocr => dialog
                .set_title("Choisir le dossier des deux modèles OCR")
                .blocking_pick_folder(),
            ModelKind::Orientation => dialog
                .set_title("Choisir le modèle officiel d’orientation")
                .add_filter("Modèle ONNX", &["onnx"])
                .blocking_pick_file(),
            ModelKind::Contextual => dialog
                .set_title("Choisir le modèle contextuel officiel")
                .add_filter("Modèle GGUF", &["gguf"])
                .blocking_pick_file(),
            ModelKind::Qwen3 => dialog
                .set_title("Choisir le GGUF Qwen3 4B Instruct 2507 Q4_K_M vérifié")
                .add_filter("Modèle GGUF", &["gguf"])
                .blocking_pick_file(),
            ModelKind::Slanet => dialog
                .set_title("Choisir le fichier ONNX officiel SLANet+")
                .add_filter("Modèle ONNX", &["onnx"])
                .blocking_pick_file(),
        };
        let Some(source) = source else {
            return Ok(false);
        };
        let source = source.into_path().map_err(|_| Error::InvalidSelection)?;
        if kind == ModelKind::Gliner2 {
            let path = if state.model_preferences().uses_c11() {
                model_cache::import_gliner25_base(&source, |_, _| {})?
            } else {
                model_cache::import_gliner2(&source)?
            };
            let mut model = state
                .contextual_model
                .lock()
                .expect("contextual model mutex");
            if model.preferences.needs_nemo_model() {
                model.nemo_cache = Some(path);
                model.nemo_status = ModelStatus::Ready;
            }
            return Ok(true);
        }
        if kind == ModelKind::Qwen3 {
            let path = model_cache::import_qwen3(&source)?;
            let mut model = state
                .contextual_model
                .lock()
                .expect("contextual model mutex");
            if model.preferences.needs_qwen3() {
                model.qwen3_cache = Some(path);
                model.qwen3_status = ModelStatus::Ready;
            }
            return Ok(true);
        }
        if matches!(kind, ModelKind::Contextual) {
            model_cache::import_contextual(&source)?;
            let generation = state.begin_contextual(None)?;
            refresh_contextual(state, generation, false);
            return Ok(true);
        }
        let previous = state.package_status(kind);
        state.set_package_status(kind, ModelStatus::Loading);
        let result = install_local(kind, &source);
        state.finish_package(kind, result, Some(previous))?;
        Ok(true)
    })
    .await
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct InstallProgress {
    /// None while a prepared folder is being checked and copied.
    #[serde(skip_serializing_if = "Option::is_none")]
    step: Option<model_install::Step>,
    received: u64,
    total: u64,
}

/// What the screen says before and between two installations.
#[derive(Serialize)]
pub(super) struct Installation {
    /// The detection model and its commit, shown as technical details.
    repository: Option<&'static str>,
    revision: Option<&'static str>,
    total: u64,
    free: Option<u64>,
    steps: Vec<model_install::StepState>,
    /// What earlier versions downloaded and this one does not read. Nothing
    /// of it is removed.
    old: u64,
}

/// The files under `directory`, links not followed.
fn size_of(directory: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| Some((entry.metadata().ok()?, entry.path())))
        .map(|(meta, path)| match () {
            () if meta.is_dir() => size_of(&path),
            () if meta.is_file() => meta.len(),
            () => 0,
        })
        .sum()
}

/// The model folders beside the two in use and the settings.
fn old_models(detection: &std::path::Path, ocr: &std::path::Path) -> u64 {
    let Some(entries) = detection
        .parent()
        .and_then(|models| std::fs::read_dir(models).ok())
    else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry.path() != detection
                && entry.path() != ocr
                && !entry.file_name().to_string_lossy().starts_with("settings")
                // The transcription models, in a build which reads them.
                && !(cfg!(feature = "audio") && entry.file_name() == "audio")
        })
        .map(|entry| size_of(&entry.path()))
        .sum()
}

struct Places {
    detection: PathBuf,
    ocr: PathBuf,
    #[cfg(feature = "audio")]
    audio: PathBuf,
}

impl Places {
    fn read() -> Result<Self, Error> {
        Ok(Self {
            detection: model_cache::base_directory()?,
            ocr: ocr_cache()?,
            #[cfg(feature = "audio")]
            audio: model_cache::directory("audio")?,
        })
    }

    fn folders(&self) -> model_install::Folders<'_> {
        model_install::Folders {
            detection: &self.detection,
            ocr: &self.ocr,
            #[cfg(feature = "audio")]
            audio: &self.audio,
        }
    }
}

#[tauri::command]
pub(super) async fn get_model_installation() -> Result<Installation, Error> {
    async_runtime::spawn_blocking(|| {
        let places = Places::read()?;
        let folders = places.folders();
        let (repository, revision) = anonym_service::base_pack::identity();
        Ok(Installation {
            repository,
            revision,
            total: model_install::total(),
            free: files::free_bytes(&places.detection),
            steps: model_install::steps(&folders),
            old: old_models(&places.detection, &places.ocr),
        })
    })
    .await
    .map_err(|_| Error::ModelCache)?
}

/// The one click: every pack the names version needs.
#[tauri::command]
pub(super) async fn install_models(app: AppHandle) -> Result<(), Error> {
    #[cfg(feature = "audio")]
    if only_recordings_wait(&Places::read()?) {
        // What reads documents is all there: they keep working while the
        // transcription models come.
        return super::worker(app, |state| {
            let _installing = state.start_installation()?;
            install_all(state)
        })
        .await;
    }
    exclusive(app, |state| {
        let _installing = state.start_installation()?;
        install_all(state)
    })
    .await
}

/// Whether everything but the transcription models is on disk, sizes only.
#[cfg(feature = "audio")]
fn only_recordings_wait(places: &Places) -> bool {
    model_install::steps(&places.folders())
        .iter()
        .all(|s| s.step == model_install::Step::Transcription || s.received == s.bytes)
}

fn install_all(state: &State) -> Result<(), Error> {
    state.installation_cancelled.store(false, Ordering::Release);
    let places = Places::read()?;
    let folders = places.folders();
    let cancelled = || state.installation_cancelled.load(Ordering::Acquire);
    let result = model_install::install(
        &folders,
        || !cancelled(),
        |step, received, total| {
            if let Ok(mut progress) = state.installation.lock() {
                *progress = Some(InstallProgress {
                    step: Some(step),
                    received,
                    total,
                });
            }
        },
    );
    if let Ok(mut progress) = state.installation.lock() {
        *progress = None;
    }
    state.verify_installed();
    match result {
        Err(model_store::Error::Missing) if cancelled() => Err(Error::ModelInstallCancelled),
        other => other.map_err(model_cache::base_error),
    }
}

/// Not an exclusive operation: it stops the one which is running.
#[tauri::command]
pub(super) fn cancel_model_installation(state: tauri::State<'_, State>) {
    state.installation_cancelled.store(true, Ordering::Release);
}

#[tauri::command]
pub(super) async fn import_models_folder(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<bool, Error> {
    exclusive(app, move |state| {
        let Some(source) = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choisir le dossier des modèles préparés")
            .blocking_pick_folder()
        else {
            return Ok(false);
        };
        let source = source.into_path().map_err(|_| Error::InvalidSelection)?;
        let _installing = state.start_installation()?;
        let places = Places::read()?;
        let folders = places.folders();
        if let Ok(mut progress) = state.installation.lock() {
            *progress = Some(InstallProgress {
                step: None,
                received: 0,
                total: 0,
            });
        }
        let result = model_install::import(&folders, &source);
        if let Ok(mut progress) = state.installation.lock() {
            *progress = None;
        }
        state.verify_installed();
        result.map_err(model_cache::base_error)?;
        Ok(true)
    })
    .await
}

#[cfg(feature = "audio")]
impl State {
    pub(super) fn transcription_status(&self) -> ModelStatus {
        *self
            .transcription_status
            .lock()
            .expect("transcription status mutex")
    }

    /// The bytes to install before a recording can be transcribed; `None` once
    /// both models are there and none was found damaged.
    pub(super) fn transcription_missing(&self) -> Option<u64> {
        let damaged = matches!(
            self.transcription_status(),
            ModelStatus::Failed {
                error: Error::ModelInvalid
            }
        );
        let present = model_cache::directory("audio")
            .is_ok_and(|dir| anonym_service::audio_pack::models_present(&dir));
        if present && !damaged {
            return None;
        }
        // Every absent pack comes with the same click.
        let missing = Places::read().ok().map_or(0, |places| {
            let steps = model_install::steps(&places.folders());
            steps
                .iter()
                .map(|step| step.bytes.saturating_sub(step.received))
                .sum()
        });
        Some(if missing == 0 {
            anonym_service::audio_pack::bytes()
        } else {
            missing
        })
    }

    pub(super) fn installation_progress(&self) -> Option<InstallProgress> {
        self.installation.lock().ok().and_then(|progress| *progress)
    }

    /// Verifies the transcription models, without fetching anything.
    fn verify_transcription(&self) {
        let set = |status| {
            *self
                .transcription_status
                .lock()
                .expect("transcription status mutex") = status;
        };
        if matches!(self.transcription_status(), ModelStatus::Ready) {
            return;
        }
        set(ModelStatus::Loading);
        let checked = model_cache::directory("audio").and_then(|dir| {
            anonym_service::audio_pack::prepare(&dir, || false, |_, _| {})
                .map_err(model_cache::base_error)
        });
        set(match checked {
            Ok(()) => ModelStatus::Ready,
            Err(error) => ModelStatus::Failed { error },
        });
    }
}

impl State {
    /// Reads again what is now on disk. Nothing is fetched here.
    fn verify_installed(&self) {
        #[cfg(feature = "audio")]
        self.verify_transcription();
        for kind in [ModelKind::Ocr, ModelKind::Orientation, ModelKind::Slanet] {
            let previous = self.package_status(kind);
            if !matches!(previous, ModelStatus::Ready) {
                let result = fetch_selected(self, kind, || false);
                let _ = self.finish_package(kind, result, Some(previous));
            }
        }
        if self.model_preferences().needs_nemo_model() {
            let _ = refresh_nemo(self, self.model_generation(), false);
        }
    }
}

pub(super) struct ContextualModel {
    preferences: ModelPreferences,
    generation: u64,
    status: ModelStatus,
    cache: Option<PathBuf>,
    nemo_status: ModelStatus,
    nemo_cache: Option<PathBuf>,
    qwen3_status: ModelStatus,
    qwen3_cache: Option<PathBuf>,
}

impl Default for ContextualModel {
    fn default() -> Self {
        Self {
            preferences: ModelPreferences::default(),
            generation: 0,
            status: ModelStatus::Loading,
            cache: None,
            nemo_status: ModelStatus::Idle,
            nemo_cache: None,
            qwen3_status: ModelStatus::Idle,
            qwen3_cache: None,
        }
    }
}

#[derive(Serialize)]
pub(super) struct ContextualStatus {
    #[cfg(feature = "s2-portable")]
    s2_portable: bool,
    #[cfg(feature = "names-dictionary")]
    #[serde(rename = "namesDictionaryAvailable")]
    names_dictionary_available: bool,
    /// The saved detector is not part of this build.
    #[serde(
        rename = "detectorUnavailable",
        skip_serializing_if = "std::ops::Not::not"
    )]
    detector_unavailable: bool,
    #[serde(flatten)]
    preferences: ModelPreferences,
    /// The settings file leaves the default detector out; the screen is always
    /// told which one is used.
    #[serde(rename = "nemo_detector", skip_serializing_if = "Option::is_none")]
    default_detector: Option<NemoDetector>,
    runtime_available: bool,
    cache: ModelStatus,
    qwen3_cache: ModelStatus,
}

fn contextual_runtime_available() -> bool {
    #[cfg(all(feature = "local-llm", not(feature = "s2-portable")))]
    {
        anonym_core::txt::contextual::LocalContextualValidator::supported()
    }
    #[cfg(any(not(feature = "local-llm"), feature = "s2-portable"))]
    {
        false
    }
}

impl State {
    pub(super) fn model_preferences(&self) -> ModelPreferences {
        self.contextual_model
            .lock()
            .expect("contextual model mutex")
            .preferences
    }

    pub(super) fn model_generation(&self) -> u64 {
        self.contextual_model
            .lock()
            .expect("contextual model mutex")
            .generation
    }

    pub(super) fn nemo_status(&self) -> ModelStatus {
        self.contextual_model
            .lock()
            .expect("contextual model mutex")
            .nemo_status
    }

    pub(super) fn nemo_models(&self) -> Result<(u64, PathBuf, Option<PathBuf>), Error> {
        let model = self
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        if model.preferences.needs_nemo_model()
            && model.preferences.nemo_detector
                == super::model_preferences::NemoDetector::Unavailable
        {
            return Err(Error::DetectorUnavailable);
        }
        if !model.preferences.needs_nemo_model()
            || (model.preferences.needs_nemo_llm() && !contextual_runtime_available())
        {
            return Err(Error::OperationUnavailable);
        }
        let cached = |path: &Option<PathBuf>, status| {
            path.clone().ok_or(match status {
                ModelStatus::Failed { error } => error,
                _ => Error::ModelMissing,
            })
        };
        Ok((
            model.generation,
            cached(&model.nemo_cache, model.nemo_status)?,
            if !model.preferences.needs_nemo_llm() {
                None
            } else if model.preferences.needs_qwen3() {
                Some(cached(&model.qwen3_cache, model.qwen3_status)?)
            } else {
                Some(cached(&model.cache, model.status)?)
            },
        ))
    }

    pub(super) fn contextual_status(&self) -> ContextualStatus {
        let model = self
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        ContextualStatus {
            #[cfg(feature = "s2-portable")]
            s2_portable: true,
            #[cfg(feature = "names-dictionary")]
            names_dictionary_available: true,
            detector_unavailable: model.preferences.nemo_detector
                == super::model_preferences::NemoDetector::Unavailable,
            preferences: model.preferences,
            default_detector: Some(model.preferences.nemo_detector)
                .filter(super::model_preferences::is_default_detector),
            runtime_available: contextual_runtime_available(),
            cache: model.status,
            qwen3_cache: model.qwen3_status,
        }
    }

    #[cfg(feature = "local-llm")]
    pub(super) fn assistance_model(&self, augmentation: bool) -> Option<(u64, PathBuf)> {
        let model = self.contextual_model.lock().ok()?;
        let enabled = if augmentation {
            model.preferences.augmentation_enabled
        } else {
            model.preferences.contextual_enabled
        };
        if !enabled || !contextual_runtime_available() {
            return None;
        }
        Some((model.generation, model.cache.clone()?))
    }

    fn begin_contextual(&self, preferences: Option<ModelPreferences>) -> Result<u64, Error> {
        // Preferences are already disabled during import in the UI. Hold the
        // same slot here so IPC callers cannot change Qwen during an active run.
        let import = self.import_job.lock().map_err(|_| Error::ModelCache)?;
        let mut model = self
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        let mut clear_device = false;
        #[cfg(feature = "local-llm")]
        let mut unload_assistance = false;
        if let Some(preferences) = preferences {
            let preferences = preferences.for_distribution();
            let detector_changed = model.preferences.nemo_detector != preferences.nemo_detector;
            clear_device = detector_changed
                || model.preferences.nemo_llm_enabled != preferences.nemo_llm_enabled
                || model.preferences.detection_engine != preferences.detection_engine
                || model.preferences.nemo_llm != preferences.nemo_llm;
            if import.is_some()
                && (clear_device || model.preferences.nemo_profile != preferences.nemo_profile)
            {
                return Err(Error::Busy);
            }
            preferences.write()?;
            if detector_changed {
                model.nemo_cache = None;
            }
            #[cfg(feature = "local-llm")]
            {
                unload_assistance = preferences.needs_nemo_model() && !preferences.needs_nemo_llm();
            }
            model.preferences = preferences;
        }
        let generation = reset_generation(&mut model);
        drop(model);
        drop(import);
        if clear_device {
            *self
                .nemo_qwen_device
                .lock()
                .map_err(|_| Error::ModelCache)? = None;
        }
        #[cfg(feature = "local-llm")]
        if unload_assistance {
            // A previous M8 review may have loaded the shared model. Do not
            // keep it active once the user selects deterministic NeMo.
            *self
                .contextual_validator
                .lock()
                .map_err(|_| Error::ModelCache)? = None;
        }
        Ok(generation)
    }
}

fn reset_generation(model: &mut ContextualModel) -> u64 {
    model.generation += 1;
    model.status = if !model.preferences.needs_contextual_model() || !contextual_runtime_available()
    {
        model.cache = None;
        ModelStatus::Idle
    } else if model.cache.is_some() {
        ModelStatus::Ready
    } else {
        ModelStatus::Loading
    };
    model.nemo_status = if !model.preferences.needs_nemo_model() {
        model.nemo_cache = None;
        ModelStatus::Idle
    } else if model.nemo_cache.is_some() {
        ModelStatus::Ready
    } else {
        ModelStatus::Loading
    };
    model.qwen3_status = if !model.preferences.needs_qwen3() {
        model.qwen3_cache = None;
        ModelStatus::Idle
    } else if !contextual_runtime_available() {
        ModelStatus::Failed {
            error: Error::OperationUnavailable,
        }
    } else if model.qwen3_cache.is_some() {
        ModelStatus::Ready
    } else {
        ModelStatus::Loading
    };
    model.generation
}

impl State {
    fn download_language_model(&self, kind: ModelKind) -> Result<(), Error> {
        if !contextual_runtime_available() {
            return Err(Error::OperationUnavailable);
        }
        let generation = self.begin_contextual(None)?;
        if kind == ModelKind::Qwen3 {
            refresh_qwen3(self, generation, true);
        } else {
            refresh_contextual(self, generation, true);
        }
        let model = self
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        match if kind == ModelKind::Qwen3 {
            model.qwen3_status
        } else {
            model.status
        } {
            ModelStatus::Failed { error } => Err(error),
            _ => Ok(()),
        }
    }
}

fn refresh_qwen3(state: &State, generation: u64, allow_network: bool) {
    if !contextual_runtime_available() {
        return;
    }
    {
        let model = state
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        if model.generation != generation
            || !model.preferences.needs_qwen3()
            || model.qwen3_cache.is_some()
        {
            return;
        }
    }
    let allowed = || allow_network && state.model_generation() == generation;
    let result = model_cache::qwen3(allowed(), allowed, |received, total| {
        let mut model = state
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        if model.generation == generation {
            model.qwen3_status = ModelStatus::Downloading { received, total };
        }
    });
    let mut model = state
        .contextual_model
        .lock()
        .expect("contextual model mutex");
    if model.generation == generation && model.qwen3_cache.is_none() {
        match result {
            Ok(path) => {
                model.qwen3_cache = Some(path);
                model.qwen3_status = ModelStatus::Ready;
            }
            Err(error) => model.qwen3_status = ModelStatus::Failed { error },
        }
    }
}

fn refresh_nemo(state: &State, generation: u64, allow_network: bool) -> Result<(), Error> {
    let use_c11 = {
        let model = state
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        if model.generation != generation || !model.preferences.needs_nemo_model() {
            return Err(Error::OperationUnavailable);
        }
        if model.nemo_cache.is_some() {
            return Ok(());
        }
        model.preferences.uses_c11()
    };
    let allowed = || allow_network && state.model_generation() == generation;
    let progress = |received, total| {
        let mut model = state
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        if model.generation == generation {
            model.nemo_status = ModelStatus::Downloading { received, total };
        }
    };
    let result = if use_c11 {
        model_cache::gliner25_base(allowed, progress)
    } else {
        model_cache::gliner2(allowed, progress)
    };
    let mut model = state
        .contextual_model
        .lock()
        .expect("contextual model mutex");
    if model.generation != generation {
        return Err(Error::OperationUnavailable);
    }
    match result {
        Ok(path) => {
            model.nemo_cache = Some(path);
            model.nemo_status = ModelStatus::Ready;
            Ok(())
        }
        Err(error) => {
            if model.nemo_cache.is_none() {
                model.nemo_status = ModelStatus::Failed { error };
            }
            Err(error)
        }
    }
}

fn refresh_contextual(state: &State, generation: u64, allow_network: bool) {
    // A package built without the optional runtime must not download its model.
    if !contextual_runtime_available() {
        return;
    }
    {
        let model = state
            .contextual_model
            .lock()
            .expect("contextual model mutex");
        if model.generation != generation
            || !model.preferences.needs_contextual_model()
            || model.cache.is_some()
        {
            return;
        }
    }
    let result = model_cache::contextual(
        allow_network,
        || allow_network && state.model_generation() == generation,
        |received, total| {
            let mut model = state
                .contextual_model
                .lock()
                .expect("contextual model mutex");
            if model.generation == generation {
                model.status = ModelStatus::Downloading { received, total };
            }
        },
    );
    let mut model = state
        .contextual_model
        .lock()
        .expect("contextual model mutex");
    if model.generation == generation {
        match result {
            Ok(path) => {
                model.cache = Some(path);
                model.status = ModelStatus::Ready;
            }
            Err(error) => {
                model.status = ModelStatus::Failed { error };
            }
        }
    }
}

#[tauri::command]
pub(super) async fn set_model_preferences(
    app: AppHandle,
    preferences: ModelPreferences,
) -> Result<(), Error> {
    let worker = app.clone();
    let generation = async_runtime::spawn_blocking(move || {
        worker.state::<State>().begin_contextual(Some(preferences))
    })
    .await
    .map_err(|_| Error::ModelCache)??;
    check_caches(&app, generation);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::model_preferences::{DetectionEngine, NemoLlm};
    use super::*;

    #[test]
    fn disabled_ne_mo_drops_qwen_paths_but_retains_verified_detector() {
        let mut model = ContextualModel {
            preferences: ModelPreferences {
                detection_engine: DetectionEngine::Nemo,
                nemo_llm: NemoLlm::Qwen34bInstruct2507,
                nemo_llm_enabled: false,
                ..ModelPreferences::default()
            },
            cache: Some(PathBuf::from("qwen25.gguf")),
            qwen3_cache: Some(PathBuf::from("qwen3.gguf")),
            nemo_cache: Some(PathBuf::from("verified-gliner2")),
            ..ContextualModel::default()
        };
        let generation = reset_generation(&mut model);
        assert!(model.cache.is_none() && model.qwen3_cache.is_none());
        assert!(matches!(model.status, ModelStatus::Idle));
        assert!(matches!(model.qwen3_status, ModelStatus::Idle));
        assert!(model.nemo_cache.is_some());
        assert!(matches!(model.nemo_status, ModelStatus::Ready));
        model.preferences.nemo_llm_enabled = true;
        assert!(reset_generation(&mut model) > generation);
        assert!(matches!(
            model.qwen3_status,
            ModelStatus::Loading
                | ModelStatus::Failed {
                    error: Error::OperationUnavailable
                }
        ));
        assert!(matches!(model.nemo_status, ModelStatus::Ready));
    }

    /// A detector this build does not know is readable, refuses the import, and
    /// stops refusing once the user selects another one in Options.
    #[cfg(all(feature = "s2-portable", not(feature = "names-dictionary")))]
    #[test]
    fn an_unknown_saved_detector_is_readable_blocks_import_and_is_replaceable() {
        use super::super::model_preferences::NemoDetector;
        let state = State::default();
        {
            let mut model = state.contextual_model.lock().unwrap();
            model.preferences = serde_json::from_str::<ModelPreferences>(
                r#"{"contextual_enabled":false,"automatic_downloads":false,"nemo_detector":"from_a_newer_build"}"#,
            )
            .unwrap()
            .for_distribution();
            // A verified model cache is present: only the detector blocks.
            model.nemo_cache = Some(PathBuf::from("verified-gliner2"));
            reset_generation(&mut model);
        }
        let status = serde_json::to_value(state.contextual_status()).unwrap();
        assert_eq!(status["nemo_detector"], "unavailable");
        assert_eq!(status["detectorUnavailable"], true);
        assert_eq!(status["cache"]["state"], "idle");
        assert_eq!(state.nemo_models().err(), Some(Error::DetectorUnavailable));

        // What `begin_contextual` does after the selector sends a valid detector.
        {
            let mut model = state.contextual_model.lock().unwrap();
            let chosen = ModelPreferences {
                nemo_detector: NemoDetector::C11,
                ..model.preferences
            }
            .for_distribution();
            assert_eq!(chosen.nemo_detector, NemoDetector::C11);
            model.preferences = chosen;
            model.nemo_cache = Some(PathBuf::from("verified-c11"));
            reset_generation(&mut model);
        }
        let status = serde_json::to_value(state.contextual_status()).unwrap();
        assert_eq!(status["nemo_detector"], "c11");
        assert!(status.get("detectorUnavailable").is_none());
        assert_eq!(
            state.nemo_models().unwrap().1,
            PathBuf::from("verified-c11")
        );
    }

    /// The screen tests start from this file: it is what a first start of the
    /// names version really sends.
    #[cfg(feature = "names-dictionary")]
    #[test]
    fn a_first_start_sends_the_status_the_screen_is_tested_with() {
        let state = State::default();
        reset_generation(&mut state.contextual_model.lock().unwrap());
        let sent = serde_json::to_value(state.contextual_status()).unwrap();
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../../../src/test-names-status.json")).unwrap();
        assert_eq!(sent, expected);
    }

    #[test]
    fn old_models_are_counted_and_nothing_else() {
        let models = tempfile::tempdir().unwrap();
        let folder = |name: &str, bytes: usize| {
            let path = models.path().join(name).join("pack");
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("file"), vec![0; bytes]).unwrap();
            models.path().join(name)
        };
        let (detection, ocr) = (folder("gliner25-base", 3), folder("ocr", 5));
        folder("settings-s2", 7);
        folder("gliner2", 11);
        folder("gliner25-c11", 13);
        assert_eq!(old_models(&detection, &ocr), 24);
    }
}
