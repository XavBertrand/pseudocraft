//! Shared strict mapping from native character ranges to the canonical TXT bytes.
use crate::inference::NemoEntity;
use nemo_gliner2_qualification::n6::FinalEntities as NemoFinalEntities;

#[path = "nemo_runtime/evidence.rs"]
mod evidence;
pub(super) use evidence::project;
pub(super) fn source_offsets(source: &str) -> Vec<usize> {
    source
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(source.len()))
        .collect()
}

pub(super) fn map_offsets(
    source: &str,
    offsets: &[usize],
    final_entities: &NemoFinalEntities,
) -> Option<Vec<NemoEntity>> {
    final_entities
        .entities
        .iter()
        .map(|entity| {
            let start = *offsets.get(entity.start_position)?;
            let end = *offsets.get(entity.end_position)?;
            if start >= end
                || source.get(start..end) != Some(entity.value.as_str())
                || entity.label.is_empty()
                || !(0.0..=1.0).contains(&entity.score)
            {
                return None;
            }
            Some(NemoEntity {
                start,
                end,
                label: entity.label.clone(),
                score: Some(entity.score),
                source: entity.source.clone(),
            })
        })
        .collect()
}
