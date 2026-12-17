use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, DetectionReport, ReviewDecision, TxtSession, detect, process},
};

struct Predictions<'a>(&'a [(&'a str, &'a str, f32)]);

impl InferenceEngine for Predictions<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(self
            .0
            .iter()
            .map(|&(surface, label, score)| {
                let start = input.text.find(surface).expect("fixture surface");
                EntitySpan {
                    start,
                    end: start + surface.len(),
                    label: label.into(),
                    score,
                }
            })
            .collect())
    }
}

fn people<'a>(source: &'a str, report: &DetectionReport) -> Vec<&'a str> {
    report
        .entities
        .iter()
        .filter(|d| d.category() == Category::Person)
        .map(|d| {
            let span = d.span();
            &source[span.start..span.end]
        })
        .collect()
}

#[test]
fn exact_repeated_complete_name_does_not_depend_on_the_short_alias_threshold() {
    let source = "Alba Rochedor confirme puis ALBA ROCHEDOR répond. Albe Rochedor conteste.";
    let mut model = Predictions(&[("Alba Rochedor", "person", 0.86)]);
    let mut session = TxtSession::with_seed([63; 32]);
    let result = process(source.as_bytes(), &mut model, &mut session).unwrap();
    assert_eq!(
        people(source, &result.detections),
        ["Alba Rochedor", "ALBA ROCHEDOR"]
    );
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("Albe Rochedor conteste."));
    let aliases: Vec<_> = session
        .mappings()
        .map(|m| m.pseudonym.to_lowercase())
        .collect();
    assert_eq!(aliases.len(), 2);
    assert_eq!(aliases[0], aliases[1]);
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn repeated_name_does_not_extend_into_another_name_or_identifier() {
    let source = "Alba Rochedor confirme. Alba Rochedor-Verdon conteste. Alba Rochedor Duclos répond. xAlba Rochedor. archive.Alba.Rochedor@example.invalid.";
    let report = detect(
        source.as_bytes(),
        &mut Predictions(&[("Alba Rochedor", "person", 0.86)]),
    )
    .unwrap();
    assert_eq!(people(source, &report), ["Alba Rochedor"]);
    assert!(
        report
            .identifier_reviews()
            .iter()
            .all(|d| d.category() != Category::Person)
    );
}

#[test]
fn medium_or_lowercase_repeat_requires_explicit_review_and_can_reuse_the_alias() {
    let source = "Alba Rochedor confirme puis alba rochedor répond. Alba Rochemor conteste.";
    let mut model = Predictions(&[("Alba Rochedor", "person", 0.67)]);
    let mut session = TxtSession::with_seed([65; 32]);
    let mut report = session.detect(source.as_bytes(), &mut model).unwrap();
    let [pending] = report.identifier_reviews() else {
        panic!("expected one pending name")
    };
    let span = pending.span();
    assert_eq!(&source[span.start..span.end], "alba rochedor");
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending[0].candidates.len(), 1);
    report
        .resolve_review(&plan, &[ReviewDecision::Link { candidate: 0 }])
        .unwrap();
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("Alba Rochemor conteste."));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn one_word_repeat_is_never_linked_automatically() {
    let source = "Avril répond. Copie : AVRIL. Le mois d’avril commence. Avis d’AVRIL.";
    let report = detect(
        source.as_bytes(),
        &mut Predictions(&[("Avril", "person", 0.95)]),
    )
    .unwrap();
    assert_eq!(people(source, &report), ["Avril"]);
    let pending: Vec<_> = report
        .identifier_reviews()
        .iter()
        .map(|d| {
            let span = d.span();
            &source[span.start..span.end]
        })
        .collect();
    assert_eq!(pending, ["AVRIL", "AVRIL"]);
}

#[test]
fn incompatible_civil_titles_never_link_a_recovered_repeat_automatically() {
    let source = "Mme Alba Rochedor confirme. M. ALBA ROCHEDOR répond.";
    let report = detect(
        source.as_bytes(),
        &mut Predictions(&[("Alba Rochedor", "person", 0.87)]),
    )
    .unwrap();
    assert_eq!(people(source, &report), ["Alba Rochedor"]);
    let [pending] = report.identifier_reviews() else {
        panic!("expected one civil-title conflict")
    };
    let span = pending.span();
    assert_eq!(&source[span.start..span.end], "ALBA ROCHEDOR");
}

#[test]
fn keep_an_independently_detected_organization_with_the_same_spelling() {
    let source = "Avril confirme. Fournisseur : AVRIL.";
    let report = detect(
        source.as_bytes(),
        &mut Predictions(&[("Avril", "person", 0.95), ("AVRIL", "organization", 0.91)]),
    )
    .unwrap();
    assert_eq!(people(source, &report), ["Avril"]);
    assert!(report.identifier_reviews().is_empty());
    assert!(
        report
            .entities
            .iter()
            .any(|d| d.category() == Category::Organization)
    );
}

#[test]
fn explicit_title_contradiction_does_not_reintroduce_the_owner_in_review() {
    let source = "Mme Alba Rochedor confirme. M. ALBA ROCHEDOR répond.";
    let mut model = Predictions(&[("Alba Rochedor", "person", 0.87)]);
    let session = TxtSession::with_seed([63; 32]);
    let mut report = session.detect(source.as_bytes(), &mut model).unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 1);
    assert!(plan.pending[0].candidates.is_empty());
    assert!(report.observations().iter().any(|observation| {
        observation.incompatible_identity_count() == 1
            && observation.origin == anonym_core::txt::observations::ObservationOrigin::Propagation
    }));
}
