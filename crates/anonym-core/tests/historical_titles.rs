use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, TxtSession, detect, process},
};

struct OnePerson(&'static str);

impl InferenceEngine for OnePerson {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        let start = input.text.find(self.0).expect("fixture surface");
        Ok(vec![EntitySpan {
            start,
            end: start + self.0.len(),
            label: "person".into(),
            score: 0.9,
        }])
    }
}

#[test]
fn the_historical_detection_keeps_mademoiselle_inside_the_person_span() {
    let source = "Le courrier de Mademoiselle Aline Verdaine est arrivé.";
    let mut model = OnePerson("Mademoiselle Aline Verdaine");
    let report = detect(source.as_bytes(), &mut model).unwrap();
    let people: Vec<_> = report
        .entities
        .iter()
        .filter(|item| item.category() == Category::Person)
        .map(|item| &source[item.span().start..item.span().end])
        .collect();
    assert_eq!(people, ["Mademoiselle Aline Verdaine"]);

    let mut session = TxtSession::with_seed([5; 32]);
    let result = process(source.as_bytes(), &mut model, &mut session).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.contains("Mademoiselle"));
    assert!(!output.contains("Verdaine"));
    assert_eq!(result.restore(output).plain_text, source);
}
