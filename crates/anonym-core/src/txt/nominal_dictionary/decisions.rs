//! User decisions on an inspected plan. Each one names the revision it was
//! taken on; the whole plan is then recomputed from the sealed report.
use super::super::{ByteSpan, TxtError};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Position of a key in `NominalPlan::keys` of one revision.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct KeyId(pub usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum NameDecision {
    IsName { key: KeyId },
    NotAName { key: KeyId },
    AddName { span: ByteSpan },
    /// Another spelling of `base`: same pseudonym base, its own rendering.
    Attach { variant: KeyId, base: KeyId },
    /// Gives an attached spelling a pseudonym of its own.
    Detach { key: KeyId },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Decision {
    pub revision: [u8; 32],
    pub name: NameDecision,
}

#[derive(Default)]
pub(super) struct Applied {
    pub accepted: BTreeSet<String>,
    pub rejected: BTreeSet<String>,
    pub added: Vec<ByteSpan>,
    pub attached: BTreeMap<String, String>,
    pub detached: BTreeSet<String>,
}

/// A stale revision is `StaleReport`; an unknown key, a second decision on the
/// same subject or a chained attachment is `InvalidSpan`.
pub(super) fn resolve(
    decisions: &[Decision],
    revision: [u8; 32],
    keys: &[&str],
) -> Result<Applied, TxtError> {
    let mut applied = Applied::default();
    let mut subjects = BTreeSet::new();
    let key = |id: KeyId| keys.get(id.0).copied().ok_or(TxtError::InvalidSpan);
    for decision in decisions {
        if decision.revision != revision {
            return Err(TxtError::StaleReport);
        }
        let fresh = match decision.name {
            NameDecision::IsName { key: id } => {
                applied.accepted.insert(key(id)?.to_owned());
                subjects.insert(id)
            }
            NameDecision::NotAName { key: id } => {
                applied.rejected.insert(key(id)?.to_owned());
                subjects.insert(id)
            }
            NameDecision::AddName { span } => {
                let fresh = !applied.added.contains(&span);
                applied.added.push(span);
                fresh
            }
            NameDecision::Attach { variant, base } => {
                applied
                    .attached
                    .insert(key(variant)?.to_owned(), key(base)?.to_owned());
                variant != base && subjects.insert(variant)
            }
            NameDecision::Detach { key: id } => {
                applied.detached.insert(key(id)?.to_owned());
                subjects.insert(id)
            }
        };
        if !fresh {
            return Err(TxtError::InvalidSpan);
        }
    }
    let chained = applied.attached.values().any(|base| {
        applied.attached.contains_key(base) || applied.rejected.contains(base)
    });
    if chained {
        return Err(TxtError::InvalidSpan);
    }
    Ok(applied)
}
