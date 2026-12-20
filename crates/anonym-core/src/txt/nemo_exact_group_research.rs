//! Explicit-review-only experimental groups for exact full person spellings.
//! The evidence is a UI hypothesis, not a proof of identity.
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource, MappingEdit, MappingTarget,
    NemoDisposition, ProcessingResult, ReviewDecision, ReviewPlan, ReviewReason, TxtError,
    TxtSession, decode,
    identity::{incompatible_full_names, person_name, person_title_end, surname_particle},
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
    DocumentaryDistinctness,
    ActivePeerSameGraphy,
    TooFewEligible,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExactPersonGroupMember {
    pub span: ByteSpan,
    pub vetoes: Vec<ExactPersonGroupVeto>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct ExactPersonGroup {
    pub explicit_selection: bool,
    pub members: Vec<ExactPersonGroupMember>,
    pub vetoes: Vec<ExactPersonGroupVeto>,
    // Prevent reusing a displayed proposal under a changed source/dictionary.
    scope: ([u8; 32], Option<[u8; 32]>, [u8; 32]),
}

fn bounded_full_name(surface: &str) -> bool {
    person_title_end(surface).is_none()
        && person_name(surface).is_some_and(|parts| {
            parts.middle.is_empty()
                && surface.split(' ').all(|word| {
                    surname_particle(word)
                        || (word.starts_with(char::is_uppercase)
                            && word.chars().filter(|c| c.is_alphabetic()).count() >= 2)
                })
        })
}

/// Prepared immutable review snapshot; a proposal still authorizes nothing.
pub fn exact_person_groups_in_prepared_review(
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
    let native: BTreeMap<_, _> = report
        .nemo_product_observations
        .iter()
        .filter_map(|row| {
            if row.mapped_category != Some(Category::Person) {
                return None;
            }
            let raw = ByteSpan {
                start: row.raw.start,
                end: row.raw.end,
            };
            let label = row.raw.label.as_str();
            match row.disposition {
                NemoDisposition::ReviewRequired
                    if matches!(label, "person_name" | "first_name") =>
                {
                    Some((raw, label))
                }
                // The product has already validated and preserved the title.
                // Recompute the same byte boundary; keep this a suggestion,
                // never a certificate of identity for the trimmed range.
                NemoDisposition::CivilTitleReview if label == "person_name" => {
                    let value = raw.slice(text).ok()?;
                    let prefix = person_title_end(value)?;
                    let span = ByteSpan {
                        start: raw.start + prefix,
                        end: raw.end,
                    };
                    let spelling = span.slice(text).ok()?;
                    (bounded_full_name(spelling)
                        && restoration_boundary(text, raw.start, raw.end)
                        && restoration_boundary(text, span.start, span.end))
                    .then_some((span, label))
                }
                _ => None,
            }
        })
        .collect();
    let pending = &report.identifier_reviews;
    if plan.pending.len() != pending.len() {
        return Err(TxtError::StaleReport);
    }
    let contradictions = incompatible_full_names(text, pending);
    let active_names: BTreeSet<_> = report
        .entities
        .iter()
        .filter(|item| item.category == Category::Person)
        .filter_map(|item| item.span.slice(text).ok())
        .collect();
    let mut groups = BTreeMap::<(&str, bool), Vec<ExactPersonGroupMember>>::new();
    let mut furthest = 0;
    for (index, item) in pending.iter().enumerate() {
        let span = item.span;
        let next = pending.get(index + 1);
        let conflict = span.start < furthest || next.is_some_and(|n| n.span.start < span.end);
        furthest = furthest.max(span.end);
        if item.category != Category::Person {
            continue;
        }
        let Ok(spelling) = span.slice(text) else {
            continue;
        };
        let short = native.get(&span) == Some(&"first_name")
            && spelling.starts_with(char::is_uppercase)
            && spelling.chars().count() >= 2
            && spelling.chars().all(char::is_alphabetic);
        if !bounded_full_name(spelling) && !short {
            continue;
        }
        let reason = &plan.pending[index];
        let mut vetoes = Vec::new();
        if item.source != DetectionSource::Nemo
            || native.get(&span) != Some(&if short { "first_name" } else { "person_name" })
        {
            vetoes.push(NonExactNativeRange);
        }
        if !restoration_boundary(text, span.start, span.end)
            || protected.overlaps(span)
            || report
                .guard_context_conflicts
                .iter()
                .any(|guard| guard.start < span.end && span.start < guard.end)
        {
            vetoes.push(BoundaryOrProtection);
        }
        if conflict {
            vetoes.push(OverlappingReview);
        }
        if !reason.candidates.is_empty()
            || report.homonym_reviews.contains(&span)
            || !matches!(reason.reason, ReviewReason::AmbiguousIdentity)
        {
            vetoes.push(CompetingDecision);
        }
        if contradictions.contains(&span) {
            vetoes.push(ConflictingCivilTitles);
        }
        groups
            .entry((spelling, short))
            .or_default()
            .push(ExactPersonGroupMember { span, vetoes });
    }
    // Bind positional decisions and candidate indices to the whole prepared
    // review, not only the selected hypothesis. This private digest is never
    // serialized or shown by Debug.
    let pending_categories: Vec<_> = pending.iter().map(|item| item.category).collect();
    let review = serde_json::to_vec(&(
        plan.historical_keys(),
        &plan.pending,
        &plan.proposed,
        pending_categories,
    ))
    .map_err(|_| TxtError::Integrity)?;
    let scope = (
        plan.source_digest,
        plan.dictionary_digest,
        Sha256::digest(review).into(),
    );
    Ok(groups
        .into_iter()
        .filter(|(_, members)| members.len() >= 2)
        .map(|((spelling, explicit_selection), members)| {
            let mut vetoes = Vec::new();
            if members
                .iter()
                .any(|member| member.vetoes.contains(&ConflictingCivilTitles))
            {
                vetoes.push(ConflictingCivilTitles);
            }
            if members
                .iter()
                .any(|member| member.vetoes.contains(&CompetingDecision))
            {
                vetoes.push(CompetingDecision);
            }
            if members.windows(2).any(|p| {
                text.get(p[0].span.end..with_local_title(text, p[1].span).start)
                    .is_some_and(|gap| {
                        matches!(
                            canonical(gap.trim()).as_str(),
                            "et" | "ou" | "&" | "," | ";"
                        )
                    })
            }) {
                vetoes.push(ExplicitCoordination);
            }
            if members.windows(2).any(|p| {
                directly_asserts_distinctness(text, p[0].span, with_local_title(text, p[1].span))
            }) {
                vetoes.push(DocumentaryDistinctness);
            }
            if active_names.contains(spelling) {
                vetoes.push(ActivePeerSameGraphy);
            }
            if members
                .iter()
                .filter(|member| member.vetoes.is_empty())
                .count()
                < 2
            {
                vetoes.push(TooFewEligible);
            }
            ExactPersonGroup {
                members,
                vetoes,
                scope,
                explicit_selection,
            }
        })
        .collect())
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
    exact_person_groups_in_prepared_review(text, &staged, &plan)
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
    if !exact_person_groups_in_prepared_review(text, &staged, &plan)?.contains(proposal) {
        return Err(StaleReport);
    }
    if !proposal.vetoes.is_empty() || selected.len() < 2 {
        return Err(InvalidSpan);
    }
    let selection: BTreeSet<_> = selected.iter().copied().collect();
    if selection.len() != selected.len()
        || selection.iter().any(|span| {
            !proposal
                .members
                .iter()
                .any(|member| member.span == *span && member.vetoes.is_empty())
        })
    {
        return Err(InvalidSpan);
    }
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
    let edits: Vec<_> = selection
        .iter()
        .copied()
        .map(|span| MappingEdit {
            span,
            target: MappingTarget::New { anchor },
        })
        .collect();
    staged.apply_mapping(&plan, &edits)?;
    session.rewrite(input, staged)
}

fn with_local_title(text: &str, span: ByteSpan) -> ByteSpan {
    let Some(prefix) = text.get(..span.start) else {
        return span;
    };
    let trimmed = prefix.trim_end_matches([' ', '\u{a0}', '\u{202f}']);
    if trimmed.len() == prefix.len() {
        return span;
    }
    let token = trimmed
        .rsplit(|c: char| !c.is_alphabetic() && c != '.')
        .next()
        .unwrap_or("");
    let start = trimmed.len() - token.len();
    let possible_title = &prefix[start..];
    if person_title_end(possible_title) == Some(possible_title.len()) {
        ByteSpan { start, ..span }
    } else {
        span
    }
}

pub(super) fn directly_asserts_distinctness(text: &str, left: ByteSpan, right: ByteSpan) -> bool {
    matches!(
        text.get(left.end..right.start),
        Some(
            ", distinct de "
                | ", distincte de "
                | " n'est pas la même personne que "
                | " n’est pas la même personne que "
        )
    ) && text
        .get(right.end..)
        .is_some_and(|tail| tail.is_empty() || tail.starts_with(['.', ',', ';', '\r', '\n']))
}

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
    let edits: Vec<_> = selection
        .iter()
        .copied()
        .map(|span| MappingEdit {
            span,
            target: MappingTarget::New { anchor },
        })
        .collect();
    staged.apply_mapping(&plan, &edits)?;
    session.rewrite(input, staged)
}

#[cfg(all(test, feature = "nemo-replay"))]
mod tests {
    use super::*;
    use crate::nemo_replay::{Entity, EntityMap, ProductPhase, replay};

    fn title_replay(input: &str, titles: &[&str], session: &TxtSession) -> DetectionReport {
        let map: EntityMap = titles
            .iter()
            .map(|title_name| {
                let start = input.find(title_name).unwrap();
                let utf8 = [start, start + title_name.len()];
                let char = utf8.map(|i| input[..i].chars().count());
                let entity = Entity {
                    label: "person_name".into(),
                    utf8,
                    char,
                    score: 0.81,
                };
                ((char, entity.label.clone()), entity)
            })
            .collect();
        let result = replay(
            input.as_bytes(),
            &map,
            session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .unwrap();
        let ProductPhase::Ready { report, review } = result.product else {
            panic!("expected prepared review");
        };
        assert_eq!(review.pending.len(), titles.len());
        *report
    }

    #[test]
    fn title_variants_offer_one_confirmation_and_keep_titles_visible() {
        let source = "Mme Élodie Varnel a conclu. Madame Élodie Varnel confirme.\r\n";
        let bytes = source.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let report = title_replay(
            source,
            &["Mme Élodie Varnel", "Madame Élodie Varnel"],
            &session,
        );
        assert!(session.rewrite(bytes, report.clone()).is_err());
        let groups = inspect_exact_person_groups(&session, bytes, &report).unwrap();
        let [group] = groups.as_slice() else {
            panic!("expected a single proposed group")
        };
        assert!(
            group.vetoes.is_empty() && group.members.iter().all(|member| member.vetoes.is_empty())
        );
        let spans: Vec<_> = group.members.iter().map(|member| member.span).collect();
        assert!(
            spans
                .iter()
                .all(|span| span.slice(source).unwrap() == "Élodie Varnel")
        );
        let output =
            confirm_exact_person_group(&mut session, bytes, &report, group, &spans, &[None, None])
                .unwrap();
        let masked = std::str::from_utf8(&output.bytes).unwrap();
        let (first, second) = masked
            .strip_prefix("Mme ")
            .unwrap()
            .split_once(" a conclu. Madame ")
            .unwrap();
        assert_eq!(first, second.strip_suffix(" confirme.\r\n").unwrap());
        assert_ne!(first, "Élodie Varnel");
        assert_eq!(output.restore(masked).plain_text.as_bytes(), bytes);
    }

    #[test]
    fn titled_homonyms_with_distinction_or_conflict_cannot_be_confirmed() {
        use ExactPersonGroupVeto::*;
        for (source, titles, veto) in [
            (
                "Mme Élodie Varnel et Madame Élodie Varnel ont signé.",
                ["Mme Élodie Varnel", "Madame Élodie Varnel"],
                ExplicitCoordination,
            ),
            (
                "Mme Élodie Varnel n’est pas la même personne que Madame Élodie Varnel.",
                ["Mme Élodie Varnel", "Madame Élodie Varnel"],
                DocumentaryDistinctness,
            ),
            (
                "Mme Élodie Varnel a conclu. Monsieur Élodie Varnel confirme.",
                ["Mme Élodie Varnel", "Monsieur Élodie Varnel"],
                ConflictingCivilTitles,
            ),
        ] {
            let mut session = TxtSession::with_seed([42; 32]);
            let bytes = source.as_bytes();
            let report = title_replay(source, &titles, &session);
            let groups = inspect_exact_person_groups(&session, bytes, &report).unwrap();
            let [group] = groups.as_slice() else {
                panic!("expected a single blocked group")
            };
            assert!(
                group.vetoes.contains(&veto),
                "missing {veto:?}: {:?}",
                group.vetoes
            );
            let spans: Vec<_> = group.members.iter().map(|member| member.span).collect();
            assert!(
                confirm_exact_person_group(
                    &mut session,
                    bytes,
                    &report,
                    group,
                    &spans,
                    &[None, None]
                )
                .is_err()
            );
            assert!(session.rewrite(bytes, report).is_err());
        }
    }
}
