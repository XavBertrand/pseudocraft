#!/usr/bin/env python3
"""Generate a test-only V2 observer beside the frozen evaluator. No writes in checkout."""
import argparse
import hashlib
from pathlib import Path

HOOKS = (
    (b"    row: &mut Value,\n) -> Result<(), (&'static str, &'static str)> {",
     b"    row: &mut Value,\n    observed: &mut Value,\n) -> Result<(), (&'static str, &'static str)> {"),
    (b'    let mut ranges: Vec<_> = gold.spans.iter().map(GoldSpan::span).collect();',
     b'    *observed = json!({"id":id,"source_sha256":obs_hash(&bytes),"oracle_sha256":obs_hash(&reference),"assertions":obs_geometry(id,&bytes,&gold,"review",None).into_iter().chain(obs_geometry(id,&bytes,&gold,"export",None)).collect::<Vec<_>>(),"identity":[]});\n    let mut ranges: Vec<_> = gold.spans.iter().map(GoldSpan::span).collect();'),
    (b'    let export_path = root.join(format!("{id}-protected.txt"));',
     b'    observed["assertions"] = json!(obs_geometry(id,&bytes,&gold,"review",Some(&output)).into_iter().chain(obs_geometry(id,&bytes,&gold,"export",None)).collect::<Vec<_>>());\n    let export_path = root.join(format!("{id}-protected.txt"));'),
    (b'    let published: Vec<_> = output',
     b'    observed["assertions"] = json!(obs_geometry(id,&bytes,&gold,"review",Some(&output)).into_iter().chain(obs_geometry(id,&bytes,&gold,"export",Some(&output))).collect::<Vec<_>>());\n    observed["identity"] = obs_identity(id,&bytes,&gold,&output,&exported_dictionary);\n    let published: Vec<_> = output'),
    (b'    let mut docs = Vec::new();',
     b'    let mut docs = Vec::new();\n    let mut observer_docs = Vec::new();'),
    (b'        let completed = evaluate(&mut store, &profile, root.path(), &input, &id, &mut row).is_ok();',
     b'        let mut observed = json!({"id":id});\n        let completed = evaluate(&mut store, &profile, root.path(), &input, &id, &mut row, &mut observed).is_ok();'),
    (b'        docs.push(row);',
     b'        observed["execution_status"] = row["execution_status"].clone();\n        observed["failed_stage"] = row["failed_stage"].clone();\n        observed["failure_kind"] = row["failure_kind"].clone();\n        observed["exported"] = row["exported"].clone();\n        observed["restored_exact"] = row["restored_exact"].clone();\n        observer_docs.push(observed);\n        docs.push(row);'),
    (b'    .expect("write aggregate report");',
     b'    .expect("write aggregate report");\n    {\n        use std::io::Write;\n        let destination = std::env::var_os("PSEUDOCRAFT_LEGAL_OBSERVATION_OUTPUT").expect("observer output");\n        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(destination).expect("unique observer output");\n        file.write_all(&serde_json::to_vec(&json!({"schema":1,"suite":"V2","profile":profile,"sha":candidate,"documents":observer_docs})).expect("observer serialization")).expect("write observer");\n    }'),
)

RUST = r'''
fn obs_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}
fn obs_position(g: &GoldSpan) -> Value {
    json!([g.start,g.end,if g.category == "phone" {"phone_number"} else {g.category.as_str()}])
}
fn obs_key(id:&str, sha:&str, kind:&str, stage:&str, positions:Value)->String {
    obs_hash(&serde_json::to_vec(&json!(["legal-observer-v1","V2",id,sha,kind,stage,positions])).expect("opaque key"))
}
fn obs_geometry(id:&str, bytes:&[u8], gold:&Gold, stage:&str, result:Option<&ProcessingResult>)->Vec<Value> {
    let source_sha = obs_hash(bytes);
    let spans = result.map(|r| r.replacement_spans().iter().map(|s| s.source).collect::<Vec<_>>());
    gold.spans.iter().map(|g| {
        let kind = if !g.sensitive() {"invariant"} else if g.critical {"critical"} else {"protected"};
        let state = match spans.as_ref() {
            None => "unobserved",
            Some(ranges) => {
                let touched = ranges.iter().any(|&p| overlap(g.span(),p));
                if !g.sensitive() { if touched {"touched"} else {"untouched"} }
                else if covers(g.span(),ranges) {"protected"}
                else if touched {"partial"} else {"clear"}
            }
        };
        json!({"key":obs_key(id,&source_sha,kind,stage,json!([obs_position(g)])),"state":state,"neutral_proof":null})
    }).collect()
}
fn obs_identity(id:&str, bytes:&[u8], gold:&Gold, result:&ProcessingResult, dictionary:&anonym_core::txt::TxtSession)->Value {
    let Some(records):Option<IdentityRecords> = serde_json::to_value(dictionary.snapshot()).ok().and_then(|v|serde_json::from_value(v).ok()) else { return Value::Null };
    let source_sha = obs_hash(bytes);
    let mut rows:Vec<_> = name_reference(gold).filter(|g|g.identity.is_some() && g.possible_identities.is_empty()).collect();
    rows.sort_by(|g,h| (g.start,g.end,g.category.as_str()).cmp(&(h.start,h.end,h.category.as_str())));
    let mut pairs = Vec::new();
    let owner = |g:&GoldSpan| -> Option<&str> {
        let mut ranges=result.replacement_spans().iter().filter(|r|r.source==g.span());
        let range=ranges.next()?;
        if ranges.next().is_some() {return None}
        let mut detections=result.detections.entities.iter().filter(|d|d.span()==g.span());
        let detection=detections.next().filter(|d|category_match(g,d.category()))?;
        if detections.next().is_some() {return None}
        let alias=std::str::from_utf8(result.bytes.get(range.output.start..range.output.end)?).ok()?;
        records.trace(detection.category(),&g.surface,alias).owner()
    };
    let owners:Vec<_> = rows.iter().map(|g|owner(g)).collect();
    for (i,g) in rows.iter().enumerate() {
        for (j,h) in rows.iter().enumerate().skip(i+1) {
            if g.category!=h.category {continue}
            let state=match (owners[i],owners[j]) {
                (Some(a),Some(b)) => {
                    let same=g.identity==h.identity;
                    if same==(a==b) {"correct"} else if same {"fragmented"} else {"false_merge"}
                }
                _ => "unobserved",
            };
            pairs.push(json!({"key":obs_key(id,&source_sha,"identity","export",json!([obs_position(g),obs_position(h)])),"state":state,"neutral_proof":null}));
        }
    }
    json!(pairs)
}
'''

def generate(raw, expected):
    if hashlib.sha256(raw).hexdigest() != expected:
        raise ValueError("frozen V2 source digest mismatch")
    for before, after in HOOKS:
        if raw.count(before) != 1:
            raise ValueError("frozen V2 hook anchor not unique")
        raw = raw.replace(before, after)
    return raw + RUST.encode()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--frozen-source", type=Path, required=True)
    parser.add_argument("--frozen-sha256", required=True, help="trusted precommitted digest")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    rendered = generate(args.frozen_source.read_bytes(), args.frozen_sha256)
    with args.out.open("xb") as file:
        file.write(rendered)

if __name__ == "__main__":
    main()
