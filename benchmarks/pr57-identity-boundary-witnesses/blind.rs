//! Test-only blind sidecar. No Gold, preview or export authority in this process.
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use anonym_core::txt::{
    Detection, TxtSession, nemo_organization_group_research::{inspect_exact_organization_groups, inspect_organization_suggestions},
};
use serde::Deserialize;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use anonym_core::txt::nemo_exact_group_research::inspect_exact_person_groups;
use std::{collections::BTreeMap,fs,io::Write,path::PathBuf,time::Instant};

const CAPTURE: &str = "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9";
const B1: &str = "0ffd0511464133e0e5d624ef0c43ecaac0d62c23";
#[derive(Deserialize)]
struct Row { start:usize,end:usize,label:String,source:String,score:Option<f64> }
struct Replay<'a> { source:&'a str, output:Option<NemoOutput> }
impl InferenceEngine for Replay<'_> {
    fn final_nemo_entities(&mut self, text:&str)->Result<Option<NemoOutput>,InferenceError>{
        assert!(text == self.source, "test requires frozen public source");
        Ok(self.output.take())
    }
    fn infer(&mut self, _:InferenceInput<'_>)->Result<Vec<EntitySpan>,InferenceError>{
        Err(InferenceError::IncompleteAnalysis)
    }
}
fn native_output(doc:&Value)->NemoOutput {
    let entities:Vec<Row>=serde_json::from_value(doc["entities"].clone()).unwrap();
    NemoOutput{
        profile:NemoProfile::ExperimentalS2,llm_enabled:false,
        evidence:serde_json::from_value::<NemoEvidence>(doc["observations"].clone()).unwrap(),
        entities:entities.into_iter().map(|r| NemoEntity {
            start:r.start,end:r.end,label:r.label,source:r.source,score:r.score
        }).collect(),
    }
}
fn entry(d:&Detection)->Value{
    let s=d.span();
    json!({"start":s.start,"end":s.end,"category":d.category()})
}
#[test]
#[ignore = "requires sealed public capture and texts only"]
fn blind_boundary_witnesses_acc_v2() {
    let root = PathBuf::from(std::env::var_os("PC57_BLIND_INPUT").unwrap());
    assert!(root.join("texts").read_dir().unwrap().all(|e| e.unwrap().path().extension().is_some_and(|v| v == "txt")));
    let bytes = fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&bytes)), CAPTURE);
    let sealed: Value = serde_json::from_slice(&bytes).unwrap();
    let docs = sealed["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 6);
    let mut result = BTreeMap::new();
    let mut pending_total = 0;
    for (n, doc) in docs.iter().enumerate() {
        let id = format!("ACC-{:02}", n + 1);
        assert_eq!(doc["id"], id);
        let source = fs::read_to_string(root.join("texts").join(format!("{id}.txt"))).unwrap();
        let fingerprint = format!("{:x}", Sha256::digest(source.as_bytes()));
        assert_eq!(doc["source_sha256"], fingerprint);
        let session = TxtSession::with_seed([42;32]);
        let original = session.detect(source.as_bytes(), &mut Replay {
            source: &source, output: Some(native_output(doc)),
        }).expect("baseline detection");
        let mut prepared = original.clone();
        let pending = session.prepare_review(source.as_bytes(), &mut prepared).unwrap().pending.len();
        pending_total += pending;
        let mut arms = BTreeMap::new();
        for (arm, alt) in [("A4",false),("A5",true)] {
            let inspect = || {
                (if alt { inspect_organization_suggestions(&session, source.as_bytes(), &original) }
                else { inspect_exact_organization_groups(&session, source.as_bytes(), &original) }).unwrap()
            };
            let warm = inspect();
            let mut times = Vec::new();
            for _ in 0..7 {
                let at = Instant::now();
                let next = inspect();
                times.push(at.elapsed().as_micros() as u64);
                assert!(warm == next);
            }
            times.sort_unstable();
            let groups:Vec<_> = warm.into_iter().map(|g| json!({
                "tier": format!("{:?}",g.tier),
                "vetoes":g.vetoes.iter().map(|v|format!("{v:?}")).collect::<Vec<_>>(),
                "members":g.members.into_iter().map(|span| prepared.identifier_reviews().iter()
                    .find(|row|row.span()==span).map(entry).unwrap()).collect::<Vec<_>>(),
            })).collect();
            arms.insert(arm,json!({"groups":groups,"median_us":times[3],"trials":times}));
        }
        let exact = inspect_exact_person_groups(&session, source.as_bytes(), &original).unwrap();
        let a:Vec<_> = exact.iter().filter(|g|g.vetoes.is_empty()).filter_map(|g| {
            let members:Vec<_> = g.members.iter().filter(|m|m.vetoes.is_empty())
                .map(|m| prepared.identifier_reviews().iter().find(|r| r.span()==m.span).map(entry).unwrap()).collect();
            (members.len()>=2).then_some(json!({"members":members}))
        }).collect();
        let pending_org:Vec<_> = prepared.identifier_reviews().iter().filter(|d|entry(d)["category"]=="organization").map(entry).collect();
        let organization_provenance:Vec<_> = original.nemo_product_observations().iter()
            .filter(|item| matches!(item.raw.label.as_str(),"company_name"|"organization_name"))
            .map(|item| {
                let r=&item.raw;
                let evidence:Vec<_>=doc["observations"]["observations"].as_array().unwrap().iter()
                    .filter(|e|e["start"]==r.start && e["end"]==r.end && e["effective_label"]==r.label)
                    .map(|e|json!({"reference":e["reference"],"source":e["source"],
                                   "source_instance":e["source_instance"],"route":e["route"],
                                   "admission":e["admission"],"arbitration":e["arbitration"]})).collect();
                json!({"start":r.start,"end":r.end,"raw_label":r.label,"final_source":r.source,
                    "product_disposition":format!("{:?}",item.disposition),"structural_native_matches":evidence})
            }).collect();
        result.insert(id,json!({"digest":fingerprint,"pending":pending,"arms":arms,"a":a,"pending_org":pending_org,"organization_provenance":organization_provenance}));
    }
    assert_eq!(pending_total, 733);
    let output = std::env::var_os("PC57_BLIND_OUTPUT").unwrap();
    fs::OpenOptions::new().create_new(true).write(true).open(output).unwrap()
        .write_all(&serde_json::to_vec(&json!({"baseline":B1,"capture":CAPTURE,"documents":result})).unwrap()).unwrap();
}
