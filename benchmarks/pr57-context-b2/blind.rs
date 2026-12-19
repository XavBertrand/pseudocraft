//! Test-only blind sidecar. No Gold, preview or export authority in this process.
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use anonym_core::txt::{
    ByteSpan, Detection, TxtSession, nemo_exact_group_research::inspect_exact_person_groups,
};
use serde::Deserialize;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs,io::Write,path::PathBuf,time::Instant};

#[path="support/preservation_b.rs"]
mod preservation_b;
#[path="support/preservation_b2.rs"]
mod preservation_b2;

const CAPTURE: &str = "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9";
const B1: &str = "0ffd0511464133e0e5d624ef0c43ecaac0d62c23";
const ARMS: [(&str,bool,bool);4] = [("B1",false,false),("A",true,false),
                                    ("B",false,true),("A+B",true,true)];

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
fn overlap(a:ByteSpan,b:ByteSpan)->bool{a.start<b.end&&b.start<a.end}
fn groups_and_vetoes(
    session:&TxtSession, bytes:&[u8], original:&anonym_core::txt::DetectionReport,
    pending:&[Detection],
)->(Vec<Value>,BTreeMap<String,usize>){
    let mut groups=Vec::new();
    let mut vetoes=BTreeMap::new();
    for g in inspect_exact_person_groups(session,bytes,original).expect("A inspection failed") {
        for v in &g.vetoes {*vetoes.entry(format!("group_{v:?}")).or_insert(0)+=1;}
        for m in &g.members {
            for v in &m.vetoes {*vetoes.entry(format!("member_{v:?}")).or_insert(0)+=1;}
        }
        let eligible:Vec<_>=g.members.iter().filter(|m|m.vetoes.is_empty())
            .map(|m| pending.iter().find(|d|d.span()==m.span)
                .expect("A proposed member not in prepared review")).collect();
        if g.vetoes.is_empty() && eligible.len()>=2 {
            groups.push(json!({"members":eligible.into_iter().map(entry).collect::<Vec<_>>(),
                "context_tier":format!("{:?}",g.context),
                "direct_birth_evidence_members":g.direct_birth_evidence_members}));
        }
    }
    for g in anonym_core::txt::nemo_organization_group_research::inspect_exact_organization_groups(
        session,bytes,original
    ).expect("A4 inspection failed") {
        for v in &g.vetoes {*vetoes.entry(format!("organization_{v:?}")).or_insert(0)+=1;}
        if g.vetoes.is_empty() && g.members.len()>=2 {
            let members=g.members.iter().map(|m| pending.iter().find(|d|
                d.span()==*m && d.category()==anonym_core::txt::Category::Organization
            ).expect("A4 proposed member not in prepared review")).map(entry).collect::<Vec<_>>();
            groups.push(json!({"members":members,"context_tier":"Plausible","qualification":"A4"}));
        }
    }
    (groups,vetoes)
}

#[test]
#[ignore = "requires sealed public capture and texts only"]
fn blind_context_b2_acc_v2(){
    let root=PathBuf::from(std::env::var_os("PC57_BLIND_INPUT").expect("blind input"));
    assert!(root.join("texts").read_dir().unwrap().all(|e|{
        e.unwrap().path().extension().is_some_and(|v|v=="txt")
    }),"blind input can only contain public TXT");
    let capture=fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    assert_eq!(format!("{:x}",Sha256::digest(&capture)),CAPTURE);
    let sealed:Value=serde_json::from_slice(&capture).unwrap();
    let docs=sealed["documents"].as_array().unwrap();
    assert_eq!(docs.len(),6);
    let mut results=BTreeMap::new();
    let mut count=0;
    for (n,doc) in docs.iter().enumerate(){
        let id=format!("ACC-{:02}",n+1);
        assert_eq!(doc["id"],id);
        let source=fs::read_to_string(root.join("texts").join(format!("{id}.txt"))).unwrap();
        let fingerprint=format!("{:x}",Sha256::digest(source.as_bytes()));
        assert_eq!(doc["source_sha256"],fingerprint);
        let detect_time=Instant::now();
        let session=TxtSession::with_seed([42;32]);
        let original=session.detect(source.as_bytes(),&mut Replay{
            source:&source,output:Some(native_output(doc))
        }).expect("baseline detection must complete");
        let mut prepared=original.clone();
        let plan=session.prepare_review(source.as_bytes(),&mut prepared).expect("baseline preparation");
        let pending=prepared.identifier_reviews();
        assert_eq!(pending.len(),plan.pending.len());
        count+=pending.len();
        let entries:Vec<_>=pending.iter().map(entry).collect();
        let mut arms=BTreeMap::new();
        for (arm,a,b) in ARMS {
            let inspect = || {
                let (groups,vetoes)=if a {groups_and_vetoes(
                    &session,source.as_bytes(),&original,pending
                )} else {(vec![],BTreeMap::new())};
                let mut preserves=vec![];
                let mut cross=0;
                if b{
                    for proposal in preservation_b2::propose(&source,&prepared,&plan) {
                        assert!(preservation_b2::independently_matches(&source,&prepared,&plan,&proposal));
                        let det=pending.get(proposal.pending_index).expect("B2 proposal index");
                        assert_eq!(det.span(),proposal.requested,"B2 proof must bind range and plan");
                        // Report any interaction; never apply either recommendation implicitly.
                        if groups.iter().any(|g|g["members"].as_array().unwrap().iter().any(|m| {
                            let group_span=ByteSpan{start:m["start"].as_u64().unwrap() as usize,
                                                    end:m["end"].as_u64().unwrap() as usize};
                            overlap(group_span,proposal.requested)
                        })){cross+=1;}
                        preserves.push(entry(det));
                    }
                }
                (groups,vetoes,preserves,cross)
            };
            let warm=inspect();
            let mut timings=Vec::new();
            for _ in 0..7 {
                let at=Instant::now();
                let actual=inspect();
                timings.push(at.elapsed().as_nanos() as u64);
                assert!(actual==warm,"non-deterministic proposal result");
            }
            timings.sort_unstable();
            let (groups,vetoes,preserves,cross)=warm;
            arms.insert(arm,json!({"pending":entries,"groups":groups,
                "preserve":preserves,"cross_channel_overlap_count":cross,
                "veto_counts":vetoes,"proposal_wall_ns":{"min":timings[0],"median":timings[3],"max":timings[6],"n":7},
                "export":{"verdict":"not_exercised","restored_exact":null}}));
        }
        results.insert(id,json!({"source_sha256":fingerprint,"arms":arms,
                  "blind_preparation_and_proposals_elapsed_us":detect_time.elapsed().as_micros() as u64}));
    }
    assert_eq!(count,733,"B1 preparation must reproduce the bound reference");
    let out=PathBuf::from(std::env::var_os("PC57_BLIND_OUTPUT").expect("ephemeral blind output"));
    fs::OpenOptions::new().create_new(true).write(true).open(out).unwrap().write_all(
        &serde_json::to_vec(&json!({"schema":1,"baseline_revision":B1,"capture_sha256":CAPTURE,
                                  "documents":results})).unwrap()
    ).unwrap();
}
