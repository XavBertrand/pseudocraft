use anonym_core::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
        NemoProfile,
    },
    txt::{Category, DetectionReport, DetectionSource, TxtError, TxtSession},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::PathBuf};

struct Replay(Option<NemoOutput>);

impl InferenceEngine for Replay {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("this fixture must use final NeMo observations")
    }

    fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
        Ok(self.0.take())
    }
}

fn detect(session: &TxtSession, text: &str, mentions: &[(&str, &str, f64)]) -> DetectionReport {
    let mut end = 0;
    let entities = mentions
        .iter()
        .map(|&(surface, label, score)| {
            let start = end + text[end..].find(surface).unwrap();
            end = start + surface.len();
            NemoEntity {
                start,
                end,
                label: label.into(),
                source: "fallback".into(),
                score: Some(score),
            }
        })
        .collect();
    session
        .detect(
            text.as_bytes(),
            &mut Replay(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                entities,
                evidence: Default::default(),
            })),
        )
        .unwrap()
}

#[test]
fn civil_title_anchors_full_name_and_its_repeated_spelling() {
    let input = "Mme Élodie Varnel signe. Élodie Varnel répond. Courriel : preuve@example.invalid. Montant : 6,40 €. Audience le 12 janvier 2024.\r\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = detect(
        &session,
        input,
        &[
            ("Élodie Varnel", "person_name", 0.0),
            ("Élodie Varnel", "person_name", 0.0),
        ],
    );
    assert!(report.identifier_reviews().is_empty());
    let result = session.rewrite(input.as_bytes(), report).unwrap();
    let rendered = std::str::from_utf8(&result.bytes).unwrap();
    let people: Vec<_> = result
        .replacement_spans()
        .iter()
        .filter(|item| &input[item.source.start..item.source.end] == "Élodie Varnel")
        .map(|item| &rendered[item.output.start..item.output.end])
        .collect();
    assert_eq!(people.len(), 2);
    assert_eq!(people[0], people[1]);
    assert!(rendered.starts_with("Mme "));
    assert!(!rendered.contains("Élodie Varnel"));
    assert!(!rendered.contains("preuve@example.invalid"));
    assert!(rendered.contains("6,40 €"));
    assert!(rendered.contains("12 janvier 2024"));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reopened.restore(rendered).plain_text.as_bytes(),
        input.as_bytes()
    );
}

#[test]
fn refined_civil_title_keeps_the_whole_name_group_in_review() {
    let input = "Mme Élodie Varnel signe. Élodie Varnel répond.";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = detect(
        &session,
        input,
        &[
            ("Mme Élodie Varnel", "person_name", 0.0),
            ("Élodie Varnel", "person_name", 0.0),
        ],
    );
    assert_eq!(report.identifier_reviews().len(), 2);
    assert!(session.rewrite(input.as_bytes(), report).is_err());
}

#[test]
fn historical_spelling_variant_shares_the_established_owner() {
    let input = "Mme Élodie Varnel signe. Elodie Varnel répond.";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = detect(
        &session,
        input,
        &[
            ("Élodie Varnel", "person_name", 0.95),
            ("Elodie Varnel", "person_name", 0.80),
        ],
    );
    assert!(report.identifier_reviews().is_empty());
    let plan = session
        .prepare_review(input.as_bytes(), &mut report.clone())
        .unwrap();
    assert_eq!(plan.proposed[0].group, plan.proposed[1].group);
    let output = session.rewrite(input.as_bytes(), report).unwrap();
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    assert_eq!(
        session.restore(rendered).plain_text.as_bytes(),
        input.as_bytes()
    );
}

#[test]
fn a_reopened_dossier_keeps_an_already_assigned_owner_for_a_spelling_variant() {
    let first = "Mme Elodie Varnel signe.";
    let next = "Mme Élodie Varnel signe. Elodie Varnel répond.";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = detect(&session, first, &[("Elodie Varnel", "person_name", 0.95)]);
    let output = session.rewrite(first.as_bytes(), report).unwrap();
    let old = output.replacement_spans()[0].output;
    let old = &output.bytes[old.start..old.end];
    let mut reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    let report = detect(
        &reopened,
        next,
        &[
            ("Élodie Varnel", "person_name", 0.95),
            ("Elodie Varnel", "person_name", 0.95),
        ],
    );
    assert!(report.identifier_reviews().is_empty());
    let output = reopened.rewrite(next.as_bytes(), report).unwrap();
    assert_eq!(output.replacement_spans().len(), 2);
    let repeated = output.replacement_spans()[1].output;
    assert_eq!(&output.bytes[repeated.start..repeated.end], old);
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    assert_eq!(
        reopened.restore(rendered).plain_text.as_bytes(),
        next.as_bytes()
    );
}

#[test]
fn conflicting_titles_coordinated_homonyms_and_unanchored_names_require_review() {
    for (input, a, b) in [
        (
            "Mme Alex Varnel signe. M. Alex Varnel répond.",
            "Alex Varnel",
            "Alex Varnel",
        ),
        (
            "Mme Élodie Varnel et Mme Elodie Varnel signent.",
            "Élodie Varnel",
            "Elodie Varnel",
        ),
        (
            "Mme Alex Varnel et Mme Alex Varnel signent.",
            "Alex Varnel",
            "Alex Varnel",
        ),
        (
            "Alex Varnel signe. Alex Varnel répond.",
            "Alex Varnel",
            "Alex Varnel",
        ),
    ] {
        let mut session = TxtSession::with_seed([42; 32]);
        let report = detect(
            &session,
            input,
            &[(a, "person_name", 0.95), (b, "person_name", 0.95)],
        );
        assert_eq!(report.identifier_reviews().len(), 2);
        assert!(matches!(
            session.rewrite(input.as_bytes(), report),
            Err(TxtError::ReviewRequired)
        ));
    }
}

#[test]
fn a_shared_surname_does_not_establish_a_partial_mention_owner() {
    let input = "Mme Alice Varnel signe. M. Luc Varnel répond. Varnel revient.";
    let session = TxtSession::with_seed([42; 32]);
    let report = detect(
        &session,
        input,
        &[
            ("Alice Varnel", "person_name", 0.95),
            ("Luc Varnel", "person_name", 0.95),
            ("Varnel", "last_name", 0.99),
        ],
    );
    assert_eq!(report.identifier_reviews().len(), 1);
    let plan = session
        .prepare_review(input.as_bytes(), &mut report.clone())
        .unwrap();
    let groups: Vec<_> = plan
        .proposed
        .iter()
        .filter_map(|row| row.pseudonym.as_ref().map(|_| row.group))
        .collect();
    assert_eq!(groups.len(), 2);
    assert_ne!(groups[0], groups[1]);
}

#[test]
#[ignore = "requires the pinned public ACC V2 capture materialized by benchmarks/core-v2/run.py"]
fn measure_automatic_people_on_public_panel() {
    let root = PathBuf::from(std::env::var_os("PSEUDOCRAFT_IDENTITY_REPLAY").unwrap());
    let bytes = fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
    );
    let capture: Value = serde_json::from_slice(&bytes).unwrap();
    let panel: Value = serde_json::from_str(include_str!(
        "../../../benchmarks/functional-baseline/expected.json"
    ))
    .unwrap();
    let docs = capture["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 6);
    for (index, doc) in docs.iter().enumerate() {
        let id = format!("ACC-{:02}", index + 1);
        assert_eq!(doc["id"], id);
        let source = fs::read(root.join(format!("corpus/{id}.txt"))).unwrap();
        assert_eq!(
            doc["source_sha256"],
            format!("{:x}", Sha256::digest(&source))
        );
        let annotation = fs::read(root.join(format!("corpus/{id}.json"))).unwrap();
        assert_eq!(panel["documents"][index]["id"], id);
        assert_eq!(
            panel["documents"][index]["annotation_sha256"],
            format!("{:x}", Sha256::digest(&annotation))
        );
        let gold: Value = serde_json::from_slice(&annotation).unwrap();
        let session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                &source,
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    entities: doc["entities"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|row| NemoEntity {
                            start: row["start"].as_u64().unwrap() as usize,
                            end: row["end"].as_u64().unwrap() as usize,
                            label: row["label"].as_str().unwrap().into(),
                            source: row["source"].as_str().unwrap().into(),
                            score: row["score"].as_f64(),
                        })
                        .collect(),
                    evidence: serde_json::from_value(doc["observations"].clone()).unwrap(),
                })),
            )
            .unwrap();
        let plan = session.prepare_review(&source, &mut report).unwrap();
        let mut groups = BTreeMap::<_, Vec<&str>>::new();
        let (mut automatic, mut unmatched, mut preserved) = (0, 0, 0);
        for (item, proposed) in report.entities.iter().zip(&plan.proposed) {
            if item.category() != Category::Person
                || item.source() != DetectionSource::Nemo
                || proposed.pseudonym.is_none()
            {
                continue;
            }
            automatic += 1;
            let span = item.span();
            let annotations = gold["spans"].as_array().unwrap();
            preserved += usize::from(annotations.iter().any(|g| {
                g["status"] == "preserve"
                    && g["start"].as_u64().unwrap() < span.end as u64
                    && g["end"].as_u64().unwrap() > span.start as u64
            }));
            let owner = annotations
                .iter()
                .find(|g| {
                    g["status"] == "sensitive" && g["start"] == span.start && g["end"] == span.end
                })
                .and_then(|g| g["identity"].as_str());
            if let Some(owner) = owner {
                groups.entry(proposed.group).or_default().push(owner);
            } else {
                unmatched += 1;
            }
        }
        let (mut same, mut distinct) = (0, 0);
        for members in groups.values() {
            for (index, left) in members.iter().enumerate() {
                for right in &members[index + 1..] {
                    if left == right {
                        same += 1;
                    } else {
                        distinct += 1;
                    }
                }
            }
        }
        println!(
            "{id} pending={} auto={automatic} unscored={unmatched} preserve={preserved} same={same} distinct={distinct}",
            plan.pending.len()
        );
        assert_eq!(distinct, 0, "{id} incorrect automatic owner pairs");
        assert_eq!(
            preserved, 0,
            "{id} automatic changes on annotated preserved text"
        );
    }
}

#[test]
fn an_established_full_name_reuses_its_alias_when_the_detector_includes_a_variant_title() {
    for (first_title, other_title, name) in [
        ("Monsieur", "Mr", "Éloi Varnel"),
        ("Mme", "Madame", "Élodie Varnel"),
    ] {
        let input = format!("{first_title} {name} signe.\r\n{other_title}\u{202f}{name} répond.");
        let other_observation = format!("{other_title}\u{202f}{name}");
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = detect(
            &session,
            &input,
            &[
                (name, "person_name", 0.0),
                (&other_observation, "person_name", 0.0),
            ],
        );
        assert!(
            report.identifier_reviews().is_empty(),
            "{first_title}/{other_title}"
        );
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.proposed.len(), 2);
        assert_eq!(plan.proposed[0].group, plan.proposed[1].group);
        let result = session.rewrite(input.as_bytes(), report).unwrap();
        let rendered = std::str::from_utf8(&result.bytes).unwrap();
        let replacements: Vec<_> = result
            .replacement_spans()
            .iter()
            .map(|r| {
                assert_eq!(&input[r.source.start..r.source.end], name);
                &rendered[r.output.start..r.output.end]
            })
            .collect();
        assert_eq!(replacements.len(), 2);
        assert_eq!(replacements[0], replacements[1]);
        assert!(rendered.starts_with(&format!("{first_title} ")));
        assert!(rendered.contains(&format!("\r\n{other_title}\u{202f}")));
        let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
        assert_eq!(
            reopened.restore(rendered).plain_text.as_bytes(),
            input.as_bytes()
        );
    }
}

#[test]
fn a_title_variant_does_not_override_coordination_or_contradictory_evidence() {
    for (input, other) in [
        (
            "M. Éloi Varnel et Mr Éloi Varnel signeront séparément.",
            "Mr Éloi Varnel",
        ),
        (
            "M. Éloi Varnel signe. Madame Éloi Varnel répond.",
            "Madame Éloi Varnel",
        ),
    ] {
        let mut session = TxtSession::with_seed([42; 32]);
        let report = detect(
            &session,
            input,
            &[
                ("Éloi Varnel", "person_name", 0.0),
                (other, "person_name", 0.0),
            ],
        );
        assert_eq!(report.identifier_reviews().len(), 2);
        assert!(matches!(
            session.rewrite(input.as_bytes(), report),
            Err(TxtError::ReviewRequired)
        ));
    }
}

#[test]
fn corroborated_surname_is_active_on_open_and_restores_exactly() {
    let input = "Varnel a signé. Mme Élodie Varnel confirme. Madame\u{a0}Varnel répond.\r\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = detect(
        &session,
        input,
        &[
            ("Varnel", "last_name", 0.95),
            ("Élodie Varnel", "person_name", 0.95),
            ("Madame\u{a0}Varnel", "person_name", 0.95),
        ],
    );
    assert!(report.identifier_reviews().is_empty());
    let plan = session
        .prepare_review(input.as_bytes(), &mut report.clone())
        .unwrap();
    assert_eq!(plan.proposed.len(), 3);
    assert!(
        plan.proposed
            .iter()
            .all(|row| row.pseudonym.is_some() && row.group == plan.proposed[0].group)
    );
    let output = session.rewrite(input.as_bytes(), report).unwrap();
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    let replacements: Vec<_> = output
        .replacement_spans()
        .iter()
        .map(|r| &rendered[r.output.start..r.output.end])
        .collect();
    assert_eq!(replacements.len(), 3);
    assert_ne!(replacements[0], "Varnel");
    assert_eq!(replacements[0], replacements[2]);
    assert_eq!(
        replacements[0],
        replacements[1].split_whitespace().last().unwrap()
    );
    assert!(rendered.contains(&format!("Madame\u{a0}{}", replacements[0])));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reopened.restore(rendered).plain_text.as_bytes(),
        input.as_bytes()
    );
}

#[test]
fn surname_review_survives_unresolved_competitors_and_role_conflicts() {
    let session = TxtSession::with_seed([42; 32]);
    for (input, a, b, label) in [
        (
            "Mme Élodie Varnel signe. Luc Varnel répond. Varnel confirme.",
            "Luc Varnel",
            "Varnel",
            "last_name",
        ),
        (
            "Mme Élodie Varnel signe. Varnel Claverie répond. Varnel confirme.",
            "Varnel Claverie",
            "Varnel",
            "last_name",
        ),
        (
            "Mme Élodie Varnel signe. Un pli arrive. M. Varnel confirme.",
            "",
            "Varnel",
            "last_name",
        ),
        (
            "Mme Élodie Varnel signe. Un pli arrive. Varnel confirme.",
            "",
            "Varnel",
            "person_name",
        ),
        (
            "Mme Élodie Varnel signe. Un pli arrive. Varnel confirme.",
            "",
            "Varnel",
            "first_name",
        ),
        (
            "Mme Élodie Varnel et Mme Varnel signent.",
            "",
            "Varnel",
            "last_name",
        ),
    ] {
        let mut mentions = vec![("Élodie Varnel", "person_name", 0.95)];
        if !a.is_empty() {
            mentions.push((a, "person_name", 0.95));
        }
        mentions.push((b, label, 0.95));
        let report = detect(&session, input, &mentions);
        let start = input.rfind(b).unwrap();
        assert!(
            report
                .identifier_reviews()
                .iter()
                .any(|row| row.span().start == start),
            "{input}"
        );
    }
}

#[test]
fn historical_competitor_vetoes_a_short_automatic_link_after_reopening() {
    let first = "M. Luc Varnel signe.";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = detect(&session, first, &[("Luc Varnel", "person_name", 0.95)]);
    session.rewrite(first.as_bytes(), report).unwrap();
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    let second = "Mme Élodie Varnel signe. Varnel revient.";
    let report = detect(
        &reopened,
        second,
        &[
            ("Élodie Varnel", "person_name", 0.95),
            ("Varnel", "last_name", 0.95),
        ],
    );
    assert_eq!(report.identifier_reviews().len(), 1);
    assert_eq!(
        report.identifier_reviews()[0].span().start,
        second.rfind("Varnel").unwrap()
    );
}

#[test]
fn corroborated_given_name_is_active_on_open_with_the_full_names_first_component() {
    let source = "Alix a signé. Mme Alix Varnel confirme. Alix revient.\r\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let mut report = detect(
        &session,
        source,
        &[
            ("Alix", "first_name", 0.95),
            ("Alix Varnel", "person_name", 0.95),
            ("Alix", "first_name", 0.95),
        ],
    );
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(plan.proposed.len(), 3);
    assert!(
        plan.proposed
            .iter()
            .all(|row| row.pseudonym.is_some() && row.group == plan.proposed[0].group)
    );
    let output = session.rewrite(source.as_bytes(), report).unwrap();
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    let replacements: Vec<_> = output
        .replacement_spans()
        .iter()
        .map(|r| &rendered[r.output.start..r.output.end])
        .collect();
    assert_eq!(replacements.len(), 3);
    assert_ne!(replacements[0], "Alix");
    assert_eq!(replacements[0], replacements[2]);
    assert_eq!(
        replacements[0],
        replacements[1].split_whitespace().next().unwrap()
    );
    assert!(!rendered.contains("Alix"));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reopened.restore(rendered).plain_text.as_bytes(),
        source.as_bytes()
    );
}

#[test]
fn short_first_name_stays_protected_if_a_surname_or_second_holder_competes() {
    let session = TxtSession::with_seed([42; 32]);
    for rival in ["Luc Alix", "Alix Claverie"] {
        let source = format!("Mme Alix Varnel signe. {rival} répond. Alix confirme.");
        let report = detect(
            &session,
            &source,
            &[
                ("Alix Varnel", "person_name", 0.95),
                (rival, "person_name", 0.95),
                ("Alix", "first_name", 0.95),
            ],
        );
        let start = source.rfind("Alix").unwrap();
        assert!(
            report
                .identifier_reviews()
                .iter()
                .any(|row| row.span().start == start)
        );
        assert!(matches!(
            TxtSession::with_seed([42; 32]).rewrite(source.as_bytes(), report),
            Err(TxtError::ReviewRequired)
        ));
    }
}

#[test]
fn same_source_given_name_can_share_a_pseudonym_without_collapsing_full_identities() {
    let source = "Mme Alix Varnel signe. Mme Alix Claverie répond. Alix Varnel revient.\r\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let mut report = detect(
        &session,
        source,
        &[
            ("Alix Varnel", "person_name", 0.95),
            ("Alix Claverie", "person_name", 0.95),
            ("Alix Varnel", "person_name", 0.95),
        ],
    );
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(plan.proposed[0].group, plan.proposed[2].group);
    assert_ne!(plan.proposed[0].group, plan.proposed[1].group);
    let output = session.rewrite(source.as_bytes(), report).unwrap();
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    let replacements: Vec<_> = output
        .replacement_spans()
        .iter()
        .map(|r| &rendered[r.output.start..r.output.end])
        .collect();
    assert_eq!(replacements[0], replacements[2]);
    assert_ne!(replacements[0], replacements[1]);
    let given = |i: usize| replacements[i].split_whitespace().next().unwrap();
    assert_eq!(given(0), given(1));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reopened.restore(rendered).plain_text.as_bytes(),
        source.as_bytes()
    );
}

#[test]
fn same_source_given_with_conflicting_civilities_keeps_distinct_gendered_aliases() {
    let source = "Mme Alix Varnel signe. M. Alix Claverie répond.";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = detect(
        &session,
        source,
        &[
            ("Alix Varnel", "person_name", 0.95),
            ("Alix Claverie", "person_name", 0.95),
        ],
    );
    let output = session.rewrite(source.as_bytes(), report).unwrap();
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    let given = |i: usize| {
        let span = output.replacement_spans()[i].output;
        rendered[span.start..span.end]
            .split_whitespace()
            .next()
            .unwrap()
    };
    assert_ne!(given(0), given(1));
    assert_eq!(
        output.restore(rendered).plain_text.as_bytes(),
        source.as_bytes()
    );
}

#[test]
fn an_existing_compatible_given_alias_is_reused_without_changing_the_previous_export() {
    let mut session = TxtSession::with_seed([42; 32]);
    let first = "Mme Alix Varnel signe.";
    let report = detect(&session, first, &[("Alix Varnel", "person_name", 0.95)]);
    let first_export = session.rewrite(first.as_bytes(), report).unwrap();
    let first_rendered = std::str::from_utf8(&first_export.bytes).unwrap();
    let span = first_export.replacement_spans()[0].output;
    let previous = &first_rendered[span.start..span.end];

    let next = "Mme Alix Claverie signe. Mme Alix Varnel dépose.";
    let mut session = TxtSession::from_snapshot(session.snapshot()).unwrap();
    let report = detect(
        &session,
        next,
        &[
            ("Alix Claverie", "person_name", 0.95),
            ("Alix Varnel", "person_name", 0.95),
        ],
    );
    let output = session.rewrite(next.as_bytes(), report).unwrap();
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    let name = |i: usize| {
        let span = output.replacement_spans()[i].output;
        &rendered[span.start..span.end]
    };
    assert_eq!(name(1), previous);
    assert_ne!(name(0), previous);
    assert_eq!(
        name(0).split_whitespace().next(),
        previous.split_whitespace().next()
    );
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reopened.restore(first_rendered).plain_text.as_bytes(),
        first.as_bytes()
    );
    assert_eq!(
        reopened.restore(rendered).plain_text.as_bytes(),
        next.as_bytes()
    );
}
