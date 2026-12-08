use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, ReviewDecision, TxtError, TxtSession},
};

struct Model<'a> {
    first: &'a [&'a str],
    second: &'a [(&'a str, f32)],
    calls: usize,
}

fn span(start: usize, value: &str, score: f32) -> EntitySpan {
    EntitySpan {
        start,
        end: start + value.len(),
        label: "person".into(),
        score,
    }
}

impl InferenceEngine for Model<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(self
            .first
            .iter()
            .map(|value| span(input.text.find(value).unwrap(), value, 0.96))
            .collect())
    }

    fn reread_people(
        &mut self,
        excerpt: &str,
        _: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        self.calls += 1;
        assert!(excerpt.len() <= 256, "bounded local context");
        Ok(Some(
            self.second
                .iter()
                .flat_map(|(value, score)| {
                    excerpt
                        .match_indices(value)
                        .map(|(i, _)| span(i, value, *score))
                })
                .collect(),
        ))
    }
}

fn approved(text: &str, model: &mut Model<'_>) -> (String, Vec<String>, usize) {
    let source = text.as_bytes();
    let mut session = TxtSession::with_seed([60; 32]);
    let mut report = session.detect(source, model).unwrap();
    let plan = session.prepare_review(source, &mut report).unwrap();
    let neutral_names = report
        .identifier_reviews()
        .iter()
        .filter(|e| e.category() == Category::Person)
        .map(|e| {
            let span = e.span();
            text[span.start..span.end].to_owned()
        })
        .collect();
    let count = report
        .resolve_export_review(
            source,
            &plan,
            &vec![ReviewDecision::Automatic; plan.pending.len()],
            &report.clone(),
        )
        .unwrap();
    let result = session.rewrite(source, report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap().to_owned();
    assert_eq!(result.restore(&output).plain_text, text);
    (output, neutral_names, count)
}

#[test]
fn rescues_a_split_name_without_a_second_model_call() {
    let input = "Anne-Lise Rochedor confirme. Signature : ANNE LISE\nROCHEDOR.";
    let mut model = Model {
        first: &["Anne-Lise Rochedor"],
        second: &[],
        calls: 0,
    };
    let (output, pending, n) = approved(input, &mut model);
    assert_eq!(pending, ["ANNE LISE\nROCHEDOR"]);
    assert_eq!(n, 1);
    assert_eq!(model.calls, 0);
    assert!(!output.contains("ROCHEDOR"));
}

#[test]
fn rereads_a_glyph_confusion_instead_of_joining_similar_people() {
    let input = "Alba Rochedor témoigne. Signature : Alba R0chedor. Alba Rochemor conteste.";
    let mut model = Model {
        first: &["Alba Rochedor", "Alba Rochemor"],
        second: &[("Alba R0chedor", 0.86), ("Alba Rochemor", 0.99)],
        calls: 0,
    };
    let (output, pending, n) = approved(input, &mut model);
    assert_eq!(pending, ["Alba R0chedor"]);
    assert_eq!(n, 1);
    assert!(model.calls >= 1);
    assert!(!output.contains("Alba Rochemor"));
    assert!(output.contains(" conteste."));
}

#[test]
fn a_reread_can_confirm_an_isolated_name_but_not_ordinary_prose() {
    let input = "Rose Rochedor témoigne. Puis rose confirme. Une rose décore le bureau.";
    let mut model = Model {
        first: &["Rose Rochedor"],
        second: &[("rose", 0.89)],
        calls: 0,
    };
    let (output, pending, n) = approved(input, &mut model);
    assert_eq!(pending, ["rose"]);
    assert_eq!(n, 1);
    assert!(output.contains("Une rose décore le bureau."));
    assert!(model.calls >= 1);
    let mut model = Model {
        first: &["Rose Rochedor"],
        second: &[("rose confirme", 0.95)],
        calls: 0,
    };
    let (_, pending, _) = approved(input, &mut model);
    assert!(
        pending.is_empty(),
        "a broader prediction cannot justify a different range"
    );
}

#[test]
fn bulk_attribution_mask_does_not_decide_whether_an_isolated_word_is_sensitive() {
    let input = "Rose Rochedor témoigne. Puis rose confirme. Une rose décore le bureau.";
    let mut model = Model {
        first: &["Rose Rochedor"],
        second: &[("rose", 0.89)],
        calls: 0,
    };
    let session = TxtSession::with_seed([60; 32]);
    let mut report = session.detect(input.as_bytes(), &mut model).unwrap();
    let plan = session
        .prepare_review(input.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 1);
    assert_eq!(
        serde_json::to_value(&plan.pending[0]).unwrap()["canMaskAmbiguousPerson"],
        false
    );
    let known = report.clone();
    assert_eq!(
        report.resolve_export_review(
            input.as_bytes(),
            &plan,
            &[ReviewDecision::MaskAmbiguousPerson],
            &known,
        ),
        Err(TxtError::InvalidSpan)
    );
}

#[test]
fn refuses_a_cross_cell_name_and_preserves_a_known_identifier() {
    let input =
        "Alba Rochedor témoigne.\nALBA\tROCHEDOR\nCourriel : alba.rochedor@example.invalid.";
    let mut model = Model {
        first: &["Alba Rochedor"],
        second: &[("ALBA\tROCHEDOR", 0.99), ("rochedor", 0.99)],
        calls: 0,
    };
    let (output, pending, _) = approved(input, &mut model);
    assert!(
        !pending
            .iter()
            .any(|name| name.contains('\t') || name == "rochedor")
    );
    assert!(output.contains('\t'));
    assert!(!output.contains("example.invalid"));
}

#[test]
fn only_rereads_a_bounded_number_of_windows() {
    let input = format!(
        "Alba Rochedor témoigne.\n\n{}",
        (0..24)
            .map(|i| format!("Puis alba a écrit au service {i}.\n\n"))
            .collect::<String>()
    );
    let mut model = Model {
        first: &["Alba Rochedor"],
        second: &[("alba", 0.91)],
        calls: 0,
    };
    let (_, pending, n) = approved(&input, &mut model);
    assert_eq!(model.calls, 8);
    assert_eq!(pending.len(), 8);
    assert_eq!(n, 8);
}

#[test]
fn a_clear_signature_field_can_trigger_a_reread_without_an_anchor() {
    let input = "Signataire : Alba Rochedor\n";
    let mut model = Model {
        first: &[],
        second: &[("Alba Rochedor", 0.88)],
        calls: 0,
    };
    let (_, pending, n) = approved(input, &mut model);
    assert_eq!(pending, ["Alba Rochedor"]);
    assert_eq!(n, 1);
}
