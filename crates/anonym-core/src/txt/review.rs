use super::{
    ByteSpan, Category, Detection, DetectionReport, TxtError,
    detection::{Form, Identity},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReviewDecision {
    Substitute,
    Keep,
    Automatic,
    Mask,
    Separate,
    Link { candidate: usize },
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewReason {
    Identifier,
    AmbiguousIdentity,
    IdentityConflict,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityCandidate {
    pub id: usize,
    pub original: String,
    pub pseudonym: String,
    pub saved: bool,
    pub compatible: bool,
    #[serde(skip)]
    pub(super) identity: Identity,
}

#[derive(Clone, Serialize)]
pub struct PendingReview {
    pub reason: ReviewReason,
    pub candidates: Vec<IdentityCandidate>,
    #[serde(skip)]
    pub(super) span: ByteSpan,
}

#[derive(Clone, Serialize)]
pub struct ReviewProposal {
    pub group: usize,
    pub pseudonym: Option<String>,
}

#[derive(Clone)]
pub struct ReviewPlan {
    pub proposed: Vec<ReviewProposal>,
    pub pending: Vec<PendingReview>,
    pub(super) identities: BTreeMap<usize, (Category, String)>,
    pub(super) source_digest: [u8; 32],
    pub(super) dictionary_digest: Option<[u8; 32]>,
}

/// Links are scoped to one prepared review. A new group is anchored to a
/// retained occurrence; the application generates its pseudonym.
#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MappingTarget {
    Existing { group: usize },
    New { anchor: ByteSpan },
}

#[derive(Clone, Copy, Deserialize)]
pub struct MappingEdit {
    pub span: ByteSpan,
    pub target: MappingTarget,
}

#[derive(Clone)]
pub(super) enum IdentityChoice {
    Separate(String),
    Mask(String),
    Link(Identity),
}

const SEPARATE_PREFIX: &str = "\0review-";

const MASK_PREFIX: &str = "\0mask-";

pub(super) fn masked_owner_id(owner: &str) -> Option<&str> {
    owner.strip_prefix(MASK_PREFIX).filter(|id| {
        id.len() == 64
            && id
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}

pub(super) fn separate_owner(owner: &str) -> bool {
    owner.strip_prefix(SEPARATE_PREFIX).is_some_and(|id| {
        id.len() == 64
            && id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

pub(super) fn identity_category(category: Category) -> bool {
    matches!(category, Category::Person | Category::Organization)
}

impl DetectionReport {
    /// Apply one explicit choice per pending range, bound to the workspace's review plan.
    pub fn resolve_review(
        &mut self,
        plan: &ReviewPlan,
        decisions: &[ReviewDecision],
    ) -> Result<(), TxtError> {
        if decisions.len() != self.identifier_reviews.len() || decisions.len() != plan.pending.len()
        {
            return Err(TxtError::ReviewRequired);
        }
        let mut selected = self.entities.clone();
        let mut choices = self.review_choices.clone();
        for ((item, pending), decision) in self
            .identifier_reviews
            .iter()
            .zip(&plan.pending)
            .zip(decisions)
        {
            if item.span != pending.span {
                return Err(TxtError::InvalidSpan);
            }
            let name = identity_category(item.category);
            let choice = match *decision {
                ReviewDecision::Keep => continue,
                ReviewDecision::Substitute if !name => None,
                ReviewDecision::Link { candidate } if name => Some(IdentityChoice::Link(
                    pending
                        .candidates
                        .get(candidate)
                        .ok_or(TxtError::InvalidSpan)?
                        .identity
                        .clone(),
                )),
                ReviewDecision::Separate if name => Some(self.separate_choice(item.span)?),
                ReviewDecision::Mask if name => Some(self.mask_choice(item.span)?),
                _ => return Err(TxtError::InvalidSpan),
            };
            selected.push(Detection::manual(item.span, item.category));
            if let Some(choice) = choice {
                choices.insert(item.span, choice);
            }
        }
        selected.sort_by_key(Detection::span);
        if selected
            .windows(2)
            .any(|pair| pair[0].span.end > pair[1].span.start)
        {
            return Err(TxtError::InvalidSpan);
        }
        self.entities = selected;
        self.review_choices = choices;
        self.identifier_reviews.clear();
        Ok(())
    }

    pub fn overlaps_pending_review(&self, span: ByteSpan) -> bool {
        let index = self
            .identifier_reviews
            .partition_point(|item| item.span.end <= span.start);
        self.identifier_reviews
            .get(index)
            .is_some_and(|item| item.span.start < span.end)
    }

    /// Explicitly split a selected name whose automatic assignment failed preview.
    pub fn separate_occurrence(
        &mut self,
        span: ByteSpan,
        category: Category,
    ) -> Result<(), TxtError> {
        if !identity_category(category)
            || !self
                .entities
                .iter()
                .any(|item| item.span == span && item.category == category)
        {
            return Err(TxtError::InvalidSpan);
        }
        self.review_choices
            .insert(span, self.separate_choice(span)?);
        Ok(())
    }

    /// Reassign only ranges that are part of the resolved, retained report.
    /// The caller still uses the normal guarded rewrite and export pipeline.
    pub fn apply_mapping(
        &mut self,
        plan: &ReviewPlan,
        edits: &[MappingEdit],
    ) -> Result<(), TxtError> {
        if edits.is_empty() {
            return Ok(());
        }
        if plan.source_digest != self.source_digest
            || plan.dictionary_digest != self.dictionary_digest
        {
            return Err(TxtError::StaleReport);
        }
        if !self.review_prepared
            || !self.identifier_reviews.is_empty()
            || edits.len() > self.entities.len()
        {
            return Err(TxtError::InvalidSpan);
        }
        let entity = |span| {
            self.entities
                .binary_search_by_key(&span, Detection::span)
                .ok()
                .map(|index| &self.entities[index])
                .filter(|item| identity_category(item.category))
                .filter(|item| {
                    !matches!(
                        self.review_choices.get(&item.span),
                        Some(IdentityChoice::Mask(_))
                    )
                })
                .ok_or(TxtError::InvalidSpan)
        };
        let anchors: BTreeSet<_> = edits
            .iter()
            .filter_map(|edit| match edit.target {
                MappingTarget::New { anchor } if edit.span == anchor => Some(anchor),
                _ => None,
            })
            .collect();
        let mut touched = BTreeSet::new();
        let mut choices = BTreeMap::new();
        for edit in edits {
            if !touched.insert(edit.span) {
                return Err(TxtError::InvalidSpan);
            }
            let item = entity(edit.span)?;
            let (category, owner) = match edit.target {
                MappingTarget::Existing { group } => {
                    let (category, owner) =
                        plan.identities.get(&group).ok_or(TxtError::InvalidSpan)?;
                    (*category, owner.clone())
                }
                MappingTarget::New { anchor } => {
                    let target = entity(anchor)?;
                    if !anchors.contains(&anchor) {
                        return Err(TxtError::InvalidSpan);
                    }
                    let choice = self.separate_choice(anchor)?;
                    (target.category, choice.owner_and_form().0.to_owned())
                }
            };
            if category != item.category || masked_owner_id(&owner).is_some() {
                return Err(TxtError::InvalidSpan);
            }
            // Retain a known surface form (surname, initial, etc.). A manual
            // span without such evidence is treated as a full value.
            let form = self
                .review_choices
                .get(&edit.span)
                .map(|choice| choice.owner_and_form().1)
                .or_else(|| item.identity.as_ref().map(|identity| identity.form))
                .unwrap_or(Form::Full);
            choices.insert(
                edit.span,
                IdentityChoice::Link(Identity {
                    canonical: owner,
                    form,
                }),
            );
        }
        self.review_choices.extend(choices);
        Ok(())
    }

    fn separate_choice(&self, span: ByteSpan) -> Result<IdentityChoice, TxtError> {
        Ok(IdentityChoice::Separate(format!(
            "{SEPARATE_PREFIX}{}",
            self.occurrence_id(span)?
        )))
    }

    pub(super) fn mask_choice(&self, span: ByteSpan) -> Result<IdentityChoice, TxtError> {
        Ok(IdentityChoice::Mask(format!(
            "{MASK_PREFIX}{}",
            self.occurrence_id(span)?
        )))
    }

    fn occurrence_id(&self, span: ByteSpan) -> Result<String, TxtError> {
        let mut digest = Sha256::new();
        digest.update(self.source_digest);
        digest.update(self.dictionary_digest.ok_or(TxtError::StaleReport)?);
        digest.update((span.start as u64).to_le_bytes());
        digest.update((span.end as u64).to_le_bytes());
        Ok(format!("{:x}", digest.finalize()))
    }
}

impl IdentityChoice {
    pub(super) fn owner_and_form(&self) -> (&str, Form) {
        match self {
            Self::Separate(owner) | Self::Mask(owner) => (owner, Form::Full),
            Self::Link(identity) => (&identity.canonical, identity.form),
        }
    }
}
