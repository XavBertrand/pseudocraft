//! Test-only adapter placed beside the unmodified S2 policy in a disposable
//! checkout of the pinned reference. The application does not include it.
use super::{Detection, TxtSession, experimental_s2};
use crate::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoOutput,
        NemoProductFailure, NemoProfile, direct::initialize_pinned_runtime,
    },
    nemo_projection::{map_offsets, project, source_offsets},
    nemo_replay::{ProductPhase, replay},
};
use nemo_gliner2_qualification::{
    infer::{Entity, EntityMap},
    native::{self, Backend, DetectionBackend, NativeResult, NemoStage, NeuralPolicy},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    fs::{self, File},
    io::{BufReader, Read},
    path::Path,
    time::Instant,
};

const REFERENCE: &str = "02b698c3ee0b527964795bfaa88ba7e6f7cff5a7";
const PUBLIC_MANIFEST_SHA256: &str =
    "3868d85cd216198e2c9948d21596e8af7193b2c7bae86b79bb57811049ee69b1";
const RELEASE_PIN: &str =
    include_str!("../../../../tools/nemo-compatible/gliner2-native-pack.json");
const S2_LABELS: &str = include_str!("../nemo_s2_labels.json");
const CAPTURE_SOURCE: &str = "legal-fr-acceptance-v2";

struct LiveOutput {
    output: Option<NemoOutput>,
    failure: Option<(NemoProductFailure, usize, usize)>,
}

impl InferenceEngine for LiveOutput {
    fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.output
            .take()
            .map(Some)
            .ok_or(InferenceError::IncompleteAnalysis)
    }

    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Err(InferenceError::IncompleteAnalysis)
    }

    fn report_nemo_product_failure(
        &mut self,
        reason: NemoProductFailure,
        completed: usize,
        total: usize,
    ) {
        self.failure = Some((reason, completed, total));
    }
}

fn identity_row(detection: &Detection) -> Value {
    let span = detection.span();
    json!({
        "start":span.start, "end":span.end, "category":detection.category(),
        "source":detection.source(), "confidence":detection.confidence(),
    })
}

fn product_phase(phase: &ProductPhase) -> Value {
    match phase {
        ProductPhase::Ready { report, review } => {
            let automatic: Vec<_> = report.entities.iter().map(identity_row).collect();
            let pending: Vec<_> = report
                .identifier_reviews()
                .iter()
                .zip(&review.pending)
                .map(|(detection, pending)| {
                    let mut row = identity_row(detection);
                    row["reason"] = json!(pending.reason);
                    row["candidate_count"] = json!(pending.candidates.len());
                    row
                })
                .collect();
            assert_eq!(automatic.len(), review.proposed.len());
            assert_eq!(pending.len(), report.identifier_reviews().len());
            json!({
                "status":"ready",
                "automatic":automatic, "pending":pending,
                "review_count":pending.len(), "automatic_count":automatic.len(),
                "prepared_automatic_count":review.proposed.iter().filter(|row| row.pseudonym.is_some()).count(),
            })
        }
        ProductPhase::MappingBlocked {
            reason,
            completed,
            total,
        } => json!({
            "status":"mapping_blocked", "reason":reason, "completed":completed, "total":total,
        }),
        ProductPhase::ReviewBlocked => json!({"status":"review_blocked"}),
    }
}

fn live_product(source: &str, native: &NativeResult, session: &TxtSession) -> ProductPhase {
    let offsets = source_offsets(source);
    let mut model = LiveOutput {
        output: Some(NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            entities: map_offsets(source, &offsets, &native.final_entities)
                .expect("live native entity UTF-8 bridge"),
            evidence: project(source, &offsets, &native.evidence, &native.final_entities),
        }),
        failure: None,
    };
    match session.detect(source.as_bytes(), &mut model) {
        Ok(mut report) => match session.prepare_review(source.as_bytes(), &mut report) {
            Ok(review) => ProductPhase::Ready {
                report: Box::new(report),
                review: Box::new(review),
            },
            Err(_) => ProductPhase::ReviewBlocked,
        },
        Err(_) => {
            let (reason, completed, total) = model
                .failure
                .map_or((None, 0, 0), |(reason, n, total)| (Some(reason), n, total));
            ProductPhase::MappingBlocked {
                reason,
                completed,
                total,
            }
        }
    }
}

fn normalized_neural(source: &str, rows: &EntityMap) -> Vec<Value> {
    let offsets = source_offsets(source);
    rows.values()
        .map(|row| {
            let [start, end] = row.utf8;
            assert!(start < end && source.get(start..end).is_some());
            assert_eq!(offsets.get(row.char[0]), Some(&start));
            assert_eq!(offsets.get(row.char[1]), Some(&end));
            assert!(row.score.is_finite() && (0.0..=1.0).contains(&row.score));
            json!({"start":start,"end":end,"label":row.label,"source":"gliner2","score":row.score})
        })
        .collect()
}

fn persisted_projected_map(source: &str, rows: &Value) -> EntityMap {
    let offsets = source_offsets(source);
    let mut result = EntityMap::new();
    for row in rows.as_array().expect("projected evidence array") {
        let start = usize::try_from(row["start"].as_u64().unwrap()).unwrap();
        let end = usize::try_from(row["end"].as_u64().unwrap()).unwrap();
        assert!(start < end && source.get(start..end).is_some());
        assert_eq!(row["source"], "gliner2");
        let label = row["label"].as_str().expect("projected label").to_owned();
        let score = row["score"].as_f64().expect("projected score") as f32;
        assert!((0.0..=1.0).contains(&score));
        let span = [start, end];
        let entity = Entity {
            char: [
                offsets
                    .binary_search(&start)
                    .expect("start scalar boundary"),
                offsets.binary_search(&end).expect("end scalar boundary"),
            ],
            utf8: span,
            label: label.clone(),
            score,
        };
        assert!(result.insert((span, label), entity).is_none());
    }
    result
}

fn micros(start: Instant) -> u64 {
    start
        .elapsed()
        .as_micros()
        .try_into()
        .expect("bounded timing")
}

fn file_sha256(path: &Path) -> String {
    let file = File::open(path).expect("pinned asset exists");
    let mut reader = BufReader::new(file);
    let mut hash = Sha256::new();
    let mut chunk = [0; 65536];
    loop {
        let n = reader.read(&mut chunk).expect("read pinned asset");
        if n == 0 {
            break;
        }
        hash.update(&chunk[..n]);
    }
    format!("{:x}", hash.finalize())
}

fn capture_document(id: &str, source: &str, models: &Path) -> Value {
    let labels: Vec<String> = serde_json::from_str(S2_LABELS).expect("pinned ordered S2 labels");
    let thresholds = experimental_s2::review_evidence_thresholds();
    let captured = RefCell::new(None);
    let hook = |source: &str, neural: &EntityMap| {
        let projected = experimental_s2::project_native_evidence(source, neural)
            .map_err(|_| "S2 source geometry".to_owned())?;
        assert!(
            captured
                .replace(Some((neural.clone(), projected.clone())))
                .is_none()
        );
        Ok(projected)
    };
    let policy = NeuralPolicy {
        labels: &labels,
        evidence_thresholds: &thresholds,
        review: &hook,
    };
    let mut cpu = false;
    let mut actual_neural_inferences = 0;
    let start = Instant::now();
    let live = native::analyze_configured_cpu(
        source,
        models,
        &models.join("tokenizer.json"),
        &|| false,
        &mut |progress| {
            assert_ne!(progress.stage, NemoStage::Validation);
            assert_ne!(progress.stage, NemoStage::Augmentation);
            if progress.stage == NemoStage::Detection {
                cpu |= progress.backend == Some(Backend::Cpu);
            }
        },
        &mut |backend| {
            assert!(backend == DetectionBackend::Cpu);
            actual_neural_inferences += 1;
        },
        &policy,
    )
    .expect("real pinned GLiNER2 S2 CPU on public synthetic TXT");
    let live_neural_pipeline_us = micros(start);
    assert!(cpu && actual_neural_inferences == 1 && live.windows_examined > 0);
    assert_eq!((live.validation_calls, live.augmentation_calls), (0, 0));
    let (neural, projected) = captured
        .into_inner()
        .expect("exactly one product projection");

    let projected_json = json!(normalized_neural(source, &projected));
    let persisted = persisted_projected_map(source, &projected_json);
    assert_eq!(
        normalized_neural(source, &projected),
        normalized_neural(source, &persisted)
    );
    let session = TxtSession::with_seed([42; 32]);
    let start = Instant::now();
    let live_product = live_product(source, &live, &session);
    let live_product_us = micros(start);
    let start = Instant::now();
    let replayed = replay(
        source.as_bytes(),
        &persisted,
        &session,
        &[],
        NemoProfile::ExperimentalS2,
    )
    .expect("model-free frozen native and historical product replay");
    let historical_replay_us = micros(start);
    let offsets = source_offsets(source);
    let entities = map_offsets(source, &offsets, &live.final_entities).expect("live UTF8 offsets");
    let observations = project(source, &offsets, &live.evidence, &live.final_entities);
    let replay_observations = project(
        source,
        &offsets,
        &replayed.native.evidence,
        &replayed.native.final_entities,
    );
    let final_equal = serde_json::to_value(&live.final_entities).unwrap()
        == serde_json::to_value(&replayed.native.final_entities).unwrap();
    let native_evidence_equal = live.evidence == replayed.native.evidence;
    let observations_equal = observations == replay_observations;
    let historic_live = product_phase(&live_product);
    let historical_replay = product_phase(&replayed.product);
    let historical_rows_equal = historic_live == historical_replay;
    // Compare serialized complete report and public plan, not just totals.
    let complete_historical_equal = match (&live_product, &replayed.product) {
        (
            ProductPhase::Ready {
                report: a,
                review: b,
            },
            ProductPhase::Ready {
                report: c,
                review: d,
            },
        ) => {
            serde_json::to_value(a).unwrap() == serde_json::to_value(c).unwrap()
                && serde_json::to_value(&b.proposed).unwrap()
                    == serde_json::to_value(&d.proposed).unwrap()
                && serde_json::to_value(&b.pending).unwrap()
                    == serde_json::to_value(&d.pending).unwrap()
        }
        _ => historical_rows_equal,
    };
    assert!(
        final_equal
            && native_evidence_equal
            && observations_equal
            && historical_rows_equal
            && complete_historical_equal
    );
    let entities: Vec<_> = entities
        .into_iter()
        .map(|e| {
            json!({
                "start":e.start,"end":e.end,"label":e.label,"source":e.source,"score":e.score,
            })
        })
        .collect();
    json!({
        "id":id, "source_bytes":source.len(), "source_sha256":format!("{:x}",Sha256::digest(source.as_bytes())),
        "windows_examined":live.windows_examined, "neural_passes":actual_neural_inferences,
        "neural":normalized_neural(source,&neural), "projected_neural":projected_json,
        "entities":entities, "observations":observations,
        "historical_replay":historical_replay,
        "parity":{
            "native_final_entities":final_equal, "native_evidence":native_evidence_equal,
            "typed_observations":observations_equal,"historical_rows":historical_rows_equal,
            "historical_full_report_and_plan":complete_historical_equal,
        },
        "timings_us":{"live_neural_pipeline":live_neural_pipeline_us,
            "live_historical_product":live_product_us, "historical_replay":historical_replay_us},
    })
}

#[test]
#[ignore = "explicit one-time capture from pinned public synthetic corpus and model files"]
fn capture_public_s2_acceptance() {
    fn env_path(key: &str) -> std::path::PathBuf {
        std::env::var_os(key).expect(key).into()
    }
    let inputs = env_path("PSEUDOCRAFT_CORE_V2_CAPTURE_CORPUS");
    let models = env_path("PSEUDOCRAFT_CORE_V2_CAPTURE_MODEL");
    let ort = env_path("PSEUDOCRAFT_CORE_V2_CAPTURE_ORT");
    let output = env_path("PSEUDOCRAFT_CORE_V2_CAPTURE_OUTPUT");

    let manifest_raw = fs::read(inputs.join("manifest.json")).expect("pinned public manifest");
    assert_eq!(
        format!("{:x}", Sha256::digest(&manifest_raw)),
        PUBLIC_MANIFEST_SHA256
    );
    let manifest: Value = serde_json::from_slice(&manifest_raw).expect("public manifest syntax");
    let pin: Value = serde_json::from_str(RELEASE_PIN).expect("model release manifest syntax");
    for file in pin["files"].as_array().expect("model files") {
        let path = models.join(file["name"].as_str().expect("asset name"));
        assert_eq!(
            fs::metadata(&path).expect("pinned asset metadata").len(),
            file["bytes"].as_u64().unwrap()
        );
        assert_eq!(file_sha256(&path), file["sha256"].as_str().unwrap());
    }
    initialize_pinned_runtime(&ort).expect("exact CPU runtime pin");
    let ort_sha256 = file_sha256(&ort);
    let corpus = manifest["documents"]
        .as_array()
        .expect("public manifest document list");
    assert_eq!(corpus.len(), 6);
    let mut documents = Vec::new();
    for doc in corpus {
        let id = doc["id"].as_str().expect("public case ID");
        assert_eq!(id, format!("ACC-{:02}", documents.len() + 1));
        let source = fs::read_to_string(inputs.join(format!("{id}.txt"))).expect("public TXT");
        assert_eq!(
            format!("{:x}", Sha256::digest(source.as_bytes())),
            doc["sha256"].as_str().expect("public TXT pin")
        );
        assert!(!source.starts_with('\u{feff}'));
        let result = capture_document(id, &source, &models);
        eprintln!(
            "{id}: {} windows, {} native entities, {}",
            result["windows_examined"],
            result["entities"].as_array().unwrap().len(),
            result["historical_replay"]["status"]
        );
        documents.push(result);
    }
    let data = json!({
        "version":1,"revision":REFERENCE,"profile":"s2_n2_cpu","scope":"public_synthetic_only",
        "corpus":CAPTURE_SOURCE,"corpus_manifest_sha256":PUBLIC_MANIFEST_SHA256,
        "coordinates":"utf8_bytes_zero_based_half_open","model_provenance":{
            "release":pin["release"],"source_revision":pin["source_revision"],"files":pin["files"],
            "ort_sha256":ort_sha256,"s2_labels_sha256":format!("{:x}",Sha256::digest(S2_LABELS.as_bytes())),
            "ort_version":"1.24.3","qwen":false,"device":"cpu",
        },
        "documents":documents,
    });
    let mut writer = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)
        .expect("new capture output");
    serde_json::to_writer(&mut writer, &data).expect("write compact capture");
}

#[test]
#[ignore = "optional isolated replay of an existing pinned public capture; no model or ORT"]
fn replay_public_s2_acceptance() {
    fn env_path(key: &str) -> std::path::PathBuf {
        std::env::var_os(key).expect(key).into()
    }
    let inputs = env_path("PSEUDOCRAFT_CORE_V2_CAPTURE_CORPUS");
    let capture = env_path("PSEUDOCRAFT_CORE_V2_CAPTURE_OUTPUT");
    let file: Value = serde_json::from_slice(&fs::read(capture).unwrap()).unwrap();
    assert_eq!(file["version"], 1);
    assert_eq!(file["revision"], REFERENCE);
    assert_eq!(file["corpus_manifest_sha256"], PUBLIC_MANIFEST_SHA256);
    let source_pin = fs::read(inputs.join("manifest.json")).expect("pinned public manifest");
    assert_eq!(
        format!("{:x}", Sha256::digest(source_pin)),
        PUBLIC_MANIFEST_SHA256
    );
    let docs = file["documents"]
        .as_array()
        .expect("pinned capture documents");
    assert_eq!(docs.len(), 6);
    for (i, doc) in docs.iter().enumerate() {
        let id = format!("ACC-{:02}", i + 1);
        assert_eq!(doc["id"], id);
        let source = fs::read_to_string(inputs.join(format!("{id}.txt"))).unwrap();
        assert_eq!(
            doc["source_sha256"],
            format!("{:x}", Sha256::digest(source.as_bytes()))
        );
        let projected = persisted_projected_map(&source, &doc["projected_neural"]);
        let session = TxtSession::with_seed([42; 32]);
        let result = replay(
            source.as_bytes(),
            &projected,
            &session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .expect("pinned historical replay without detector");
        let offsets = source_offsets(&source);
        let entities:Vec<_> = map_offsets(&source,&offsets,&result.native.final_entities)
            .unwrap().into_iter()
            .map(|e|json!({"start":e.start,"end":e.end,"label":e.label,"source":e.source,"score":e.score}))
            .collect();
        let observations = project(
            &source,
            &offsets,
            &result.native.evidence,
            &result.native.final_entities,
        );
        assert!(
            doc["entities"] == json!(entities),
            "{id}: native final entities differ"
        );
        assert!(
            doc["observations"] == json!(observations),
            "{id}: typed observations differ"
        );
        assert!(
            doc["historical_replay"] == product_phase(&result.product),
            "{id}: historical downstream rows differ"
        );
        eprintln!("{id}: detector-free file replay exactly matches");
    }
}

#[test]
fn projected_utf8_geometry_roundtrips_and_rejects_split_character() {
    let source = "Élodie parle à Zoë.";
    let rows = json!([{
        "start":0,"end":7,"label":"person_name","source":"gliner2","score":0.625,
    }]);
    let map = persisted_projected_map(source, &rows);
    assert_eq!(json!(normalized_neural(source, &map)), rows);
    let broken = json!([{
        "start":1,"end":7,"label":"person_name","source":"gliner2","score":0.625,
    }]);
    assert!(std::panic::catch_unwind(|| persisted_projected_map(source, &broken)).is_err());
}
