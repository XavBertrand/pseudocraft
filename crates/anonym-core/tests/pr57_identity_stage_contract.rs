//! Frozen B1 product-path boundary and authorization characterization (no inference).
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput, NemoProfile,
};
use anonym_core::txt::{Category, DetectionReport, NemoDisposition, ReviewDecision, ReviewReason, TxtSession};

struct Inject<'a>(&'a str, Option<NemoOutput>);
impl InferenceEngine for Inject<'_> {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("no model inference in contract test")
    }
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        assert_eq!(text, self.0);
        Ok(self.1.take())
    }
}
fn detect(session: &TxtSession, src: &str, surface: &str, label: &str) -> DetectionReport {
    let entities = src.match_indices(surface)
        .map(|(start, s)| NemoEntity { start, end: start+s.len(), label: label.to_owned(),
            source: "fallback".to_owned(), score: Some(0.0) }).collect();
    let mut engine = Inject(src, Some(NemoOutput {
        profile: NemoProfile::ExperimentalS2, llm_enabled: false, evidence: Default::default(), entities,
    }));
    session.detect(src.as_bytes(), &mut engine).unwrap()
}

#[test]
fn same_full_name_span_civil_title_outside_and_inside_has_different_b1_disposition() {
    let src = "Mme Élodie Terval a signé. Référence : RC-4728.";
    let mut session = TxtSession::with_seed([42;32]);
    let outside = detect(&session, src, "Élodie Terval", "person_name");
    assert_eq!(outside.nemo_product_observations()[0].disposition, NemoDisposition::Accepted);
    assert!(outside.identifier_reviews().is_empty());

    let mut inside = detect(&session, src, "Mme Élodie Terval", "person_name");
    assert_eq!(inside.nemo_product_observations()[0].disposition, NemoDisposition::CivilTitleReview);
    let span = inside.identifier_reviews()[0].span();
    assert_eq!(&src[span.start..span.end], "Élodie Terval");
    let plan = session.prepare_review(src.as_bytes(), &mut inside).unwrap();
    let known = inside.clone();
    inside.resolve_export_review(src.as_bytes(), &plan, &[ReviewDecision::Automatic], &known).unwrap();
    let out = session.rewrite(src.as_bytes(), inside).unwrap();
    let txt = std::str::from_utf8(&out.bytes).unwrap();
    assert!(!txt.contains("Élodie Terval"));
    assert!(txt.starts_with("Mme ") && txt.ends_with("a signé. Référence : RC-4728."));
    assert_eq!(out.restore(txt).plain_text.as_bytes(), src.as_bytes());
}

#[test]
fn component_label_on_same_exact_span_maps_to_person_but_does_not_authorize_an_owner() {
    let src = "Mme Élodie Terval a signé. Référence : RC-4728.";
    for label in ["first_name", "last_name"] {
        let session = TxtSession::with_seed([42;32]);
        let mut report = detect(&session, src, "Élodie Terval", label);
        assert_eq!(report.nemo_product_observations()[0].mapped_category, Some(Category::Person));
        assert_eq!(report.nemo_product_observations()[0].disposition, NemoDisposition::ReviewRequired);
        let plan = session.prepare_review(src.as_bytes(), &mut report).unwrap();
        assert_eq!(plan.pending.len(), 1);
        assert!(plan.pending[0].candidates.is_empty());
    }
}

#[test]
fn organization_synonyms_have_same_policy_and_do_not_pick_an_identity() {
    let src = "L'audience cite Atelier des Trois Mâts. Un autre acte cite Atelier des Trois Mâts.";
    for label in ["company_name", "organization_name"] {
        let session = TxtSession::with_seed([42;32]);
        let mut report = detect(&session, src, "Atelier des Trois Mâts", label);
        assert_eq!(report.nemo_product_observations().len(), 2);
        for r in report.nemo_product_observations() {
            assert_eq!(r.mapped_category, Some(Category::Organization));
            assert_eq!(r.disposition, NemoDisposition::ReviewRequired);
        }
        let plan = session.prepare_review(src.as_bytes(), &mut report).unwrap();
        assert_eq!(plan.pending.len(), 2);
        assert!(plan.pending.iter().all(|p| p.candidates.is_empty()));
    }

    let session = TxtSession::with_seed([42;32]);
    let report = detect(&session, src, "Atelier des Trois Mâts", "court_name");
    assert!(report.identifier_reviews().is_empty());
    assert!(report.nemo_product_observations().iter().all(|p|p.disposition == NemoDisposition::PreservedByProfile));
}

#[test]
fn contradictory_titles_do_not_make_a_shared_owner() {
    let src = "Mme Camille Terval, puis M. Camille Terval, signent.";
    let mut session = TxtSession::with_seed([42;32]);
    let mut report = detect(&session, src, "Camille Terval", "person_name");
    let plan = session.prepare_review(src.as_bytes(), &mut report).unwrap();
    assert_eq!(plan.pending.len(), 2);
    assert!(plan.pending.iter().all(|p| p.candidates.is_empty()
        && matches!(p.reason, ReviewReason::IdentityConflict)));
    let known = report.clone();
    report.resolve_export_review(src.as_bytes(), &plan, &[ReviewDecision::Automatic; 2], &known).unwrap();
    let out = session.rewrite(src.as_bytes(), report).unwrap();
    let txt = std::str::from_utf8(&out.bytes).unwrap();
    let spans = out.replacement_spans();
    assert_eq!(spans.len(), 2);
    let a = spans[0].output;
    let b = spans[1].output;
    assert_ne!(&txt[a.start..a.end], &txt[b.start..b.end]);
    assert!(!txt.contains("Camille Terval"));
    assert_eq!(out.restore(txt).plain_text.as_bytes(), src.as_bytes());
}
