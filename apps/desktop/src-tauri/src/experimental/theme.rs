//! The appearance choice, the only interface setting PseudoCraft remembers.
//! The window is incognito, so browser storage is lost when it closes.
use super::{Error, files::validate_local, model_preferences::ModelPreferences};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::Path,
};

const FILE: &str = "theme";
const LIMIT: u64 = 16;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Theme {
    #[default]
    Windows,
    Clair,
    Nuit,
}

impl Theme {
    fn name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Clair => "clair",
            Self::Nuit => "nuit",
        }
    }

    /// A missing, unreadable, oversized or unknown file means "like Windows":
    /// the choice never prevents PseudoCraft from starting.
    fn read_at(dir: &Path) -> Self {
        let path = dir.join(FILE);
        if validate_local(&path, true).is_err() {
            return Self::Windows;
        }
        let mut bytes = Vec::new();
        let read =
            std::fs::File::open(path).and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes));
        if read.is_err() {
            return Self::Windows;
        }
        [Self::Clair, Self::Nuit]
            .into_iter()
            .find(|theme| theme.name().as_bytes() == bytes)
            .unwrap_or_default()
    }

    fn write_at(self, dir: &Path) -> Result<(), Error> {
        let path = dir.join(FILE);
        validate_local(&path, true).map_err(|_| Error::ModelCache)?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| Error::ModelCache)?;
        file.write_all(self.name().as_bytes())
            .and_then(|()| file.as_file().sync_all())
            .map_err(|_| Error::ModelCache)?;
        file.persist(path).map_err(|_| Error::ModelCache)?;
        Ok(())
    }
}

#[tauri::command]
pub(super) async fn get_theme() -> Theme {
    ModelPreferences::settings_directory()
        .map(|dir| Theme::read_at(&dir))
        .unwrap_or_default()
}

#[tauri::command]
pub(super) async fn set_theme(theme: Theme) -> Result<(), Error> {
    theme.write_at(&ModelPreferences::settings_directory()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_survives_and_is_kept_out_of_the_model_settings() {
        let dir = tempfile::tempdir().unwrap();
        for theme in [Theme::Nuit, Theme::Clair, Theme::Windows] {
            theme.write_at(dir.path()).unwrap();
            assert_eq!(Theme::read_at(dir.path()), theme);
        }
        assert!(!dir.path().join("models.json").exists());
    }

    #[test]
    fn a_missing_file_means_windows() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Theme::read_at(dir.path()), Theme::Windows);
    }

    #[test]
    fn an_unreadable_file_means_windows() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(FILE)).unwrap();
        assert_eq!(Theme::read_at(dir.path()), Theme::Windows);
        assert!(Theme::Nuit.write_at(dir.path()).is_err());
    }

    #[test]
    fn an_oversized_or_unknown_file_means_windows() {
        let dir = tempfile::tempdir().unwrap();
        for content in [
            "nuit".repeat(5),
            "clair\n".into(),
            "sombre".into(),
            String::new(),
        ] {
            std::fs::write(dir.path().join(FILE), content).unwrap();
            assert_eq!(Theme::read_at(dir.path()), Theme::Windows);
        }
    }

    #[test]
    fn the_command_accepts_only_the_three_choices() {
        use serde::de::value::{Error as NameError, StrDeserializer};
        let parse = |name| Theme::deserialize(StrDeserializer::<NameError>::new(name));
        for name in ["windows", "clair", "nuit"] {
            assert_eq!(parse(name).unwrap().name(), name);
        }
        for name in ["Nuit", "dark", "", "clair "] {
            assert!(parse(name).is_err());
        }
    }
}
