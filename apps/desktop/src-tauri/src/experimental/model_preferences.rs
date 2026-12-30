use super::{Error, files::validate_local, model_cache};
use anonym_core::inference::device::DevicePreference;
use anonym_core::nemo_runtime::NemoPromptProfile;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read},
    path::Path,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum DetectionEngine {
    #[default]
    M8,
    Nemo,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum NemoProfile {
    #[default]
    Reference,
    LegalFr,
    #[cfg(feature = "s2-portable")]
    ExperimentalS2,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) enum NemoLlm {
    #[default]
    #[serde(rename = "qwen_2_5_1_5b")]
    Qwen2515b,
    #[serde(rename = "qwen_3_4b_instruct_2507")]
    Qwen34bInstruct2507,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum NemoDetector {
    #[default]
    N0,
    C11,
    #[cfg(feature = "names-dictionary")]
    #[serde(rename = "gliner25_c11_names")]
    Gliner25C11Names,
    /// A saved detector this build does not provide. It blocks analysis: it
    /// never silently becomes N0 or standard C11.
    Unavailable,
}

/// Read a detector name, keeping an unknown one visible as unavailable.
fn saved_detector<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<NemoDetector, D::Error> {
    use serde::de::value::{Error as NameError, StringDeserializer};
    let name = String::deserialize(deserializer)?;
    // The lexical review was removed: its saved choice is the default again.
    if name == "gliner25_c11_hybrid" {
        return Ok(default_detector());
    }
    Ok(
        NemoDetector::deserialize(StringDeserializer::<NameError>::new(name))
            .unwrap_or(NemoDetector::Unavailable),
    )
}

/// The detector a profile without a saved choice uses: the names dictionary
/// in a build which offers it, N0 otherwise.
fn default_detector() -> NemoDetector {
    #[cfg(feature = "names-dictionary")]
    return NemoDetector::Gliner25C11Names;
    #[cfg(not(feature = "names-dictionary"))]
    NemoDetector::N0
}

/// Only the default is left out of the file, so an explicit N0 survives a
/// build whose default is another detector.
pub(super) fn is_default_detector(model: &NemoDetector) -> bool {
    *model == default_detector()
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelPreferences {
    pub contextual_enabled: bool,
    #[serde(default)]
    pub augmentation_enabled: bool,
    /// Read and written for saved settings only: nothing downloads without a
    /// click, whatever it says.
    pub automatic_downloads: bool,
    #[serde(default)]
    pub provision_orientation: bool,
    #[serde(default)]
    pub provision_tables: bool,
    #[serde(default)]
    pub inference_device: DevicePreference,
    #[serde(default)]
    pub detection_engine: DetectionEngine,
    #[serde(default)]
    pub nemo_profile: NemoProfile,
    #[serde(
        default = "default_detector",
        deserialize_with = "saved_detector",
        skip_serializing_if = "is_default_detector"
    )]
    pub nemo_detector: NemoDetector,
    #[serde(default)]
    pub nemo_llm: NemoLlm,
    #[serde(default = "enabled", skip_serializing_if = "is_enabled")]
    pub nemo_llm_enabled: bool,
    #[serde(default, skip_serializing_if = "reference_prompt")]
    pub nemo_prompt_profile: NemoPromptProfile,
}

fn enabled() -> bool {
    true
}

fn is_enabled(value: &bool) -> bool {
    *value
}

fn reference_prompt(profile: &NemoPromptProfile) -> bool {
    *profile == NemoPromptProfile::Reference
}

impl Default for ModelPreferences {
    fn default() -> Self {
        Self {
            contextual_enabled: false,
            augmentation_enabled: false,
            automatic_downloads: false,
            provision_orientation: false,
            provision_tables: false,
            inference_device: DevicePreference::Auto,
            detection_engine: DetectionEngine::M8,
            #[cfg(not(feature = "s2-portable"))]
            nemo_profile: NemoProfile::Reference,
            #[cfg(feature = "s2-portable")]
            nemo_profile: NemoProfile::ExperimentalS2,
            nemo_detector: default_detector(),
            nemo_llm: NemoLlm::Qwen2515b,
            nemo_llm_enabled: true,
            nemo_prompt_profile: NemoPromptProfile::Reference,
        }
        .for_distribution()
    }
}

impl ModelPreferences {
    /// The names version has one detection, whatever a test version saved: no
    /// choice is offered, so none is kept.
    #[cfg(feature = "names-dictionary")]
    pub(super) fn for_distribution(mut self) -> Self {
        self.contextual_enabled = false;
        self.augmentation_enabled = false;
        self.inference_device = DevicePreference::Cpu;
        self.detection_engine = DetectionEngine::Nemo;
        self.nemo_llm_enabled = false;
        self.nemo_profile = NemoProfile::ExperimentalS2;
        self.nemo_detector = NemoDetector::Gliner25C11Names;
        self
    }

    #[cfg(all(feature = "s2-portable", not(feature = "names-dictionary")))]
    pub(super) fn for_distribution(mut self) -> Self {
        self.contextual_enabled = false;
        self.augmentation_enabled = false;
        self.inference_device = DevicePreference::Cpu;
        self.detection_engine = DetectionEngine::Nemo;
        self.nemo_llm_enabled = false;
        if self.nemo_profile == NemoProfile::Reference {
            self.nemo_profile = NemoProfile::ExperimentalS2;
        }
        if self.nemo_profile != NemoProfile::ExperimentalS2
            && self.nemo_detector != NemoDetector::Unavailable
        {
            self.nemo_detector = NemoDetector::N0;
        }
        self
    }

    /// Without the S2 profile this build has one detector and no selector, so
    /// a saved name cannot be shown or changed: it is N0, not a hidden block.
    #[cfg(not(feature = "s2-portable"))]
    pub(super) fn for_distribution(mut self) -> Self {
        self.nemo_detector = NemoDetector::N0;
        self
    }

    pub(super) fn uses_c11(self) -> bool {
        self.nemo_detector == NemoDetector::C11 || self.uses_names()
    }

    pub(super) fn uses_names(self) -> bool {
        #[cfg(feature = "names-dictionary")]
        {
            self.nemo_detector == NemoDetector::Gliner25C11Names
                && self.nemo_profile == NemoProfile::ExperimentalS2
        }
        #[cfg(not(feature = "names-dictionary"))]
        {
            false
        }
    }

    const SETTINGS: &str = if cfg!(feature = "s2-portable") {
        "settings-s2"
    } else {
        "settings"
    };

    pub(super) fn needs_contextual_model(self) -> bool {
        if self.needs_nemo_model() && !self.nemo_llm_enabled {
            return false;
        }
        self.contextual_enabled
            || self.augmentation_enabled
            || (self.needs_nemo_llm() && self.nemo_llm == NemoLlm::Qwen2515b)
    }

    pub(super) fn needs_nemo_model(self) -> bool {
        self.detection_engine == DetectionEngine::Nemo
    }

    pub(super) fn needs_nemo_llm(self) -> bool {
        self.needs_nemo_model() && self.nemo_llm_enabled
    }

    pub(super) fn needs_qwen3(self) -> bool {
        self.needs_nemo_llm() && self.nemo_llm == NemoLlm::Qwen34bInstruct2507
    }

    /// Where this distribution keeps its settings.
    pub(super) fn settings_directory() -> Result<std::path::PathBuf, Error> {
        model_cache::directory(Self::SETTINGS)
    }

    pub(super) fn read() -> Result<Self, Error> {
        Self::read_at(&model_cache::directory(Self::SETTINGS)?).map(Self::for_distribution)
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
        self.write_at(&model_cache::directory(Self::SETTINGS)?)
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
        assert!(!preferences.automatic_downloads);
    }

    #[test]
    fn legacy_defaults_to_m8_and_nemo_profile_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.json"),
            br#"{"contextual_enabled":false,"automatic_downloads":false}"#,
        )
        .unwrap();
        let legacy = ModelPreferences::read_at(dir.path()).unwrap();
        assert_eq!(legacy.detection_engine, DetectionEngine::M8);
        assert_eq!(legacy.nemo_prompt_profile, NemoPromptProfile::Reference);
        assert!(
            serde_json::to_value(legacy)
                .unwrap()
                .get("nemo_prompt_profile")
                .is_none()
        );
        assert!(!legacy.needs_contextual_model());
        ModelPreferences {
            detection_engine: DetectionEngine::Nemo,
            nemo_profile: NemoProfile::LegalFr,
            nemo_prompt_profile: NemoPromptProfile::QwenCompact,
            ..legacy
        }
        .write_at(dir.path())
        .unwrap();
        let reopened = ModelPreferences::read_at(dir.path()).unwrap();
        assert_eq!(reopened.detection_engine, DetectionEngine::Nemo);
        assert_eq!(reopened.nemo_profile, NemoProfile::LegalFr);
        assert_eq!(reopened.nemo_prompt_profile, NemoPromptProfile::QwenCompact);
        assert_eq!(reopened.nemo_llm, NemoLlm::Qwen2515b);
        assert!(reopened.needs_contextual_model());
        assert!(!reopened.contextual_enabled);
        assert!(!reopened.augmentation_enabled);
    }

    #[test]
    fn nemo_llm_opt_out_persists_without_needing_either_qwen_model() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings: ModelPreferences = serde_json::from_str(
            r#"{"contextual_enabled":true,"augmentation_enabled":true,"automatic_downloads":true,"detection_engine":"nemo","nemo_llm":"qwen_3_4b_instruct_2507"}"#,
        ).unwrap();
        assert!(settings.nemo_llm_enabled && settings.needs_qwen3());
        assert!(
            serde_json::to_value(settings)
                .unwrap()
                .get("nemo_llm_enabled")
                .is_none()
        );
        settings.nemo_llm_enabled = false;
        settings.write_at(dir.path()).unwrap();
        let mut reopened = ModelPreferences::read_at(dir.path()).unwrap();
        assert!(reopened.needs_nemo_model());
        assert!(!reopened.needs_contextual_model() && !reopened.needs_qwen3());
        reopened.nemo_llm = NemoLlm::Qwen2515b;
        assert!(!reopened.needs_contextual_model() && !reopened.needs_qwen3());
        reopened.nemo_llm_enabled = true;
        assert!(reopened.needs_contextual_model());
        reopened.nemo_llm_enabled = false;
        reopened.detection_engine = DetectionEngine::M8;
        assert!(
            reopened.needs_contextual_model(),
            "preserve explicit M8 settings"
        );
    }

    // The names version has one detector: see the test of its saved choices.
    #[cfg(all(feature = "s2-portable", not(feature = "names-dictionary")))]
    #[test]
    fn an_unknown_saved_detector_stays_unavailable_instead_of_becoming_n0() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.json"),
            br#"{"contextual_enabled":false,"automatic_downloads":false,"nemo_detector":"not_in_this_build"}"#,
        )
        .unwrap();
        let saved = ModelPreferences::read_at(dir.path())
            .unwrap()
            .for_distribution();
        assert_eq!(saved.nemo_detector, NemoDetector::Unavailable);
        assert!(!saved.uses_c11() && !saved.uses_names());
    }

    #[test]
    fn the_removed_lexical_review_choice_reads_as_the_default_detector() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.json"),
            br#"{"contextual_enabled":false,"automatic_downloads":false,"nemo_detector":"gliner25_c11_hybrid"}"#,
        )
        .unwrap();
        let saved = ModelPreferences::read_at(dir.path())
            .unwrap()
            .for_distribution();
        assert_eq!(
            saved.nemo_detector,
            ModelPreferences::default().nemo_detector
        );
    }

    #[cfg(not(feature = "s2-portable"))]
    #[test]
    fn a_build_without_a_detector_selector_never_blocks_on_a_saved_name() {
        let saved = ModelPreferences {
            nemo_detector: NemoDetector::Unavailable,
            ..ModelPreferences::default()
        };
        assert_eq!(saved.for_distribution().nemo_detector, NemoDetector::N0);
    }

    #[cfg(feature = "names-dictionary")]
    #[test]
    fn the_names_detector_is_saved_and_needs_its_profile() {
        let dir = tempfile::tempdir().unwrap();
        ModelPreferences {
            nemo_detector: NemoDetector::Gliner25C11Names,
            ..ModelPreferences::default()
        }
        .write_at(dir.path())
        .unwrap();
        let saved = ModelPreferences::read_at(dir.path())
            .unwrap()
            .for_distribution();
        assert!(saved.uses_names() && saved.uses_c11());
    }

    /// Whatever an earlier test version saved, the names version reads with
    /// the names dictionary.
    #[cfg(feature = "names-dictionary")]
    #[test]
    fn the_names_version_keeps_no_other_saved_choice() {
        for saved in [
            r#""nemo_detector":"n0""#,
            r#""nemo_detector":"c11""#,
            r#""nemo_detector":"from_a_newer_build""#,
            r#""nemo_profile":"legal_fr""#,
        ] {
            let read = serde_json::from_str::<ModelPreferences>(&format!(
                r#"{{"contextual_enabled":true,"automatic_downloads":false,{saved}}}"#
            ))
            .unwrap()
            .for_distribution();
            assert!(read.uses_names(), "{saved}");
            assert_eq!(read.nemo_profile, NemoProfile::ExperimentalS2);
        }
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
            ..ModelPreferences::default()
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

    #[test]
    fn the_default_detector_is_the_names_one_only_where_the_build_offers_it() {
        let saved: ModelPreferences =
            serde_json::from_slice(br#"{"contextual_enabled":false,"automatic_downloads":false}"#)
                .unwrap();
        #[cfg(feature = "names-dictionary")]
        assert_eq!(saved.nemo_detector, NemoDetector::Gliner25C11Names);
        #[cfg(not(feature = "names-dictionary"))]
        assert_eq!(saved.nemo_detector, NemoDetector::N0);
        assert_eq!(
            saved.nemo_detector,
            ModelPreferences::default().nemo_detector
        );
    }

    #[cfg(feature = "s2-portable")]
    #[test]
    fn an_explicit_n0_choice_is_written_and_read_back_whatever_the_default() {
        let chosen = ModelPreferences {
            nemo_detector: NemoDetector::N0,
            ..ModelPreferences::default()
        };
        let bytes = serde_json::to_vec(&chosen).unwrap();
        let reopened: ModelPreferences = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(reopened.nemo_detector, NemoDetector::N0);
    }
}
