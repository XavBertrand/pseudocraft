//! Name dictionary: people's given names and surnames are pseudonymized as
//! components, without identity resolution.
mod admission;
mod amounts;
mod clear;
mod correction;
mod decisions;
mod glued;
mod leave;
pub mod lexicon;
mod occurrences;
mod organizations;
mod place_contexts;
mod places;
mod plurals;
mod report;
mod roles;
mod seeds;
mod standard_policy;
#[cfg(all(test, feature = "nemo-replay", feature = "identity-diagnostics"))]
mod standard_policy_tests;
mod tokens;
mod variants;
mod wrapped;
mod wraps;

pub(in crate::txt) use admission::Status;
pub use admission::addable_occurrence;
pub use clear::ClearReason;
pub use decisions::{Decision, KeyId, NameDecision, Recategory};
pub(in crate::txt) use occurrences::find;
#[cfg(feature = "identity-diagnostics")]
pub use report::reference_review;
#[cfg(feature = "spoken")]
pub use report::voice_stays;
pub use report::{
    Candidate, CandidateReason, NamePlan, NamesAnalysis, NamesState, NominalPlan, PlanKey,
    analyze_names, inspect, inspect_names, inspect_standard_review, prepare_export,
    preview_pseudonyms, preview_values,
};
pub(in crate::txt) use report::{NominalStaging, staging_seal};
pub(in crate::txt) use standard_policy::{MONTH_ABBREVIATIONS, accented, way_end, written};
pub use standard_policy::{ValueKind, ValueSlot};

/// Whether an official place already bears this name.
pub(in crate::txt) fn listed_place(name: &str) -> bool {
    places::known(&places::key(name)).is_some()
}

/// The key under which a written name is planned.
pub fn name_key(surface: &str) -> String {
    tokens::key(surface)
}
pub(in crate::txt) use roles::{Gender, Particle, Role, bases};
pub(in crate::txt) use variants::{derive, elision_rank, heard, related, typographic_key};
