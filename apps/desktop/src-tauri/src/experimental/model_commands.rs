//! Model provisioning isolated from document import and analysis.
use super::{Error, ModelStatus, State, binary_assets, exclusive, model_cache};
use anonym_service::ocr_preview::cache;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ModelKind {
    Gliner,
    Ocr,
    Orientation,
    Slanet,
}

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

fn cache_error(error: cache::Error) -> Error {
    match error {
        cache::Error::Download => Error::OcrModelDownload,
        cache::Error::Integrity => Error::OcrModelInvalid,
        cache::Error::Local => Error::OcrModelCache,
    }
}

/// Startup may inspect and hash local assets; only explicit commands can fetch.
pub(super) fn initialize_offline(state: &State) {
    for kind in [
        ModelKind::Ocr,
        ModelKind::Orientation,
        ModelKind::Slanet,
        ModelKind::Gliner,
    ] {
        let result = match kind {
            ModelKind::Gliner => model_cache::verified_cache().map(Some),
            ModelKind::Slanet => ocr_cache().and_then(|path| {
                cache::slanet_ready(&path)
                    .map_err(cache_error)?
                    .then_some(None)
                    .ok_or(Error::ModelMissing)
            }),
            ModelKind::Ocr | ModelKind::Orientation => ocr_cache().and_then(|path| {
                let ready = if matches!(kind, ModelKind::Ocr) {
                    cache::base_ready(&path)
                } else {
                    cache::orientation_ready(&path)
                }
                .map_err(cache_error)?;
                if ready {
                    Ok(None)
                } else {
                    Err(if matches!(kind, ModelKind::Ocr) {
                        Error::OcrModelMissing
                    } else {
                        Error::ModelMissing
                    })
                }
            }),
        };
        let _ = state.finish_package(kind, result, None);
    }
}

fn install_local(kind: ModelKind, source: &Path) -> Result<Option<PathBuf>, Error> {
    let install: fn(&Path, &Path) -> Result<(), cache::Error> = match kind {
        ModelKind::Gliner => return model_cache::import_pack(source).map(Some),
        ModelKind::Ocr => cache::import_base,
        ModelKind::Orientation => cache::import_orientation,
        ModelKind::Slanet => cache::import_slanet,
    };
    let path = ocr_cache()?;
    let _lock = model_cache::lock(&path).map_err(|_| Error::OcrModelCache)?;
    install(&path, source).map_err(cache_error)?;
    Ok(None)
}

fn fetch_selected(state: &State, kind: ModelKind) -> Result<Option<PathBuf>, Error> {
    match kind {
        ModelKind::Gliner => model_cache::prepare(|received, total| {
            state.set_model_status(ModelStatus::Downloading { received, total });
        })
        .map(Some),
        ModelKind::Slanet => Err(Error::OperationUnavailable),
        ModelKind::Ocr | ModelKind::Orientation => {
            let path = ocr_cache()?;
            let _lock = model_cache::lock(&path).map_err(|_| Error::OcrModelCache)?;
            if matches!(kind, ModelKind::Ocr) {
                let legacy = binary_assets().ok().map(|assets| assets.join("ocr"));
                cache::prepare(&path, legacy.as_deref())
            } else {
                cache::prepare_orientation(&path)
            }
            .map_err(cache_error)?;
            Ok(None)
        }
    }
}

#[tauri::command]
pub(super) async fn download_models(app: AppHandle, kind: ModelKind) -> Result<(), Error> {
    if matches!(kind, ModelKind::Slanet) {
        return Err(Error::OperationUnavailable);
    }
    exclusive(app, move |state| {
        let previous = state.package_status(kind);
        state.set_package_status(kind, ModelStatus::Loading);
        let result = fetch_selected(state, kind);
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
        let dialog = window.dialog().file().set_parent(&window);
        let source = match kind {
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
            ModelKind::Slanet => dialog
                .set_title("Choisir le fichier ONNX officiel SLANet+")
                .add_filter("Modèle ONNX", &["onnx"])
                .blocking_pick_file(),
        };
        let Some(source) = source else {
            return Ok(false);
        };
        let source = source.into_path().map_err(|_| Error::InvalidSelection)?;
        let previous = state.package_status(kind);
        state.set_package_status(kind, ModelStatus::Loading);
        let result = install_local(kind, &source);
        state.finish_package(kind, result, Some(previous))?;
        Ok(true)
    })
    .await
}
