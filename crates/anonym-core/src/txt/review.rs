use super::{
    ByteSpan, Category, Detection, DetectionReport, TxtError,
    detection::{Form, Identity},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReviewDecision {
    Substitute,
    Keep,
    Automatic,
    Mask,
    /// Explicit neutral masking of a complete person-attribution ambiguity.
    MaskAmbiguousPerson,
    /// Keep a demonstrably generic role, not an actual identity, in the source.
    ExcludeFalsePositive,
    ReclassifyIdentity {
        category: Category,
    },
    Separate,
    Link {
        candidate: usize,
    },
    /// A separately confirmed S2 anchor in the same prepared review.
    LinkS2 {
        anchor: ByteSpan,
    },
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
    #[serde(rename = "s2IdentityAnchor", skip_serializing_if = "Option::is_none")]
    pub s2_identity_anchor: Option<ByteSpan>,
    #[serde(
        rename = "s2IdentitySuggestions",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub s2_identity_suggestions: Vec<ByteSpan>,
    #[serde(skip)]
    pub(super) s2_identity_individual_evidence: Vec<super::s2_identity::Link>,
    #[serde(skip)]
    pub(super) s2_identity_evidence: Option<super::s2_identity::Link>,
    #[serde(rename = "canMaskAmbiguousPerson")]
    pub(super) can_mask_ambiguous_person: bool,
    #[serde(rename = "canExcludeAsFalsePositive")]
    pub(super) can_exclude_as_false_positive: bool,
    #[serde(rename = "canReclassifyIdentity")]
    pub(super) can_reclassify_identity: bool,
    #[serde(skip)]
    pub(super) span: ByteSpan,
}

#[derive(Clone, Serialize)]
pub struct ReviewProposal {
    pub group: usize,
    pub pseudonym: Option<String>,
    #[serde(rename = "canonicalPseudonym", skip_serializing_if = "Option::is_none")]
    pub canonical_pseudonym: Option<String>,
}

#[derive(Clone)]
pub struct ReviewPlan {
    /// Local resolver duration for synthetic qualification, not serialized to the app.
    pub s2_identity_elapsed_micros: u64,
    pub proposed: Vec<ReviewProposal>,
    pub pending: Vec<PendingReview>,
    pub(super) identities: BTreeMap<usize, (Category, String)>,
    pub(super) source_digest: [u8; 32],
    pub(super) dictionary_digest: Option<[u8; 32]>,
}

/// Links are scoped to one prepared review. A new group is anchored to a
/// retained occurrence; the application generates its pseudonym.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MappingTarget {
    Existing {
        group: usize,
    },
    New {
        anchor: ByteSpan,
    },
    Replacement {
        anchor: ByteSpan,
        generation: u32,
        alias: Option<String>,
    },
}

#[derive(Clone, Deserialize, Serialize)]
pub struct MappingEdit {
    pub span: ByteSpan,
    pub target: MappingTarget,
}

#[derive(Clone)]
pub(super) enum IdentityChoice {
    Separate(String),
    Mask(String),
    Link(Identity),
    Custom {
        identity: Identity,
        base: String,
        anchor: bool,
    },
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

/// Explicit mapping can group locations without changing detection or the
/// decision protocol. Other categories have format-specific pseudonyms.
pub(super) fn mapping_category(category: Category) -> bool {
    identity_category(category) || category == Category::Location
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
            if let ReviewDecision::ReclassifyIdentity { category } = *decision {
                if !name
                    || !pending.can_reclassify_identity
                    || !mapping_category(category)
                    || category == item.category
                    || plan.source_digest != self.source_digest
                    || plan.dictionary_digest != self.dictionary_digest
                {
                    return Err(TxtError::InvalidSpan);
                }
                // Only change the type of this exact retained replacement.
                // It cannot become a disclosure permission or widen the span.
                selected.push(Detection::manual(item.span, category));
                choices.remove(&item.span);
                continue;
            }
            let choice = match *decision {
                ReviewDecision::Keep => continue,
                ReviewDecision::ExcludeFalsePositive
                    if name
                        && !item.category.requires_masking()
                        && pending.can_exclude_as_false_positive
                        && plan.source_digest == self.source_digest
                        && plan.dictionary_digest == self.dictionary_digest =>
                {
                    continue;
                }
                ReviewDecision::Substitute if !name => None,
                ReviewDecision::Link { candidate } if name => Some(IdentityChoice::Link(
                    pending
                        .candidates
                        .get(candidate)
                        .ok_or(TxtError::InvalidSpan)?
                        .identity
                        .clone(),
                )),
                ReviewDecision::LinkS2 { anchor } if name => {
                    let evidence = pending.s2_link(anchor).ok_or(TxtError::InvalidSpan)?;
                    if plan.source_digest != self.source_digest
                        || plan.dictionary_digest != self.dictionary_digest
                    {
                        return Err(TxtError::StaleReport);
                    }
                    if self.nemo_profile() != Some(crate::inference::NemoProfile::ExperimentalS2)
                        || anchor == item.span
                        || (anchor.start < item.span.end && item.span.start < anchor.end)
                        || !evidence.form.valid_for(item.category)
                    {
                        return Err(TxtError::InvalidSpan);
                    }
                    let anchor_index = plan
                        .pending
                        .binary_search_by_key(&anchor, |row| row.span)
                        .map_err(|_| TxtError::InvalidSpan)?;
                    if !matches!(decisions[anchor_index], ReviewDecision::Separate)
                        || self.identifier_reviews[anchor_index].span != anchor
                        || self.identifier_reviews[anchor_index].category != item.category
                        || self.identifier_reviews[anchor_index].source
                            != super::DetectionSource::Nemo
                        || item.source != super::DetectionSource::Nemo
                    {
                        return Err(TxtError::InvalidSpan);
                    }
                    Some(IdentityChoice::Link(Identity {
                        canonical: self.separate_choice(anchor)?.owner_and_form().0.to_owned(),
                        form: evidence.form,
                    }))
                }
                ReviewDecision::Separate if name => Some(self.separate_choice(item.span)?),
                ReviewDecision::Mask if name => Some(self.mask_choice(item.span)?),
                ReviewDecision::MaskAmbiguousPerson
                    if item.category == Category::Person
                        && pending.can_mask_ambiguous_person
                        && plan.source_digest == self.source_digest
                        && plan.dictionary_digest == self.dictionary_digest =>
                {
                    Some(self.mask_choice(item.span)?)
                }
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
        if !mapping_category(category)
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
                .filter(|item| mapping_category(item.category))
                .filter(|item| {
                    !matches!(
                        self.review_choices.get(&item.span),
                        Some(IdentityChoice::Mask(_))
                    )
                })
                .ok_or(TxtError::InvalidSpan)
        };
        let anchors: BTreeMap<_, _> = edits
            .iter()
            .filter_map(|edit| match &edit.target {
                MappingTarget::New { anchor } | MappingTarget::Replacement { anchor, .. }
                    if edit.span == *anchor =>
                {
                    Some((*anchor, &edit.target))
                }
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
            let (category, owner, custom) = match &edit.target {
                MappingTarget::Existing { group } => {
                    let (category, owner) =
                        plan.identities.get(group).ok_or(TxtError::InvalidSpan)?;
                    (*category, owner.clone(), None)
                }
                MappingTarget::New { anchor } | MappingTarget::Replacement { anchor, .. } => {
                    let target = entity(*anchor)?;
                    if anchors.get(anchor).copied() != Some(&edit.target) {
                        return Err(TxtError::InvalidSpan);
                    }
                    match &edit.target {
                        MappingTarget::Replacement {
                            alias, generation, ..
                        } => {
                            if *generation == 0
                                || alias.as_deref().is_some_and(|alias| {
                                    !valid_custom_alias(alias, target.category)
                                })
                            {
                                return Err(TxtError::InvalidSpan);
                            }
                            let mut hash = Sha256::new();
                            hash.update(b"pseudo-review-alias-v1");
                            hash.update(self.occurrence_id(*anchor)?);
                            hash.update(generation.to_le_bytes());
                            if let Some(alias) = alias {
                                hash.update(alias.as_bytes());
                            }
                            (
                                target.category,
                                format!("{SEPARATE_PREFIX}{:x}", hash.finalize()),
                                alias.clone(),
                            )
                        }
                        _ => {
                            let choice = self.separate_choice(*anchor)?;
                            (target.category, choice.owner_and_form().0.to_owned(), None)
                        }
                    }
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
            let identity = Identity {
                canonical: owner,
                form,
            };
            choices.insert(
                edit.span,
                match custom {
                    Some(base) => IdentityChoice::Custom {
                        identity,
                        base,
                        anchor: matches!(&edit.target, MappingTarget::Replacement { anchor, .. } if *anchor == edit.span),
                    },
                    None => IdentityChoice::Link(identity),
                },
            );
        }
        self.review_choices.extend(choices);
        Ok(())
    }

    pub(super) fn separate_choice(&self, span: ByteSpan) -> Result<IdentityChoice, TxtError> {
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
        digest.update(
            self.historical_occurrence_scope
                .or(self.dictionary_digest)
                .ok_or(TxtError::StaleReport)?,
        );
        digest.update((span.start as u64).to_le_bytes());
        digest.update((span.end as u64).to_le_bytes());
        Ok(format!("{:x}", digest.finalize()))
    }
}

impl IdentityChoice {
    pub(super) fn owner_and_form(&self) -> (&str, Form) {
        match self {
            Self::Separate(owner) | Self::Mask(owner) => (owner, Form::Full),
            Self::Link(identity) | Self::Custom { identity, .. } => {
                (&identity.canonical, identity.form)
            }
        }
    }
}

pub(super) fn valid_custom_alias(alias: &str, category: Category) -> bool {
    mapping_category(category)
        && !alias.is_empty()
        && alias.len() <= 160
        && alias == alias.trim()
        && alias.chars().all(|c| {
            c.is_alphabetic()
                || unicode_normalization_alignments::char::is_combining_mark(c)
                || matches!(c, ' ' | '-' | '\'' | '’' | '.')
                || (category == Category::Organization && c.is_ascii_digit())
        })
        && if category == Category::Person {
            let mut parts = alias.split_ascii_whitespace();
            let valid_part = |part: &str| part.chars().filter(|c| c.is_alphabetic()).count() >= 2;
            parts.next().is_some_and(valid_part)
                && parts.next().is_some_and(valid_part)
                && parts.next().is_none()
        } else {
            alias.chars().filter(|c| c.is_alphabetic()).count() >= 2
        }
}

/// Only used in a protected historical-review snapshot, never a UI projection.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewKeys {
    identities: BTreeMap<usize, (Category, String)>,
    pending: Vec<(ByteSpan, Vec<Identity>)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    s2_evidence: Vec<(ByteSpan, super::s2_identity::Link)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    s2_individual: Vec<(ByteSpan, Vec<super::s2_identity::Link>)>,
}

impl PendingReview {
    fn s2_link(&self, anchor: ByteSpan) -> Option<super::s2_identity::Link> {
        self.s2_identity_evidence
            .filter(|link| link.anchor == anchor)
            .or_else(|| {
                self.s2_identity_individual_evidence
                    .iter()
                    .find(|link| link.anchor == anchor)
                    .copied()
            })
    }
}

impl ReviewPlan {
    pub fn historical_keys(&self) -> ReviewKeys {
        ReviewKeys {
            identities: self.identities.clone(),
            s2_evidence: self
                .pending
                .iter()
                .filter_map(|row| {
                    row.s2_identity_evidence
                        .map(|evidence| (row.span, evidence))
                })
                .collect(),
            s2_individual: self
                .pending
                .iter()
                .filter(|row| !row.s2_identity_individual_evidence.is_empty())
                .map(|row| (row.span, row.s2_identity_individual_evidence.clone()))
                .collect(),
            pending: self
                .pending
                .iter()
                .map(|item| {
                    (
                        item.span,
                        item.candidates
                            .iter()
                            .map(|candidate| candidate.identity.clone())
                            .collect(),
                    )
                })
                .collect(),
        }
    }

    /// Translate only proven identity matches. Never trust a historical index
    /// as a reference to a current group or candidate.
    pub fn restore_mapping(&self, keys: &ReviewKeys, edit: &mut MappingEdit) -> bool {
        if let MappingTarget::Existing { group } = &mut edit.target {
            let Some(key) = keys.identities.get(group) else {
                return false;
            };
            let Some((id, _)) = self.identities.iter().find(|(_, current)| *current == key) else {
                return false;
            };
            *group = *id;
        }
        true
    }

    /// Keep is a disclosure permission for one export, not blanket consent for
    /// another. Re-present it. Other decisions survive only on the same span
    /// with a matching eligible candidate where applicable.
    pub fn restore_decisions(
        &self,
        keys: &ReviewKeys,
        old: &[ReviewDecision],
    ) -> Vec<Option<ReviewDecision>> {
        self.pending
            .iter()
            .map(|item| {
                let previous = keys
                    .pending
                    .iter()
                    .position(|(span, _)| *span == item.span)?;
                match *old.get(previous)? {
                    ReviewDecision::Keep | ReviewDecision::Automatic => None,
                    ReviewDecision::MaskAmbiguousPerson if !item.can_mask_ambiguous_person => None,
                    ReviewDecision::ExcludeFalsePositive if !item.can_exclude_as_false_positive => {
                        None
                    }
                    ReviewDecision::ReclassifyIdentity { .. } if !item.can_reclassify_identity => {
                        None
                    }
                    ReviewDecision::Link { candidate } => {
                        let identity = keys.pending[previous].1.get(candidate)?;
                        let candidate = item.candidates.iter().position(|current| {
                            current.compatible && &current.identity == identity
                        })?;
                        Some(ReviewDecision::Link { candidate })
                    }
                    ReviewDecision::LinkS2 { anchor } => {
                        let historical = keys
                            .s2_evidence
                            .iter()
                            .find_map(|(span, link)| {
                                (*span == item.span && link.anchor == anchor).then_some(*link)
                            })
                            .or_else(|| {
                                keys.s2_individual
                                    .iter()
                                    .find(|(span, _)| *span == item.span)?
                                    .1
                                    .iter()
                                    .find(|link| link.anchor == anchor)
                                    .copied()
                            })?;
                        let prior_anchor =
                            keys.pending.iter().position(|(span, _)| *span == anchor)?;
                        let current_anchor = self.pending.iter().find(|row| row.span == anchor)?;
                        (historical.anchor == anchor
                            && item.s2_link(anchor) == Some(historical)
                            && current_anchor.s2_identity_evidence.is_none()
                            && current_anchor.s2_identity_individual_evidence.is_empty()
                            && matches!(old.get(prior_anchor), Some(ReviewDecision::Separate)))
                        .then_some(ReviewDecision::LinkS2 { anchor })
                    }
                    decision => Some(decision),
                }
            })
            .collect()
    }
}
