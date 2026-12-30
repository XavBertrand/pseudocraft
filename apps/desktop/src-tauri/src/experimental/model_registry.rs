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

#[derive(Deserialize)]
pub(super) struct Entry {
    pub kind: ModelKind,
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
    fn registry_lists_every_model_once() {
        assert_eq!(entries().len(), KINDS.len());
        for kind in KINDS {
            assert_eq!(
                entries().iter().filter(|entry| entry.kind == kind).count(),
                1
            );
        }
    }
}
