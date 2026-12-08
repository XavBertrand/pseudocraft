use super::{
    AssignmentConflicts, Category, Detection, DetectionReport, Dictionary, Form, Identity, Key,
    TxtError, TxtSession, assign, canonical, decode, fold_name, given_name, given_name_gender,
    name, name_attempt, random, render_name, separate_owner, set_date_shift, surname,
};
use crate::txt::{
    IdentityCandidate, PendingReview, ReviewPlan, ReviewProposal, ReviewReason,
    protected::ProtectedRanges,
    review::{IdentityChoice, identity_category},
    rules,
    surface::restoration_boundary,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

impl TxtSession {
    /// Inspect assignment ownership before a desktop user starts reviewing.
    /// This stages proposals in memory and leaves the active dictionary untouched.
    pub fn prepare_review(
        &self,
        input: &[u8],
        report: &mut DetectionReport,
    ) -> Result<ReviewPlan, TxtError> {
        let (text, _) = decode(input)?;
        if report.source_digest != <[u8; 32]>::from(Sha256::digest(input)) {
            return Err(TxtError::StaleReport);
        }
        self.check_inspection(report)?;
        complete_review_ranges(text, report);
        report.review_prepared = true;
        let prior = &self.revision.dictionary;
        let mut staged = prior.clone();
        let original = canonical(text);
        let mut conflicts = AssignmentConflicts {
            collect: true,
            review: true,
            spans: Vec::new(),
        };
        // Date allocation can retry during the verified preview. Probe names even
        // when a date would need a later attempt or a user correction.
        let (automatic, date_source): (Vec<_>, Vec<_>) = report
            .entities
            .iter()
            .cloned()
            .partition(|item| item.category != Category::Date);
        assign(
            &self.seed,
            &mut staged,
            text,
            &original,
            &automatic,
            &mut conflicts,
        )?;
        let conflicts: BTreeSet<_> = conflicts.spans.into_iter().collect();
        report.entities.retain(|item| {
            if conflicts.contains(&item.span) {
                report.identifier_reviews.push(item.clone());
                false
            } else {
                true
            }
        });
        report.identifier_reviews.sort_by_key(Detection::span);
        if !date_source.is_empty() {
            let attempts = if prior.date_shift.is_some() { 1 } else { 128 };
            for attempt in 0..attempts {
                let mut dates = staged.clone();
                set_date_shift(&self.seed, &mut dates, true, attempt);
                if assign(
                    &self.seed,
                    &mut dates,
                    text,
                    &original,
                    &date_source,
                    &mut AssignmentConflicts::default(),
                )
                .is_ok()
                {
                    staged = dates;
                    break;
                }
            }
        }
        let mut labels = BTreeMap::<Key, &str>::new();
        for (category, surface, owner, _) in staged.identity_surfaces() {
            let label = labels
                .entry((category, owner.to_owned()))
                .or_insert(surface);
            if canonical(surface) == owner {
                *label = surface;
            }
        }
        let mut ids = BTreeMap::new();
        let mut id = |key| {
            let next = ids.len();
            *ids.entry(key).or_insert(next)
        };
        let proposed = report
            .entities
            .iter()
            .map(|item| {
                let surface = item.span.slice(text)?;
                let key = (item.category, surface.to_owned());
                let default = canonical(surface);
                let owner = staged
                    .alias_owners
                    .get(&key)
                    .map(String::as_str)
                    .or_else(|| {
                        item.identity
                            .as_ref()
                            .map(|identity| identity.canonical.as_str())
                    })
                    .unwrap_or(&default);
                let pseudonym = staged
                    .reviewed
                    .get(&key)
                    .and_then(|owners| owners.get(owner))
                    .map(|(_, emitted)| emitted)
                    .or_else(|| staged.forward.get(&key))
                    .cloned();
                let group = id((item.category, owner.to_owned()));
                #[cfg(feature = "identity-diagnostics")]
                if crate::txt::identity_diagnostics::shadow_evidence_room()
                    && matches!(item.category, Category::Person | Category::Organization)
                {
                    use crate::txt::identity_diagnostics::{self, EvidenceState};
                    let form = staged
                        .identity_forms
                        .get(&key)
                        .copied()
                        .or_else(|| item.identity.as_ref().map(|identity| identity.form))
                        .unwrap_or(Form::Full);
                    let anchor = form == Form::Full
                        && owner == default
                        && surface.split_whitespace().take(2).count() == 2;
                    identity_diagnostics::evidence(
                        item.span,
                        item.category,
                        owner,
                        form,
                        EvidenceState::PlanRetained { group, anchor },
                    );
                }
                Ok(ReviewProposal { group, pseudonym })
            })
            .collect::<Result<_, TxtError>>()?;
        let pending = report
            .identifier_reviews
            .iter()
            .map(|item| {
                let surface = item.span.slice(text)?;
                let key = (item.category, surface.to_owned());
                let mut candidates = Vec::new();
                if identity_category(item.category) {
                    let mut claims = BTreeMap::new();
                    for identity in report
                        .identity_claims
                        .get(&item.span)
                        .into_iter()
                        .flatten()
                        .chain(&item.identity)
                    {
                        claims
                            .entry(identity.canonical.clone())
                            .or_insert(identity.form);
                    }
                    for dictionary in [prior, &staged] {
                        if let Some(owner) = dictionary.alias_owners.get(&key) {
                            claims.insert(
                                owner.clone(),
                                dictionary
                                    .identity_forms
                                    .get(&key)
                                    .copied()
                                    .unwrap_or(Form::Full),
                            );
                        } else if dictionary.forward.contains_key(&key) {
                            claims.entry(canonical(surface)).or_insert(Form::Full);
                        }
                        for (owner, (form, _)) in
                            dictionary.reviewed.get(&key).into_iter().flatten()
                        {
                            claims.insert(owner.clone(), *form);
                        }
                    }
                    for (owner, form) in claims {
                        let owner_key = (item.category, owner.clone());
                        let Some(base) = staged.names.get(&owner_key) else {
                            #[cfg(feature = "identity-diagnostics")]
                            crate::txt::identity_diagnostics::evidence(
                                item.span, item.category, &owner, form,
                                crate::txt::identity_diagnostics::EvidenceState::Review {
                                    technical_fit: crate::txt::identity_diagnostics::TechnicalFit::NoStagedBase,
                                },
                            );
                            continue;
                        };
                        #[cfg(feature = "identity-diagnostics")]
                        {
                            let explicit_separation = separate_owner(&owner);
                            let assignment_conflict = conflicts.contains(&item.span);
                            use crate::txt::identity_diagnostics::{self, EvidenceState, TechnicalFit};
                            let technical_fit = match (explicit_separation, assignment_conflict) {
                                (true, true) => TechnicalFit::SeparationAndConflict,
                                (true, false) => TechnicalFit::ExplicitSeparation,
                                (false, true) => TechnicalFit::AssignmentConflict,
                                (false, false) => TechnicalFit::Compatible,
                            };
                            identity_diagnostics::evidence(
                                item.span, item.category, &owner, form, EvidenceState::Review { technical_fit },
                            );
                        }
                        candidates.push(IdentityCandidate {
                            id: id(owner_key.clone()),
                            original: labels
                                .get(&owner_key)
                                .copied()
                                .unwrap_or(surface)
                                .to_owned(),
                            pseudonym: base.clone(),
                            saved: prior.names.contains_key(&owner_key),
                            compatible: !separate_owner(&owner) && !conflicts.contains(&item.span),
                            identity: Identity {
                                canonical: owner,
                                form,
                            },
                        });
                    }
                }
                let conflict = conflicts.contains(&item.span)
                    || candidates.len() > 1
                    || prior.has_alias_owner(key.0, &key.1)
                    || report
                        .identity_claims
                        .get(&item.span)
                        .is_some_and(|claims| {
                            claims.iter().any(|claim| {
                                prior.has_identity_base(item.category, &claim.canonical)
                                    && prior.identity_conflict(item.category, surface, claim)
                            })
                        });
                let reason = if !identity_category(item.category) {
                    ReviewReason::Identifier
                } else if conflict {
                    ReviewReason::IdentityConflict
                } else {
                    ReviewReason::AmbiguousIdentity
                };
                Ok(PendingReview {
                    reason,
                    candidates,
                    span: item.span,
                })
            })
            .collect::<Result<_, TxtError>>()?;
        Ok(ReviewPlan { proposed, pending })
    }
}

// A model fragment can hide a wider deterministic candidate during detection.
// Present the whole value for the same mandatory review when a rule confirms it.
fn complete_review_ranges(text: &str, report: &mut DetectionReport) {
    let incomplete = |item: &Detection| {
        !identity_category(item.category)
            && !restoration_boundary(text, item.span.start, item.span.end)
    };
    if !report.identifier_reviews.iter().any(incomplete) {
        return;
    }
    let protected = ProtectedRanges::find(text);
    let mut rules = rules::detections(text);
    rules.retain(|rule| !protected.overlaps(rule.span));
    for index in 0..report.identifier_reviews.len() {
        let item = &report.identifier_reviews[index];
        if !incomplete(item) {
            continue;
        }
        let mut matches = rules.iter().filter(|rule| {
            rule.category == item.category
                && rule.span.start <= item.span.start
                && rule.span.end >= item.span.end
                && restoration_boundary(text, rule.span.start, rule.span.end)
        });
        if let Some(rule) = matches.next()
            && matches.next().is_none()
            && !report
                .entities
                .iter()
                .chain(
                    report
                        .identifier_reviews
                        .iter()
                        .enumerate()
                        .filter(|&(other, _)| other != index)
                        .map(|(_, item)| item),
                )
                .any(|other| other.span.start < rule.span.end && rule.span.start < other.span.end)
        {
            report.identifier_reviews[index].span = rule.span;
        }
    }
}

pub(super) fn assign_reviewed(
    seed: &[u8; 32],
    dictionary: &mut Dictionary,
    text: &str,
    original: &str,
    detection: &Detection,
    choice: &IdentityChoice,
    reserved: &mut BTreeSet<String>,
) -> Result<String, TxtError> {
    let surface = detection.span.slice(text)?;
    let category = detection.category;
    let key = (category, surface.to_owned());
    let (owner, form) = choice.owner_and_form();
    if let Some((_, emitted)) = dictionary
        .reviewed
        .get(&key)
        .and_then(|owners| owners.get(owner))
    {
        return Ok(emitted.clone());
    }
    if let Some(emitted) = super::neutral_identity(owner, surface) {
        let folded = canonical(&emitted);
        if original.contains(&folded) || !reserved.insert(folded) {
            return Err(TxtError::PseudonymCollision);
        }
        dictionary
            .reviewed
            .entry(key.clone())
            .or_default()
            .insert(owner.to_owned(), (form, emitted.clone()));
        dictionary.reverse.insert(emitted.clone(), key);
        return Ok(emitted);
    }
    let selected = Identity {
        canonical: owner.to_owned(),
        form,
    };
    if let Some(emitted) = dictionary.forward.get(&key)
        && !dictionary.primary_conflict(&key, &selected)
    {
        return Ok(emitted.clone());
    }
    let owner_key = (category, owner.to_owned());
    let saved = dictionary.names.get(&owner_key);
    let name_source = if separate_owner(owner) {
        surface
    } else {
        owner
    };
    let first = (category == Category::Person)
        .then(|| given_name(name_source).map(fold_name))
        .flatten();
    let gender = first.as_deref().and_then(given_name_gender);
    for attempt in 0..512 {
        let base = saved
            .cloned()
            .unwrap_or_else(|| name(category, random(seed, category, owner, attempt), gender));
        if saved.is_none()
            && (original.contains(&canonical(&base))
                || dictionary.reserved_names.contains(&canonical(&base))
                || (category == Category::Person
                    && (given_name(&base).map(fold_name) == first
                        || dictionary
                            .person_surnames
                            .contains(&canonical(surname(&base))))))
        {
            continue;
        }
        let (attempt, allocated) = name_attempt(&base, form, attempt, saved.is_some(), true);
        let emitted = render_name(category, &base, form, surface, attempt, allocated);
        let folded = canonical(&emitted);
        if emitted.is_empty() || original.contains(&folded) || !reserved.insert(folded) {
            continue;
        }
        if saved.is_none() {
            dictionary.reserved_names.insert(canonical(&base));
            if category == Category::Person {
                dictionary.person_surnames.insert(canonical(surname(&base)));
            }
            dictionary.names.insert(owner_key, base);
        }
        dictionary
            .reviewed
            .entry(key.clone())
            .or_default()
            .insert(owner.to_owned(), (form, emitted.clone()));
        dictionary.reverse.insert(emitted.clone(), key);
        return Ok(emitted);
    }
    Err(TxtError::PseudonymExhausted)
}
