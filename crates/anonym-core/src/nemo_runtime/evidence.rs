use crate::inference::nemo_evidence::{
    MAX_ROWS, NemoAdmissionReason, NemoAdmissionRoute, NemoAdmissionStatus, NemoArbitration,
    NemoEvidence, NemoEvidenceOmission, NemoObservation, NemoObservationRef, NemoObservationSource,
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

use super::NemoFinalEntities;

#[derive(Deserialize)]
struct TraceAdmission {
    route: NemoAdmissionRoute,
    status: NemoAdmissionStatus,
    effective_label: Option<String>,
    reason: NemoAdmissionReason,
}

type ObservationKey<'a> = (&'a str, &'a str);

fn key(value: &Value) -> Option<ObservationKey<'_>> {
    Some((
        value.get("detection_result_id")?.as_str()?,
        value.get("observation_id")?.as_str()?,
    ))
}

fn array(value: &Value) -> Option<&[Value]> {
    Some(value.as_array()?.as_slice())
}

pub(crate) fn project(
    source: &str,
    offsets: &[usize],
    trace: &Value,
    final_entities: &NemoFinalEntities,
) -> NemoEvidence {
    match project_inner(source, offsets, trace, final_entities) {
        Ok(Some(ledger)) if ledger.checked_for_source(source) => ledger,
        Err(reason) => NemoEvidence::Omitted { reason },
        _ => NemoEvidence::Omitted {
            reason: NemoEvidenceOmission::InvalidTrace,
        },
    }
}

fn project_inner(
    source: &str,
    offsets: &[usize],
    trace: &Value,
    final_entities: &NemoFinalEntities,
) -> Result<Option<NemoEvidence>, NemoEvidenceOmission> {
    let count = |envelope: &Value| envelope["observations"].as_array().map_or(0, Vec::len);
    let regex = trace["_regex_detection_results"]
        .as_array()
        .map(Vec::as_slice);
    let seed = &trace["_seed_detection_result"];
    let augmentation = trace.get("_augmentation_detection_result");
    let total = regex
        .into_iter()
        .flatten()
        .fold(count(seed), |sum, rule| sum.saturating_add(count(rule)))
        .saturating_add(augmentation.map_or(0, count));
    if total > MAX_ROWS {
        return Err(NemoEvidenceOmission::RowLimit);
    }
    Ok(extract(source, offsets, trace, final_entities, total))
}

fn extract(
    source: &str,
    offsets: &[usize],
    trace: &Value,
    final_entities: &NemoFinalEntities,
    total: usize,
) -> Option<NemoEvidence> {
    let regex = array(&trace["_regex_detection_results"])?;
    let mut envelopes = Vec::with_capacity(regex.len() + 2);
    envelopes.push(&trace["_seed_detection_result"]);
    envelopes.extend(regex);
    if let Some(augmentation) = trace.get("_augmentation_detection_result") {
        envelopes.push(augmentation);
    }
    let mut observations = BTreeMap::new();
    for envelope in envelopes {
        for observation in array(&envelope["observations"])? {
            if observations
                .insert(key(observation)?, observation)
                .is_some()
            {
                return None;
            }
        }
    }
    let mut admission = BTreeMap::new();
    for field in ["_admission_results", "_augmentation_admission_results"] {
        if let Some(section) = trace.get(field) {
            for item in array(&section["results"])? {
                if admission
                    .insert(key(&item["observation_ref"])?, item)
                    .is_some()
                {
                    return None;
                }
            }
        }
    }
    if observations.len() != total || observations.len() != admission.len() {
        return None;
    }

    // Use the real N6 winners and their lineage, not a reconstruction of its
    // ranking rules. Coalesced witnesses share the exact same winner.
    let published: BTreeSet<_> = final_entities
        .entities
        .iter()
        .map(|entity| {
            (
                entity.start_position,
                entity.end_position,
                entity.label.as_str(),
            )
        })
        .collect();
    let mut winners = BTreeMap::new();
    for candidate in array(&trace["_reconciled_candidates"]["candidates"])? {
        let start = usize::try_from(candidate["start_position"].as_u64()?).ok()?;
        let end = usize::try_from(candidate["end_position"].as_u64()?).ok()?;
        let label = candidate["label"].as_str()?;
        let arbitration = if published.contains(&(start, end, label)) {
            NemoArbitration::Published
        } else {
            NemoArbitration::ReconciledButNotPublished
        };
        for reference in array(&candidate["lineage"])? {
            let reference = key(reference)?;
            let raw = observations.get(&reference)?;
            if raw["start_position"] != candidate["start_position"]
                || raw["end_position"] != candidate["end_position"]
                || winners.insert(reference, arbitration).is_some()
            {
                return None;
            }
        }
    }

    let mut rows = Vec::with_capacity(total);
    for ((result, id), raw) in observations {
        let admission = TraceAdmission::deserialize(*admission.get(&(result, id))?).ok()?;
        let start = *offsets.get(usize::try_from(raw["start_position"].as_u64()?).ok()?)?;
        let end = *offsets.get(usize::try_from(raw["end_position"].as_u64()?).ok()?)?;
        if source.get(start..end)? != raw["value"].as_str()? {
            return None;
        }
        let arbitration = winners.get(&(result, id)).copied().unwrap_or({
            if admission.status == NemoAdmissionStatus::Rejected {
                NemoArbitration::NotAdmitted
            } else {
                NemoArbitration::SuppressedByOverlap
            }
        });
        let source_instance = raw["source_instance"].as_str()?.to_owned();
        let native_score = match raw.get("native_score") {
            Some(field) if !field.is_null() => Some(field.as_f64()?),
            _ => None,
        };
        rows.push(NemoObservation {
            reference: NemoObservationRef {
                detection_result_id: result.to_owned(),
                observation_id: id.to_owned(),
            },
            start,
            end,
            proposed_label: raw["label"].as_str()?.to_owned(),
            effective_label: admission.effective_label,
            native_score,
            source: NemoObservationSource::deserialize(&raw["source_kind"]).ok()?,
            source_instance,
            route: admission.route,
            admission: admission.status,
            reason: admission.reason,
            arbitration,
        });
    }
    Some(NemoEvidence::Complete { observations: rows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_reclassifications_losers_and_calibration_without_source_text() {
        let text = "Élodie";
        let offsets = super::super::source_offsets(text);
        let observation = |id, source, instance, label| {
            json!({
                "detection_result_id":"r1","observation_id":id,"start_position":0,
                "end_position":6,"value":text,"source_kind":source,"source_instance":instance,
                "label":label,"native_score":0.73,
            })
        };
        let reference = |id| json!({"detection_result_id":"r1","observation_id":id});
        let decision = |id, status, label, reason| {
            json!({
                "observation_ref":reference(id),"route":"llm_validation","status":status,
                "effective_label":label,"reason":reason,
            })
        };
        let trace = json!({
            "_seed_detection_result":{"observations":[
                observation("o1","initial_detector","gliner-pii-detector","last_name"),
                observation("o2","initial_detector","gliner-pii-detector","city"),
                observation("o3","initial_detector","gliner-pii-detector","company_name"),
                observation("o4","regex_builtin","rule-0","first_name"),
            ]},
            "_regex_detection_results":[],
            "_admission_results":{"results":[
                decision("o1","accepted",Some("first_name"),"validator_reclass"),
                decision("o2","fallback_protected",Some("city"),"missing_decision_fallback"),
                decision("o3","rejected",None,"validator_drop"),
                decision("o4","accepted",Some("first_name"),"validator_keep"),
            ]},
            "_reconciled_candidates":{"candidates":[
                {"start_position":0,"end_position":6,"label":"first_name","lineage":[reference("o1"),reference("o4")]}
            ]},
            "completions":[{"prompt":"private prompt","response":"private response"}],
        });
        let final_entities: NemoFinalEntities = serde_json::from_value(json!({"entities":[{
            "id":"first_name_0_6","value":text,"label":"first_name",
            "start_position":0,"end_position":6,"score":0.73,"source":"detector",
        }]}))
        .unwrap();
        let ledger = project(text, &offsets, &trace, &final_entities);
        let rows = ledger.observations().unwrap();
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|row| row.start == 0 && row.end == 7));
        assert_eq!(rows[0].proposed_label, "last_name");
        assert_eq!(rows[0].effective_label.as_deref(), Some("first_name"));
        assert!(rows[0].reason == NemoAdmissionReason::ValidatorReclass);
        assert!(rows[0].arbitration == NemoArbitration::Published);
        assert!(rows[1].arbitration == NemoArbitration::SuppressedByOverlap);
        assert_eq!(rows[1].native_score, Some(0.73));
        assert!(rows[2].arbitration == NemoArbitration::NotAdmitted);
        assert!(rows[3].source == NemoObservationSource::RegexBuiltin);
        assert_eq!(rows[3].source_instance, "rule-0");
        assert!(rows[3].arbitration == NemoArbitration::Published);
        let json = serde_json::to_string(&ledger).unwrap();
        for secret in [text, "private prompt", "private response"] {
            assert!(!json.contains(secret));
        }
        let empty = NemoFinalEntities { entities: vec![] };
        let filtered = project(text, &offsets, &trace, &empty);
        assert!(
            filtered.observations().unwrap()[0].arbitration
                == NemoArbitration::ReconciledButNotPublished
        );
        let mut bad = trace;
        bad["_seed_detection_result"]["observations"][0]["value"] = json!("incorrect");
        assert!(matches!(
            project(text, &offsets, &bad, &final_entities),
            NemoEvidence::Omitted {
                reason: NemoEvidenceOmission::InvalidTrace
            }
        ));
        bad["_seed_detection_result"]["observations"] =
            Value::Array(vec![Value::Null; MAX_ROWS + 1]);
        assert!(matches!(
            project(text, &offsets, &bad, &final_entities),
            NemoEvidence::Omitted {
                reason: NemoEvidenceOmission::RowLimit
            }
        ));
    }
}
