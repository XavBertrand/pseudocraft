use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, ReviewDecision, TxtError, TxtSession, process},
};

// All text and values in this file are fictional. The prediction surface
// simulates model segmentation; the tests require neither OCR nor model weights.
struct Pred<'a>(&'a [(&'a str, &'a str)]);
impl InferenceEngine for Pred<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(self
            .0
            .iter()
            .map(|&(surface, label)| {
                let start = input.text.find(surface).expect("fictional fixture");
                EntitySpan {
                    start,
                    end: start + surface.len(),
                    label: label.to_owned(),
                    score: 0.98,
                }
            })
            .collect())
    }
}
const PHONE: &str = "01 99 00 04 29";
const ORG: &str = "Maison de Verre du\nCIÉLUNE";

#[test]
fn split_organization_proposal_is_reviewed_as_a_whole_before_rewrite() {
    for (full, fragment, public_tail) in [
        (ORG, "Maison de Verre du\nCIÉ", "CIÉLUNE"),
        (
            "Maison de Verre du\nCI!LUNE",
            "Maison de Verre du\nCI!",
            "CI!LUNE",
        ),
    ] {
        let source = format!("Association {full} présente le dossier.");
        let mut session = TxtSession::with_seed([97; 32]);
        let mut report = session
            .detect(source.as_bytes(), &mut Pred(&[(fragment, "organization")]))
            .unwrap();
        let plan = session
            .prepare_review(source.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 1);
        let review = &report.identifier_reviews()[0];
        assert_eq!(review.category(), Category::Organization);
        assert_eq!(&source[review.span().start..review.span().end], full);
        assert!(matches!(
            session.rewrite(source.as_bytes(), report.clone()),
            Err(TxtError::ReviewRequired)
        ));
        assert_eq!(session.mappings().count(), 0);

        report
            .resolve_review(&plan, &[ReviewDecision::Separate])
            .unwrap();
        let result = session.rewrite(source.as_bytes(), report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert!(output.starts_with("Association "));
        assert!(output.ends_with(" présente le dossier."));
        assert!(!output.contains(public_tail));
        assert_eq!(result.restore(output).plain_text, source);
    }
}

#[test]
fn explicit_phone_rule_beats_a_prediction_that_absorbs_a_number_after_a_blank_line() {
    let source = format!("Téléphone : {PHONE}\n\n42\nTéléphone : {PHONE}\n");
    let mut session = TxtSession::with_seed([97; 32]);
    let guess = format!("{PHONE}\n\n42");
    let result = process(
        source.as_bytes(),
        &mut Pred(&[(&guess, "phone_number")]),
        &mut session,
    )
    .unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert_eq!(result.substitution_count, 2);
    assert_eq!(session.mappings().count(), 1);
    let alias = session.mappings().next().unwrap();
    assert_eq!(
        output,
        format!(
            "Téléphone : {}\n\n42\nTéléphone : {}\n",
            alias.pseudonym, alias.pseudonym
        )
    );
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn dotted_mobile_split_by_an_isolated_dash_is_caught_without_a_model() {
    let original = "01.99.0004\n–\n29";
    let source = format!("Mobile : {original}.\nTotal : 1 270,48 €");
    let mut session = TxtSession::with_seed([97; 32]);
    let result = process(source.as_bytes(), &mut Pred(&[]), &mut session).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert_eq!(result.substitution_count, 1);
    assert!(!output.contains(original));
    assert!(output.ends_with(".\nTotal : 1 270,48 €"));
    assert!(output.contains("\n–\n"));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn separate_values_are_not_joined_outside_an_explicit_phone_field() {
    let mut session = TxtSession::with_seed([97; 32]);
    for source in [
        "Stock : 01.99.0004\n–\n29.\nTotal : 1 270,48 €",
        "Forfait mobile + service du 01.09.2029\n–\n29,00 €",
        "Mobile : 01.99.0004\n\n29.",
        "Mobile : 01.99.0004\n–\n29 €",
        "Mobile : 01.99.0004\n–\n29. 42",
        "Mobile : 01.99.0004\n–\n29. Rubrique de la liste",
        "Mobile : 01.99.0004\n–\n\t29",
        "Mobile : 01.99.0004\n– ligne suivante\n29",
    ] {
        let result = process(source.as_bytes(), &mut Pred(&[]), &mut session).unwrap();
        assert_eq!(result.substitution_count, 0, "{source}");
        assert_eq!(result.bytes, source.as_bytes());
    }
}

#[test]
fn an_unproven_phone_fragment_still_requires_a_review() {
    let source = "Référence de rappel : 77 19 88 23\n\n42";
    let mut session = TxtSession::with_seed([97; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Pred(&[("77 19 88 23\n\n42", "phone_number")]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 1);
    assert!(matches!(
        session.rewrite(source.as_bytes(), report),
        Err(TxtError::ReviewRequired)
    ));
}

#[test]
fn a_prediction_ending_inside_the_next_value_does_not_override_review() {
    let source = format!("Téléphone : {PHONE}\n\n4217 notice");
    let guess = format!("{PHONE}\n\n42");
    let mut session = TxtSession::with_seed([97; 32]);
    let mut report = session
        .detect(source.as_bytes(), &mut Pred(&[(&guess, "phone_number")]))
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 1);
    assert!(matches!(
        session.rewrite(source.as_bytes(), report),
        Err(TxtError::ReviewRequired)
    ));
}

#[test]
fn mobile_invoice_date_and_price_are_preserved_even_if_a_model_guesses_phone() {
    let source = "Forfait mobile + service du 01.09.2029\n–\n29,00 €";
    let guess = "01.09.2029\n–\n29";
    let mut session = TxtSession::with_seed([97; 32]);
    let result = process(
        source.as_bytes(),
        &mut Pred(&[(guess, "phone_number")]),
        &mut session,
    )
    .unwrap();
    assert_eq!(result.substitution_count, 0);
    assert_eq!(result.bytes, source.as_bytes());
}

#[test]
fn an_exclamation_before_ordinary_prose_does_not_extend_an_organization() {
    let source = "Association Maison de Verre du\nCI!Suite du paragraphe.";
    let mut session = TxtSession::with_seed([97; 32]);
    let report = session
        .detect(
            source.as_bytes(),
            &mut Pred(&[("Maison de Verre du\nCI!", "organization")]),
        )
        .unwrap();
    assert!(report.identifier_reviews().is_empty());
    let span = report.entities[0].span();
    assert_eq!(&source[span.start..span.end], "Maison de Verre du\nCI!");
    assert!(matches!(
        session.rewrite(source.as_bytes(), report),
        Err(TxtError::IntegrityAt(_))
    ));
    assert_eq!(session.mappings().count(), 0);
}
