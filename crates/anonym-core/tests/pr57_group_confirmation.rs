//! Persistent production-path guard against same-surname overgrouping.
#![cfg(feature = "identity-diagnostics")]
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProfile,
};
use anonym_core::txt::{
    ReviewDecision, TxtError, TxtSession,
    nemo_exact_group_research::{confirm_exact_person_group, inspect_exact_person_groups},
};

struct Inject(Option<NemoOutput>);
impl InferenceEngine for Inject {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("no inference in this test")
    }
    fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
        Ok(self.0.take())
    }
}

#[test]
fn group_confirmation_keeps_distinct_surname_peer_and_unattributed_surname_protected() {
    let source = concat!(
        "Solène Quermel signe la première note. Solène Quermel paraphe la seconde. ",
        "Maud Quermel dépose un autre courrier. Une signature de Quermel demeure sans prénom.\r\n",
    );
    let lone = source.rfind("Quermel").unwrap();
    let mut entities = Vec::new();
    for (name, label) in [
        ("Solène Quermel", "person_name"),
        ("Maud Quermel", "person_name"),
    ] {
        entities.extend(source.match_indices(name).map(|(start, _)| NemoEntity {
            start,
            end: start + name.len(),
            label: label.into(),
            source: "fallback".into(),
            score: Some(0.0),
        }));
    }
    entities.push(NemoEntity {
        start: lone,
        end: lone + "Quermel".len(),
        label: "last_name".into(),
        source: "fallback".into(),
        score: Some(0.0),
    });
    entities.sort_by_key(|row| row.start);
    let mut session = TxtSession::with_seed([42; 32]);
    let input = source.as_bytes();
    let report = session
        .detect(
            input,
            &mut Inject(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: Default::default(),
                entities,
            })),
        )
        .unwrap();
    let groups = inspect_exact_person_groups(&session, input, &report).unwrap();
    let [group] = groups.as_slice() else {
        panic!("expected exactly one candidate bucket")
    };
    assert!(group.vetoes.is_empty());
    assert_eq!(group.members.len(), 2);
    assert_eq!(report.identifier_reviews().len(), 4);
    let selected = [group.members[0].span, group.members[1].span];
    for span in selected {
        assert_eq!(&source[span.start..span.end], "Solène Quermel");
    }
    assert!(matches!(
        confirm_exact_person_group(
            &mut session,
            input,
            &report,
            group,
            &selected,
            &[None, None, Some(ReviewDecision::Separate), None],
        ),
        Err(TxtError::ReviewRequired)
    ));
    let out = confirm_exact_person_group(
        &mut session,
        input,
        &report,
        group,
        &selected,
        &[
            None,
            None,
            Some(ReviewDecision::Separate),
            Some(ReviewDecision::Automatic),
        ],
    )
    .unwrap();
    let rendered = std::str::from_utf8(&out.bytes).unwrap();
    let aliases: Vec<_> = out
        .replacement_spans()
        .iter()
        .map(|r| &rendered[r.output.start..r.output.end])
        .collect();
    assert_eq!(aliases.len(), 4);
    assert_eq!(aliases[0], aliases[1]);
    assert_ne!(aliases[0], aliases[2]);
    assert_ne!(aliases[0], aliases[3]);
    assert!(!rendered.contains("Quermel"));
    assert_eq!(out.restore(rendered).plain_text.as_bytes(), input);
}

#[test]
fn short_name_group_is_a_user_selected_subset_not_an_assignment() {
    let source = "Jeanne ouvre la première note. Jeanne ouvre la seconde note. Jeanne intervient dans un autre dossier.";
    let mut session = TxtSession::with_seed([42; 32]);
    let input = source.as_bytes();
    let report = session
        .detect(
            input,
            &mut Inject(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: Default::default(),
                entities: source
                    .match_indices("Jeanne")
                    .map(|(start, s)| NemoEntity {
                        start,
                        end: start + s.len(),
                        label: "first_name".into(),
                        source: "fallback".into(),
                        score: Some(0.0),
                    })
                    .collect(),
            })),
        )
        .unwrap();
    let groups = inspect_exact_person_groups(&session, input, &report).unwrap();
    let [group] = groups.as_slice() else {
        panic!("expected one short-name hypothesis")
    };
    assert!(group.explicit_selection);
    assert!(group.vetoes.is_empty());
    assert_eq!(report.identifier_reviews().len(), 3);
    let selected = [group.members[0].span, group.members[1].span];
    assert!(matches!(
        confirm_exact_person_group(&mut session, input, &report, group, &[], &[None; 3]),
        Err(TxtError::InvalidSpan)
    ));
    assert!(matches!(
        confirm_exact_person_group(&mut session, input, &report, group, &selected, &[None; 3]),
        Err(TxtError::ReviewRequired)
    ));
    let out = confirm_exact_person_group(
        &mut session,
        input,
        &report,
        group,
        &selected,
        &[None, None, Some(ReviewDecision::Separate)],
    )
    .unwrap();
    let text = std::str::from_utf8(&out.bytes).unwrap();
    let spans = out.replacement_spans();
    assert_eq!(spans.len(), 3);
    let alias = |i: usize| &text[spans[i].output.start..spans[i].output.end];
    assert_eq!(alias(0), alias(1));
    assert_ne!(alias(0), alias(2));
    assert_eq!(out.restore(text).plain_text.as_bytes(), input);
}
