//! Headless C11 CPU detector and unchanged post-detector S2 policy.
//! This feature has no LLM dependency and can be verified independently.
use crate::{
    c11_trace::{
        C11_PROJECTION_EVENT_LIMIT, C11NominalLedger, NominalCollector, NominalProjectionCensus,
        NominalWindow, NominalWindowCardinality,
    },
    inference::{
        direct::initialize_pinned_runtime,
        nominal_evidence::{NominalEvidence, NominalHypothesis, NominalRole},
    },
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

pub(crate) const C11_OBSERVATION_FLOOR: f32 = 0.20;

type C11Result = (NativeResult, NominalEvidence, Option<C11NominalLedger>);

#[cfg(any(test, feature = "nemo-runtime"))]
pub(crate) fn analyze(
    source: &str,
    graph_dir: &Path,
    ort_library: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(NemoProgress),
) -> Result<C11Result, C11Failure> {
    let (raw, nominal, total) =
        observe_decoded(source, graph_dir, ort_library, cancel, &mut progress)?;
    let result = finalize_observed(source, &raw, total, Some(&nominal))?;
    check_cancel(cancel)?;
    Ok(result)
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), C11Failure> {
    if cancel.load(Ordering::Acquire) {
        Err(C11Failure::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) fn observe_decoded(
    source: &str,
    graph_dir: &Path,
    ort_library: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(NemoProgress),
) -> Result<(EntityMap, NominalCollector, usize), C11Failure> {
    let event = |stage, completed, total, backend| NemoProgress {
        stage,
        completed,
        total,
        backend,
        retries: 0,
        retry_reason: None,
    };
    check_cancel(cancel)?;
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
            check_cancel(cancel)?;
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
        check_cancel(cancel)?;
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
            .extract(piece, &labels, C11_OBSERVATION_FLOOR)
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
    check_cancel(cancel)?;
    Ok((raw, nominal, total))
}

pub(crate) fn finalize_observed(
    source: &str,
    raw: &EntityMap,
    windows: usize,
    nominal: Option<&NominalCollector>,
) -> Result<C11Result, C11Failure> {
    // The full geometry-deduplicated input is available here, before either
    // projection or the optional diagnostic ledger. Do not recover it from
    // the capped audit rows or from the already deduplicated S2 output.
    let functional = NominalEvidence::from_source(
        source,
        raw.values().filter_map(|row| {
            Some(NominalHypothesis {
                start: row.utf8[0],
                end: row.utf8[1],
                role: NominalRole::parse(&row.label)?,
                score: row.score,
            })
        }),
    )
    .ok_or(C11Failure::CandidateContract)?;
    let ledger = Cell::new(None);
    let result = native::finalize_configured_cpu(source, raw, windows, &|source, evidence| {
        let mut events = Vec::new();
        let mut truncated = false;
        let projected = crate::txt::experimental_s2::project_c11_native_evidence_traced(
            source,
            evidence,
            &mut |event| {
                if nominal.is_none() {
                    return;
                }
                if events.len() < C11_PROJECTION_EVENT_LIMIT {
                    events.push(event);
                } else {
                    truncated = true;
                }
            },
        )
        .map_err(|_| "S2 source geometry")?;
        if let Some(nominal) = nominal {
            let mut current = nominal.finish(&projected);
            let mut census = NominalProjectionCensus::from_projection(&functional, &projected);
            census.native_window_cardinality = Some(NominalWindowCardinality {
                emitted_nominal_rows_before_cross_window_coalescing: current.observations,
                invalid_nominal_rows: current.invalid_observations,
                repeated_exact_role_range_across_windows: if current.invalid_observations == 0 {
                    current
                        .observations
                        .checked_sub(census.unique_native_hypotheses)
                } else {
                    None
                },
            });
            current.projection_census = Some(census);
            current.reconstruction_events = events;
            current.reconstruction_events_truncated = truncated;
            ledger.set(Some(current));
        }
        Ok(projected)
    })
    .map_err(|_| C11Failure::CandidateContract)?;
    Ok((result, functional, ledger.into_inner()))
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
        let run = |reverse, limit| {
            let mut raw = EntityMap::new();
            let mut nominal = NominalCollector::new(2);
            nominal.test_row_limit(limit);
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
            let (with_trace, functional, ledger) =
                finalize_observed(source, &raw, 2, Some(&nominal)).unwrap();
            let (without_trace, without_diagnostic_pool, no_ledger) =
                finalize_observed(source, &raw, 2, None).unwrap();
            assert!(no_ledger.is_none());
            assert!(functional == without_diagnostic_pool);
            assert_eq!(functional.observations().len(), 4);
            let name = candidate("Éloane Terval", "person", 0.90);
            assert_eq!(functional.roles_at(name.utf8[0], name.utf8[1]).len(), 2);
            let surname = candidate("Terval", "last_name", 0.93);
            assert_eq!(
                functional.roles_at(surname.utf8[0], surname.utf8[1])[0].score,
                0.93
            );
            assert_eq!(with_trace.evidence, without_trace.evidence);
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
        let ledger = run(false, 20);
        assert_eq!(ledger, run(true, 20));
        let truncated = run(false, 1);
        assert!(truncated.row_limit_reached);
        assert_eq!(truncated.hypotheses.len(), 1);
        assert_eq!(ledger.projection_census, truncated.projection_census);
        assert_eq!(ledger.hypotheses.len(), 4);
        let census = ledger.projection_census.as_ref().unwrap();
        assert_eq!(census.unique_native_hypotheses, 4);
        let cardinality = census.native_window_cardinality.as_ref().unwrap();
        assert_eq!(
            cardinality.emitted_nominal_rows_before_cross_window_coalescing,
            5
        );
        assert_eq!(
            cardinality.repeated_exact_role_range_across_windows,
            Some(1)
        );
        assert_eq!(cardinality.invalid_nominal_rows, 0);
        assert_eq!(census.same_range_person_alias, 2);
        assert_eq!(census.absorbed_component_in_full_range, 2);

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

#[cfg(all(test, feature = "nemo-replay", feature = "identity-diagnostics"))]
#[path = "nemo_c11_synthetic_bench.rs"]
mod synthetic_bench;
