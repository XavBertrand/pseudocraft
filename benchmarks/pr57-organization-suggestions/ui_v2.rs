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
use std::{collections::BTreeMap,fs,io::Write,path::PathBuf};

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
use anonym_core::txt::nemo_exact_group_research::inspect_exact_person_groups;
#[test]
#[ignore = "requires sealed public synthetic UI v2 source and observations only"]
fn ui_v2_rust_plan() {
    let dir = PathBuf::from(std::env::var_os("PC57_UI_INPUT").unwrap());
    let capture: Value=serde_json::from_slice(&fs::read(dir.join("capture.json")).unwrap()).unwrap();
    let mut result=BTreeMap::new();
    for doc in capture["documents"].as_array().unwrap() {
        let id=doc["id"].as_str().unwrap();
        let source=fs::read_to_string(dir.join("texts").join(format!("{id}.txt"))).unwrap();
        assert_eq!(doc["source_sha256"],format!("{:x}",Sha256::digest(source.as_bytes())));
        let session=TxtSession::with_seed([42;32]);
        let original=session.detect(source.as_bytes(),&mut Replay{source:&source,output:Some(native_output(doc))}).unwrap();
        let mut prepared=original.clone();
        let plan=session.prepare_review(source.as_bytes(),&mut prepared).unwrap();
        let people=inspect_exact_person_groups(&session,source.as_bytes(),&original).unwrap();
        let org=inspect_organization_suggestions(&session,source.as_bytes(),&original).unwrap();
        let strict=inspect_exact_organization_groups(&session,source.as_bytes(),&original).unwrap();
        let p:Vec<_>=people.iter().map(|g|json!({
            "members":g.members.iter().filter(|m|m.vetoes.is_empty()).map(|m|json!([m.span.start,m.span.end])).collect::<Vec<_>>(),
            "member_count":g.members.len(),"veto_count":g.vetoes.len(),
        })).collect();
        let o:Vec<_>=org.iter().map(|g|json!({
            "members":g.members.iter().map(|m|json!([m.start,m.end])).collect::<Vec<_>>(),
            "veto_count":g.vetoes.len(),"tier":format!("{:?}",g.tier),
        })).collect();
        result.insert(id,json!({"pending":plan.pending.len(),"strict_org":strict.iter().filter(|g|g.vetoes.is_empty()).count(),"people":p,"organizations":o}));
    }
    fs::OpenOptions::new().create_new(true).write(true).open(std::env::var_os("PC57_UI_OUTPUT").unwrap()).unwrap().write_all(&serde_json::to_vec(&result).unwrap()).unwrap();
}
