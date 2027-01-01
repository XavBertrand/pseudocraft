//! Model-free replay from a complete, local decoded capture before S2.
//! An audit trace or ReviewBasis cannot substitute for this capture.
use super::{Entity, EntityMap, ProductPhase, ReplayError};
use crate::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoOutput,
        NemoProductFailure, NemoProfile, nominal_evidence::NominalEvidence,
    },
    nemo_projection::{map_offsets, project, source_offsets},
    txt::{OcrNirField, TxtSession, decode},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::atomic::AtomicBool};

const MAX_OBSERVATIONS: usize = 200_000;
const MAX_CAPTURE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    label: String,
    utf8: [usize; 2],
    chars: [usize; 2],
    score: f32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ArchivalInput {
    schema: u8,
    contract: String,
    source_sha256: String,
    complete: bool,
    window_count: usize,
    decoded_unique_rows: usize,
    rows: Vec<Row>,
}

struct InjectedC11 {
    output: Option<NemoOutput>,
    functional: NominalEvidence,
    failure: Option<NemoProductFailure>,
}

impl InferenceEngine for InjectedC11 {
    fn report_nemo_product_failure(&mut self, reason: NemoProductFailure, _: usize, _: usize) {
        self.failure = Some(reason);
    }

    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Err(InferenceError::IncompleteAnalysis)
    }

    fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.output
            .take()
            .map(Some)
            .ok_or(InferenceError::IncompleteAnalysis)
    }

    fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
        std::mem::take(&mut self.functional)
    }
}

fn decode_archival_input<'a>(
    input: &'a [u8],
    archive: &[u8],
) -> Result<(&'a str, EntityMap, usize), ReplayError> {
    let (source, _) = decode(input).map_err(|_| ReplayError::Source)?;
    if source.is_empty() || source.contains('\0') || archive.len() > MAX_CAPTURE_BYTES {
        return Err(ReplayError::Source);
    }
    let archive: ArchivalInput =
        serde_json::from_slice(archive).map_err(|_| ReplayError::Native)?;
    if archive.schema != 1
        || archive.contract != "c11-decoded-pre-s2-exact-v1"
        || !archive.complete
        || archive.source_sha256 != format!("{:x}", Sha256::digest(input))
        || archive.window_count == 0
        || archive.window_count > source.len()
        || archive.rows.len() != archive.decoded_unique_rows
        || archive.rows.len() > MAX_OBSERVATIONS
    {
        return Err(ReplayError::Native);
    }
    let queries: Vec<String> = serde_json::from_str(include_str!("../nemo_s2_labels.json"))
        .map_err(|_| ReplayError::Native)?;
    let offsets = source_offsets(source);
    let mut raw = EntityMap::new();
    for row in archive.rows {
        if row.utf8[0] >= row.utf8[1]
            || offsets.get(row.chars[0]) != Some(&row.utf8[0])
            || offsets.get(row.chars[1]) != Some(&row.utf8[1])
            || !(crate::nemo_c11::C11_OBSERVATION_FLOOR..=1.0).contains(&row.score)
            || !queries.contains(&row.label)
        {
            return Err(ReplayError::OffsetContract);
        }
        let entity = Entity {
            utf8: row.utf8,
            char: row.chars,
            score: row.score,
            label: row.label,
        };
        if raw
            .insert((entity.char, entity.label.clone()), entity)
            .is_some()
        {
            return Err(ReplayError::Native);
        }
    }
    Ok((source, raw, archive.window_count))
}

fn encode_archival_input(
    input: &[u8],
    raw: EntityMap,
    windows: usize,
) -> Result<Vec<u8>, ReplayError> {
    if raw.len() > MAX_OBSERVATIONS {
        return Err(ReplayError::Native);
    }
    let archive = ArchivalInput {
        schema: 1,
        contract: "c11-decoded-pre-s2-exact-v1".to_owned(),
        source_sha256: format!("{:x}", Sha256::digest(input)),
        complete: true,
        window_count: windows,
        decoded_unique_rows: raw.len(),
        rows: raw
            .into_values()
            .map(|value| Row {
                label: value.label,
                utf8: value.utf8,
                chars: value.char,
                score: value.score,
            })
            .collect(),
    };
    let bytes = serde_json::to_vec(&archive).map_err(|_| ReplayError::Native)?;
    // Validate the actual serialized archive including all label/range fields.
    decode_archival_input(input, &bytes)?;
    Ok(bytes)
}

/// Explicit acquisition for a local research runner. This performs inference,
/// using the live C11 decoding/window/coalescing logic, and stops before S2.
/// The caller is responsible for a durable one-shot marker and for keeping
/// the return value private. This function never writes files.
pub fn capture_c11_before_s2(
    input: &[u8],
    graph_dir: &Path,
    ort: &Path,
) -> Result<Vec<u8>, ReplayError> {
    let (source, _) = decode(input).map_err(|_| ReplayError::Source)?;
    let (raw, _, windows) = crate::nemo_c11::observe_decoded(
        source,
        graph_dir,
        ort,
        &AtomicBool::new(false),
        None,
        |_| {},
    )
    .map_err(|_| ReplayError::Native)?;
    encode_archival_input(input, raw, windows)
}

/// Run the same pre-S2 native finalizer and product detection adapter as live
/// C11, but never initialize a detector or ONNX runtime, configure Qwen, guess
/// review decisions, or write an export. `archive` must encode the exact
/// complete decoded, coalesced map passed to the C11 finalizer. Its provenance
/// and frozen configuration must be established separately by the experiment;
/// structural validation cannot prove that a detached archive is complete.
/// No diagnostic ledger is reconstructed; its absence is intentional.
pub fn replay_c11_before_s2(
    input: &[u8],
    archive: &[u8],
    session: &TxtSession,
    fields: &[OcrNirField],
) -> Result<ProductPhase, ReplayError> {
    let (mut engine, total) = injected_archive(input, archive)?;
    let product = match session.detect_ocr_nir(input, &mut engine, fields) {
        Ok(mut report) => match session.prepare_review(input, &mut report) {
            Ok(review) => ProductPhase::Ready {
                report: Box::new(report),
                review: Box::new(review),
            },
            Err(_) => ProductPhase::ReviewBlocked,
        },
        Err(_) => ProductPhase::MappingBlocked {
            reason: engine.failure,
            completed: 0,
            total,
        },
    };
    Ok(product)
}

fn injected_archive(input: &[u8], archive: &[u8]) -> Result<(InjectedC11, usize), ReplayError> {
    let (source, raw, windows) = decode_archival_input(input, archive)?;
    let offsets = source_offsets(source);
    let (native, functional, _) = crate::nemo_c11::finalize_observed(source, &raw, windows, None)
        .map_err(|_| ReplayError::Native)?;
    let entities =
        map_offsets(source, &offsets, &native.final_entities).ok_or(ReplayError::OffsetContract)?;
    let engine = InjectedC11 {
        output: Some(NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            entities,
            evidence: project(source, &offsets, &native.evidence, &native.final_entities),
        }),
        functional,
        failure: None,
    };
    Ok((engine, native.final_entities.entities.len()))
}

/// The exact injected engine used by the replays above, for benches that drive
/// their own detection path. No detector or ONNX runtime is initialized.
pub fn c11_replay_engine(
    input: &[u8],
    archive: &[u8],
) -> Result<impl InferenceEngine, ReplayError> {
    injected_archive(input, archive).map(|(engine, _)| engine)
}

/// Build an immutable B inspection from the same exact capture. This does
/// not prepare identity proposals or allocate names in the A engine.
#[cfg(feature = "nominal-dictionary")]
pub fn replay_c11_hybrid_before_s2(
    input: &[u8],
    archive: &[u8],
    session: &TxtSession,
    fields: &[OcrNirField],
) -> Result<crate::txt::DetectionReport, ReplayError> {
    let (mut engine, _) = injected_archive(input, archive)?;
    session
        .detect_c11_hybrid(input, &mut engine, fields)
        .map_err(|error| ReplayError::Refused {
            code: error.code(),
            reason: engine.failure,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::txt::Category;
    use serde_json::{Value, json};

    fn fixture() -> (String, Value) {
        let input = "\u{feff}Mme Élodie Varnel signe.\r\nTémoin : valid@example.test.\r\n";
        let source = decode(input.as_bytes()).unwrap().0;
        let row = |label: &str, surface: &str| {
            let start = source.find(surface).unwrap();
            let end = start + surface.len();
            json!({ "label": label, "utf8": [start, end], "chars": [
                source[..start].chars().count(), source[..end].chars().count()
            ], "score": 0.96 })
        };
        (
            input.to_owned(),
            json!({
                "schema": 1,
                "complete": true,
                "contract": "c11-decoded-pre-s2-exact-v1",
                "source_sha256": format!("{:x}", Sha256::digest(input.as_bytes())),
                "window_count": 1,
                "decoded_unique_rows": 3,
                "rows": [row("first_name", "Élodie"), row("last_name", "Varnel"), row("person", "Élodie Varnel")],
            }),
        )
    }

    #[test]
    fn exact_c11_archive_replay_uses_functional_evidence_and_independent_rules() {
        let (input, archive) = fixture();
        let ProductPhase::Ready { report, review } = replay_c11_before_s2(
            input.as_bytes(),
            &serde_json::to_vec(&archive).unwrap(),
            &TxtSession::with_seed([42; 32]),
            &[],
        )
        .ok()
        .unwrap() else {
            panic!("expected prepared local plan");
        };
        assert_eq!(report.nemo_profile(), Some(NemoProfile::ExperimentalS2));
        assert_eq!(report.nemo_llm_enabled(), Some(false));
        assert!(report.c11_functional_nominal().is_available());
        assert!(
            report
                .entities
                .iter()
                .any(|e| e.category() == Category::Email)
        );
        assert!(!report.identifier_reviews().is_empty() || !review.proposed.is_empty());
    }

    #[test]
    fn exact_c11_archive_writer_round_trips_all_typed_rows_before_projection() {
        let (input, mut prior) = fixture();
        let body = decode(input.as_bytes()).unwrap().0;
        // A decoded observation need not persist in the product for the writer
        // to retain it. Here the source contains an independent-rule email.
        let start = body.find("valid@example.test").unwrap();
        let end = start + "valid@example.test".len();
        prior["rows"].as_array_mut().unwrap().push(json!({
            "label": "email", "utf8": [start, end], "chars": [
                body[..start].chars().count(), body[..end].chars().count(),
            ], "score": 0.96
        }));
        prior["decoded_unique_rows"] = json!(4);
        let original = serde_json::to_vec(&prior).unwrap();
        let (_, raw, windows) = decode_archival_input(input.as_bytes(), &original).unwrap();
        let serialized = encode_archival_input(input.as_bytes(), raw.clone(), windows).unwrap();
        let (_, roundtrip, roundtrip_windows) =
            decode_archival_input(input.as_bytes(), &serialized).unwrap();
        assert_eq!(roundtrip_windows, windows);
        assert_eq!(roundtrip.len(), raw.len());
        for (k, row) in roundtrip {
            assert_eq!(row.utf8, raw[&k].utf8);
            assert_eq!(row.char, raw[&k].char);
            assert_eq!(row.label, raw[&k].label);
            assert_eq!(row.score.to_bits(), raw[&k].score.to_bits());
        }
        let text = std::str::from_utf8(&serialized).unwrap();
        assert!(!text.contains("valid@example.test") && !text.contains("Varnel"));
    }

    #[cfg(feature = "nominal-dictionary")]
    #[test]
    fn a_refused_replay_keeps_its_cause() {
        let input = "IBAN : FR76 8419 2978 9175 8031 3145 8120\n";
        let end = "IBAN : FR76".len();
        let archive = serde_json::to_vec(&json!({
            "schema": 1,
            "complete": true,
            "contract": "c11-decoded-pre-s2-exact-v1",
            "source_sha256": format!("{:x}", Sha256::digest(input.as_bytes())),
            "window_count": 1,
            "decoded_unique_rows": 1,
            "rows": [{ "label": "person", "utf8": [0, end], "chars": [0, end], "score": 0.96 }],
        }))
        .unwrap();
        let refused = replay_c11_hybrid_before_s2(
            input.as_bytes(),
            &archive,
            &TxtSession::with_seed([42; 32]),
            &[],
        );
        assert_eq!(
            refused.err(),
            Some(ReplayError::Refused {
                code: "inference",
                reason: Some(NemoProductFailure::IndependentRuleReviewPending),
            })
        );
    }

    #[test]
    fn exact_c11_archive_refuses_partial_mismatched_and_rekeyed_input() {
        let (input, original) = fixture();
        let cases: [fn(&mut Value); 6] = [
            |a| a["complete"] = json!(false),
            |a| a["source_sha256"] = json!("f".repeat(64)),
            |a| a["decoded_unique_rows"] = json!(1),
            |a| a["rows"][0]["chars"] = json!([0, 3]),
            |a| a["rows"][0]["label"] = json!("arbitrary_label"),
            |a| a["rows"][1] = a["rows"][0].clone(),
        ];
        for mutate in cases {
            let mut item = original.clone();
            mutate(&mut item);
            assert!(
                replay_c11_before_s2(
                    input.as_bytes(),
                    &serde_json::to_vec(&item).unwrap(),
                    &TxtSession::with_seed([42; 32]),
                    &[],
                )
                .is_err()
            );
        }
    }
}
