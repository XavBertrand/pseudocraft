use super::model_preferences::ModelPreferences;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ModelKind {
    Gliner,
    Gliner2,
    Ocr,
    Orientation,
    Slanet,
    Contextual,
    Qwen3,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Policy {
    Default,
    Optional,
}

#[derive(Deserialize)]
pub(super) struct Entry {
    pub kind: ModelKind,
    policy: Policy,
}
#[derive(Deserialize)]
struct Registry {
    schema: u8,
    packs: Vec<Entry>,
}

pub(super) fn entries() -> &'static [Entry] {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let json = include_str!("../../../../../tools/m8/model-registry.json");
        let registry: Registry = serde_json::from_str(json).expect("embedded model registry");
        assert_eq!(registry.schema, 1, "unsupported model registry");
        registry
    });
    &registry.packs
}

pub(super) fn automatic(kind: ModelKind, preferences: ModelPreferences) -> bool {
    if !preferences.automatic_downloads {
        return false;
    }
    let Some(entry) = entries().iter().find(|entry| entry.kind == kind) else {
        return false;
    };
    match entry.policy {
        Policy::Default => true,
        Policy::Optional => match kind {
            ModelKind::Gliner2 => preferences.needs_nemo_model(),
            ModelKind::Qwen3 => preferences.needs_qwen3(),
            ModelKind::Orientation => preferences.provision_orientation,
            ModelKind::Slanet => preferences.provision_tables,
            ModelKind::Contextual => preferences.needs_contextual_model(),
            ModelKind::Gliner | ModelKind::Ocr => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KINDS: [ModelKind; 7] = [
        ModelKind::Gliner,
        ModelKind::Gliner2,
        ModelKind::Ocr,
        ModelKind::Orientation,
        ModelKind::Slanet,
        ModelKind::Contextual,
        ModelKind::Qwen3,
    ];

    #[test]
    fn registry_is_complete_and_default_never_fetches_optional_models() {
        assert_eq!(entries().len(), KINDS.len());
        let pref = ModelPreferences::default();
        for kind in KINDS {
            assert_eq!(
                entries().iter().filter(|entry| entry.kind == kind).count(),
                1
            );
            assert_eq!(
                automatic(kind, pref),
                !cfg!(feature = "s2-portable")
                    && matches!(kind, ModelKind::Gliner | ModelKind::Ocr)
            );
        }
    }

    #[test]
    fn opt_out_overrides_all_roles_and_augmentation_shares_the_contextual_pack() {
        let mut pref = ModelPreferences {
            provision_tables: true,
            augmentation_enabled: true,
            automatic_downloads: true,
            detection_engine: super::super::model_preferences::DetectionEngine::M8,
            ..ModelPreferences::default()
        };
        assert!(automatic(ModelKind::Slanet, pref));
        assert!(automatic(ModelKind::Contextual, pref));
        assert!(!automatic(ModelKind::Orientation, pref));
        pref.automatic_downloads = false;
        assert!(KINDS.into_iter().all(|kind| !automatic(kind, pref)));
    }
}
