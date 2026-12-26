use super::{
    AssignmentConflicts, Category, Detection, DetectionReport, Dictionary, Form, Identity, Key,
    TxtError, TxtSession, assign, canonical, component_policy, decode, fold_name, given_name,
    given_name_gender, name, name_attempt, organization_name_candidate, random, render_name,
    repeats_a_word, separate_owner, set_date_shift, surname,
};
use crate::txt::{
    DetectionSource, IdentityCandidate, PendingReview, ReviewPlan, ReviewProposal, ReviewReason,
    identity::{following_legal_form, person_name, preceding_legal_form},
    nemo_identity::{
        DocumentNominalEvidence, FamilyOwners, product_name_rows, unresolved_given_family_context,
    },
    nominal_context::title_before,
    protected::ProtectedRanges,
    review::{IdentityChoice, identity_category, mapping_category},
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
            families: false,
            collect: true,
            review: true,
            s2_components: component_policy(report),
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
                Ok(ReviewProposal {
                    group: id((item.category, owner.to_owned())),
                    pseudonym,
                    canonical_pseudonym: staged
                        .names
                        .get(&(item.category, owner.to_owned()))
                        .cloned(),
                })
            })
            .collect::<Result<_, TxtError>>()?;
        let mut locally_incompatible: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
        let mut locally_supported: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
        for observation in report.observations() {
            if !observation.incompatible.is_empty() {
                locally_incompatible
                    .entry(observation.evaluated)
                    .or_default()
                    .extend(
                        observation
                            .incompatible
                            .iter()
                            .map(|identity| identity.canonical.as_str()),
                    );
            }
            if !observation.locally_supported.is_empty() {
                locally_supported
                    .entry(observation.evaluated)
                    .or_default()
                    .extend(
                        observation
                            .locally_supported
                            .iter()
                            .map(|identity| identity.canonical.as_str()),
                    );
            }
        }
        let documentary_roles = (report.nemo_profile
            == Some(crate::inference::NemoProfile::ExperimentalS2)
            && report.nemo_llm_enabled == Some(false))
        .then(|| DocumentNominalEvidence::from_report(text, report));
        let has_c11_pool = report.c11_functional_nominal().is_available();
        let product_roles = product_name_rows(text, report);
        let typed_surnames = product_roles
            .iter()
            .filter(|(_, (_, _, label))| *label == "last_name")
            .map(|(span, _)| *span)
            .collect();
        let family = FamilyOwners::build(text, report, &BTreeMap::new(), &typed_surnames);
        let protected = ProtectedRanges::find(text);
        let mut historical_roles: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        if documentary_roles.is_some() {
            for (category, value, owner, form) in prior.identity_surfaces() {
                if category != Category::Person {
                    continue;
                }
                let historic = match form {
                    Some(Form::Full) => {
                        let Some(parts) = person_name(value) else {
                            continue;
                        };
                        [
                            (Some(Form::Given), parts.given),
                            (Some(Form::Surname), parts.surname),
                        ]
                    }
                    _ => [(form, value), (form, value)],
                };
                for (form, component) in historic {
                    historical_roles
                        .entry((form, canonical(component)))
                        .or_default()
                        .insert(owner);
                }
            }
        }
        let pending = report
            .identifier_reviews
            .iter()
            .map(|item| {
                let surface = item.span.slice(text)?;
                let key = (item.category, surface.to_owned());
                let mut candidates = Vec::new();
                // Do not turn an explicitly contradictory owner into a new
                // suggestion merely by looking up the graphie in a dictionary.
                // Keep the pre-filter count for the unchanged protection policy.
                let mut protection_candidate_count = 0;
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
                    // Advisory only: keep the occurrence mandatory, even if a
                    // single owner survives. Alternatives use established
                    // dictionary bases, never new or inferred owners.
                    let documentary_claims = documentary_roles.as_ref().and_then(|document| {
                        if item.source != DetectionSource::Nemo
                            || item.category != Category::Person
                            || item.identity.is_some()
                            || !claims.is_empty()
                            || report.homonym_reviews.contains(&item.span)
                            || report.guard_context_conflicts.iter()
                                .any(|guard| guard.start < item.span.end && item.span.start < guard.end)
                            || !complete_person_surface(text, item.span, surface)
                            || protected.overlaps(item.span)
                        {
                            return None;
                        }
                        let (ordinary, _, label) = product_roles.get(&item.span)?;
                        let form = document.component_role_for_review(text, item.span, label)?;
                        let title = title_before(text, item.span.start);
                        let (gender, title_start) = title.map_or(
                            (None, item.span.start), |title| (title.gender, title.span[0]),
                        );
                        let individual_only = has_c11_pool && (!*ordinary
                            || document.component_role(text, item.span, label) != Some(form));
                        if !*ordinary && (!has_c11_pool || form != Form::Surname || gender.is_none()
                            || !family.assess(text, surface, gender, title_start).0
                                .blocks_collective_surname_confirmation())
                        {
                            // Existing confirmable groups from a simple
                            // title partition take priority over new options.
                            return None;
                        }
                        let owners: BTreeSet<_> = document.established_component_owners(form, surface).collect();
                        let key = canonical(surface);
                        // Do not mistake a new document for the entire history.
                        // A historical competing owner outside this evidence
                        // set remains a reason to require targeted review.
                        if [Some(form), None].into_iter().any(|form| {
                            historical_roles.get(&(form, key.clone()))
                                .is_some_and(|peers| peers.iter().any(|peer| !owners.contains(peer)))
                        }) {
                            return None;
                        }
                        let candidates = owners.into_iter().filter_map(|owner| {
                            if form == Form::Surname
                                && !family.candidate_owner_compatibility(
                                    text, surface, gender, title_start, owner,
                                )
                            {
                                return None;
                            }
                            let identity = Identity { canonical: owner.to_owned(), form };
                            (!staged.identity_conflict(item.category, surface, &identity)).then_some(identity)
                        });
                        Some((candidates.collect::<Vec<_>>(), individual_only))
                    });
                    let (options, individual_only) = documentary_claims.unwrap_or_default();
                    let mut individual_owners = BTreeSet::new();
                    for id in options {
                        if individual_only {
                            individual_owners.insert(id.canonical.clone());
                        }
                        claims.insert(id.canonical, id.form);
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
                        protection_candidate_count += 1;
                        // An automatic occurrence elsewhere may have staged
                        // this given-name alias. It does not resolve a
                        // written family role at the current occurrence.
                        if documentary_roles.is_some()
                            && item.source == DetectionSource::Nemo
                            && item.category == Category::Person
                            && form == Form::Given
                            && unresolved_given_family_context(text, item.span)
                        {
                            continue;
                        }
                        let location = (item.span, item.category);
                        if report.homonym_reviews.contains(&item.span) {
                            continue;
                        }
                        if locally_incompatible.get(&location).is_some_and(|owners| owners.contains(owner.as_str()))
                            && !locally_supported.get(&location).is_some_and(|owners| owners.contains(owner.as_str()))
                            && !report.review_choices.get(&item.span).is_some_and(
                                |choice| matches!(choice, IdentityChoice::Link(choice) if choice.canonical == owner)
                            )
                        {
                            continue;
                        }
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
                            individual_only: individual_owners.contains(&owner),
                            identity: Identity {
                                canonical: owner,
                                form,
                            },
                        });
                    }
                }
                let ambiguity = report.homonym_reviews.contains(&item.span);
                let conflict = conflicts.contains(&item.span)
                    || ambiguity
                    || protection_candidate_count > 1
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
                let can_mask_ambiguous_person = item.category == Category::Person
                    && (ambiguity || protection_candidate_count > 1
                        || report
                            .identity_claims
                            .get(&item.span)
                            .is_some_and(|claims| {
                                claims.first().is_some_and(|first| {
                                    claims
                                        .iter()
                                        .any(|claim| claim.canonical != first.canonical)
                                })
                            }))
                    && complete_person_surface(text, item.span, surface);
                let can_exclude_as_false_positive = identity_category(item.category)
                    && !item.category.requires_masking()
                    && !conflict
                    && protection_candidate_count == 0
                    && item.identity.is_none()
                    && !report.identity_claims.contains_key(&item.span)
                    && complete_person_surface(text, item.span, surface)
                    && rules::generic_professional_role(surface, &text[..item.span.start])
                    && preceding_legal_form(&text[..item.span.start]).is_none()
                    && following_legal_form(&text[item.span.end..]).is_none();
                let shared_name = (item.category == Category::Organization)
                    .then(|| {
                        let written = |span: crate::txt::ByteSpan| {
                            canonical(&text[span.start..span.end])
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ")
                        };
                        let name = written(item.span);
                        let same: Vec<_> = report
                            .entities
                            .iter()
                            .chain(&report.identifier_reviews)
                            .filter(|other| {
                                other.category == Category::Organization
                                    && written(other.span) == name
                            })
                            .collect();
                        (same.len() > 1).then(|| {
                            // An identity already read there is kept.
                            same.iter()
                                .find_map(|other| other.identity.clone())
                                .or_else(|| {
                                    (canonical(surface) != name).then(|| Identity {
                                        canonical: name.clone(),
                                        form: Form::Full,
                                    })
                                })
                        })
                    })
                    .flatten();
                Ok(PendingReview {
                    shared_name,
                    reason,
                    candidates,
                    span: item.span,
                    can_mask_ambiguous_person,
                    can_exclude_as_false_positive,
                    // A place, a person or an organization may always become
                    // one of the two others, whatever its written form.
                    // So may a question which proves no identifier.
                    can_reclassify_identity: mapping_category(item.category)
                        || report.keepable_remainders.contains(&item.span),
                    can_keep_in_clear: !item.category.requires_masking()
                        || report.keepable_remainders.contains(&item.span),
                })
            })
            .collect::<Result<_, TxtError>>()?;
        Ok(ReviewPlan {
            proposed,
            pending,
            identities: ids.into_iter().map(|(key, group)| (group, key)).collect(),
            source_digest: report.source_digest,
            dictionary_digest: report.dictionary_digest,
        })
    }
}

/// Bulk masking is for attribution ambiguity, never for a suspected partial
/// identifier or a span with unknown boundaries. Preserve neighboring fields
/// and reject multi-line, numeric, or otherwise non-name-shaped ranges.
fn complete_person_surface(text: &str, span: crate::txt::ByteSpan, surface: &str) -> bool {
    surface.len() <= 256
        && surface == surface.trim()
        && surface.chars().any(char::is_alphabetic)
        && surface.chars().all(|c| {
            c.is_alphabetic()
                || unicode_normalization_alignments::char::is_combining_mark(c)
                || matches!(
                    c,
                    ' ' | '\u{a0}' | '\u{202f}' | '-' | '‐' | '‑' | '\'' | '’' | '.'
                )
        })
        && restoration_boundary(text, span.start, span.end)
}

#[cfg(all(test, feature = "nemo-replay"))]
#[test]
fn established_documentary_alternatives_stay_pending_and_link_to_the_selected_owner() {
    use crate::{
        inference::NemoProfile,
        nemo_replay::{Entity, EntityMap, ProductPhase, replay},
        txt::{ReviewDecision, TxtError},
    };

    let source = "Mme Élodie Varmont confirme. Mme Cécile Varmont signe.\nMadame\nVarmont notifie.";
    let mut map = EntityMap::new();
    for (start, name, label) in [
        (
            source.find("Élodie Varmont").unwrap(),
            "Élodie Varmont",
            "person_name",
        ),
        (
            source.find("Cécile Varmont").unwrap(),
            "Cécile Varmont",
            "person_name",
        ),
        (source.rfind("Varmont").unwrap(), "Varmont", "last_name"),
    ] {
        let utf8 = [start, start + name.len()];
        let char = utf8.map(|i| source[..i].chars().count());
        map.insert(
            (char, label.to_owned()),
            Entity {
                label: label.to_owned(),
                utf8,
                char,
                score: 0.81,
            },
        );
    }
    let baseline = TxtSession::with_seed([42; 32]);
    let ProductPhase::Ready { report, review } = replay(
        source.as_bytes(),
        &map,
        &baseline,
        &[],
        NemoProfile::ExperimentalS2,
    )
    .unwrap()
    .product
    else {
        panic!("requires review")
    };
    assert_eq!(report.entities.len(), 2);
    assert_eq!(review.pending.len(), 1);
    let row = &review.pending[0];
    assert!(matches!(row.reason, ReviewReason::IdentityConflict));
    assert_eq!(row.candidates.len(), 2);
    assert!(row.candidates.iter().all(|c| c.compatible));
    assert_eq!(
        row.candidates
            .iter()
            .map(|c| c.original.as_str())
            .collect::<BTreeSet<_>>(),
        ["Cécile Varmont", "Élodie Varmont"].into_iter().collect()
    );

    let mut baseline = baseline;
    assert!(matches!(
        baseline.rewrite(source.as_bytes(), (*report).clone()),
        Err(TxtError::ReviewRequired)
    ));

    let mut invalid_plan = review.clone();
    invalid_plan.pending[0].candidates[0].compatible = false;
    let mut staged = (*report).clone();
    assert!(matches!(
        staged.resolve_export_review(
            source.as_bytes(),
            &invalid_plan,
            &[ReviewDecision::Link { candidate: 0 }],
            &report
        ),
        Err(TxtError::InvalidSpan)
    ));
    let mut invalid_plan = review.clone();
    invalid_plan.source_digest = [0; 32];
    let mut staged = (*report).clone();
    assert!(matches!(
        staged.resolve_export_review(
            source.as_bytes(),
            &invalid_plan,
            &[ReviewDecision::Link { candidate: 0 }],
            &report
        ),
        Err(TxtError::InvalidSpan)
    ));

    for candidate in 0..row.candidates.len() {
        let mut session = TxtSession::with_seed([42; 32]);
        let mut staged = (*report).clone();
        staged
            .resolve_export_review(
                source.as_bytes(),
                &review,
                &[ReviewDecision::Link { candidate }],
                &report,
            )
            .unwrap();
        let exported = session.rewrite(source.as_bytes(), staged).unwrap();
        let text = std::str::from_utf8(&exported.bytes).unwrap();
        assert_eq!(
            exported.restore(text).plain_text.as_bytes(),
            source.as_bytes()
        );
        let surname = row.candidates[candidate]
            .pseudonym
            .split_once(' ')
            .unwrap()
            .1;
        assert!(text.contains(&format!("Madame\n{surname} notifie.")));
        assert_eq!(exported.replacement_spans.len(), 3);
        assert!(matches!(exported.detections.review_choices.get(&row.span),
            Some(IdentityChoice::Link(selected)) if selected == &row.candidates[candidate].identity));
    }
}

#[cfg(test)]
#[test]
fn generic_role_can_be_excluded_but_a_role_with_a_name_cannot() {
    use crate::{
        inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
        txt::{ByteSpan, ReviewDecision},
    };

    struct NoModel;
    impl InferenceEngine for NoModel {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(Vec::new())
        }
    }

    assert!(rules::generic_professional_role("Maire", "Fonction : "));
    assert!(!rules::generic_professional_role("Maire", "Monsieur "));
    assert!(!rules::generic_professional_role("Juge aux affaires", ""));

    for (role, category, permitted) in [
        ("Juge aux affaires familiales", Category::Person, true),
        ("Conseillère prud’homale", Category::Organization, true),
        ("Maire", Category::Person, false),
        (
            "Juge aux affaires familiales É. Bruneval",
            Category::Person,
            false,
        ),
        (
            "Juge aux affaires familiales 40822",
            Category::Person,
            false,
        ),
        ("Juge aux affaires familiales", Category::Iban, false),
    ] {
        let input = format!("{role} : contact@example.invalid");
        let mut session = TxtSession::with_seed([29; 32]);
        let mut report = session.detect(input.as_bytes(), &mut NoModel).unwrap();
        report.identifier_reviews.push(Detection::manual(
            ByteSpan {
                start: 0,
                end: role.len(),
            },
            category,
        ));
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 1);
        assert_eq!(
            serde_json::to_value(&plan.pending[0]).unwrap()["canExcludeAsFalsePositive"],
            permitted
        );
        let decision = ReviewDecision::ExcludeFalsePositive;
        let known = report.clone();
        let recorded = plan.restore_decisions(&plan.historical_keys(), &[decision]);
        assert_eq!(recorded[0].is_some(), permitted);
        let location = ReviewDecision::ReclassifyIdentity {
            category: Category::Location,
        };
        // A number in the value is no reason to fix its category: it stays
        // replaced either way.
        let can_reclassify = identity_category(category);
        let mut reclassified = known.clone();
        let changed =
            reclassified.resolve_export_review(input.as_bytes(), &plan, &[location], &known);
        if can_reclassify {
            changed.unwrap();
            assert!(reclassified.entities.iter().any(|entry| {
                entry.span().start == 0
                    && entry.span().end == role.len()
                    && entry.category() == Category::Location
            }));
        } else {
            assert_eq!(changed, Err(TxtError::InvalidSpan));
        }
        let protected = ReviewDecision::ReclassifyIdentity {
            category: Category::Iban,
        };
        assert_eq!(
            known
                .clone()
                .resolve_export_review(input.as_bytes(), &plan, &[protected], &known),
            Err(TxtError::InvalidSpan)
        );
        let resolution = report.resolve_export_review(input.as_bytes(), &plan, &[decision], &known);
        if permitted {
            resolution.unwrap();
            let result = session.rewrite(input.as_bytes(), report).unwrap();
            let output = std::str::from_utf8(&result.bytes).unwrap();
            assert!(output.starts_with(role));
            assert!(!output.contains("contact@example.invalid"));
            assert_eq!(result.restore(output).plain_text, input);
        } else {
            assert_eq!(resolution, Err(TxtError::InvalidSpan));
            assert_eq!(report.identifier_reviews().len(), 1);
        }
    }
}

#[cfg(test)]
#[test]
fn explicit_neutral_mask_requires_a_complete_person_shaped_surface() {
    use crate::txt::ByteSpan;

    for (text, value, expected) in [
        (
            "Mention : Éloïse d’Ormière. Total : 42 €.",
            "Éloïse d’Ormière",
            true,
        ),
        ("M. Rosseau.", "Rosseau", true),
        ("M. Rosseau.", "Rosse", false),
        ("M. Marc-Rosseau.", "Rosseau", false),
        ("Nom : Pierre 71000", "Pierre 71000", false),
        ("Nom : Pierre\nRochedor", "Pierre\nRochedor", false),
        ("Référence : FR99 1234", "FR99 1234", false),
    ] {
        let start = text.find(value).unwrap();
        let span = ByteSpan {
            start,
            end: start + value.len(),
        };
        assert_eq!(
            complete_person_surface(text, span, value),
            expected,
            "{value:?}"
        );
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
    if let IdentityChoice::Custom { base, .. } = choice {
        if let Some(saved) = dictionary.names.get(&owner_key) {
            if saved != base {
                return Err(TxtError::PseudonymCollision);
            }
        } else {
            let folded = canonical(base);
            let family = canonical(surname(base));
            if folded.is_empty()
                || original.contains(&folded)
                || reserved.contains(&folded)
                || dictionary.reserved_names.contains(&folded)
                || (category == Category::Person && dictionary.person_surnames.contains(&family))
            {
                return Err(TxtError::PseudonymCollision);
            }
            dictionary.reserved_names.insert(folded);
            if category == Category::Person {
                dictionary.person_surnames.insert(family);
            }
            dictionary.names.insert(owner_key.clone(), base.clone());
        }
    }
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
    let organization_roots = (category == Category::Organization && saved.is_none())
        .then(|| dictionary.organization_roots_in_use());
    let root_start = organization_roots
        .as_ref()
        .map(|_| random(seed, category, owner, 0));
    let owner_start = random(seed, category, owner, 0);
    for attempt in 0..512 {
        let base = match (saved, &organization_roots, root_start) {
            (Some(base), _, _) => base.clone(),
            (None, Some(roots), Some(start)) => {
                let Some(base) = organization_name_candidate(
                    random(seed, category, owner, attempt),
                    start,
                    attempt,
                    roots,
                ) else {
                    continue;
                };
                base
            }
            (None, _, _) => name(
                category,
                random(seed, category, owner, attempt),
                gender,
                owner_start,
                attempt,
            ),
        };
        if saved.is_none()
            && (original.contains(&canonical(&base))
                || dictionary.reserved_names.contains(&canonical(&base))
                || (category == Category::Person
                    && (repeats_a_word(&base, surface)
                        || repeats_a_word(&base, name_source)
                        || given_name(&base).map(fold_name) == first
                        || dictionary
                            .person_surnames
                            .contains(&canonical(surname(&base))))))
        {
            continue;
        }
        let (attempt, allocated) = name_attempt(&base, form, attempt, saved.is_some(), true);
        let emitted = render_name(category, &base, form, surface, attempt, allocated);
        let folded = canonical(&emitted);
        if emitted.is_empty()
            || original.contains(&folded)
            || super::holds(&emitted, surface)
            || !reserved.insert(folded)
        {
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
