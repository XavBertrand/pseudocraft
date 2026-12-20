//! Headless C11 CPU detector and unchanged post-detector S2 policy.
//! This feature has no LLM dependency and can be verified independently.
use crate::{
    c11_trace::{C11_PROJECTION_EVENT_LIMIT, C11NominalLedger, NominalCollector, NominalWindow},
    inference::direct::initialize_pinned_runtime,
};
use nemo_gliner2_qualification::{
    c11_boundary::BoundaryRuntime,
    infer::EntityMap,
    native::{self, Backend as NemoBackend, NativeResult, NemoProgress, NemoStage},
    prepare::windows_with_width,
};
use std::cell::Cell;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum C11Failure {
    Cancelled,
    InvalidInput,
    OrtInitialization,
    ModelUnavailable,
    CandidateContract,
    OrtExecution,
}

pub(crate) fn analyze(
    source: &str,
    graph_dir: &Path,
    ort_library: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(NemoProgress),
) -> Result<(NativeResult, Option<C11NominalLedger>), C11Failure> {
    let check = || {
        if cancel.load(Ordering::Acquire) {
            Err(C11Failure::Cancelled)
        } else {
            Ok(())
        }
    };
    let event = |stage, completed, total, backend| NemoProgress {
        stage,
        completed,
        total,
        backend,
        retries: 0,
        retry_reason: None,
    };
    check()?;
    if source.is_empty() || source.contains('\0') {
        return Err(C11Failure::InvalidInput);
    }
    progress(event(NemoStage::Preparing, 0, None, None));
    initialize_pinned_runtime(ort_library).map_err(|_| C11Failure::OrtInitialization)?;
    let mut runtime = BoundaryRuntime::from_initialized_path(graph_dir)
        .map_err(|_| C11Failure::ModelUnavailable)?;
    let labels: Vec<String> = serde_json::from_str(include_str!("nemo_s2_labels.json"))
        .map_err(|_| C11Failure::InvalidInput)?;
    let doc = [source.to_owned()];
    let mut selected = None;
    for width in [128, 96, 64, 32] {
        let windows = windows_with_width(&doc, width);
        let mut fits = true;
        for window in &windows {
            check()?;
            let piece = source
                .get(window.byte[0]..window.byte[1])
                .ok_or(C11Failure::InvalidInput)?;
            if !runtime
                .window_fits(piece, &labels)
                .map_err(|_| C11Failure::CandidateContract)?
            {
                fits = false;
                break;
            }
        }
        if fits {
            selected = Some(windows);
            break;
        }
    }
    let Some(windows) = selected else {
        return Err(C11Failure::CandidateContract);
    };
    let total = windows.len();
    let mut raw = EntityMap::new();
    let mut nominal = NominalCollector::new(total);
    for (i, window) in windows.iter().enumerate() {
        check()?;
        progress(event(
            NemoStage::Detection,
            i,
            Some(total),
            Some(NemoBackend::Cpu),
        ));
        let piece = source
            .get(window.byte[0]..window.byte[1])
            .ok_or(C11Failure::InvalidInput)?;
        // C11's native floor for the first experimental arm. S2 still applies
        // its own unchanged label/geometry rules to the complete candidate map.
        for (_, mut item) in runtime
            .extract(piece, &labels, 0.20)
            .map_err(|_| C11Failure::OrtExecution)?
        {
            for b in &mut item.utf8 {
                *b += window.byte[0];
            }
            for c in &mut item.char {
                *c += window.char[0];
            }
            nominal.observe(
                source,
                NominalWindow {
                    ordinal: i,
                    start: window.byte[0],
                    end: window.byte[1],
                },
                &item,
            );
            let key = (item.char, item.label.clone());
            if raw.get(&key).is_none_or(|old| item.score > old.score) {
                raw.insert(key, item);
            }
        }
    }
    check()?;
    let result = finalize_observed(source, &raw, total, &nominal)?;
    check()?;
    Ok(result)
}

fn finalize_observed(
    source: &str,
    raw: &EntityMap,
    windows: usize,
    nominal: &NominalCollector,
) -> Result<(NativeResult, Option<C11NominalLedger>), C11Failure> {
    let ledger = Cell::new(None);
    let result = native::finalize_configured_cpu(source, raw, windows, &|source, evidence| {
        let mut events = Vec::new();
        let mut truncated = false;
        let projected = crate::txt::experimental_s2::project_c11_native_evidence_traced(
            source,
            evidence,
            &mut |event| {
                if events.len() < C11_PROJECTION_EVENT_LIMIT {
                    events.push(event);
                } else {
                    truncated = true;
                }
            },
        )
        .map_err(|_| "S2 source geometry")?;
        let mut current = nominal.finish(&projected);
        current.reconstruction_events = events;
        current.reconstruction_events_truncated = truncated;
        ledger.set(Some(current));
        Ok(projected)
    })
    .map_err(|_| C11Failure::CandidateContract)?;
    Ok((result, ledger.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn nested_c11_candidates_stay_available_without_changing_the_product_plan() {
        use crate::c11_trace::{NominalLabel, NominalProjection};
        use nemo_gliner2_qualification::infer::Entity;
        let source = "Mme Éloane Terval signe.";
        let candidate = |surface: &str, label: &str, score| {
            let start = source.find(surface).unwrap();
            let end = start + surface.len();
            Entity {
                label: label.to_owned(),
                utf8: [start, end],
                char: [
                    source[..start].chars().count(),
                    source[..end].chars().count(),
                ],
                score,
            }
        };
        let items = [
            (1, candidate("Éloane Terval", "person", 0.90)),
            (1, candidate("Éloane Terval", "full_name", 0.83)),
            (0, candidate("Éloane", "first_name", 0.95)),
            (1, candidate("Terval", "last_name", 0.93)),
            (0, candidate("Terval", "last_name", 0.84)),
        ];
        let run = |reverse| {
            let mut raw = EntityMap::new();
            let mut nominal = NominalCollector::new(2);
            for i in 0..items.len() {
                let (idx, item) = &items[if reverse { items.len() - 1 - i } else { i }];
                nominal.observe(
                    source,
                    NominalWindow {
                        ordinal: *idx,
                        start: 0,
                        end: source.len(),
                    },
                    item,
                );
                let key = (item.char, item.label.clone());
                if raw.get(&key).is_none_or(|old| item.score > old.score) {
                    raw.insert(key, item.clone());
                }
            }
            let (with_trace, ledger) = finalize_observed(source, &raw, 2, &nominal).unwrap();
            let baseline = native::finalize_configured_cpu(source, &raw, 2, &|source, evidence| {
                crate::txt::experimental_s2::project_c11_native_evidence(source, evidence)
                    .map_err(|_| "S2 source geometry".into())
            })
            .unwrap();
            assert_eq!(with_trace.evidence, baseline.evidence);
            assert_eq!(
                serde_json::to_value(with_trace.final_entities).unwrap(),
                serde_json::to_value(baseline.final_entities).unwrap()
            );
            ledger.unwrap()
        };
        let ledger = run(false);
        assert_eq!(ledger, run(true));
        assert_eq!(ledger.hypotheses.len(), 4);
        let wire = serde_json::to_value(&ledger).unwrap();
        assert_eq!(
            wire["reconstruction_events"],
            serde_json::json!([{
                "reason": "joined_typed_roles",
                "source_utf8": [[4, 11], [12, 18]],
                "result_utf8": [[4, 18]]
            }])
        );
        assert_eq!(wire["reconstruction_events_truncated"], false);
        assert!(!wire.to_string().contains("Terval"));
        let surname = ledger
            .hypotheses
            .iter()
            .find(|r| r.label == NominalLabel::LastName)
            .unwrap();
        assert_eq!(surname.score, 0.93);
        assert_eq!(surname.observations, 2);
        assert_eq!(surname.best_window.ordinal, 1);
        assert_eq!(
            surname.projection,
            NominalProjection::NoExactNominalProjection
        );
        assert!(
            ledger
                .hypotheses
                .iter()
                .any(|r| r.label == NominalLabel::Person
                    && r.projection == NominalProjection::PersonNameAtSameSpan)
        );
    }

    #[test]
    fn rejects_cancelled_or_invalid_input_before_opening_models() {
        let missing = Path::new("not-a-c11-pack");
        assert_eq!(
            analyze(
                "Texte fictif.",
                missing,
                missing,
                &AtomicBool::new(true),
                |_| panic!("cancelled run reported progress")
            )
            .err(),
            Some(C11Failure::Cancelled)
        );
        assert_eq!(
            analyze(
                "nul\0 interne",
                missing,
                missing,
                &AtomicBool::new(false),
                |_| panic!("invalid input reported progress")
            )
            .err(),
            Some(C11Failure::InvalidInput)
        );
    }
}
