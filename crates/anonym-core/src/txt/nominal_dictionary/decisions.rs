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
    IsName {
        key: KeyId,
    },
    NotAName {
        key: KeyId,
    },
    AddName {
        span: ByteSpan,
    },
    /// Another spelling of `base`: same pseudonym base, its own rendering.
    Attach {
        variant: KeyId,
        base: KeyId,
    },
    /// Gives an attached spelling a pseudonym of its own.
    Detach {
        key: KeyId,
    },
    /// Leaves every writing of the replaced value at `span` in clear.
    KeepValue {
        span: ByteSpan,
    },
    /// Replaces every writing of what was left in clear at `span`.
    ReplaceKept {
        span: ByteSpan,
    },
    /// The word at `span` is a place, wherever it is written.
    DeclarePlace {
        span: ByteSpan,
    },
    /// The word at `span` is an organization, wherever it is written.
    DeclareOrganization {
        span: ByteSpan,
    },
    /// The passage at `span` is something else, whatever it holds. It is
    /// hidden with every other writing of it; what was replaced stays replaced.
    Recategorize {
        span: ByteSpan,
        category: Recategory,
    },
    /// `Recategorize` which also asks for a fictitious writing of that
    /// category, however the passage is written: an article stays, and a
    /// neutral label is left only where nothing fits.
    HideAs {
        span: ByteSpan,
        category: Recategory,
    },
    /// Masks the passage at `span` and every other writing of it, whatever it
    /// holds.
    HidePassage {
        span: ByteSpan,
    },
    /// Leaves in clear every writing of the sensitive value at `span`, which
    /// the user has confirmed. A name it holds keeps its own decision.
    LeaveSensitive {
        span: ByteSpan,
    },
}

/// What a word can be said to be.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Recategory {
    Person,
    Place,
    Organization,
    Address,
    Date,
    Phone,
    Email,
    /// A registration number or a file reference.
    Reference,
    /// An official or bank number: it keeps the token of the kind it has.
    OfficialNumber,
    Other,
}

impl Recategory {
    /// Every category, in the order a menu lists them.
    pub const ALL: [Self; 10] = [
        Self::Person,
        Self::Place,
        Self::Organization,
        Self::Address,
        Self::Date,
        Self::Phone,
        Self::Email,
        Self::Reference,
        Self::OfficialNumber,
        Self::Other,
    ];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Decision {
    pub revision: [u8; 32],
    pub name: NameDecision,
}

#[derive(Clone, Default)]
pub(super) struct Applied {
    pub accepted: BTreeSet<String>,
    pub rejected: BTreeSet<String>,
    pub added: Vec<ByteSpan>,
    pub attached: BTreeMap<String, String>,
    pub detached: BTreeSet<String>,
    pub values: Choices,
    pub recategorized: Vec<(ByteSpan, Recategory)>,
    /// Those of them which ask for a fictitious writing.
    pub aliased: Vec<ByteSpan>,
    /// A passage was given a category twice, which an earlier engine refuses.
    pub repeated: bool,
    pub passages: Vec<ByteSpan>,
    /// The values confirmed as left in clear, as chosen.
    pub leave: Vec<ByteSpan>,
    /// Every writing of those, once located in the review.
    pub left: Vec<ByteSpan>,
    /// Ranges no name may take: set while a correction is applied.
    pub held: Vec<ByteSpan>,
}

/// What the user decided about informations which are not names.
#[derive(Clone, Default)]
pub(super) struct Choices {
    pub keep: Vec<ByteSpan>,
    pub replace: Vec<ByteSpan>,
    pub places: Vec<ByteSpan>,
    pub organizations: Vec<ByteSpan>,
}

fn once(list: &mut Vec<ByteSpan>, span: ByteSpan) -> bool {
    let fresh = !list.contains(&span);
    list.push(span);
    fresh
}

fn meets(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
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
            NameDecision::KeepValue { span } => once(&mut applied.values.keep, span),
            NameDecision::ReplaceKept { span } => once(&mut applied.values.replace, span),
            NameDecision::DeclarePlace { span } => once(&mut applied.values.places, span),
            NameDecision::DeclareOrganization { span } => {
                once(&mut applied.values.organizations, span)
            }
            // A later choice about one same thing replaces the earlier one.
            NameDecision::Recategorize { span, category } => {
                applied.leave.retain(|&left| !meets(left, span));
                applied.repeated |= applied.recategorized.iter().any(|c| c.0 == span);
                applied.aliased.retain(|&earlier| !meets(earlier, span));
                applied.recategorized.push((span, category));
                true
            }
            NameDecision::HideAs { span, category } => {
                applied.leave.retain(|&left| !meets(left, span));
                applied.repeated |= applied.recategorized.iter().any(|c| c.0 == span);
                applied.recategorized.push((span, category));
                applied.aliased.push(span);
                true
            }
            NameDecision::HidePassage { span } => {
                applied.leave.retain(|&left| !meets(left, span));
                once(&mut applied.passages, span)
            }
            NameDecision::LeaveSensitive { span } => once(&mut applied.leave, span),
        };
        if !fresh {
            return Err(TxtError::InvalidSpan);
        }
    }
    let chained = applied
        .attached
        .values()
        .any(|base| applied.attached.contains_key(base) || applied.rejected.contains(base));
    if chained {
        return Err(TxtError::InvalidSpan);
    }
    Ok(applied)
}
