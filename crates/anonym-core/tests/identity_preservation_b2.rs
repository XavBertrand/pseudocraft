//! Blinded offline B1 sidecar for the public ACC V2 identity oracle.
use anonym_core::inference::{
    InferenceEngine, InferenceError, InferenceInput, EntitySpan, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use anonym_core::txt::{Detection, DetectionSource, NemoDisposition, ReviewDecision, TxtError, TxtSession};
#[path = "support/preservation_b.rs"]
mod preservation_b;
#[path = "support/preservation_b2.rs"]
mod preservation_b2;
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
fn frozen_b1_preservation_b2_blinded_sidecar() {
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
                   "disposition":disposition,"label":row.raw.label,"source":row.raw.source})
        }).collect();
        let suggestions: Vec<_> = preservation_b2::propose(&source, &report, &plan)
            .into_iter().map(|p| {
                assert!(preservation_b2::independently_matches(&source, &report, &plan, &p));
                json!({"pending_index":p.pending_index, "start":p.requested.start,
                    "end":p.requested.end, "proof":"bound_documentary_b2"})
            }).collect();
        sidecar.push(json!({"document":id,"source_sha256":doc["source_sha256"],
            "entities":entities,"pending":pending,"native_dispositions":observations,
            "b_research_proposals":suggestions}));
    }
    let output = PathBuf::from(std::env::var_os("PSEUDOCRAFT_ORACLE_BLIND_OUTPUT").unwrap());
    use std::{fs::OpenOptions, io::Write};
    OpenOptions::new().write(true).create_new(true).open(output).unwrap()
        .write_all(&serde_json::to_vec(&json!({"schema":1,"capture_sha256":digest,"documents":sidecar})).unwrap()).unwrap();
}

fn fixture<'a>(text: &'a str, values: &[(&str, &str)]) -> Replay<'a> {
    let entities = values.iter().flat_map(|&(value,label)| {
        text.match_indices(value).map(move |(start, x)| NemoEntity {
            start, end:start+x.len(), label:label.into(), source:"fallback".into(), score:Some(0.9),
        })
    }).collect();
    Replay {
        nemo:Some(NemoOutput {
            profile:NemoProfile::ExperimentalS2, llm_enabled:false,
            evidence:Default::default(), entities,
        }),
        source:text,
    }
}

#[test]
fn explicit_keep_of_documentary_hint_cannot_bypass_existing_b1_guard() {
    let iban = "FR76 3000 6000 0112 3456 7890 189";
    let text = format!("Pièce GRE-31\nLe document renvoie au repère GRE-31.\nIBAN : {iban}\nMontant : 300,00 €");
    let mut session = TxtSession::with_seed([42;32]);
    let mut draft = session.detect(text.as_bytes(), &mut fixture(&text, &[("GRE-31","sensitive_account_id")])).unwrap();
    let plan = session.prepare_review(text.as_bytes(), &mut draft).unwrap();
    let proposals = preservation_b::propose(&text, &draft, &plan);
    assert_eq!(proposals.len(), 2);
    assert!(matches!(session.rewrite(text.as_bytes(), draft.clone()), Err(TxtError::ReviewRequired)));
    let mut explicit = vec![ReviewDecision::Substitute; plan.pending.len()];
    for h in &proposals {
        explicit[h.pending_index] = ReviewDecision::Keep;
    }
    let mut attempt = draft.clone();
    assert!(matches!(
        attempt.resolve_export_review(text.as_bytes(), &plan, &explicit, &draft),
        Err(TxtError::UnmaskedCritical)
    ));
    // A genuine standard decision remains protected and byte-restorable.
    let mut approved = draft.clone();
    approved.resolve_export_review(text.as_bytes(), &plan,
        &vec![ReviewDecision::Substitute; plan.pending.len()], &draft).unwrap();
    let exported = session.rewrite(text.as_bytes(), approved).unwrap();
    let out = std::str::from_utf8(&exported.bytes).unwrap();
    assert!(!out.contains(iban));
    assert!(!out.contains("GRE-31"));
    assert!(out.contains("300,00 €"));
    assert_eq!(exported.restore(out).plain_text.as_bytes(),text.as_bytes());
}

#[test]
fn genuine_sensitive_and_mixed_uses_are_never_proposed() {
    for s in [
        "Compte privé : SEC-45\nCode d'accès : SEC-45.",
        "Pièce SEC-45\nVoir le repère SEC-45.\nCompte privé : SEC-45.",
        "Pièce SEC-45 pour la personne\nVoir le repère SEC-45.",
    ] {
        let mut session = TxtSession::with_seed([42;32]);
        let mut report = session.detect(s.as_bytes(), &mut fixture(s,&[("SEC-45","sensitive_account_id")])).unwrap();
        let plan = session.prepare_review(s.as_bytes(), &mut report).unwrap();
        assert!(!plan.pending.is_empty());
        assert!(preservation_b::propose(s,&report,&plan).is_empty());
    }
}


#[test]
fn b2_bound_claim_is_recomputed_but_never_supersedes_guard() {
    let iban = "FR76 3000 6000 0112 3456 7890 189";
    let text = format!("Préambule\r\nPièce n°\u{202f}PX-42\r\nVoir le repère\u{a0}PX-42.\r\nIBAN : {iban}\r\nMontant : 300,00 €");
    let mut session = TxtSession::with_seed([42;32]);
    let mut report = session.detect(text.as_bytes(), &mut fixture(&text, &[("PX-42","sensitive_account_id")])).unwrap();
    let plan = session.prepare_review(text.as_bytes(), &mut report).unwrap();
    let certs = preservation_b2::propose(&text, &report, &plan);
    assert_eq!(certs.len(), 2);

    let mut choices = vec![ReviewDecision::Substitute; plan.pending.len()];
    for cert in certs {
        assert!(preservation_b2::independently_matches(&text, &report, &plan, &cert));
        let mut bad = cert;
        bad.requested.end -= 1;
        assert!(!preservation_b2::independently_matches(&text, &report, &plan, &bad));
        let mut bad = cert;
        bad.pending_index = plan.pending.len();
        assert!(!preservation_b2::independently_matches(&text, &report, &plan, &bad));
        assert!(!preservation_b2::independently_matches(&format!("{text}\n"), &report, &plan, &cert));
        // In the exact double-label case B1 may reject the injected evidence
        // earlier at detection. If it does prepare a plan, B2 must abstain.
        match session.detect(
            text.as_bytes(), &mut fixture(&text, &[("PX-42","sensitive_account_id"), ("PX-42","employee_id")]),
        ) {
            Err(TxtError::Inference(InferenceError::IncompleteAnalysis)) => (),
            Ok(mut fresh_with_conflict) => {
                let other_plan = session.prepare_review(text.as_bytes(), &mut fresh_with_conflict).unwrap();
                assert!(!preservation_b2::independently_matches(&text, &fresh_with_conflict, &other_plan, &cert));
            }
            Err(other) => panic!("unexpected error in conflicting evidence: {other:?}"),
        }
        choices[cert.pending_index] = ReviewDecision::Keep;
    }
    assert!(matches!(
        report.clone().resolve_export_review(text.as_bytes(), &plan, &choices, &report),
        Err(TxtError::UnmaskedCritical)
    ));

    let mut approved = report.clone();
    approved.resolve_export_review(text.as_bytes(), &plan,
        &vec![ReviewDecision::Substitute; plan.pending.len()], &report).unwrap();
    let exported = session.rewrite(text.as_bytes(), approved).unwrap();
    let out = std::str::from_utf8(&exported.bytes).unwrap();
    assert!(!out.contains(iban));
    assert!(!out.contains("PX-42"));
    assert!(out.contains("300,00 €"));
    assert_eq!(exported.restore(out).plain_text.as_bytes(), text.as_bytes());
}

#[test]
fn b2_sensitive_contrasts_abstain_without_vacant_review() {
    let contrasts = [
        "Compte individuel PX-42\nVoir le repère PX-42.",
        "Référence bancaire PX-42\nVoir le repère PX-42.",
        "Identifiant fiscal PX-42\nVoir le repère PX-42.",
        "Matricule PX-42\nVoir le repère PX-42.",
        "Contrat de prêt individuel PX-42\nVoir le repère PX-42.",
        "Dossier PX-42\nVoir le repère PX-42.",
        "Référence PX-42\nVoir le repère PX-42.",
        "Pièce PX-42\nVoir le repère PX-42.\nCompte privé : PX-42.",
        "Pièce PX-42\nVoir le repère PX-42.\nRéférence : px-42.",
        "Pièce PX-42\nVoir le repère PX-42.\nMatricule PX-42/7.",
        "Pièce PX-42 de Mme Untel\nVoir le repère PX-42.",
        "Pièce PX-42\nVoir le repère PX-42 de Mme Untel.",
        "Pièce PX-42\nCode du compte au repère PX-42.",
        "Pièce PX-42 / coordonnées privées\nVoir le repère PX-42.",
        "Pièce PX-42 : compte privé\nVoir le repère PX-42.",
        "Pièce PX-42\nVoir le repère PX-42.3.",
        "Pièce PX-42\nVoir le repère PX-42‑3.",
        "Pièce PX-42\nVoir le repère PX-42; compte.",
        "Pièce PX-42\nVoir le repère PX-42.\nDossier personnel APX-42.",
    ];
    for (i,s) in contrasts.into_iter().enumerate() {
        let mut session = TxtSession::with_seed([42;32]);
        let mut report = session.detect(s.as_bytes(), &mut fixture(s,&[("PX-42","sensitive_account_id")])).unwrap();
        let plan = session.prepare_review(s.as_bytes(), &mut report).unwrap();
        assert!(!plan.pending.is_empty(), "contrast {i}: expected a pending review");
        assert!(preservation_b2::propose(s,&report,&plan).is_empty(), "contrast {i}: unexpected certificate");
        assert!(matches!(
            report.clone().resolve_export_review(s.as_bytes(), &plan,
                &vec![ReviewDecision::Keep;plan.pending.len()], &report),
            Err(TxtError::UnmaskedCritical)
        ), "contrast {i}: the unchanged guard must still reject Keep");
    }
}
