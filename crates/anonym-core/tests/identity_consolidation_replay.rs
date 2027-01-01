//! Offline comparison on the six public ACC v2 TXT documents. No shipped code.
use anonym_core::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use anonym_core::txt::{ByteSpan, Category, Detection, ReviewDecision, TxtSession};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Deserialize)]
struct Row {
    start: usize,
    end: usize,
    label: String,
    source: String,
    score: Option<f64>,
}

#[derive(Deserialize)]
struct Gold {
    start: usize,
    end: usize,
    category: String,
    status: String,
    critical: bool,
    identity: Option<String>,
}

impl Gold {
    fn span(&self) -> ByteSpan {
        ByteSpan {
            start: self.start,
            end: self.end,
        }
    }

    fn exact(&self, detection: &Detection) -> bool {
        self.span() == detection.span()
            && serde_json::to_value(detection.category()).unwrap()
                == if self.category == "phone" {
                    "phone_number"
                } else {
                    &self.category
                }
    }
}

struct Replay<'a> {
    nemo: Option<NemoOutput>,
    legacy: Option<Vec<EntitySpan>>,
    source: &'a str,
    rereads: usize,
}

impl InferenceEngine for Replay<'_> {
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        assert!(text == self.source);
        Ok(self.nemo.take())
    }

    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        assert!(input.text == self.source);
        self.legacy.take().ok_or(InferenceError::IncompleteAnalysis)
    }

    fn reread_people(
        &mut self,
        _: &str,
        _: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        assert!(self.nemo.is_none());
        self.rereads += 1;
        Ok(None)
    }
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

fn contains(a: ByteSpan, b: ByteSpan) -> bool {
    a.start <= b.start && b.end <= a.end
}

fn covered(target: ByteSpan, spans: &[ByteSpan]) -> bool {
    let mut at = target.start;
    for span in spans {
        if span.start > at {
            return false;
        }
        at = at.max(span.end);
        if at >= target.end {
            return true;
        }
    }
    false
}

fn pairs<T: Eq>(gold: &[&Gold], owners: &[Option<T>]) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::from([
        ("correct_same", 0),
        ("correct_distinct", 0),
        ("false_merge", 0),
        ("false_split", 0),
        ("unobserved_same", 0),
        ("unobserved_distinct", 0),
    ]);
    for (i, a) in gold.iter().enumerate() {
        for (j, b) in gold.iter().enumerate().skip(i + 1) {
            let same = a.category == b.category && a.identity == b.identity;
            let observed = owners[i]
                .as_ref()
                .zip(owners[j].as_ref())
                .map(|(x, y)| x == y);
            let key = match (same, observed) {
                (true, Some(true)) => "correct_same",
                (false, Some(false)) => "correct_distinct",
                (false, Some(true)) => "false_merge",
                (true, Some(false)) => "false_split",
                (true, None) => "unobserved_same",
                (false, None) => "unobserved_distinct",
            };
            *counts.get_mut(key).unwrap() += 1;
        }
    }
    counts
}

// Associate an actual emitted alias with a unique dictionary owner. A neutral
// mask and an alias with insufficient or conflicting evidence stay unobserved.
fn emitted_owner(
    snapshot: &Value,
    category: Category,
    surface: &str,
    alias: &str,
) -> Option<String> {
    let category = serde_json::to_value(category).ok()?;
    let matching = |r: &&Value| r["category"] == category && r["original"] == surface;
    let rows = |key| snapshot[key].as_array().into_iter().flatten();
    let mut owners: Vec<&str> = rows("reviewed")
        .filter(matching)
        .filter(|r| r["pseudonym"] == alias)
        .filter_map(|r| r["owner"].as_str())
        .collect();
    if rows("substitutions")
        .filter(matching)
        .any(|r| r["pseudonym"] == alias)
    {
        if !owners.is_empty() {
            return None;
        }
        owners.extend(
            rows("alias_owners")
                .filter(matching)
                .filter(|r| !r["form"].is_null())
                .filter_map(|r| r["owner"].as_str()),
        );
        if surface.is_ascii() && owners.is_empty() {
            owners.extend(
                rows("name_bases")
                    .filter(|r| {
                        r["category"] == category
                            && r["pseudonym"] == alias
                            && r["original"] == surface.to_ascii_lowercase()
                    })
                    .filter_map(|r| r["original"].as_str()),
            );
        }
    }
    let [owner] = owners.as_slice() else {
        return None;
    };
    rows("name_bases")
        .any(|r| r["category"] == category && r["original"] == *owner)
        .then(|| format!("{category}:{owner}"))
}

fn measure(source: &str, mut model: Replay<'_>, gold: &[Gold]) -> Value {
    let bytes = source.as_bytes();
    let mut session = TxtSession::with_seed([42; 32]);
    let mut report = match session.detect(bytes, &mut model) {
        Ok(report) => report,
        Err(error) => return json!({"blocked":format!("detect:{error:?}")}),
    };
    let plan = match session.prepare_review(bytes, &mut report) {
        Ok(plan) => plan,
        Err(error) => return json!({"blocked":format!("prepare:{error:?}")}),
    };
    let sensitive: Vec<_> = gold.iter().filter(|g| g.status == "sensitive").collect();
    let known: Vec<_> = sensitive
        .iter()
        .copied()
        .filter(|g| g.identity.is_some())
        .collect();
    let automatic: Vec<_> = known
        .iter()
        .map(|g| {
            report
                .entities
                .iter()
                .zip(&plan.proposed)
                .find(|(d, p)| p.pseudonym.is_some() && g.exact(d))
                .map(|(_, p)| p.group)
        })
        .collect();
    let pending = report.identifier_reviews();
    let mut ranges: Vec<_> = report
        .entities
        .iter()
        .chain(pending)
        .map(Detection::span)
        .collect();
    ranges.sort_unstable();
    let mut mixed = 0;
    let mut mixed_multiple = 0;
    let decisions: Vec<_> = pending
        .iter()
        .map(|d| {
            let span = d.span();
            let hits: Vec<_> = sensitive
                .iter()
                .filter(|g| overlaps(g.span(), span))
                .collect();
            if hits.is_empty() {
                return ReviewDecision::Keep;
            }
            if !hits.iter().any(|g| contains(g.span(), span)) {
                mixed += 1;
                mixed_multiple += usize::from(hits.len() > 1);
            }
            ReviewDecision::Automatic
        })
        .collect();
    let mut metrics = json!({
        "potentially_covered":sensitive.iter().filter(|g| covered(g.span(), &ranges)).count(),
        "sensitive":sensitive.len(),
        "exact":sensitive.iter().filter(|g| report.entities.iter().chain(pending).any(|d| g.exact(d))).count(),
        "reported":ranges.len(),
        "critical":sensitive.iter().filter(|g|g.critical).count(),
        "potentially_covered_critical":sensitive.iter().filter(|g|g.critical && covered(g.span(),&ranges)).count(),
        "manual_decisions":pending.len(), "mixed_ranges":mixed,
        "mixed_multiple_sensitive":mixed_multiple, "detector_rereads_withheld":model.rereads,
        "saved_owner_options":plan.pending.iter().flat_map(|p| &p.candidates)
            .filter(|candidate|candidate.saved && candidate.compatible).count(),
        "automatic_substitutions":plan.proposed.iter().filter(|p|p.pseudonym.is_some()).count(),
        "automatic_owner_pairs":pairs(&known,&automatic), "export":null,
    });
    if mixed > 0 {
        metrics["blocked"] = json!("review:mixed_unresolved_ranges");
        return metrics;
    }
    let original = report.clone();
    if let Err(error) = report.resolve_export_review(bytes, &plan, &decisions, &original) {
        metrics["blocked"] = json!(format!("resolve:{error:?}"));
        return metrics;
    }
    let result = match session.rewrite(bytes, report) {
        Ok(result) => result,
        Err(error) => {
            metrics["blocked"] = json!(format!("rewrite:{error:?}"));
            return metrics;
        }
    };
    let output = std::str::from_utf8(&result.bytes).unwrap();
    let snapshot = session.snapshot();
    let reopened = TxtSession::from_snapshot(snapshot).unwrap();
    let snapshot = serde_json::to_value(reopened.snapshot()).unwrap();
    let written: Vec<_> = result
        .replacement_spans()
        .iter()
        .map(|r| r.source)
        .collect();
    let owners: Vec<_> = known
        .iter()
        .map(|g| {
            let sub = result
                .replacement_spans()
                .iter()
                .find(|r| r.source == g.span())?;
            let detection = result.detections.entities.iter().find(|d| g.exact(d))?;
            emitted_owner(
                &snapshot,
                detection.category(),
                source.get(g.start..g.end)?,
                output.get(sub.output.start..sub.output.end)?,
            )
        })
        .collect();
    metrics["export"] = json!({
        "restored_exact":reopened.restore(output).plain_text.as_bytes() == bytes,
        "protected":sensitive.iter().filter(|g|covered(g.span(),&written)).count(),
        "unprotected_critical":sensitive.iter().filter(|g|g.critical && !covered(g.span(),&written)).count(),
        "preservation_violations":gold.iter().filter(|g|g.status == "preserve" &&
            written.iter().any(|&s|overlaps(s,g.span()))).count(),
        "owner_pairs":pairs(&known,&owners),
    });
    metrics
}

#[test]
#[ignore = "requires the verified public ACC v2 corpus and decompressed capture from benchmarks/core-v2/run.py"]
fn pinned_public_identity_comparison() {
    let root = PathBuf::from(
        std::env::var_os("PSEUDOCRAFT_IDENTITY_REPLAY").expect("public replay directory"),
    );
    let bytes = fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
    );
    let capture: Value = serde_json::from_slice(&bytes).unwrap();
    let panel: Value = serde_json::from_str(include_str!(
        "../../../benchmarks/functional-baseline/expected.json"
    ))
    .unwrap();
    let docs = capture["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 6);
    let mut results = Vec::new();
    for (index, doc) in docs.iter().enumerate() {
        let id = format!("ACC-{:02}", index + 1);
        assert_eq!(doc["id"], id);
        let source = fs::read_to_string(root.join(format!("corpus/{id}.txt"))).unwrap();
        assert_eq!(
            doc["source_sha256"],
            format!("{:x}", Sha256::digest(source.as_bytes()))
        );
        let annotation = fs::read(root.join(format!("corpus/{id}.json"))).unwrap();
        assert_eq!(panel["documents"][index]["id"], id);
        assert_eq!(
            panel["documents"][index]["annotation_sha256"],
            format!("{:x}", Sha256::digest(&annotation))
        );
        let annotation: Value = serde_json::from_slice(&annotation).unwrap();
        let gold: Vec<Gold> = serde_json::from_value(annotation["spans"].clone()).unwrap();
        let projected: Vec<Row> = serde_json::from_value(doc["projected_neural"].clone()).unwrap();
        let legacy = projected
            .iter()
            .filter_map(|r| {
                let label = match r.label.as_str() {
                    "person_name" | "first_name" | "last_name" => "person",
                    "company_name"
                    | "organization_name"
                    | "university"
                    | "prison_detention_facility" => "organization",
                    _ => return None,
                };
                Some(EntitySpan {
                    start: r.start,
                    end: r.end,
                    label: label.into(),
                    score: r.score.unwrap_or_default() as f32,
                })
            })
            .collect();
        let rows: Vec<Row> = serde_json::from_value(doc["entities"].clone()).unwrap();
        let nemo = NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            evidence: serde_json::from_value::<NemoEvidence>(doc["observations"].clone()).unwrap(),
            entities: rows
                .into_iter()
                .map(|r| NemoEntity {
                    start: r.start,
                    end: r.end,
                    label: r.label,
                    source: r.source,
                    score: r.score,
                })
                .collect(),
        };
        let s2 = Replay {
            nemo: Some(nemo),
            legacy: None,
            source: &source,
            rereads: 0,
        };
        let historic = Replay {
            nemo: None,
            legacy: Some(legacy),
            source: &source,
            rereads: 0,
        };
        results.push(json!({"document":id,"s2":measure(&source,s2,&gold),
            "legacy_identity_projection":measure(&source,historic,&gold)}));
    }
    fs::write(
        root.join("identity-comparison.json"),
        serde_json::to_vec_pretty(&results).unwrap(),
    )
    .unwrap();
}
