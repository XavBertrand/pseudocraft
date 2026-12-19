//! Test-only boundary audit. No models, no input reference annotations.
use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput,
    NemoEntity, NemoOutput, NemoProfile, nemo_evidence::NemoEvidence};
use anonym_core::txt::{ByteSpan, Category, DetectionReport, NemoDisposition, ReviewDecision, TxtError, TxtSession};
use serde::Deserialize;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::collections::BTreeMap;
use std::fs;

struct Replay<'a> {
    text: &'a str,
    output: Option<NemoOutput>,
}

impl InferenceEngine for Replay<'_> {
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        assert!(text == self.text);
        Ok(self.output.take())
    }
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Err(InferenceError::IncompleteAnalysis)
    }
    fn reread_people(&mut self, _: &str, _: f32) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        Ok(None)
    }
}

fn output(rows: Vec<NemoEntity>, evidence: NemoEvidence) -> NemoOutput {
    NemoOutput { profile: NemoProfile::ExperimentalS2, llm_enabled: false, evidence, entities: rows }
}

fn row(text: &str, value: &str, label: &str, source: &str) -> NemoEntity {
    let start = text.find(value).expect("synthetic exact value");
    NemoEntity { start, end:start + value.len(), label:label.into(), source:source.into(), score:Some(0.9) }
}

fn detect(session: &mut TxtSession, text: &str, rows: Vec<NemoEntity>) -> Result<DetectionReport, TxtError> {
    session.detect(text.as_bytes(), &mut Replay { text, output:Some(output(rows, Default::default())) })
}

type Signature = (Option<Category>, NemoDisposition, usize, usize, bool);

fn case(text: &str, value: &str, label: &str, source: &str) -> (Signature, Vec<u8>) {
    let mut session = TxtSession::with_seed([42;32]);
    let raw = row(text, value, label, source);
    let mut report = detect(&mut session, text, vec![raw]).expect("detect");
    let plan = session.prepare_review(text.as_bytes(), &mut report).expect("prepare review");
    let original = report.clone();
    let observation = &original.nemo_product_observations()[0];
    let keeps = vec![ReviewDecision::Keep; plan.pending.len()];
    let keep_denied = match original.clone().resolve_export_review(text.as_bytes(), &plan, &keeps, &original) {
        Ok(_) => false,
        Err(TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive) => true,
        Err(other) => panic!("unexpected failure on guarded preparation: {other:?}"),
    };
    report.resolve_export_review(text.as_bytes(), &plan,
        &vec![ReviewDecision::Substitute; plan.pending.len()], &original).expect("prepare substitutions");
    let rewritten = session.rewrite(text.as_bytes(), report).expect("guarded rewrite");
    assert_eq!(rewritten.restore(std::str::from_utf8(&rewritten.bytes).unwrap()).plain_text.as_bytes(), text.as_bytes());
    assert!(!rewritten.bytes.windows(value.len()).any(|x| x == value.as_bytes()));
    ((observation.mapped_category, observation.disposition, plan.pending.len(), plan.proposed.len(), keep_denied), rewritten.bytes)
}

#[test]
fn same_geometries_and_product_aliases_keep_disposition_and_restoration() {
    for (value, a, b) in [
        ("44 allée du Marronnier", "address", "street_address"),
        ("Montélise", "state_or_region", "state"),
        ("Montélise", "city", "place_name"),
        ("81007", "postal_code", "postcode"),
        ("01X-29-SY", "routing_number", "bank_routing_number"),
    ] {
        let text = format!("Valeur : {value}. Fin.");
        assert_eq!(case(&text,value,a,"fallback"), case(&text,value,b,"fallback"),
                   "distinction on exact same geometry and intended alias {a}/{b}");
    }
}

#[test]
fn authority_is_not_a_label_shorthand_and_not_semantically_neutral() {
    let text = "Lieu mentionné : Montélise. Fin.";
    let (a,_) = case(text,"Montélise","state","fallback");
    let (b,_) = case(text,"Montélise","state","deterministic_fixture");
    assert_eq!(a,(Some(Category::Location),NemoDisposition::ReviewRequired,1,0,false));
    assert_eq!(b,(Some(Category::Location),NemoDisposition::Accepted,0,1,false));
    // The Rust handoff trusts the upstream representative origin. This
    // injected alternate origin is a negative control, not a way to label
    // fallback as verified or evidence of any source in frozen ACC.
}

#[test]
fn generic_and_typed_identifiers_keep_mandate_even_when_formatter_differs() {
    let text = "Valeur témoin : 1234 5678 9012 3456. Fin.";
    let a = case(text,"1234 5678 9012 3456","card_number","fallback").0;
    let b = case(text,"1234 5678 9012 3456","credit_debit_card","fallback").0;
    assert_eq!(a.0,Some(Category::SensitiveData));
    assert_eq!(b.0,Some(Category::CreditCard));
    assert!(a.0.unwrap().requires_masking() && b.0.unwrap().requires_masking());
    assert_eq!(a.4,b.4);
    // Verify independent masking has not made Keep accidentally issuable
    // for a pending typed/generic candidate.
    assert!(a.4 || a.2 == 0);
    assert!(b.4 || b.2 == 0);
}

#[test]
fn equivalent_unicode_non_addressed_by_byte_reuse_restores_exactly() {
    let nfc = "Montélise";
    let nfd = "Monte\u{301}lise";
    let a = case(&format!("Lieu : {nfc}. Fin."),nfc,"state","fallback").0;
    let b = case(&format!("Lieu : {nfd}. Fin."),nfd,"state","fallback").0;
    assert_eq!(a,b);
}

#[test]
fn sorted_nonoverlap_handoff_does_not_accept_post_merge_mutations() {
    let text = "Lieu Montélise. Lieu Normelac.";
    let a = || row(text,"Montélise","state","fallback");
    let b = || row(text,"Normelac","state","fallback");
    let mut session = TxtSession::with_seed([42;32]);
    assert!(detect(&mut session,text,vec![a(),b()]).is_ok());
    for rows in [vec![b(),a()], vec![a(),a(),b()], vec![a(),row(text,"Montélise","state_or_region","fallback"),b()]] {
        assert!(matches!(detect(&mut session,text,rows), Err(TxtError::Inference(InferenceError::IncompleteAnalysis))));
    }
    let bad = NemoEntity { start: a().start + "Mont".len() + 1, ..a() };
    assert!(matches!(detect(&mut session,text,vec![bad]), Err(TxtError::Inference(InferenceError::IncompleteAnalysis))));
}

#[derive(Deserialize)]
struct Row { start: usize, end: usize, label: String, source: String, score: Option<f64> }

fn add(counts: &mut BTreeMap<String,usize>, tag: String) {
    *counts.entry(tag).or_default() += 1;
}

#[test]
#[ignore = "requires pinned public six-document ACC fixture, without annotations"]
fn frozen_acc_contract_counts() {
    let root = std::path::PathBuf::from(std::env::var_os("PSEUDOCRAFT_ORACLE_BLIND_INPUT").unwrap());
    let bytes = fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(digest,"ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9");
    let capture: Value = serde_json::from_slice(&bytes).unwrap();
    let docs = capture["documents"].as_array().unwrap();
    assert_eq!(docs.len(),6);
    let mut out = BTreeMap::new();
    let mut overall = BTreeMap::<String,usize>::new();
    for (i,d) in docs.iter().enumerate() {
        let id = format!("ACC-{:02}",i+1);
        assert_eq!(d["id"],id);
        let source = fs::read_to_string(root.join(format!("{id}.txt"))).unwrap();
        assert_eq!(d["source_sha256"],format!("{:x}",Sha256::digest(source.as_bytes())));
        let rows: Vec<Row> = serde_json::from_value(d["entities"].clone()).unwrap();
        let mut engine = Replay {
            text:&source,
            output:Some(output(rows.into_iter().map(|r| NemoEntity {
                start:r.start, end:r.end, label:r.label, source:r.source, score:r.score,
            }).collect(),serde_json::from_value(d["observations"].clone()).unwrap())),
        };
        let mut session = TxtSession::with_seed([42;32]);
        let mut report = session.detect(source.as_bytes(), &mut engine).unwrap();
        let plan = session.prepare_review(source.as_bytes(), &mut report).unwrap();
        let mut counts = BTreeMap::new();
        for r in d["neural"].as_array().unwrap() {
            if let Some(label) = r["label"].as_str() { add(&mut counts,format!("native:{label}")); }
        }
        for r in d["projected_neural"].as_array().unwrap() {
            add(&mut counts,format!("projected:{}",r["label"].as_str().unwrap()));
        }
        for r in report.nemo_product_observations() {
            let category = match r.mapped_category {
                Some(cat) => format!("{cat:?}"),
                None => "none".into(),
            };
            let span = ByteSpan { start:r.raw.start, end:r.raw.end };
            let pending = report.identifier_reviews().iter().any(|d| d.span() == span);
            let final_tag = format!("final:{}:{}:{}:{:?}:pending_exact={pending}",r.raw.label,r.raw.source,category,r.disposition);
            add(&mut counts,final_tag);
        }
        for (r,prepared) in report.entities.iter().zip(&plan.proposed) {
            add(&mut counts, format!("accepted:{:?}:{:?}:critical={}:prepared={}", r.category(),r.source(),r.category().requires_masking(),prepared.pseudonym.is_some()));
        }
        for (r,prepared) in report.identifier_reviews().iter().zip(&plan.pending) {
            add(&mut counts, format!("pending:{:?}:{:?}:critical={}:reason={}:candidates={}", r.category(),r.source(),r.category().requires_masking(),json!(prepared.reason),prepared.candidates.len()));
        }
        for (k,v) in &counts { *overall.entry(k.clone()).or_default() += v; }
        out.insert(id,counts);
    }
    let output = std::path::PathBuf::from(std::env::var_os("PSEUDOCRAFT_ORACLE_BLIND_OUTPUT").unwrap());
    use std::io::Write;
    fs::OpenOptions::new().create_new(true).write(true).open(output).unwrap()
        .write_all(&serde_json::to_vec_pretty(&json!({"capture_sha256":digest,"by_document":out,"all_documents":overall})).unwrap()).unwrap();
}
