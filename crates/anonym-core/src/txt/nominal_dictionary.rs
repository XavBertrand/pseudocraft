//! Name dictionary: people's given names and surnames are pseudonymized as
//! components, without identity resolution.
mod admission;
mod decisions;
pub mod lexicon;
mod occurrences;
mod report;
mod roles;
mod seeds;
mod tokens;
mod variants;

pub(in crate::txt) use admission::Status;
pub use admission::addable_occurrence;
pub use decisions::{Decision, KeyId, NameDecision};
pub(in crate::txt) use occurrences::find;
pub(in crate::txt) use report::{NominalStaging, staging_seal};
pub use report::{
    Candidate, CandidateReason, NamePlan, NominalPlan, PlanKey, inspect, inspect_names,
    inspect_standard_review, prepare_export, preview_pseudonyms,
};

/// The key under which a written name is planned.
pub fn name_key(surface: &str) -> String {
    tokens::key(surface)
}
pub(in crate::txt) use roles::{Gender, Particle, Role, bases};
pub(in crate::txt) use variants::{derive, related, typographic_key};
