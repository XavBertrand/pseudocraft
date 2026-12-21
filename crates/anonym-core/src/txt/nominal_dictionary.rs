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

pub(in crate::txt) use admission::Status;
pub use decisions::{Decision, KeyId, NameDecision};
pub(in crate::txt) use occurrences::find;
pub(in crate::txt) use report::{NominalStaging, staging_seal};
pub use report::{Candidate, CandidateReason, NominalPlan, PlanKey, inspect, prepare_export};
pub(in crate::txt) use roles::{Gender, Role, bases, strip_accents};
pub(in crate::txt) use tokens::accent_key;
