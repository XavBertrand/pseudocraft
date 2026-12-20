//! Explicit-review-only groups for full names and corroborated short forms.
//! The evidence is a UI hypothesis, not a proof of identity.
pub use super::nemo_identity::FamilyCompatibility;
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource, MappingEdit, MappingTarget,
    NemoDisposition, ProcessingResult, ReviewDecision, ReviewPlan, ReviewReason, TxtError,
    TxtSession, decode,
    detection::Form,
    identity::{
        bounded_surname_shape, incompatible_full_names, person_name, person_title_end,
        surname_particle,
    },
    nemo_identity::{DocumentNominalEvidence, FamilyOwners, unresolved_given_family_context},
    nominal_context::{title_before, title_prefix},
    protected::ProtectedRanges,
    pseudonyms::GivenNameGender,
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
    UnresolvedFamilyRole,
    ConflictingFamilyRole,
    CompetingSurnameOwners,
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
    pub family_compatibility: Option<FamilyCompatibility>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct ExactPersonGroup {
    pub explicit_selection: bool,
    pub titled_surname: bool,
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
                    if matches!(label, "person_name" | "first_name" | "last_name") =>
                {
                    Some((raw, label))
                }
                // The product has already validated and preserved the title.
                // Recompute the same byte boundary; keep this a suggestion,
                // never a certificate of identity for the trimmed range.
                NemoDisposition::CivilTitleReview if label == "person_name" => {
                    let value = raw.slice(text).ok()?;
                    let prefix = title_prefix(value)?.name_start;
                    let span = ByteSpan {
                        start: raw.start + prefix,
                        end: raw.end,
                    };
                    let spelling = span.slice(text).ok()?;
                    ((bounded_full_name(spelling) || bounded_surname_shape(spelling, false))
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
    let nominal = DocumentNominalEvidence::from_report(text, report);
    let conflicting_reviews: BTreeSet<_> = plan
        .pending
        .iter()
        .filter(|row| matches!(row.reason, ReviewReason::IdentityConflict))
        .map(|row| row.span)
        .collect();
    let active_names: BTreeSet<_> = report
        .entities
        .iter()
        .filter(|item| item.category == Category::Person)
        .filter_map(|item| item.span.slice(text).ok())
        .collect();
    let typed_surnames = report
        .nemo_product_observations
        .iter()
        .filter(|row| row.raw.label == "last_name")
        .map(|row| ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        })
        .collect();
    let family = FamilyOwners::build(text, report, &BTreeMap::new(), &typed_surnames);
    #[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
    enum Role {
        Full,
        Given,
        TitledSurname(GivenNameGender),
    }
    let mut groups = BTreeMap::<(String, Role), Vec<ExactPersonGroupMember>>::new();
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
        let label = native.get(&span).copied();
        let title = title_before(text, span.start)
            .filter(|title| !title.wrapped || label == Some("last_name"))
            .and_then(|title| title.gender);
        let role_evidence = label.and_then(|label| nominal.component_role(text, span, label));
        // A title alone does not turn an explicitly tagged given name into
        // a surname when no full documentary anchor supports that reading.
        let corroborated_relabel = label == Some("first_name")
            && role_evidence == Some(Form::Surname)
            && title.is_some_and(|gender| {
                let proof = family
                    .assess(
                        text,
                        spelling,
                        Some(gender),
                        with_local_title(text, span).start,
                    )
                    .0;
                proof.incompatible == 0
                    && !proof.anchor_conflict
                    && proof.compatible + proof.indeterminate > 0
            });
        let role = if let Some(title) = title
            && (matches!(label, Some("last_name" | "person_name")) || corroborated_relabel)
            && bounded_surname_shape(spelling, label == Some("last_name"))
        {
            Role::TitledSurname(title)
        } else if role_evidence == Some(Form::Given)
            && spelling.starts_with(char::is_uppercase)
            && spelling.chars().count() >= 2
            && spelling.chars().all(char::is_alphabetic)
        {
            Role::Given
        } else if bounded_full_name(spelling) {
            Role::Full
        } else {
            continue;
        };
        let reason = &plan.pending[index];
        let mut vetoes = Vec::new();
        if item.source != DetectionSource::Nemo
            || !match role {
                Role::Full => label == Some("person_name"),
                Role::Given => role_evidence == Some(Form::Given),
                Role::TitledSurname(_) => {
                    matches!(label, Some("last_name" | "person_name")) || corroborated_relabel
                }
            }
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
        if !matches!(role, Role::TitledSurname(_)) && contradictions.contains(&span) {
            vetoes.push(ConflictingCivilTitles);
        }
        let family_compatibility = if let Role::TitledSurname(title) = role {
            Some(
                family
                    .assess(
                        text,
                        spelling,
                        Some(title),
                        with_local_title(text, span).start,
                    )
                    .0,
            )
        } else {
            None
        };
        if family_compatibility.is_some_and(|proof| proof.family_role_conflict) {
            vetoes.push(ConflictingFamilyRole);
        } else if family_compatibility.is_some_and(|proof| proof.family_role_indeterminate)
            || (role == Role::Given && unresolved_given_family_context(text, span))
        {
            // This member needs targeted review, not rejection of every
            // independently usable occurrence with that spelling and title.
            vetoes.push(UnresolvedFamilyRole);
        }
        let spelling = if matches!(role, Role::TitledSurname(_)) {
            surname_key(spelling)
        } else {
            spelling.to_owned()
        };
        groups
            .entry((spelling, role))
            .or_default()
            .push(ExactPersonGroupMember {
                span,
                vetoes,
                family_compatibility,
            });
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
        .map(|((spelling, role), members)| {
            let titled_surname = matches!(role, Role::TitledSurname(_));
            let mut vetoes = Vec::new();
            if members
                .iter()
                .any(|member| member.vetoes.contains(&ConflictingCivilTitles))
            {
                vetoes.push(ConflictingCivilTitles);
            }
            if members.iter().any(|member| {
                report.homonym_reviews.contains(&member.span)
                    || (role == Role::Full && conflicting_reviews.contains(&member.span))
            }) {
                vetoes.push(CompetingDecision);
            }
            if members
                .windows(2)
                .any(|p| coordinated_mentions(text, p[0].span, p[1].span))
            {
                vetoes.push(ExplicitCoordination);
            }
            if members.windows(2).any(|p| {
                directly_asserts_distinctness(text, p[0].span, with_local_title(text, p[1].span))
            }) {
                vetoes.push(DocumentaryDistinctness);
            }
            if active_names.contains(spelling.as_str())
                || (titled_surname
                    && active_names
                        .iter()
                        .any(|name| surname_key(name) == spelling))
            {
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
            if (titled_surname
                && members
                    .iter()
                    .filter_map(|m| m.family_compatibility)
                    .any(|proof| {
                        proof.anchor_conflict
                            || proof.nominal_component_conflict
                            || proof.compatible > 1
                            || (proof.indeterminate != 0
                                && proof.compatible + proof.incompatible + proof.indeterminate > 1)
                    }))
                || (role == Role::Given && family.known_surname(&spelling))
            {
                vetoes.push(CompetingSurnameOwners);
            }
            ExactPersonGroup {
                members,
                vetoes,
                scope,
                explicit_selection: role != Role::Full,
                titled_surname,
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

fn surname_key(spelling: &str) -> String {
    canonical(&spelling.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn with_local_title(text: &str, span: ByteSpan) -> ByteSpan {
    title_before(text, span.start).map_or(span, |title| ByteSpan {
        start: title.span[0],
        ..span
    })
}

fn coordinated_mentions(text: &str, left: ByteSpan, right: ByteSpan) -> bool {
    text.get(left.end..with_local_title(text, right).start)
        .is_some_and(|gap| {
            matches!(
                canonical(gap.trim()).as_str(),
                "et" | "ou" | "&" | "," | ";"
            )
        })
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

    fn repeated_replay(
        input: &str,
        surfaces: &[(&str, &str)],
        session: &TxtSession,
    ) -> DetectionReport {
        let map: EntityMap = surfaces
            .iter()
            .flat_map(|(surface, label)| {
                input.match_indices(surface).map(move |(start, _)| {
                    let utf8 = [start, start + surface.len()];
                    let char = utf8.map(|i| input[..i].chars().count());
                    let entity = Entity {
                        label: (*label).into(),
                        utf8,
                        char,
                        score: 0.81,
                    };
                    ((char, entity.label.clone()), entity)
                })
            })
            .collect();
        let product = replay(
            input.as_bytes(),
            &map,
            session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .unwrap()
        .product;
        match product {
            ProductPhase::Ready { report, .. } => *report,
            _ => panic!("expected prepared review"),
        }
    }

    #[test]
    fn fifty_feminine_and_forty_masculine_titled_surnames_are_two_collective_decisions() {
        let source = format!(
            "{}{}",
            "Mme Martin signe. Madame Martin écrit. ".repeat(25),
            "Monsieur Durand répond. M. Durand rappelle. ".repeat(20)
        );
        let mut session = TxtSession::with_seed([42; 32]);
        let report = repeated_replay(
            &source,
            &[
                ("Mme Martin", "person_name"),
                ("Madame Martin", "person_name"),
                ("Monsieur Durand", "person_name"),
                ("M. Durand", "person_name"),
            ],
            &session,
        );
        assert!(
            report.entities.is_empty(),
            "surname-only hypotheses must never be automatic"
        );
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(report.identifier_reviews.len(), 90);
        for (group, wanted, count) in [(&groups[0], "Durand", 40), (&groups[1], "Martin", 50)] {
            assert!(group.titled_surname && group.explicit_selection && group.vetoes.is_empty());
            assert_eq!(group.members.len(), count);
            assert!(
                group.members.iter().all(|member| member.vetoes.is_empty()
                    && member.span.slice(&source).unwrap() == wanted)
            );
        }
        let selected: Vec<_> = groups[0].members.iter().map(|member| member.span).collect();
        let row_decisions: Vec<_> = report
            .identifier_reviews
            .iter()
            .map(|row| (!selected.contains(&row.span)).then_some(ReviewDecision::Separate))
            .collect();
        let output = confirm_exact_person_group(
            &mut session,
            source.as_bytes(),
            &report,
            &groups[0],
            &selected,
            &row_decisions,
        )
        .unwrap();
        let rendered = std::str::from_utf8(&output.bytes).unwrap();
        assert_eq!(
            output.restore(rendered).plain_text.as_bytes(),
            source.as_bytes()
        );
        assert_eq!(rendered.matches("Monsieur ").count(), 20);
        assert_eq!(rendered.matches("M. ").count(), 20);
        assert_eq!(rendered.matches("Durand").count(), 0);
    }

    #[test]
    fn particle_and_compound_surnames_survive_unicode_title_separation() {
        let source = "Mme\u{00a0}Le Gall signe. Madame\u{202f}Le Gall écrit. Mme Fontaine-Verne parle. Madame Fontaine-Verne constate.";
        let session = TxtSession::with_seed([42; 32]);
        let report = repeated_replay(
            source,
            &[
                ("Mme\u{00a0}Le Gall", "person_name"),
                ("Madame\u{202f}Le Gall", "person_name"),
                ("Mme Fontaine-Verne", "person_name"),
                ("Madame Fontaine-Verne", "person_name"),
            ],
            &session,
        );
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        assert_eq!(groups.len(), 2);
        assert!(
            groups
                .iter()
                .all(|g| g.titled_surname && g.vetoes.is_empty())
        );
    }

    #[test]
    fn explicitly_typed_surname_next_to_a_separate_title_is_the_same_proposal() {
        let source = "Mme Le Gall signe. Madame\u{00a0}Le\u{202f}Gall écrit.";
        let mut session = TxtSession::with_seed([42; 32]);
        let report = repeated_replay(
            source,
            &[
                ("Mme Le Gall", "person_name"),
                ("Madame", "person_name"),
                ("Le\u{202f}Gall", "last_name"),
            ],
            &session,
        );
        assert!(report.entities.is_empty());
        assert_eq!(report.identifier_reviews.len(), 2);
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        let [group] = groups.as_slice() else {
            panic!("both title representations in one group")
        };
        assert!(group.titled_surname && group.vetoes.is_empty());
        assert_eq!(group.members.len(), 2);
        let selected: Vec<_> = group.members.iter().map(|member| member.span).collect();
        let exported = confirm_exact_person_group(
            &mut session,
            source.as_bytes(),
            &report,
            group,
            &selected,
            &[None, None],
        )
        .unwrap();
        let rendered = std::str::from_utf8(&exported.bytes).unwrap();
        assert_eq!(
            exported.restore(rendered).plain_text.as_bytes(),
            source.as_bytes()
        );
    }

    #[test]
    fn opposite_local_title_does_not_veto_one_hundred_compatible_short_mentions() {
        let source = format!(
            "{}Monsieur Varnel intervient.",
            "Mme Varnel signe. ".repeat(100)
        );
        let session = TxtSession::with_seed([42; 32]);
        let report = repeated_replay(
            &source,
            &[
                ("Mme Varnel", "person_name"),
                ("Monsieur Varnel", "person_name"),
            ],
            &session,
        );
        assert_eq!(report.identifier_reviews.len(), 101);
        assert_eq!(report.entities.len(), 0);
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        let [group] = groups.as_slice() else {
            panic!("one hypothesis")
        };
        assert_eq!(group.members.len(), 100);
        assert!(group.vetoes.is_empty());
        assert!(
            group
                .members
                .iter()
                .all(|m| m.span.start < source.rfind("Monsieur").unwrap())
        );
    }

    #[test]
    fn coordination_and_distinct_family_anchors_veto_short_surname_confirmation() {
        let session = TxtSession::with_seed([42; 32]);
        for (source, surfaces, veto) in [
            (
                "Mme Varnel et Madame Varnel signent.",
                vec![
                    ("Mme Varnel", "person_name"),
                    ("Madame Varnel", "person_name"),
                ],
                ExactPersonGroupVeto::ExplicitCoordination,
            ),
            (
                "Mme Varnel n’est pas la même personne que Madame Varnel.",
                vec![
                    ("Mme Varnel", "person_name"),
                    ("Madame Varnel", "person_name"),
                ],
                ExactPersonGroupVeto::DocumentaryDistinctness,
            ),
            (
                "Mme Élodie Varnel signe. Sa fille Claire Varnel répond. Mme Varnel écrit. Madame Varnel confirme.",
                vec![
                    ("Élodie Varnel", "person_name"),
                    ("Claire Varnel", "person_name"),
                    ("Mme Varnel", "person_name"),
                    ("Madame Varnel", "person_name"),
                ],
                ExactPersonGroupVeto::CompetingSurnameOwners,
            ),
        ] {
            let report = repeated_replay(source, &surfaces, &session);
            let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
            let short = groups
                .iter()
                .find(|g| g.titled_surname)
                .expect("short surname proposal");
            assert!(short.vetoes.contains(&veto), "{:?}", short.vetoes);
        }
    }

    #[test]
    fn contradictory_full_anchors_veto_short_proposal_even_with_identical_graphy() {
        let session = TxtSession::with_seed([42; 32]);
        let source = "Mme Élodie Varnel et Madame Élodie Varnel signent. Mme Varnel s’exprime. Madame Varnel écrit.";
        let report = repeated_replay(
            source,
            &[
                ("Élodie Varnel", "person_name"),
                ("Mme Varnel", "person_name"),
                ("Madame Varnel", "person_name"),
            ],
            &session,
        );
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        let short = groups.iter().find(|g| g.titled_surname).unwrap();
        assert!(
            short
                .vetoes
                .contains(&ExactPersonGroupVeto::CompetingSurnameOwners)
        );
    }
    #[test]
    fn two_explicit_titles_can_form_review_partitions_without_sharing_a_reversible_alias() {
        let session = TxtSession::with_seed([42; 32]);
        let source = "Monsieur Abel Varmont conclut. Madame Alice Varmont écrit. Mr Varmont répond. Monsieur Varmont signe. Mme Varmont intervient. Madame Varmont réplique.";
        let report = repeated_replay(
            source,
            &[
                ("Abel Varmont", "person_name"),
                ("Alice Varmont", "person_name"),
                ("Mr Varmont", "person_name"),
                ("Monsieur Varmont", "person_name"),
                ("Mme Varmont", "person_name"),
                ("Madame Varmont", "person_name"),
            ],
            &session,
        );
        assert_eq!(report.identifier_reviews().len(), 4);
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        let short: Vec<_> = groups.iter().filter(|group| group.titled_surname).collect();
        assert_eq!(short.len(), 2);
        for group in short {
            assert!(group.vetoes.is_empty(), "{:?}", group.vetoes);
            assert_eq!(group.members.len(), 2);
            assert!(group.explicit_selection);
            for row in &group.members {
                assert!(row.vetoes.is_empty());
                let known = row.family_compatibility.unwrap();
                assert_eq!(
                    (known.compatible, known.incompatible, known.indeterminate),
                    (1, 1, 0)
                );
            }
        }
    }

    #[test]
    fn a_same_title_and_an_unknown_title_owner_are_not_excluded_by_a_role_field_alone() {
        let session = TxtSession::with_seed([42; 32]);
        for (full, expected) in [("M. Hugo Varmont", (2, 0, 0)), ("Hugo Varmont", (1, 0, 1))] {
            let source = format!(
                "Père : M. Abel Varmont.\nFils : {full}.\nPère : Mme Lupin parle.\nPère : M. Varmont parle.\nPère : Monsieur Varmont répond."
            );
            let report = repeated_replay(
                &source,
                &[
                    ("Abel Varmont", "person_name"),
                    ("Hugo Varmont", "person_name"),
                    ("M. Varmont", "person_name"),
                    ("Monsieur Varmont", "person_name"),
                ],
                &session,
            );
            let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
            let short = groups.iter().find(|g| g.titled_surname).unwrap();
            assert!(
                short
                    .vetoes
                    .contains(&ExactPersonGroupVeto::CompetingSurnameOwners)
            );
            for row in &short.members {
                let proof = row.family_compatibility.unwrap();
                assert_eq!(
                    (proof.compatible, proof.incompatible, proof.indeterminate),
                    expected
                );
                assert!(proof.explicit_family_role && proof.role_corroborated);
            }
        }
    }
    #[test]
    fn unresolved_family_role_is_local_to_the_proposal_member() {
        let session = TxtSession::with_seed([42; 32]);
        let source = "M. Varmont dépose un document.\nMonsieur Varmont téléphone.\nSon fils, M. Varmont parle.";
        let report = repeated_replay(source, &[("Varmont", "last_name")], &session);
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        let short = groups.iter().find(|g| g.titled_surname).unwrap();
        assert!(short.vetoes.is_empty());
        assert_eq!(short.members.len(), 3);
        assert!(
            short.members[..2]
                .iter()
                .all(|member| member.vetoes.is_empty())
        );
        assert_eq!(
            short.members[2].vetoes,
            [ExactPersonGroupVeto::UnresolvedFamilyRole]
        );
    }

    #[test]
    fn pending_full_name_supports_mislabeled_titled_components_for_confirmation_only() {
        let session = TxtSession::with_seed([42; 32]);
        let source = "Élodie Varmont intervient. Mme Varmont signe. Madame Varmont notifie.";
        let mut map = EntityMap::new();
        for (start, name, label) in [
            (0, "Élodie Varmont", "person_name"),
            (
                source.find("Varmont signe").unwrap(),
                "Varmont",
                "first_name",
            ),
            (
                source.find("Varmont notifie").unwrap(),
                "Varmont",
                "first_name",
            ),
        ] {
            let utf8 = [start, start + name.len()];
            let char = utf8.map(|i| source[..i].chars().count());
            let entity = Entity {
                label: label.to_owned(),
                utf8,
                char,
                score: 0.81,
            };
            map.insert((char, label.to_owned()), entity);
        }
        let ProductPhase::Ready {
            report: candidate,
            review,
        } = replay(
            source.as_bytes(),
            &map,
            &session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .unwrap()
        .product
        else {
            panic!("needs review")
        };
        assert_eq!(review.pending.len(), 3);
        assert_eq!(candidate.entities.len(), 0);
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &candidate).unwrap();
        let short = groups.iter().find(|group| group.titled_surname).unwrap();
        assert_eq!(short.members.len(), 2);
        assert!(short.vetoes.is_empty());
    }

    #[test]
    fn title_plus_weak_given_label_alone_never_implies_surname_group() {
        let session = TxtSession::with_seed([42; 32]);
        let source = "Mme Camille signe. Madame Camille notifie.";
        let report = repeated_replay(source, &[("Camille", "first_name")], &session);
        assert!(
            inspect_exact_person_groups(&session, source.as_bytes(), &report)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn wrapped_exact_surname_has_a_usable_advisory_link_without_automatic_promotion() {
        let mut session = TxtSession::with_seed([42; 32]);
        let source = "Mme Élodie Varmont confirme.
Madame
Varmont signe.";
        let mut map = EntityMap::new();
        for (start, name, label) in [
            (
                source.find("Élodie Varmont").unwrap(),
                "Élodie Varmont",
                "person_name",
            ),
            (source.rfind("Varmont").unwrap(), "Varmont", "last_name"),
        ] {
            let utf8 = [start, start + name.len()];
            let char = utf8.map(|i| source[..i].chars().count());
            let entity = Entity {
                label: label.to_owned(),
                utf8,
                char,
                score: 0.81,
            };
            map.insert((char, label.to_owned()), entity);
        }
        let ProductPhase::Ready { report, review } = replay(
            source.as_bytes(),
            &map,
            &session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .unwrap()
        .product
        else {
            panic!("needs review")
        };
        assert_eq!(review.pending.len(), 1);
        assert_eq!(report.entities.len(), 1);
        assert_eq!(review.pending[0].candidates.len(), 1);
        assert!(review.pending[0].candidates[0].compatible);
        assert!(
            session
                .rewrite(source.as_bytes(), (*report).clone())
                .is_err()
        );
        let mut staged = (*report).clone();
        staged
            .resolve_export_review(
                source.as_bytes(),
                &review,
                &[ReviewDecision::Link { candidate: 0 }],
                &report,
            )
            .unwrap();
        let result = session.rewrite(source.as_bytes(), staged).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert_eq!(
            result.restore(output).plain_text.as_bytes(),
            source.as_bytes()
        );
    }

    #[test]
    fn typed_wrapped_civil_titles_are_groupable_but_not_across_paragraph_or_indent() {
        let session = TxtSession::with_seed([42; 32]);
        let source = "Mme Varmont.\r\nMme\nVarmont.\r\nMadame\r\nVarmont.\nMme\n\nVarmont.\nMadame\n    Varmont.";
        let report = repeated_replay(source, &[("Varmont", "last_name")], &session);
        assert_eq!(report.identifier_reviews().len(), 5);
        let groups = inspect_exact_person_groups(&session, source.as_bytes(), &report).unwrap();
        let short = groups.iter().find(|g| g.titled_surname).unwrap();
        assert!(short.vetoes.is_empty());
        assert_eq!(short.members.len(), 3);
        assert!(short.explicit_selection);
    }
}
