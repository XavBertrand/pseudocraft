//! Blinded offline B1 sidecar for the public ACC V2 identity oracle.
use anonym_core::inference::{
    InferenceEngine, InferenceError, InferenceInput, EntitySpan, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use anonym_core::txt::{Detection, DetectionSource, NemoDisposition, TxtSession};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

#[derive(Deserialize)]
struct Row {
    start: usize,
    end: usize,
    label: String,
    source: String,
    score: Option<f64>,
}

struct Replay<'a> {
    nemo: Option<NemoOutput>,
    source: &'a str,
}

impl InferenceEngine for Replay<'_> {
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        assert!(text == self.source);
        Ok(self.nemo.take())
    }

    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        assert!(input.text == self.source);
        Err(InferenceError::IncompleteAnalysis)
    }

    fn reread_people(
        &mut self,
        _: &str,
        _: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        assert!(self.nemo.is_none());

        Ok(None)
    }
}

fn shape(det: &Detection) -> Value {
    let span = det.span();
    json!({"start":span.start, "end":span.end, "category":det.category(), "rule_source":det.source()==DetectionSource::Rule})
}

#[test]
#[ignore = "requires pinned public text and capture, no reference annotations"]
fn frozen_b1_blinded_sidecar() {
    let root = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ORACLE_BLIND_INPUT").unwrap());
    let bytes = fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(digest, "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9");
    let capture: Value = serde_json::from_slice(&bytes).unwrap();
    let docs = capture["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 6);

    let mut sidecar = Vec::new();
    for (index, doc) in docs.iter().enumerate() {
        let id = format!("ACC-{:02}", index + 1);
        assert_eq!(doc["id"], id);
        let source = fs::read_to_string(root.join(format!("{id}.txt"))).unwrap();
        assert_eq!(doc["source_sha256"], format!("{:x}", Sha256::digest(source.as_bytes())));
        let rows: Vec<Row> = serde_json::from_value(doc["entities"].clone()).unwrap();
        let mut model = Replay {
            source: &source,
            nemo: Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: serde_json::from_value::<NemoEvidence>(doc["observations"].clone()).unwrap(),
                entities: rows.into_iter().map(|r| NemoEntity {
                    start: r.start, end: r.end, label: r.label, source: r.source, score: r.score,
                }).collect(),
            }),
        };
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = match session.detect(source.as_bytes(), &mut model) {
            Ok(report) => report,
            Err(_) => {
                sidecar.push(json!({"document":id, "blocked":"detect", "source_sha256":doc["source_sha256"]}));
                continue;
            }
        };
        let plan = match session.prepare_review(source.as_bytes(), &mut report) {
            Ok(plan) => plan,
            Err(_) => {
                sidecar.push(json!({"document":id, "blocked":"prepare", "source_sha256":doc["source_sha256"]}));
                continue;
            }
        };
        assert_eq!(report.entities.len(), plan.proposed.len());
        assert_eq!(report.identifier_reviews().len(), plan.pending.len());

        let entities: Vec<_> = report.entities.iter().zip(&plan.proposed).map(|(det, p)| {
            json!({"span":shape(det), "automatic":p.pseudonym.is_some(), "group":p.group})
        }).collect();
        let pending: Vec<_> = report.identifier_reviews().iter().zip(&plan.pending).map(|(det, p)| {
            let compatible: Vec<_> = p.candidates.iter().filter(|c| c.compatible).map(|c| c.id).collect();
            let wire = serde_json::to_value(p).expect("pending review wire contract");
            json!({
                "span":shape(det), "reason":p.reason, "candidates":compatible,
                "candidate_count":p.candidates.len(),
                "can_exclude":wire["canExcludeAsFalsePositive"].as_bool().unwrap_or(false),
                "can_mask_neutral":wire["canMaskAmbiguousPerson"].as_bool().unwrap_or(false),
            })
        }).collect();
        let observations: Vec<_> = report.nemo_product_observations().iter().map(|row| {
            use NemoDisposition::*;
            let disposition = match row.disposition {
                PreservedByProfile => "preserved_by_profile",
                CoveredByIndependentRule => "covered_by_independent_rule",
                ReviewRequired => "review_required",
                CivilTitleReview => "civil_title_review",
                NeutralGeneratorReview => "neutral_generator_review",
                PartialIndependentCoverage { .. } => "partial_independent_coverage",
                OptionalRuleConflict { .. } => "optional_rule_conflict",
                Accepted => "accepted",
            };
            json!({"start":row.raw.start,"end":row.raw.end,"category":row.mapped_category,
                   "disposition":disposition})
        }).collect();
        sidecar.push(json!({"document":id,"source_sha256":doc["source_sha256"],
            "entities":entities,"pending":pending,"native_dispositions":observations}));
    }
    let output = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ORACLE_BLIND_OUTPUT").unwrap());
    use std::{fs::OpenOptions, io::Write};
    OpenOptions::new().write(true).create_new(true).open(output).unwrap()
        .write_all(&serde_json::to_vec(&json!({"schema":1,"capture_sha256":digest,"documents":sidecar})).unwrap()).unwrap();
}
