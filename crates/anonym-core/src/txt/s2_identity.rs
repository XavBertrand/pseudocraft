//! Evidence for explicit, document-local identity review. Never adds a
//! detection, clears a review obligation, or grants an automatic identity.
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource,
    detection::Form,
    identity::{
        PersonCues, organization_name, organization_seed, organization_spelling, person_name,
        person_spelling, same_person_spelling, surname_particle,
    },
    review::{PendingReview, ReviewReason},
    rules::generic_professional_role,
    surface::{canonical, restoration_boundary},
};
use crate::inference::{
    NemoProfile,
    nemo_evidence::{NemoArbitration, NemoObservationSource},
};
use std::collections::{BTreeMap, BTreeSet};

/// Advisory work is bounded independently of detection and review.
const MAX_MENTIONS: usize = 1_024;
const MAX_CONTEXT_BYTES: usize = 4_096;
const MAX_NAME_BYTES: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) struct Link {
    pub anchor: ByteSpan,
    pub form: Form,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    FullName,
    Given,
    Surname,
    Organization,
}

impl Role {
    fn from_label(label: &str, category: Category) -> Option<Self> {
        match (category, label) {
            (Category::Person, "person_name") => Some(Self::FullName),
            (Category::Person, "first_name") => Some(Self::Given),
            (Category::Person, "last_name") => Some(Self::Surname),
            (Category::Organization, "company_name" | "organization_name") => {
                Some(Self::Organization)
            }
            _ => None,
        }
    }
}

struct Row<'a> {
    index: usize,
    span: ByteSpan,
    surface: &'a str,
    role: Role,
    can_anchor: bool,
}

impl Row<'_> {
    fn name(&self) -> Option<super::identity::PersonName<'_>> {
        (self.role == Role::FullName)
            .then(|| person_name(self.surface))
            .flatten()
            .filter(|name| {
                name.given.starts_with(char::is_uppercase)
                    && name
                        .surname
                        .split_whitespace()
                        .find(|part| !surname_particle(part))
                        .is_some_and(|part| part.starts_with(char::is_uppercase))
            })
    }
}

/// A relation asserted in the text, not an inference from adjacency. A
/// narrow whole-gap match avoids crossing conjunctions, cells or clauses.
fn declared_alias(gap: &str) -> bool {
    if gap.contains(['\n', '\r', '\t', '\u{2028}', '\u{2029}']) || gap.len() > 96 {
        return false;
    }
    let gap = gap.trim().trim_start_matches([',', '(']).trim();
    let gap = gap.trim_end_matches(['«', '"', '\u{201c}']).trim_end();
    matches!(
        canonical(gap).as_str(),
        "aussi appelé"
            | "aussi appelée"
            | "également appelé"
            | "également appelée"
            | "ci-après dénommé"
            | "ci-après dénommée"
    )
}

fn initialled_surname(value: &str, name: super::identity::PersonName<'_>) -> bool {
    let mut parts = value.split_whitespace();
    let Some(initial) = parts.next() else {
        return false;
    };
    let Some(following) = value.strip_prefix(initial).map(str::trim_start) else {
        return false;
    };
    let starts_with_initial = |name: &str, initial: &str| {
        initial.strip_suffix('.').is_some_and(|letter| {
            letter.chars().count() == 1
                && letter.starts_with(char::is_uppercase)
                && name.starts_with(|ch: char| canonical(&ch.to_string()) == canonical(letter))
        })
    };
    starts_with_initial(name.given, initial)
        && (person_spelling(following) == person_spelling(name.surname)
            || parts.next().is_some_and(|middle| {
                name.middle.split_whitespace().count() == 1
                    && starts_with_initial(name.middle, middle)
                    && following.strip_prefix(middle).is_some_and(|suffix| {
                        person_spelling(suffix.trim_start()) == person_spelling(name.surname)
                    })
            }))
}

fn proposed_form(text: &str, anchor: &Row<'_>, target: &Row<'_>) -> Option<Form> {
    let gap = text.get(anchor.span.end..target.span.start)?;
    if gap.len() > MAX_CONTEXT_BYTES {
        return None;
    }
    let declared = declared_alias(gap);
    if anchor.role == Role::Organization {
        // Exact full labels are not sufficient to distinguish two legal
        // entities. Only prefer the already explicit relation.
        return (target.role == Role::Organization && declared).then_some(Form::Full);
    }
    let name = anchor.name()?;
    let mut cues = PersonCues::default();
    cues.record(text, anchor.span.start, anchor.surface);
    if cues.contradicts(text, target.span.start, target.surface) {
        return None;
    }
    let titled = cues.civil_title_matches(text, target.span.start, target.surface) == Some(true);
    let same_surname = person_spelling(target.surface) == person_spelling(name.surname);
    match target.role {
        Role::Surname if declared || (titled && same_surname) => Some(Form::Surname),
        Role::Given
            if declared && person_spelling(target.surface) == person_spelling(name.given) =>
        {
            Some(Form::Given)
        }
        Role::FullName if titled && same_surname => Some(Form::Surname),
        Role::FullName if (declared || titled) && initialled_surname(target.surface, name) => {
            // The paired initials remain an advisory hint; output uses the
            // existing reversible initial-and-surname rendering.
            Some(Form::Initial)
        }
        Role::FullName if declared && target.name().is_some() => Some(Form::Full),
        _ => None,
    }
}

/// Any competing detected full name can veto a partial link. Never rely on
/// the absence of a *staged* candidate: a later mention or a separate owner
/// may already supply contradictory evidence. We intentionally omit fuzzy
/// links; accent/spacing normalization is more permissive for vetoes only.
fn competes(
    anchor: &Row<'_>,
    target: &Row<'_>,
    form: Form,
    span: ByteSpan,
    category: Category,
    surface: &str,
) -> bool {
    if span == anchor.span || span == target.span {
        return false;
    }
    if anchor.role == Role::Organization {
        let spelling = |surface| organization_spelling(organization_name(surface).body);
        let other = spelling(surface);
        return category == Category::Organization
            && other.is_some()
            && (other == spelling(anchor.surface) || other == spelling(target.surface));
    }
    if category != Category::Person {
        return false;
    }
    let Some(other_name) = person_name(surface.trim()) else {
        return false;
    };
    let Some(name) = anchor.name() else {
        return false;
    };
    same_person_spelling(surface, anchor.surface)
        || same_person_spelling(surface, target.surface)
        || matches!(form, Form::Surname | Form::Initial)
            && same_person_spelling(other_name.surname, name.surname)
        || form == Form::Given && same_person_spelling(other_name.given, name.given)
}

/// Every usable item must be an existing NeMo review range with a matching,
/// published native label. Shared safe review mechanics handle the result.
pub(super) fn proposals(text: &str, report: &DetectionReport, pending: &mut [PendingReview]) {
    if report.nemo_profile() != Some(NemoProfile::ExperimentalS2) {
        return;
    }
    let candidate_items = || {
        report
            .identifier_reviews
            .iter()
            .chain(&report.entities)
            .filter(|item| matches!(item.category(), Category::Person | Category::Organization))
    };
    if candidate_items().take(MAX_MENTIONS + 1).count() > MAX_MENTIONS {
        return;
    }
    let Some(evidence) = report.nemo_native_evidence().observations() else {
        return;
    };
    let mut labels: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for row in evidence.iter().filter(|row| {
        row.source == NemoObservationSource::InitialDetector
            && row.arbitration == NemoArbitration::Published
    }) {
        let Some(label) = row.effective_label.as_deref() else {
            continue;
        };
        labels
            .entry(ByteSpan {
                start: row.start,
                end: row.end,
            })
            .or_default()
            .insert(label);
    }
    let rows: Vec<_> = report
        .identifier_reviews
        .iter()
        .zip(pending.iter())
        .enumerate()
        .filter_map(|(index, (item, pending))| {
            let span = item.span();
            let surface = span.slice(text).ok()?;
            if item.source() != DetectionSource::Nemo
                || surface != surface.trim()
                || surface.len() > MAX_NAME_BYTES
                || !restoration_boundary(text, span.start, span.end)
                || generic_professional_role(surface, &text[..span.start])
            {
                return None;
            }
            let role = labels
                .get(&span)?
                .iter()
                .filter_map(|label| Role::from_label(label, item.category()))
                .collect::<BTreeSet<_>>();
            if role.len() != 1 {
                return None;
            }
            let role = role.into_iter().next()?;
            let scoped_owner = report.separate_choice(span).ok()?;
            // Previous reviewed forms for this same scoped group can be safe
            // on reopen. A competing historical claim cannot be overridden.
            let can_anchor = !pending.can_exclude_as_false_positive
                && !report.homonym_reviews.contains(&span)
                && (matches!(pending.reason, ReviewReason::AmbiguousIdentity)
                    || !pending.candidates.is_empty())
                && pending.candidates.iter().all(|candidate| {
                    candidate.identity.canonical == scoped_owner.owner_and_form().0
                        && candidate.identity.form == Form::Full
                });
            Some(Row {
                index,
                span,
                surface,
                role,
                can_anchor,
            })
        })
        .collect();
    let rivals: Vec<_> = candidate_items()
        .filter_map(|item| Some((item.span(), item.category(), item.span().slice(text).ok()?)))
        .collect();
    for target in &rows {
        let item = &pending[target.index];
        if item.can_exclude_as_false_positive || report.homonym_reviews.contains(&target.span) {
            continue;
        }
        let right = rows.partition_point(|row| row.span.start < target.span.start);
        let mut matches = rows[..right].iter().filter_map(|anchor| {
            if !anchor.can_anchor
                || (anchor.role == Role::Organization && !organization_seed(anchor.surface))
            {
                return None;
            }
            let form = proposed_form(text, anchor, target)?;
            let scoped_owner = report.separate_choice(anchor.span).ok()?;
            if (!matches!(item.reason, ReviewReason::AmbiguousIdentity)
                && item.candidates.is_empty())
                || item.candidates.iter().any(|candidate| {
                    candidate.identity.canonical != scoped_owner.owner_and_form().0
                        || candidate.identity.form != form
                })
                || rivals.iter().any(|&(span, category, surface)| {
                    competes(anchor, target, form, span, category, surface)
                })
            {
                return None;
            }
            Some(Link {
                anchor: anchor.span,
                form,
            })
        });
        if let Some(link) = matches.next()
            && matches.next().is_none()
        {
            pending[target.index].s2_identity_anchor = Some(link.anchor);
            pending[target.index].s2_identity_evidence = Some(link);
        }
    }
    // A proposal can never bootstrap another proposal in the same gesture.
    let dependants: BTreeSet<_> = pending
        .iter()
        .filter(|item| item.s2_identity_evidence.is_some())
        .map(|item| item.span)
        .collect();
    for item in pending {
        if item
            .s2_identity_anchor
            .is_some_and(|span| dependants.contains(&span))
        {
            item.s2_identity_anchor = None;
            item.s2_identity_evidence = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        inference::{
            EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
            nemo_evidence::{
                NemoAdmissionReason, NemoAdmissionRoute, NemoAdmissionStatus, NemoEvidence,
                NemoObservation, NemoObservationRef,
            },
        },
        txt::{ReviewBasis, ReviewDecision, TxtError, TxtSession},
    };

    struct Output(Option<NemoOutput>);
    impl InferenceEngine for Output {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("must not reactivate legacy inference")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    fn fixture(text: &str, mentions: &[(&str, &str)], profile: NemoProfile) -> Output {
        let mut start = 0;
        let mut entities = Vec::new();
        let mut observations = Vec::new();
        for (index, &(value, label)) in mentions.iter().enumerate() {
            start += text[start..].find(value).unwrap();
            let end = start + value.len();
            entities.push(NemoEntity {
                start,
                end,
                label: label.to_owned(),
                source: "fallback".to_owned(),
                score: Some(0.7),
            });
            observations.push(NemoObservation {
                reference: NemoObservationRef {
                    detection_result_id: String::from("r1"),
                    observation_id: format!("o{index:04}"),
                },
                start,
                end,
                proposed_label: label.to_owned(),
                effective_label: Some(label.to_owned()),
                native_score: Some(0.7),
                source: NemoObservationSource::InitialDetector,
                source_instance: String::from("gliner-pii-detector"),
                route: NemoAdmissionRoute::LlmValidation,
                admission: NemoAdmissionStatus::FallbackProtected,
                reason: NemoAdmissionReason::LlmDisabledReview,
                arbitration: NemoArbitration::Published,
            });
            start = end;
        }
        Output(Some(NemoOutput {
            profile,
            llm_enabled: false,
            entities,
            evidence: NemoEvidence::Complete { observations },
        }))
    }

    #[test]
    fn s2_certificate_requires_explicit_anchor_and_preserves_real_rewrite() {
        let text =
            "Mme Élise Maud Tissot-Lerme signe. Mme Tissot-Lerme répond. Contact elu@example.test";
        let names = &[
            ("Élise Maud Tissot-Lerme", "person_name"),
            ("Tissot-Lerme", "last_name"),
        ];
        let mut session = TxtSession::with_seed([42; 32]);
        let mut detected = session
            .detect(
                text.as_bytes(),
                &mut fixture(text, names, NemoProfile::ExperimentalS2),
            )
            .unwrap();
        let known = detected.clone();
        let snapshot = ReviewBasis::capture(&known).unwrap();
        let plan = session
            .prepare_review(text.as_bytes(), &mut detected)
            .unwrap();
        assert_eq!(plan.pending.len(), 2);
        let anchor = plan.pending[0].span;
        assert_eq!(plan.pending[1].s2_identity_anchor, Some(anchor));
        assert!(detected.review_choices.is_empty());
        assert!(matches!(
            session.rewrite(text.as_bytes(), detected.clone()),
            Err(TxtError::ReviewRequired)
        ));

        let choices = [ReviewDecision::Separate, ReviewDecision::LinkS2 { anchor }];
        let forged = ByteSpan {
            start: anchor.start + 1,
            end: anchor.end,
        };
        for wrong in [
            [ReviewDecision::Mask, choices[1]],
            [choices[0], ReviewDecision::LinkS2 { anchor: forged }],
            [ReviewDecision::LinkS2 { anchor }, choices[1]],
        ] {
            assert!(
                detected
                    .clone()
                    .resolve_export_review(text.as_bytes(), &plan, &wrong, &known)
                    .is_err()
            );
        }
        let mut stale = plan.clone();
        stale.source_digest = [0; 32];
        assert!(matches!(
            detected
                .clone()
                .resolve_export_review(text.as_bytes(), &stale, &choices, &known),
            Err(TxtError::StaleReport)
        ));
        let mut mismatched = plan.clone();
        mismatched.pending[1].s2_identity_anchor = Some(forged);
        assert!(
            detected
                .clone()
                .resolve_export_review(
                    text.as_bytes(),
                    &mismatched,
                    &[choices[0], ReviewDecision::LinkS2 { anchor: forged }],
                    &known
                )
                .is_err()
        );
        assert!(plan.restore_decisions(&plan.historical_keys(), &choices)[1].is_some());
        assert!(
            plan.restore_decisions(&plan.historical_keys(), &[ReviewDecision::Mask, choices[1]])[1]
                .is_none()
        );
        detected
            .resolve_export_review(text.as_bytes(), &plan, &choices, &known)
            .unwrap();
        let owner = |span| detected.review_choices.get(&span).unwrap().owner_and_form();
        let a = owner(anchor);
        let b = owner(plan.pending[1].span);
        assert_eq!((a.0, a.1, b.1), (b.0, Form::Full, Form::Surname));
        let result = session.rewrite(text.as_bytes(), detected).unwrap();
        let written = std::str::from_utf8(&result.bytes).unwrap();
        assert!(!written.contains("Tissot-Lerme"));
        assert!(!written.contains("elu@example.test"));
        assert_eq!(
            result.restore(written).plain_text.as_bytes(),
            text.as_bytes()
        );

        let mut restored = snapshot
            .restore(text.as_bytes(), &TxtSession::with_seed([42; 32]), &session)
            .unwrap();
        let restored_plan = session
            .prepare_review(text.as_bytes(), &mut restored)
            .unwrap();
        assert_eq!(restored_plan.pending[1].s2_identity_anchor, Some(anchor));
        assert!(restored_plan.restore_decisions(&plan.historical_keys(), &choices)[1].is_some());
    }

    #[test]
    fn s2_abstains_for_competition_homonym_missing_role_and_legacy() {
        for (source, mentions, profile) in [
            (
                "Mme Élise Tissot signe. Mme Camille Tissot rédige. Mme Tissot répond.",
                vec![
                    ("Élise Tissot", "person_name"),
                    ("Camille Tissot", "person_name"),
                    ("Tissot", "last_name"),
                ],
                NemoProfile::ExperimentalS2,
            ),
            (
                "Mme Élise Tissot signe. Mme Élise Tissot rédige. Mme Tissot répond.",
                vec![
                    ("Élise Tissot", "person_name"),
                    ("Élise Tissot", "person_name"),
                    ("Tissot", "last_name"),
                ],
                NemoProfile::ExperimentalS2,
            ),
            (
                "Mme Élise Tissot signe. M. Tissot répond.",
                vec![("Élise Tissot", "person_name"), ("Tissot", "last_name")],
                NemoProfile::ExperimentalS2,
            ),
            (
                "Mme Élise Tissot signe. Le dossier Tissot est ouvert.",
                vec![("Élise Tissot", "person_name"), ("Tissot", "last_name")],
                NemoProfile::ExperimentalS2,
            ),
            (
                "Mme Élise Tissot signe. Mme Tissot répond.",
                vec![("Élise Tissot", "person_name"), ("Tissot", "last_name")],
                NemoProfile::LegalFr,
            ),
        ] {
            let session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(source.as_bytes(), &mut fixture(source, &mentions, profile))
                .unwrap();
            let plan = session
                .prepare_review(source.as_bytes(), &mut report)
                .unwrap();
            assert_eq!(plan.pending.len(), mentions.len());
            assert!(
                plan.pending
                    .iter()
                    .all(|row| row.s2_identity_anchor.is_none())
            );
        }
    }

    #[test]
    fn s2_preserves_partial_roles_and_explicit_organization_aliases() {
        let text = "Mme Élise Maud de Rives cite Mme É. M. de Rives. Société des Dunes, ci-après dénommée Les Dunes.";
        let names = &[
            ("Élise Maud de Rives", "person_name"),
            ("É. M. de Rives", "person_name"),
            ("Société des Dunes", "company_name"),
            ("Les Dunes", "organization_name"),
        ];
        let session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                text.as_bytes(),
                &mut fixture(text, names, NemoProfile::ExperimentalS2),
            )
            .unwrap();
        let plan = session
            .prepare_review(text.as_bytes(), &mut report)
            .unwrap();
        assert!(matches!(
            plan.pending[1].s2_identity_evidence,
            Some(Link {
                form: Form::Initial,
                ..
            })
        ));
        assert!(matches!(
            plan.pending[3].s2_identity_evidence,
            Some(Link {
                form: Form::Full,
                ..
            })
        ));
    }
}
