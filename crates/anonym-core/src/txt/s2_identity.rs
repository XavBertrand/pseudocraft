//! Document-local identity advice for existing S2 review ranges.
//! These links never admit a detection, change an owner or authorize export.
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource,
    detection::Form,
    identity::{
        PersonCues, PersonName, organization_name, organization_seed, organization_spelling,
        person_name, person_spelling, same_person_spelling, surname_particle,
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

const MAX_MENTIONS: usize = 1_024;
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
            (Category::Person, "person_name" | "person" | "full_name") => Some(Self::FullName),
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
    roles: BTreeSet<Role>,
    name: Option<PersonName<'a>>,
    spelling: String,
    cues: PersonCues,
    eligible: bool,
}

impl Row<'_> {
    fn organization(&self) -> bool {
        self.roles.contains(&Role::Organization)
    }

    fn key(&self) -> (bool, &str) {
        (self.organization(), &self.spelling)
    }
}

/// A relation asserted in the text, not an inference from adjacency.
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
            | "née"
            | "né"
    )
}

fn initialled_surname(value: &str, name: PersonName<'_>) -> bool {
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

fn full_name(value: &str) -> Option<PersonName<'_>> {
    person_name(value).filter(|name| {
        name.given.chars().filter(|ch| ch.is_alphabetic()).count() > 1
            && name
                .surname
                .split_whitespace()
                .find(|part| !surname_particle(part))
                .is_some_and(|part| part.chars().filter(|ch| ch.is_alphabetic()).count() > 1)
            && !name.middle.contains('.')
    })
}

fn gap(text: &str, a: ByteSpan, b: ByteSpan) -> &str {
    text.get(a.end.min(b.end)..a.start.max(b.start))
        .unwrap_or_default()
}

fn conflict(text: &str, anchor: &Row<'_>, target: &Row<'_>) -> bool {
    if anchor.organization() {
        return false;
    }
    let between = gap(text, anchor.span, target.span);
    anchor
        .cues
        .contradicts(text, target.span.start, target.surface)
        || target
            .cues
            .contradicts(text, anchor.span.start, anchor.surface)
        || (between.len() <= 24
            && matches!(
                canonical(between.trim()).as_str(),
                "et" | "ou" | "&" | "contre"
            ))
}

/// A local explicit distinction vetoes exact-name grouping. This is not a
/// general role classifier and cannot distinguish every unmarked homonym.
fn local_distinction(text: &str, span: ByteSpan) -> bool {
    let suffix = &text[span.end..];
    let limit = suffix
        .char_indices()
        .take_while(|(i, ch)| *i < 160 && !matches!(ch, '.' | ';' | '\r' | '\n'))
        .last()
        .map_or(0, |(i, ch)| i + ch.len_utf8());
    let suffix = canonical(&suffix[..limit]);
    suffix.contains(" et non ") || suffix.contains(" homonyme ")
}

fn relation(text: &str, anchor: &Row<'_>, target: &Row<'_>) -> Option<(Form, bool)> {
    if anchor.organization() != target.organization() || conflict(text, anchor, target) {
        return None;
    }
    let declared =
        anchor.span.end <= target.span.start && declared_alias(gap(text, anchor.span, target.span));
    if anchor.organization() {
        return if canonical(anchor.surface) == canonical(target.surface) || declared {
            Some((Form::Full, true))
        } else {
            (anchor.spelling == target.spelling).then_some((Form::Full, false))
        };
    }
    let name = anchor.name?;
    let titled = anchor
        .cues
        .civil_title_matches(text, target.span.start, target.surface)
        == Some(true);
    if target.name.is_some() && anchor.spelling == target.spelling {
        return Some((Form::Full, true));
    }
    if declared && target.name.is_some() {
        return Some((Form::Full, true));
    }
    if initialled_surname(target.surface, name) {
        return Some((Form::Initial, titled || declared));
    }
    if (target.roles.contains(&Role::Surname) || target.roles.contains(&Role::FullName))
        && same_person_spelling(target.surface, name.surname)
    {
        return Some((
            Form::Surname,
            declared
                || (titled && person_spelling(target.surface) == person_spelling(name.surname)),
        ));
    }
    if target.roles.contains(&Role::Given) && same_person_spelling(target.surface, name.given) {
        return Some((Form::Given, declared));
    }
    if declared && target.roles.contains(&Role::Surname) {
        return Some((Form::Surname, true));
    }
    if target.name.is_some_and(|other| {
        same_person_spelling(name.given, other.given)
            && same_person_spelling(name.surname, other.surname)
            && (name.middle.is_empty()
                || other.middle.is_empty()
                || same_person_spelling(name.middle, other.middle))
    }) {
        return Some((Form::Full, false));
    }
    if name.middle.is_empty()
        && target.name.is_some_and(|other| {
            other.middle.is_empty()
                && same_person_spelling(name.given, other.surname)
                && same_person_spelling(name.surname, other.given)
        })
    {
        return Some((Form::Reversed, false));
    }
    None
}

fn compatible_choice(item: &PendingReview, report: &DetectionReport, link: Link) -> bool {
    let Ok(owner) = report.separate_choice(link.anchor) else {
        return false;
    };
    item.candidates.iter().all(|candidate| {
        // The exact scoped owner is deliberately not offered as a regular
        // legacy Link candidate, but it can be re-confirmed through LinkS2.
        candidate.identity.canonical == owner.owner_and_form().0
            && candidate.identity.form == link.form
    })
}

/// Use published evidence and bounded, compatible component evidence. A
/// crossing, rejected or isolated suppressed observation cannot certify a row.
fn published_roles(
    surface: &str,
    span: ByteSpan,
    category: Category,
    evidence: &[(ByteSpan, &str, NemoArbitration)],
) -> BTreeSet<Role> {
    let mut roles = BTreeSet::new();
    let mut components = BTreeSet::new();
    let mut published = false;
    for &(bounds, label, arbitration) in evidence {
        if bounds.start >= span.end {
            break;
        }
        let Some(role) = Role::from_label(label, category) else {
            continue;
        };
        if bounds == span && arbitration == NemoArbitration::Published {
            roles.insert(role);
            published = true;
        } else if bounds.start >= span.start
            && bounds.end <= span.end
            && arbitration != NemoArbitration::NotAdmitted
            && matches!(role, Role::Given | Role::Surname)
            && restoration_boundary(surface, bounds.start - span.start, bounds.end - span.start)
        {
            components.insert(role);
            published |= arbitration == NemoArbitration::Published;
        }
    }
    if published && full_name(surface).is_some() && components.len() == 2 {
        roles.insert(Role::FullName);
    }
    roles
}

/// One document-wide collection of roots. Repeated equivalent observations
/// never count as additional owners. Only direct evidence to a root can be
/// proposed, and contradictory/previously owned rows cannot become roots.
pub(super) fn proposals(text: &str, report: &DetectionReport, pending: &mut [PendingReview]) {
    if report.nemo_profile() != Some(NemoProfile::ExperimentalS2) {
        return;
    }
    let items = || {
        report
            .identifier_reviews
            .iter()
            .chain(&report.entities)
            .filter(|item| matches!(item.category(), Category::Person | Category::Organization))
    };
    if items().take(MAX_MENTIONS + 1).count() > MAX_MENTIONS {
        return;
    }
    let Some(evidence) = report.nemo_native_evidence().observations() else {
        return;
    };
    let mut evidence: Vec<_> = evidence
        .iter()
        .filter_map(|row| {
            (row.source == NemoObservationSource::InitialDetector).then_some((
                ByteSpan {
                    start: row.start,
                    end: row.end,
                },
                row.effective_label.as_deref()?,
                row.arbitration,
            ))
        })
        .collect();
    evidence.sort_by_key(|row| row.0);
    let rows: Vec<_> = report
        .identifier_reviews
        .iter()
        .zip(pending.iter())
        .enumerate()
        .filter_map(|(index, (item, choice))| {
            let category = item.category();
            let span = item.span();
            let surface = span.slice(text).ok()?;
            if !matches!(category, Category::Person | Category::Organization)
                || item.source() != DetectionSource::Nemo
                || surface != surface.trim()
                || surface.len() > MAX_NAME_BYTES
                || !restoration_boundary(text, span.start, span.end)
                || generic_professional_role(surface, &text[..span.start])
            {
                return None;
            }
            let roles = published_roles(surface, span, category, &evidence);
            if roles.is_empty() {
                return None;
            }
            let mut cues = PersonCues::default();
            cues.record(text, span.start, surface);
            let name = (category == Category::Person)
                .then(|| full_name(surface))
                .flatten();
            let spelling = if category == Category::Organization {
                organization_spelling(organization_name(surface).body)?
            } else {
                person_spelling(surface)
            };
            let eligible = !choice.can_exclude_as_false_positive
                && !report.homonym_reviews.contains(&span)
                && (matches!(choice.reason, ReviewReason::AmbiguousIdentity)
                    || !choice.candidates.is_empty());
            Some(Row {
                index,
                span,
                surface,
                roles,
                name,
                spelling,
                cues,
                eligible,
            })
        })
        .collect();

    let mut buckets = BTreeMap::<_, Vec<usize>>::new();
    for (index, row) in rows.iter().enumerate() {
        if row.name.is_some() || row.organization() {
            buckets.entry(row.key()).or_default().push(index);
        }
    }
    let mut blocked = BTreeSet::new();
    let mut roots = Vec::new();
    for (&key, members) in &buckets {
        if members.iter().enumerate().any(|(i, &id)| {
            let row = &rows[id];
            !row.eligible
                || (!row.organization() && local_distinction(text, row.span))
                || members[i + 1..]
                    .iter()
                    .any(|&other| conflict(text, row, &rows[other]))
        }) {
            blocked.insert(key);
            continue;
        }
        if let Some(&id) = members.iter().find(|&&id| {
            let row = &rows[id];
            let has_shape =
                row.roles.contains(&Role::FullName) || row.roles.contains(&Role::Organization);
            has_shape
                && (!row.organization() || organization_seed(row.surface))
                && compatible_choice(
                    &pending[row.index],
                    report,
                    Link {
                        anchor: row.span,
                        form: Form::Full,
                    },
                )
        }) {
            roots.push(id);
        }
    }
    // A competing historical or automatic owner is not a new group root.
    let locked_owners: Vec<_> = report
        .entities
        .iter()
        .filter_map(|item| {
            let span = item.span();
            let value = span.slice(text).ok()?;
            match item.category() {
                Category::Person => Some((false, person_spelling(value), full_name(value))),
                Category::Organization => Some((
                    true,
                    organization_spelling(organization_name(value).body)?,
                    None,
                )),
                _ => None,
            }
        })
        .collect();
    let mut active_roots: BTreeSet<_> = roots.iter().copied().collect();
    // A directly declared alias can attach a second root, but never a root
    // already supporting another declaration (no chained confirmations).
    for &target in &roots {
        let declared: Vec<_> = roots
            .iter()
            .copied()
            .filter(|&anchor| {
                anchor != target
                    && rows[anchor].span.end <= rows[target].span.start
                    && declared_alias(gap(text, rows[anchor].span, rows[target].span))
                    && relation(text, &rows[anchor], &rows[target]).is_some()
            })
            .collect();
        if let [root] = declared.as_slice()
            && active_roots.contains(root)
        {
            active_roots.remove(&target);
        }
    }
    for (index, target) in rows.iter().enumerate() {
        if !target.eligible || blocked.contains(&target.key()) || active_roots.contains(&index) {
            continue;
        }
        // An explicitly conflicting owner bucket still counts as a rival:
        // it must not make some other root appear uniquely supported.
        if blocked.iter().any(|key| {
            buckets[key].iter().any(|&id| {
                rows[id].span != target.span && relation(text, &rows[id], target).is_some()
            })
        }) {
            continue;
        }
        let mut matches = Vec::new();
        for &root in &active_roots {
            let anchor = &rows[root];
            let members = &buckets[&anchor.key()];
            if members
                .iter()
                .map(|&id| &rows[id])
                .any(|member| member.span != target.span && conflict(text, member, target))
            {
                continue;
            }
            let Some((form, strong)) = relation(text, anchor, target) else {
                continue;
            };
            let link = Link {
                anchor: anchor.span,
                form,
            };
            if !compatible_choice(&pending[target.index], report, link) {
                continue;
            }
            // Do not suggest overriding an already assigned owner.
            if locked_owners.iter().any(|(org, spelling, name)| {
                *org == target.organization()
                    && (spelling == &target.spelling
                        || spelling == &anchor.spelling
                        || name.is_some_and(|name| match form {
                            Form::Surname => same_person_spelling(target.surface, name.surname),
                            Form::Initial => initialled_surname(target.surface, name),
                            Form::Given => same_person_spelling(target.surface, name.given),
                            _ => false,
                        }))
            }) {
                continue;
            }
            matches.push((link, strong));
        }
        if let [(link, true)] = matches.as_slice() {
            pending[target.index].s2_identity_anchor = Some(link.anchor);
            pending[target.index].s2_identity_evidence = Some(*link);
        } else {
            pending[target.index].s2_identity_suggestions =
                matches.iter().map(|(link, _)| link.anchor).collect();
            pending[target.index].s2_identity_individual_evidence =
                matches.into_iter().map(|(link, _)| link).collect();
        }
    }

    // Isolated spelling variants and inverted full names can be reviewed
    // individually. Never demote an anchor that already has dependants,
    // and never use a demoted root as an indirect source of evidence.
    let mut used: BTreeSet<_> = pending
        .iter()
        .flat_map(|row| {
            row.s2_identity_anchor
                .iter()
                .chain(&row.s2_identity_suggestions)
        })
        .copied()
        .collect();
    let mut ranked: Vec<_> = active_roots.iter().copied().collect();
    ranked.sort_by_key(|&id| {
        let row = &rows[id];
        std::cmp::Reverse((
            buckets[&row.key()].len(),
            row.name.map_or(0, |name| name.middle.len()),
            std::cmp::Reverse(row.span),
        ))
    });
    let mut owners: Vec<usize> = Vec::new();
    for id in ranked {
        let target = &rows[id];
        let choice = &pending[target.index];
        if used.contains(&target.span)
            || !choice.candidates.is_empty()
            || buckets[&target.key()].len() != 1
            || locked_owners.iter().any(|(org, spelling, _)| {
                *org == target.organization() && spelling == &target.spelling
            })
        {
            owners.push(id);
            continue;
        }
        let links: Vec<_> = owners
            .iter()
            .filter_map(|&owner| {
                let anchor = &rows[owner];
                let (form, strong) = relation(text, anchor, target)?;
                (!strong
                    && !locked_owners.iter().any(|(org, spelling, _)| {
                        *org == anchor.organization() && spelling == &anchor.spelling
                    })
                    && buckets[&anchor.key()]
                        .iter()
                        .all(|&member| !conflict(text, &rows[member], target)))
                .then_some(Link {
                    anchor: anchor.span,
                    form,
                })
            })
            .collect();
        if links.is_empty() {
            owners.push(id);
        } else {
            used.extend(links.iter().map(|link| link.anchor));
            pending[target.index].s2_identity_suggestions =
                links.iter().map(|link| link.anchor).collect();
            pending[target.index].s2_identity_individual_evidence = links;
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
                label: (if label == "full_name" {
                    "person_name"
                } else {
                    label
                })
                .to_owned(),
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
                "Mme Élise Tissot signe. M. Élise Tissot rédige. Mme Tissot répond.",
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
    fn s2_groups_repeat_and_suggests_earlier_partial_without_forcing_an_owner() {
        let gap = " Un paragraphe sans donnée sensible.".repeat(160);
        let text = format!("Tissot signe.{gap} Élise Tissot répond. ÉLISE TISSOT confirme.");
        let names = &[
            ("Tissot", "last_name"),
            ("Élise Tissot", "person_name"),
            ("ÉLISE TISSOT", "full_name"),
        ];
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                text.as_bytes(),
                &mut fixture(&text, names, NemoProfile::ExperimentalS2),
            )
            .unwrap();
        let known = report.clone();
        let plan = session
            .prepare_review(text.as_bytes(), &mut report)
            .unwrap();
        let anchor = plan.pending[1].span;
        assert!(anchor.start > 4_096);
        assert!(plan.pending[0].s2_identity_anchor.is_none());
        assert_eq!(plan.pending[0].s2_identity_suggestions, vec![anchor]);
        assert_eq!(plan.pending[2].s2_identity_anchor, Some(anchor));
        assert!(report.review_choices.is_empty());

        let decisions = [
            ReviewDecision::LinkS2 { anchor },
            ReviewDecision::Separate,
            ReviewDecision::LinkS2 { anchor },
        ];
        assert!(plan.restore_decisions(&plan.historical_keys(), &decisions)[0].is_some());
        report
            .resolve_export_review(text.as_bytes(), &plan, &decisions, &known)
            .unwrap();
        let owner = |id: usize| report.review_choices[&plan.pending[id].span].owner_and_form();
        assert_eq!(owner(0).0, owner(1).0);
        assert_eq!(owner(1).0, owner(2).0);
        let written = session.rewrite(text.as_bytes(), report).unwrap();
        assert_eq!(
            written
                .restore(std::str::from_utf8(&written.bytes).unwrap())
                .plain_text,
            text
        );
    }

    #[test]
    fn s2_keeps_multiple_owners_individual_and_respects_explicit_distinction() {
        let text = "Camille Dorval, directrice et non la salariée, signe. Camille Dorval répond. Noé Varlan et Léonie Varlan sont présents. Varlan dépose le document.";
        let names = &[
            ("Camille Dorval", "person_name"),
            ("Camille Dorval", "person_name"),
            ("Noé Varlan", "person_name"),
            ("Léonie Varlan", "person_name"),
            ("Varlan", "last_name"),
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
        assert!(
            plan.pending
                .iter()
                .all(|row| row.s2_identity_anchor.is_none())
        );
        assert!(
            plan.pending[..2]
                .iter()
                .all(|row| row.s2_identity_suggestions.is_empty())
        );
        assert_eq!(plan.pending[4].s2_identity_suggestions.len(), 2);
    }

    #[test]
    fn published_components_support_compatible_geometry_but_not_crossing_or_rejected() {
        let span = ByteSpan { start: 5, end: 17 };
        let given = ByteSpan { start: 5, end: 12 };
        let surname = ByteSpan { start: 13, end: 17 };
        let published = NemoArbitration::Published;
        let reconciled = NemoArbitration::ReconciledButNotPublished;
        let role = |end, state| {
            published_roles(
                "Éliane Rive",
                span,
                Category::Person,
                &[(given, "first_name", published), (end, "last_name", state)],
            )
        };
        assert!(role(surname, reconciled).contains(&Role::FullName));
        assert!(role(surname, NemoArbitration::NotAdmitted).is_empty());
        assert!(role(ByteSpan { start: 13, end: 18 }, reconciled).is_empty());
    }

    #[test]
    fn s2_presents_inversion_as_an_individual_suggestion() {
        let text = "Élise BERGER signe. BERGER Élise accuse réception.";
        let names = &[
            ("Élise BERGER", "person_name"),
            ("BERGER Élise", "person_name"),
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
        assert!(
            plan.pending
                .iter()
                .all(|row| row.s2_identity_anchor.is_none())
        );
        assert_eq!(
            plan.pending[1].s2_identity_suggestions,
            vec![plan.pending[0].span]
        );
        assert!(matches!(
            plan.pending[1].s2_identity_individual_evidence.as_slice(),
            [Link {
                form: Form::Reversed,
                ..
            }]
        ));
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
