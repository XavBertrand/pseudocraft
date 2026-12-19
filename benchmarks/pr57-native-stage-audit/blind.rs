//! Test-only blind sidecar. No Gold, preview or export authority in this process.
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use anonym_core::txt::{
    Detection, TxtSession,
};
use serde::Deserialize;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs,io::Write,path::PathBuf};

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

fn count(i:&mut BTreeMap<String,usize>,x:String){*i.entry(x).or_insert(0)+=1;}
#[test]
#[ignore = "requires sealed public capture and texts only"]
fn blind_native_stage_audit() {
    let root = PathBuf::from(std::env::var_os("PC57_BLIND_INPUT").unwrap());
    let bytes = fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&bytes)), CAPTURE);
    let sealed: Value = serde_json::from_slice(&bytes).unwrap();
    let mut result = BTreeMap::new();
    for doc in sealed["documents"].as_array().unwrap() {
        let id=doc["id"].as_str().unwrap();
        let source = fs::read_to_string(root.join("texts").join(format!("{id}.txt"))).unwrap();
        assert_eq!(doc["source_sha256"], format!("{:x}", Sha256::digest(source.as_bytes())));
        let session = TxtSession::with_seed([42;32]);
        let original = session.detect(source.as_bytes(), &mut Replay {
            source: &source, output: Some(native_output(doc)),
        }).expect("baseline detection");
        let mut prepared = original.clone();
        let plan = session.prepare_review(source.as_bytes(), &mut prepared).unwrap();
        let mut present=BTreeMap::new();
        let mut native_flows=BTreeMap::new();
        let mut product_flows=BTreeMap::new();
        let mut final_join=BTreeMap::new();
        let mut review=BTreeMap::new();
        let evidence=doc["observations"]["observations"].as_array().unwrap();
        let final_rows=original.nemo_product_observations();
        for r in final_rows {
            let category=serde_json::to_value(r.mapped_category).unwrap();
            let disposition=format!("{:?}",r.disposition);
            count(&mut present,r.raw.label.clone());
            count(&mut product_flows,format!("{} | {} | {} | {}",r.raw.label,r.raw.source,category,disposition));
            // Exact effective-label/span match is a descriptive structural join only;
            // it is not attribution and does not recover dropped/suppressed lineage.
            let matches=evidence.iter().filter(|e|e["start"]==r.raw.start && e["end"]==r.raw.end
                && e["effective_label"]==r.raw.label).count();
            count(&mut final_join,format!("{} | {}",r.raw.label,if matches==0 {"none"} else if matches==1 {"one"} else {"many"}));
        }
        for r in evidence {
            count(&mut native_flows,format!("{} | {} | {} | {} | {}",r["proposed_label"],r["source"],r["route"],r["admission"],r["arbitration"]));
        }
        for row in prepared.identifier_reviews() {
            count(&mut review,format!("{} | {:?}",entry(row)["category"],row.source()));
        }
        result.insert(id,json!({"native_count":evidence.len(),"product_count":final_rows.len(),
             "prepared_pending":plan.pending.len(),"preserved_labels":present,"native_flows":native_flows,
             "product_flows":product_flows,"structural_exact_effective_label_join":final_join,"review_flows":review}));
    }
    fs::OpenOptions::new().create_new(true).write(true).open(std::env::var_os("PC57_BLIND_OUTPUT").unwrap()).unwrap()
        .write_all(&serde_json::to_vec_pretty(&json!({"baseline":B1,"capture":CAPTURE,"documents":result})).unwrap()).unwrap();
}
