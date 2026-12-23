use anonym_core::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
        NemoProfile,
    },
    txt::{Category, DetectionSource, ReviewDecision, TxtError, TxtSession},
};

struct EmptyPredictions;
impl InferenceEngine for EmptyPredictions {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(Vec::new())
    }
}
struct Replay(Option<NemoOutput>);
impl InferenceEngine for Replay {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("no model inference in the synthetic replay");
    }
    fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.0
            .take()
            .map(Some)
            .ok_or(InferenceError::IncompleteAnalysis)
    }
}
struct CrossingPrediction;
impl InferenceEngine for CrossingPrediction {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(vec![EntitySpan {
            start: input.text.find("FR76").unwrap(),
            end: input.text.len(),
            label: "organization".into(),
            score: 0.99,
        }])
    }
}
fn replay(text: &str, value: &str, label: &str) -> Replay {
    let start = text.find(value).unwrap();
    Replay(Some(NemoOutput {
        profile: NemoProfile::ExperimentalS2,
        llm_enabled: false,
        evidence: Default::default(),
        entities: vec![NemoEntity {
            start,
            end: start + value.len(),
            label: label.into(),
            source: "fallback".into(),
            score: Some(0.0),
        }],
    }))
}
fn mandatory_whole(source: &str, value: &str, model: &mut dyn InferenceEngine) {
    let mut session = TxtSession::with_seed([49; 32]);
    let mut report = session.detect(source.as_bytes(), model).unwrap();
    let start = source.find(value).unwrap();
    assert!(
        report
            .entities
            .iter()
            .all(|d| d.span().end <= start || d.span().start >= start + value.len())
    );
    let review = report.identifier_reviews();
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].category(), Category::SensitiveData);
    assert_eq!(review[0].source(), DetectionSource::Rule);
    assert_eq!(
        (review[0].span().start, review[0].span().end),
        (start, start + value.len())
    );
    assert!(matches!(
        session.rewrite(source.as_bytes(), report.clone()),
        Err(TxtError::ReviewRequired)
    ));
    let known = report.clone();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 1);
    let mut attempted = report.clone();
    assert!(
        attempted
            .resolve_export_review(source.as_bytes(), &plan, &[ReviewDecision::Keep], &known)
            .is_err()
    );
    // Deleting the pending row through the older API cannot bypass the actual rewrite.
    let mut old = known.clone();
    if old.resolve_identifier_reviews(&[false]).is_ok() {
        assert!(matches!(
            session.rewrite(source.as_bytes(), old),
            Err(TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive)
        ));
    }
    report
        .resolve_export_review(
            source.as_bytes(),
            &plan,
            &[ReviewDecision::Automatic],
            &known,
        )
        .unwrap();
    let output = session.rewrite(source.as_bytes(), report).unwrap();
    let written = std::str::from_utf8(&output.bytes).unwrap();
    let [replaced] = output.replacement_spans() else {
        panic!("expected exactly one neutral mask")
    };
    assert_eq!(
        (replaced.source.start, replaced.source.end),
        (start, start + value.len())
    );
    assert!(!written.contains(value));
    assert_ne!(&written[replaced.output.start..replaced.output.end], value);
    assert_eq!(&source[..start], &written[..replaced.output.start]);
    assert_eq!(
        &source[start + value.len()..],
        &written[replaced.output.end..]
    );
    assert_eq!(
        output.restore(written).plain_text.as_bytes(),
        source.as_bytes()
    );
}

#[test]
fn public_gretel_four_overlength_fields_require_whole_neutral_review() {
    // Public, fictional fields only. Gretel synthetic_pii_finance_multilingual,
    // revision 3a44850c478f01b157b0ba0f02013a55920007de, Apache-2.0.
    // M7 identifiers / pinned France shard row indices:
    // 056e36dd3ec929ab (397), 9b52fe32ac84fb19 (74),
    // e5d34bd4b3489ff8 (134), e8f36400e5396f9d (368).
    for (label, value, tail) in [
        ("IBAN: ", "FR76 8419 2978 9175 8031 3145 8120", ""),
        (
            "IBAN : ",
            "FR76 1234 5678 9012 3456 7890 1234",
            "\nBIC/SWIFT : ABCDEFGHIJK\n",
        ),
        (
            "IBAN\u{a0}: ",
            "FR76 7014 4858 6919 9424 6720 8210",
            "\n\nDépôt initial\u{a0}: 4 500,00 €\n",
        ),
        (
            "IBAN : ",
            "FR76 3000 4008 9400 0103 4567 8923 45",
            "\nBIC/SWIFT : BNPAFRPPXXX\n",
        ),
    ] {
        let source = format!("{label}{value}{tail}");
        mandatory_whole(&source, value, &mut EmptyPredictions);
        mandatory_whole(&source, value, &mut replay(&source, value, "iban"));
        // A wrong shorter label is covered by the same mandatory field, never promoted.
        let end = value.char_indices().last().unwrap().0;
        mandatory_whole(
            &source,
            value,
            &mut replay(&source, &value[..end], "person_name"),
        );
    }
}

#[test]
fn bounded_fields_preserve_independent_amounts_and_unicode_spacing() {
    let value = "FR76\u{202f}8419 2978 9175 8031 3145 8120";
    let source = format!("  IBAN : {value} ; Montant : 100 EUR");
    mandatory_whole(&source, value, &mut EmptyPredictions);
    mandatory_whole(
        &source,
        value,
        &mut replay(&source, value, "monetary_amount"),
    );
}

#[test]
fn ambiguous_continuations_remain_blocked_and_are_not_truncated() {
    let invalid = "FR76 8419 2978 9175 8031 3145 8120";
    let valid = "FR76 3000 6000 0112 3456 7890 189";
    for source in [
        format!("IBAN : {invalid} EUR"),
        format!("IBAN : {invalid} 100 EUR"),
        format!("IBAN : {invalid} autre mot"),
        format!("Voir IBAN : {invalid}"),
        format!("IBAN : {valid} 100"),
        format!("IBAN : {valid}100 EUR"),
        format!("IBAN : {invalid}123456789012345678901234"),
        format!("IBAN : {invalid}\u{2028}123"),
        format!("IBAN : {invalid}\n 123"),
        format!("IBAN : {invalid}         123"),
    ] {
        let session = TxtSession::with_seed([50; 32]);
        assert!(
            matches!(
                session.detect(source.as_bytes(), &mut EmptyPredictions),
                Err(TxtError::UnmaskedCritical)
            ),
            "{source}"
        );
    }
    let source = format!("IBAN : {invalid} ; Montant : 100 EUR");
    let session = TxtSession::with_seed([50; 32]);
    // A native range crossing the proved field boundary remains ambiguous.
    assert!(matches!(
        session.detect(
            source.as_bytes(),
            &mut replay(&source, &format!("{invalid} ; Montant"), "iban")
        ),
        Err(TxtError::Inference(_))
    ));
    assert!(matches!(
        session.detect(source.as_bytes(), &mut CrossingPrediction),
        Err(TxtError::UnmaskedCritical)
    ));
}
