//! Explicit-review-only experimental groups for exact full person spellings.
//! The evidence is a UI hypothesis, not a proof of identity.
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource, MappingEdit, MappingTarget,
    NemoDisposition, ProcessingResult, ReviewDecision, ReviewPlan, ReviewReason,
    TxtError, TxtSession, decode,
    identity::{incompatible_full_names, person_name, surname_particle},
    protected::ProtectedRanges,
    surface::{canonical, restoration_boundary},
};
use crate::inference::NemoProfile;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ExactPersonGroupVeto {
    NonExactNativeRange,
    BoundaryOrProtection,
    OverlappingReview,
    CompetingDecision,
    ConflictingCivilTitles,
    ExplicitCoordination,
    ActivePeerSameGraphy,
    TooFewEligible,
    DistinctDirectlyAttributedBirthDates,
    ExplicitDocumentaryDistinctness,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExactPersonGroupMember {
    pub span: ByteSpan,
    pub vetoes: Vec<ExactPersonGroupVeto>,
}

/// Even the strongest tier requires an explicit human confirmation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExactPersonGroupContext {
    StronglyCorroborated,
    Plausible,
    ContradictoryOrAmbiguous,
}

#[derive(Clone, Eq, PartialEq)]
pub struct ExactPersonGroup {
    pub members: Vec<ExactPersonGroupMember>,
    pub vetoes: Vec<ExactPersonGroupVeto>,
    pub context: ExactPersonGroupContext,
    /// Number of members with direct, syntactically bound birth-date evidence.
    /// No dates or persistent derived identity are exposed.
    pub direct_birth_evidence_members: usize,
    /// Review-priority metadata only, never an identity proof or veto.
    pub explicit_other_contrast_pairs: usize,
    // Prevent reusing a displayed proposal under a changed source/dictionary.
    scope: ([u8; 32], Option<[u8; 32]>, [u8; 32]),
}

fn bounded_full_name(surface: &str) -> bool {
    person_name(surface).is_some_and(|parts| {
        parts.middle.is_empty()
            && surface.split(' ').all(|word| {
                surname_particle(word) || (word.starts_with(char::is_uppercase)
                    && word.chars().filter(|c| c.is_alphabetic()).count() >= 2)
            })
    })
}

// Closed, same-clause apposition only. This is documentary attribution,
// not an inference that a nearby date belongs to the mention.
fn directly_attributed_birth(text: &str, span: ByteSpan) -> Option<time::Date> {
    let tail = text.get(span.end..)?;
    let value = tail.strip_prefix(" (né le ").or_else(|| tail.strip_prefix(" (née le "))?;
    let token = value.get(..10)?;
    if !token.is_ascii() || !value.get(10..)?.starts_with(')') {
        return None;
    }
    let digits = |part: &str| {
        if part.bytes().all(|byte| byte.is_ascii_digit()) {
            part.parse::<u16>().ok()
        } else {
            None
        }
    };
    let (year, month, day) = match token.as_bytes() {
        [_, _, _, _, b'-', _, _, b'-', _, _] => (
            digits(&token[..4])?, digits(&token[5..7])?, digits(&token[8..])?,
        ),
        [_, _, b'/', _, _, b'/', _, _, _, _] => (
            digits(&token[6..])?, digits(&token[3..5])?, digits(&token[..2])?,
        ),
        _ => return None,
    };
    if year < 1 { return None; }
    time::Date::from_calendar_date(i32::from(year), time::Month::try_from(month as u8).ok()?, day as u8).ok()
}

// A closed nominal contrast. Do not treat 'other', different jobs, or
// distant occurrences as distinctness, and never partition on this signal.
pub(super) fn directly_asserts_distinctness(text: &str, left: ByteSpan, right: ByteSpan) -> bool {
    matches!(
        text.get(left.end..right.start),
        Some(", distinct de " | ", distincte de " | " n'est pas la même personne que "
            | " n’est pas la même personne que ")
    )
        && text.get(right.end..).is_some_and(|tail| {
            tail.is_empty() || tail.starts_with(['.', ',', ';', '\r', '\n'])
        })
}

// Priority hint only: exact repeated full names in one explicit, closed
// contrast. Reject quoted examples, shifted speakers and loose referents.
fn explicit_other_contrast(text: &str, left: ByteSpan, right: ByteSpan) -> bool {
    if !matches!(
        text.get(left.end..right.start),
        Some(", mais l’autre " | ", mais l'autre " | "; en revanche, l’autre "
            | "; en revanche, l'autre ")
    ) || !text.get(right.end..).is_some_and(|tail| tail.starts_with(['.', ',', ';', '!', '?']))
    {
        return false;
    }
    let Some(before) = text.get(..left.start) else { return false; };
    let line = before.rsplit(['\r', '\n']).next().unwrap_or("");
    let unquoted_french = match (line.rfind('«'), line.rfind('»')) {
        (None, _) => true,
        (Some(open), Some(close)) => open < close,
        _ => false,
    };
    unquoted_french && line.matches('"').count() % 2 == 0
        && line.rsplit(['.', '!', '?']).next().is_some_and(|start| start.trim().is_empty())
}

fn propose(
    text: &str,
    report: &DetectionReport,
    plan: &ReviewPlan,
) -> Result<Vec<ExactPersonGroup>, TxtError> {
    use ExactPersonGroupVeto::*;
    if report.nemo_profile != Some(NemoProfile::ExperimentalS2)
        || report.nemo_llm_enabled != Some(false)
    {
        return Ok(Vec::new());
    }
    let protected = ProtectedRanges::find(text);
    let native: BTreeSet<_> = report.nemo_product_observations.iter().filter(|row| {
        row.raw.label == "person_name" && row.mapped_category == Some(Category::Person)
            && row.disposition == NemoDisposition::ReviewRequired
    }).map(|row| ByteSpan { start: row.raw.start, end: row.raw.end }).collect();
    let pending = &report.identifier_reviews;
    let contradictions = incompatible_full_names(text, pending);
    let active_names: BTreeSet<_> = report.entities.iter().filter(|item| item.category == Category::Person)
        .filter_map(|item| item.span.slice(text).ok()).collect();
    let mut groups = BTreeMap::<&str, Vec<ExactPersonGroupMember>>::new();
    let mut furthest = 0;
    for (index, item) in pending.iter().enumerate() {
        let span = item.span;
        let next = pending.get(index + 1);
        let conflict = span.start < furthest || next.is_some_and(|n| n.span.start < span.end);
        furthest = furthest.max(span.end);
        if item.category != Category::Person { continue; }
        let Ok(spelling) = span.slice(text) else { continue };
        if !bounded_full_name(spelling) { continue; }
        let reason = &plan.pending[index];
        let mut vetoes = Vec::new();
        if item.source != DetectionSource::Nemo || !native.contains(&span) {
            vetoes.push(NonExactNativeRange);
        }
        if !restoration_boundary(text, span.start, span.end)
            || protected.overlaps(span)
            || report.guard_context_conflicts.iter().any(|guard| {
                guard.start < span.end && span.start < guard.end
            })
        {
            vetoes.push(BoundaryOrProtection);
        }
        if conflict { vetoes.push(OverlappingReview); }
        if !reason.candidates.is_empty() || report.homonym_reviews.contains(&span)
            || !matches!(reason.reason, ReviewReason::AmbiguousIdentity)
        {
            vetoes.push(CompetingDecision);
        }
        if contradictions.contains(&span) { vetoes.push(ConflictingCivilTitles); }
        groups.entry(spelling).or_default().push(ExactPersonGroupMember { span, vetoes });
    }
    // Bind positional decisions and candidate indices to the whole prepared
    // review, not only the selected hypothesis. This private digest is never
    // serialized or shown by Debug.
    let pending_categories: Vec<_> = pending.iter().map(|item| item.category).collect();
    let review = serde_json::to_vec(&(
        plan.historical_keys(), &plan.pending, &plan.proposed, pending_categories,
    )).map_err(|_| TxtError::Integrity)?;
    let scope = (plan.source_digest, plan.dictionary_digest, Sha256::digest(review).into());
    Ok(groups.into_iter().filter(|(_, members)| members.len() >= 2).map(|(spelling, members)| {
        let mut vetoes = Vec::new();
        if members.iter().any(|member| member.vetoes.contains(&ConflictingCivilTitles)) {
            vetoes.push(ConflictingCivilTitles);
        }
        if members.iter().any(|member| member.vetoes.contains(&CompetingDecision)) {
            vetoes.push(CompetingDecision);
        }
        if members.windows(2).any(|p| text.get(p[0].span.end..p[1].span.start).is_some_and(|gap| {
            matches!(canonical(gap.trim()).as_str(), "et" | "ou" | "&" | "," | ";")
        })) { vetoes.push(ExplicitCoordination); }
        if active_names.contains(spelling) { vetoes.push(ActivePeerSameGraphy); }
        if members.iter().filter(|member| member.vetoes.is_empty()).count() < 2 {
            vetoes.push(TooFewEligible);
        }
        if members.windows(2).any(|p| directly_asserts_distinctness(text, p[0].span, p[1].span)) {
            vetoes.push(ExplicitDocumentaryDistinctness);
        }
        let explicit_other_contrast_pairs = members.windows(2)
            .filter(|pair| explicit_other_contrast(text, pair[0].span, pair[1].span))
            .count();
        let dates: Vec<_> = members.iter().filter_map(|member| {
            directly_attributed_birth(text, member.span)
        }).collect();
        let disagreement = dates.iter().skip(1).any(|date| Some(date) != dates.first());
        if disagreement { vetoes.push(DistinctDirectlyAttributedBirthDates); }
        let context = if !vetoes.is_empty() {
            ExactPersonGroupContext::ContradictoryOrAmbiguous
        } else if dates.len() == members.len() && members.iter().all(|member| member.vetoes.is_empty()) {
            ExactPersonGroupContext::StronglyCorroborated
        } else {
            ExactPersonGroupContext::Plausible
        };
        ExactPersonGroup {
            members, vetoes, context, direct_birth_evidence_members: dates.len(),
            explicit_other_contrast_pairs, scope,
        }
    }).collect())
}

/// Return hypotheses including hard-blocked buckets, not authorization to
/// combine their members. The original report and dictionary are untouched.
pub fn inspect_exact_person_groups(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
) -> Result<Vec<ExactPersonGroup>, TxtError> {
    let (text, _) = decode(input)?;
    let mut staged = report.clone();
    let plan = session.prepare_review(input, &mut staged)?;
    propose(text, &staged, &plan)
}

/// A single explicit human confirmation of the precisely selected subset.
/// Every unselected pending row still needs its own explicit decision in
/// prepare-review order. Selected rows must be `None` in that vector.
pub fn confirm_exact_person_group(
    session: &mut TxtSession,
    input: &[u8],
    report: &DetectionReport,
    proposal: &ExactPersonGroup,
    selected: &[ByteSpan],
    other_decisions: &[Option<ReviewDecision>],
) -> Result<ProcessingResult, TxtError> {
    use TxtError::*;
    let (text, _) = decode(input)?;
    let mut staged = report.clone();
    let plan = session.prepare_review(input, &mut staged)?;
    if !propose(text, &staged, &plan)?.contains(proposal) {
        return Err(StaleReport);
    }
    if !proposal.vetoes.is_empty() || selected.len() < 2 {
        return Err(InvalidSpan);
    }
    let selection: BTreeSet<_> = selected.iter().copied().collect();
    if selection.len() != selected.len() || selection.iter().any(|span| !proposal.members.iter()
        .any(|member| member.span == *span && member.vetoes.is_empty()))
    {
        return Err(InvalidSpan);
    }
    confirm_selected(session, input, staged, plan, &selection, other_decisions)
}

/// Shared guarded transaction; callers must have rederived and verified the proposal.
pub(super) fn confirm_selected(
    session: &mut TxtSession,
    input: &[u8],
    mut staged: DetectionReport,
    plan: ReviewPlan,
    selection: &BTreeSet<ByteSpan>,
    other_decisions: &[Option<ReviewDecision>],
) -> Result<ProcessingResult, TxtError> {
    use TxtError::*;
    if other_decisions.len() != plan.pending.len() {
        return Err(ReviewRequired);
    }
    let mut decisions = Vec::with_capacity(plan.pending.len());
    for (row, choice) in plan.pending.iter().zip(other_decisions) {
        decisions.push(match (selection.contains(&row.span), choice) {
            (true, None) => ReviewDecision::Separate,
            (false, Some(choice)) => *choice,
            _ => return Err(ReviewRequired),
        });
    }
    let known = staged.clone();
    staged.resolve_export_review(input, &plan, &decisions, &known)?;
    let anchor = *selection.first().ok_or(InvalidSpan)?;
    let edits: Vec<_> = selection.iter().copied().map(|span| MappingEdit {
        span, target: MappingTarget::New { anchor },
    }).collect();
    staged.apply_mapping(&plan, &edits)?;
    session.rewrite(input, staged)
}
