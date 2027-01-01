//! Research only: tentative groups for byte-identical complete legal denominations.
//! A denomination and legal form are not proof that two references co-identify.
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource, NemoDisposition, ProcessingResult,
    ReviewDecision, ReviewPlan, ReviewReason, TxtError, TxtSession, decode,
    identity::{organization_name, organization_spelling},
    nemo_exact_group_research,
    protected::ProtectedRanges,
    surface::restoration_boundary,
};
use crate::inference::NemoProfile;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum OrganizationGroupVeto {
    MixedOrIneligibleMember,
    CompetingDecision,
    ConflictingLegalForms,
    DistinctDirectlyBoundVerifiedSiren,
    DocumentaryDistinctness,
    ExistingExactActivePeer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrganizationSuggestionTier {
    ExplicitLegalDenomination,
    PlausibleUnqualifiedDenomination,
}

#[derive(Clone, Eq, PartialEq)]
pub struct ExactOrganizationGroup {
    pub tier: OrganizationSuggestionTier,
    pub members: Vec<ByteSpan>,
    pub vetoes: Vec<OrganizationGroupVeto>,
    // Always a hypothesis, never an identity proof; binding stays in memory.
    scope: ([u8; 32], Option<[u8; 32]>, [u8; 32]),
}

fn verified_bound_siren<'a>(
    text: &'a str,
    span: ByteSpan,
    checked: &BTreeSet<ByteSpan>,
) -> Option<&'a str> {
    let tail = text.get(span.end..)?.strip_prefix(" (SIREN ")?;
    let value = tail.get(..9)?;
    if !value.bytes().all(|c| c.is_ascii_digit()) || !tail.get(9..)?.starts_with(')') {
        return None;
    }
    let start = span.end + " (SIREN ".len();
    checked
        .contains(&ByteSpan {
            start,
            end: start + 9,
        })
        .then_some(value)
}

fn propose(
    text: &str,
    report: &DetectionReport,
    plan: &ReviewPlan,
    include_unqualified: bool,
) -> Result<Vec<ExactOrganizationGroup>, TxtError> {
    use OrganizationGroupVeto::*;
    use OrganizationSuggestionTier::*;
    if report.nemo_profile != Some(NemoProfile::ExperimentalS2)
        || report.nemo_llm_enabled != Some(false)
    {
        return Ok(Vec::new());
    }
    let protected = ProtectedRanges::find(text);
    let native: BTreeSet<_> = report
        .nemo_product_observations
        .iter()
        .filter(|row| {
            matches!(row.raw.label.as_str(), "organization_name" | "company_name")
                && row.mapped_category == Some(Category::Organization)
                && row.disposition == NemoDisposition::ReviewRequired
        })
        .map(|row| ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        })
        .collect();
    let check_siren: BTreeSet<_> = report
        .entities
        .iter()
        .filter(|item| item.category == Category::Siren && item.source == DetectionSource::Rule)
        .map(|item| item.span)
        .collect();
    let active: BTreeSet<_> = report
        .entities
        .iter()
        .filter(|item| item.category == Category::Organization)
        .filter_map(|item| item.span.slice(text).ok())
        .collect();
    // Normalize only for contradiction screening, never for a proposal.
    let mut forms = BTreeMap::<String, BTreeSet<&str>>::new();
    for item in report
        .identifier_reviews
        .iter()
        .chain(&report.entities)
        .filter(|i| i.category == Category::Organization)
    {
        let surface = item.span.slice(text)?;
        let name = organization_name(surface);
        if let Some(base) = organization_spelling(name.body) {
            forms.entry(base).or_default().extend(name.legal_forms());
        }
    }
    let mut groups = BTreeMap::<
        &str,
        (
            OrganizationSuggestionTier,
            Vec<ByteSpan>,
            BTreeSet<OrganizationGroupVeto>,
        ),
    >::new();
    let pending = &report.identifier_reviews;
    if plan.pending.len() != pending.len() {
        return Err(TxtError::StaleReport);
    }
    let mut before_end = 0;
    for (index, item) in pending.iter().enumerate() {
        let span = item.span;
        let overlap = span.start < before_end
            || pending
                .get(index + 1)
                .is_some_and(|p| p.span.start < span.end);
        before_end = before_end.max(span.end);
        if item.category != Category::Organization {
            continue;
        }
        let surface = item.span.slice(text)?;
        let name = organization_name(surface);
        let tier = if name.has_uppercase_legal_form() {
            ExplicitLegalDenomination
        } else if include_unqualified && name.legal_forms().next().is_none() {
            PlausibleUnqualifiedDenomination
        } else {
            continue;
        };
        if !name.body.starts_with(char::is_uppercase)
            || name.body.contains(['\r', '\n', '\t'])
            || name
                .body
                .split_whitespace()
                .filter(|word| {
                    word.chars().filter(|c| c.is_alphabetic()).count() >= 3
                        && word.chars().any(char::is_lowercase)
                })
                .count()
                < 2
        {
            continue;
        }
        let Some(base) = organization_spelling(name.body) else {
            continue;
        };
        let row = &plan.pending[index];
        let (_, members, vetoes) = groups
            .entry(surface)
            .or_insert_with(|| (tier, Vec::new(), BTreeSet::new()));
        members.push(span);
        if item.source != DetectionSource::Nemo
            || !native.contains(&span)
            || overlap
            || protected.overlaps(span)
            || !restoration_boundary(text, span.start, span.end)
            || report
                .guard_context_conflicts
                .iter()
                .any(|guard| guard.start < span.end && span.start < guard.end)
        {
            vetoes.insert(MixedOrIneligibleMember);
        }
        if !row.candidates.is_empty()
            || !matches!(row.reason, ReviewReason::AmbiguousIdentity)
            || report.homonym_reviews.contains(&span)
            || report.identity_claims.contains_key(&span)
        {
            vetoes.insert(CompetingDecision);
        }
        if forms.get(&base).is_some_and(|known| known.len() > 1) {
            vetoes.insert(ConflictingLegalForms);
        }
    }
    let inventory: Vec<_> = pending.iter().map(|row| row.category).collect();
    let encoded = serde_json::to_vec(&(
        plan.historical_keys(),
        &plan.pending,
        &plan.proposed,
        inventory,
    ))
    .map_err(|_| TxtError::Integrity)?;
    let scope = (
        plan.source_digest,
        plan.dictionary_digest,
        Sha256::digest(encoded).into(),
    );
    Ok(groups
        .into_iter()
        .filter(|(_, (_, members, _))| members.len() >= 2)
        .map(|(surface, (tier, members, mut vetoes))| {
            let ids: BTreeSet<_> = members
                .iter()
                .filter_map(|span| verified_bound_siren(text, *span, &check_siren))
                .collect();
            if ids.len() > 1 {
                vetoes.insert(DistinctDirectlyBoundVerifiedSiren);
            }
            if members
                .windows(2)
                .any(|p| nemo_exact_group_research::directly_asserts_distinctness(text, p[0], p[1]))
            {
                vetoes.insert(DocumentaryDistinctness);
            }
            if active.contains(surface) {
                vetoes.insert(ExistingExactActivePeer);
            }
            ExactOrganizationGroup {
                tier,
                members,
                vetoes: vetoes.into_iter().collect(),
                scope,
            }
        })
        .collect())
}

/// Return plausible hypotheses only; never edit a report or approve export.
pub fn inspect_exact_organization_groups(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
) -> Result<Vec<ExactOrganizationGroup>, TxtError> {
    let (text, _) = decode(input)?;
    let mut staged = report.clone();
    let plan = session.prepare_review(input, &mut staged)?;
    propose(text, &staged, &plan, false)
}

/// Read-only A5 preview, including unqualified designations. Its weaker tier
/// cannot be passed as an A4 decision and requires the separate A5 contract.
pub fn inspect_organization_suggestions(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
) -> Result<Vec<ExactOrganizationGroup>, TxtError> {
    let (text, _) = decode(input)?;
    let mut staged = report.clone();
    let plan = session.prepare_review(input, &mut staged)?;
    propose(text, &staged, &plan, true)
}

/// Research desktop adapter for a current prepared review. No state is edited.
pub fn organization_suggestions_in_prepared_review(
    text: &str,
    report: &DetectionReport,
    plan: &ReviewPlan,
) -> Result<Vec<ExactOrganizationGroup>, TxtError> {
    propose(text, report, plan, true)
}

/// Revalidate the chosen subset and full prepared review before the
/// shared Rust atomic decision/mapping/export transaction.
pub fn confirm_exact_organization_group(
    session: &mut TxtSession,
    input: &[u8],
    report: &DetectionReport,
    proposal: &ExactOrganizationGroup,
    selected: &[ByteSpan],
    other_decisions: &[Option<ReviewDecision>],
) -> Result<ProcessingResult, TxtError> {
    confirm_group(
        session,
        input,
        report,
        proposal,
        selected,
        other_decisions,
        false,
    )
}

/// Experiment-only explicit confirmation; unqualified repeated strings are
/// still hypotheses and all independent pending rows need their own decisions.
pub fn confirm_organization_suggestion(
    session: &mut TxtSession,
    input: &[u8],
    report: &DetectionReport,
    proposal: &ExactOrganizationGroup,
    selected: &[ByteSpan],
    other_decisions: &[Option<ReviewDecision>],
) -> Result<ProcessingResult, TxtError> {
    confirm_group(
        session,
        input,
        report,
        proposal,
        selected,
        other_decisions,
        true,
    )
}

fn confirm_group(
    session: &mut TxtSession,
    input: &[u8],
    report: &DetectionReport,
    proposal: &ExactOrganizationGroup,
    selected: &[ByteSpan],
    other_decisions: &[Option<ReviewDecision>],
    include_unqualified: bool,
) -> Result<ProcessingResult, TxtError> {
    let (text, _) = decode(input)?;
    let mut staged = report.clone();
    let plan = session.prepare_review(input, &mut staged)?;
    if !propose(text, &staged, &plan, include_unqualified)?.contains(proposal) {
        return Err(TxtError::StaleReport);
    }
    let selection: BTreeSet<_> = selected.iter().copied().collect();
    if !proposal.vetoes.is_empty()
        || selection.len() < 2
        || selection.len() != selected.len()
        || !selection.iter().all(|span| proposal.members.contains(span))
    {
        return Err(TxtError::InvalidSpan);
    }
    nemo_exact_group_research::confirm_selected(
        session,
        input,
        staged,
        plan,
        &selection,
        other_decisions,
    )
}
