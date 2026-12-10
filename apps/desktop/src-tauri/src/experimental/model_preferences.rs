use super::{Error, files::validate_local, model_cache};
use anonym_core::inference::device::DevicePreference;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read},
    path::Path,
};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelPreferences {
    pub contextual_enabled: bool,
    #[serde(default)]
    pub augmentation_enabled: bool,
    pub automatic_downloads: bool,
    #[serde(default)]
    pub provision_orientation: bool,
    #[serde(default)]
    pub provision_tables: bool,
    #[serde(default)]
    pub inference_device: DevicePreference,
}

impl Default for ModelPreferences {
    fn default() -> Self {
        Self {
            contextual_enabled: false,
            augmentation_enabled: false,
            automatic_downloads: true,
            provision_orientation: false,
            provision_tables: false,
            inference_device: DevicePreference::Auto,
        }
    }
}

impl ModelPreferences {
    pub(super) fn needs_contextual_model(self) -> bool {
        self.contextual_enabled || self.augmentation_enabled
    }

    pub(super) fn read() -> Result<Self, Error> {
        Self::read_at(&model_cache::directory("settings")?)
    }

    fn read_at(dir: &Path) -> Result<Self, Error> {
        let path = dir.join("models.json");
        validate_local(&path, true).map_err(|_| Error::ModelCache)?;
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => return Err(Error::ModelCache),
        };
        let mut bytes = Vec::new();
        file.take(1025)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::ModelCache)?;
        if bytes.len() > 1024 {
            return Err(Error::ModelCache);
        }
        serde_json::from_slice(&bytes).map_err(|_| Error::ModelCache)
    }

    pub(super) fn write(self) -> Result<(), Error> {
        self.write_at(&model_cache::directory("settings")?)
    }

    fn write_at(self, dir: &Path) -> Result<(), Error> {
        let _lock = model_cache::lock(dir)?;
        let path = dir.join("models.json");
        validate_local(&path, true).map_err(|_| Error::ModelCache)?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| Error::ModelCache)?;
        serde_json::to_writer(&mut file, &self).map_err(|_| Error::ModelCache)?;
        file.as_file().sync_all().map_err(|_| Error::ModelCache)?;
        file.persist(path).map_err(|_| Error::ModelCache)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_preferences_do_not_activate_the_optional_model() {
        let dir = tempfile::tempdir().unwrap();
        let preferences = ModelPreferences::read_at(dir.path()).unwrap();
        assert!(!preferences.contextual_enabled);
        assert!(!preferences.augmentation_enabled);
        assert!(preferences.automatic_downloads);
    }

    #[test]
    fn opt_out_reopens_without_falling_back_on_malformed_settings() {
        let dir = tempfile::tempdir().unwrap();
        ModelPreferences {
            contextual_enabled: true,
            augmentation_enabled: false,
            automatic_downloads: false,
            provision_orientation: true,
            provision_tables: false,
            inference_device: DevicePreference::Cpu,
        }
        .write_at(dir.path())
        .unwrap();
        let reopened = ModelPreferences::read_at(dir.path()).unwrap();
        assert!(reopened.contextual_enabled);
        assert!(!reopened.automatic_downloads);
        assert!(reopened.provision_orientation);
        assert!(!reopened.provision_tables);
        assert_eq!(reopened.inference_device, DevicePreference::Cpu);
        std::fs::write(dir.path().join("models.json"), b"broken").unwrap();
        assert!(matches!(
            ModelPreferences::read_at(dir.path()),
            Err(Error::ModelCache)
        ));
    }
}
