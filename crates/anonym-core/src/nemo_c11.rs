//! Headless C11 CPU detector and unchanged post-detector S2 policy.
//! This feature has no LLM dependency and can be verified independently.
use crate::{
    c11_trace::{
        C11_PROJECTION_EVENT_LIMIT, C11NominalLedger, C11Timings, NominalCollector,
        NominalProjectionCensus, NominalWindow, NominalWindowCardinality,
    },
    inference::{
        direct::initialize_pinned_runtime,
        nominal_evidence::{NominalEvidence, NominalHypothesis, NominalRole},
    },
};
use nemo_gliner2_qualification::{
    c11_boundary::BoundaryRuntime,
    infer::{Entity, EntityMap},
    native::{self, Backend as NemoBackend, NativeResult, NemoProgress, NemoStage},
    prepare::{Window, windows_with_width},
};
use std::cell::Cell;
use std::{
    ops::ControlFlow,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

#[path = "nemo_c11_parallel.rs"]
mod parallel;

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

/// Each window is read a second time with these labels alone: the model finds
/// with them companies it misses among the whole list. Only the companies of
/// that reading are kept: its other proposals hid common words and raised
/// useless questions. All eight labels are still asked, as with fewer the
/// model finds fewer companies.
const SHORT_LABELS: [&str; 8] = [
    "person",
    "organization_name",
    "email",
    "phone_number",
    "address",
    "date_of_birth",
    "iban",
    "employee_id",
];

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
        observe_decoded(source, graph_dir, ort_library, cancel, None, &mut progress)?;
    let started = Instant::now();
    let mut result = finalize_observed(source, &raw, total, Some(&nominal))?;
    if let Some(ledger) = &mut result.2 {
        ledger.timings = Some(C11Timings {
            s2_ms: milliseconds(started),
            ..nominal.timings
        });
    }
    check_cancel(cancel)?;
    Ok(result)
}

fn milliseconds(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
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
    threads: Option<usize>,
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
    let started = Instant::now();
    initialize_pinned_runtime(ort_library).map_err(|_| C11Failure::OrtInitialization)?;
    let runtime = BoundaryRuntime::from_initialized_path(graph_dir)
        .map_err(|_| C11Failure::ModelUnavailable)?;
    let labels: Vec<String> = serde_json::from_str(include_str!("nemo_s2_labels.json"))
        .map_err(|_| C11Failure::InvalidInput)?;
    let mut timings = C11Timings {
        model_load_ms: milliseconds(started),
        ..Default::default()
    };
    let started = Instant::now();
    let doc = [source.to_owned()];
    let available = parallel::available();
    let mut selected = None;
    for width in [128, 96, 64, 32] {
        let windows = windows_with_width(&doc, width);
        let mut fits = true;
        parallel::in_order(
            windows.len(),
            parallel::thread_count(threads, available, windows.len()),
            cancel,
            |i| {
                runtime
                    .window_fits(piece(source, &windows[i])?, &labels)
                    .map_err(|_| C11Failure::CandidateContract)
            },
            |_| {},
            |_, window_fits| {
                if window_fits {
                    ControlFlow::Continue(())
                } else {
                    fits = false;
                    ControlFlow::Break(())
                }
            },
        )?;
        if fits {
            selected = Some(windows);
            break;
        }
    }
    let Some(windows) = selected else {
        return Err(C11Failure::CandidateContract);
    };
    let total = windows.len();
    timings.window_check_ms = milliseconds(started);
    timings.windows = total;
    timings.threads = parallel::thread_count(threads, available, total);
    let started = Instant::now();
    let short: Vec<String> = SHORT_LABELS.map(String::from).into();
    let (raw, mut nominal) = observe_windows(
        source,
        &windows,
        timings.threads,
        cancel,
        |done| {
            progress(event(
                NemoStage::Detection,
                done,
                Some(total),
                Some(NemoBackend::Cpu),
            ));
        },
        // C11's native floor for the first experimental arm. S2 still applies
        // its own unchanged label/geometry rules to the complete candidate map.
        |_, piece| {
            let read = |labels: &[String]| {
                runtime
                    .extract(piece, labels, C11_OBSERVATION_FLOOR)
                    .map_err(|_| C11Failure::OrtExecution)
            };
            let all = read(&labels)?;
            check_cancel(cancel)?;
            Ok((all, read(&short)?))
        },
    )?;
    timings.inference_ms = milliseconds(started);
    nominal.timings = timings;
    Ok((raw, nominal, total))
}

fn piece<'a>(source: &'a str, window: &Window) -> Result<&'a str, C11Failure> {
    source
        .get(window.byte[0]..window.byte[1])
        .ok_or(C11Failure::InvalidInput)
}

/// Extract every window and merge in window order: ties keep the first window.
fn observe_windows(
    source: &str,
    windows: &[Window],
    threads: usize,
    cancel: &AtomicBool,
    mut completed: impl FnMut(usize),
    // What the whole list finds in a window, and what the short one does.
    extract: impl Fn(usize, &str) -> Result<(EntityMap, EntityMap), C11Failure> + Sync,
) -> Result<(EntityMap, NominalCollector), C11Failure> {
    let total = windows.len();
    let mut raw = EntityMap::new();
    let mut nominal = NominalCollector::new(total);
    let mut added = Vec::new();
    completed(0);
    parallel::in_order(
        total,
        threads,
        cancel,
        |i| extract(i, piece(source, &windows[i])?),
        completed,
        |i, (found, more): (EntityMap, EntityMap)| {
            let window = &windows[i];
            let place = |mut item: Entity| {
                for b in &mut item.utf8 {
                    *b += window.byte[0];
                }
                for c in &mut item.char {
                    *c += window.char[0];
                }
                item
            };
            for item in found.into_values().map(place) {
                nominal.observe(source, nominal_window(i, window), &item);
                keep_best(&mut raw, item);
            }
            added.extend(
                more.into_values()
                    .filter(|item| item.label == "organization_name")
                    .map(|item| (i, place(item))),
            );
            ControlFlow::Continue(())
        },
    )?;
    add_uncovered(source, windows, &mut raw, &mut nominal, added);
    Ok((raw, nominal))
}

fn nominal_window(ordinal: usize, window: &Window) -> NominalWindow {
    NominalWindow {
        ordinal,
        start: window.byte[0],
        end: window.byte[1],
    }
}

fn keep_best(raw: &mut EntityMap, item: Entity) {
    let key = (item.char, item.label.clone());
    if raw.get(&key).is_none_or(|old| item.score > old.score) {
        raw.insert(key, item);
    }
}

/// The reading with the whole list stands. The short one only adds the
/// companies which overlap none of it, its best proposals first.
fn add_uncovered(
    source: &str,
    windows: &[Window],
    raw: &mut EntityMap,
    nominal: &mut NominalCollector,
    mut added: Vec<(usize, Entity)>,
) {
    added.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
    for (i, item) in added {
        let covered = raw.values().any(|old| {
            old.label == item.label && old.utf8[0] < item.utf8[1] && item.utf8[0] < old.utf8[1]
        });
        if !covered {
            nominal.observe(source, nominal_window(i, &windows[i]), &item);
            keep_best(raw, item);
        }
    }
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

    /// A fake engine: every window reports its own first word, and a word the
    /// next window reports too, at the same score.
    type Readings = (EntityMap, EntityMap);

    fn fake(windows: &[Window], i: usize, piece: &str) -> Result<Readings, C11Failure> {
        use nemo_gliner2_qualification::infer::Entity;
        // Later windows finish first.
        std::thread::sleep(std::time::Duration::from_millis(
            ((windows.len() - i) * 7 % 11) as u64,
        ));
        let mut found = EntityMap::new();
        let shared = windows
            .get(i + 1)
            .map(|next| next.byte[0] - windows[i].byte[0]);
        for start in [Some(0), shared].into_iter().flatten() {
            let end = start + piece[start..].find(' ').unwrap_or(piece.len() - start);
            let char = [piece[..start].chars().count(), piece[..end].chars().count()];
            found.insert(
                (char, "last_name".to_owned()),
                Entity {
                    label: "last_name".to_owned(),
                    utf8: [start, end],
                    char,
                    score: 0.5,
                },
            );
        }
        // The short reading finds the same ranges under another label.
        let short = found
            .iter()
            .map(|(&(char, _), e)| {
                let mut e = e.clone();
                e.label = "person".to_owned();
                ((char, e.label.clone()), e)
            })
            .collect();
        Ok((found, short))
    }

    #[test]
    fn the_short_reading_only_adds_the_companies_the_whole_list_left() {
        let text = "Bertin SARL Orbe et Meral".to_owned();
        let windows = windows_with_width(std::slice::from_ref(&text), 128);
        let entry = |label: &str, start: usize, end: usize, score: f32| {
            use nemo_gliner2_qualification::infer::Entity;
            let entity = Entity {
                label: label.to_owned(),
                utf8: [start, end],
                char: [start, end],
                score,
            };
            (([start, end], label.to_owned()), entity)
        };
        let all = EntityMap::from([entry("organization_name", 7, 17, 0.3)]);
        let short = EntityMap::from([
            // Inside the company of the whole list: left out, whatever its
            // score.
            entry("organization_name", 12, 17, 0.9),
            // A company apart from it: added.
            entry("organization_name", 20, 25, 0.5),
            // Two companies of the short reading which overlap: the best one.
            entry("organization_name", 0, 6, 0.8),
            entry("organization_name", 0, 11, 0.6),
            // Anything but a company: left out, even apart.
            entry("person", 0, 6, 0.99),
            entry("address", 18, 19, 0.99),
        ]);
        let (raw, _) = observe_windows(
            &text,
            &windows,
            1,
            &AtomicBool::new(false),
            |_| {},
            |_, _| Ok((all.clone(), short.clone())),
        )
        .unwrap();
        let found: Vec<_> = raw.values().map(|e| (e.label.as_str(), e.utf8)).collect();
        assert_eq!(
            found,
            [
                ("organization_name", [0, 6]),
                ("organization_name", [7, 17]),
                ("organization_name", [20, 25]),
            ]
        );
    }

    fn long_text() -> String {
        (0..900).map(|i| format!("Quermel{i} signe. ")).collect()
    }

    #[test]
    fn the_merged_observations_do_not_depend_on_the_thread_count() {
        let text = long_text();
        let windows = windows_with_width(std::slice::from_ref(&text), 128);
        assert!(windows.len() > 16);
        let run = |threads| {
            let mut seen = Vec::new();
            let (raw, nominal) = observe_windows(
                &text,
                &windows,
                threads,
                &AtomicBool::new(false),
                |done| seen.push(done),
                |i, piece| fake(&windows, i, piece),
            )
            .unwrap();
            assert_eq!(seen, (0..=windows.len()).collect::<Vec<_>>());
            let rows: Vec<_> = raw
                .into_iter()
                .map(|(key, e)| (key, e.utf8, e.score.to_bits()))
                .collect();
            // The ledger keeps the first and best window of every hypothesis.
            (rows, nominal.finish(&EntityMap::new()))
        };
        let one = run(1);
        assert_eq!(one, run(2));
        assert_eq!(one, run(8));
    }

    #[test]
    fn cancellation_error_or_panic_in_one_window_returns_nothing() {
        let text = long_text();
        let windows = windows_with_width(std::slice::from_ref(&text), 128);
        for threads in [1, 2, 8] {
            let run = |cancel_after: Option<usize>, broken: Option<(usize, bool)>| {
                let cancel = AtomicBool::new(false);
                let mut last = 0;
                let result = observe_windows(
                    &text,
                    &windows,
                    threads,
                    &cancel,
                    |done| {
                        assert!(done >= last, "progress went back");
                        last = done;
                        if cancel_after == Some(done) {
                            cancel.store(true, Ordering::Release);
                        }
                    },
                    |i, piece| match broken {
                        Some((at, true)) if at == i => panic!("synthetic window panic"),
                        Some((at, false)) if at == i => Err(C11Failure::OrtExecution),
                        _ => fake(&windows, i, piece),
                    },
                );
                result.err()
            };
            assert_eq!(run(Some(3), None), Some(C11Failure::Cancelled));
            assert_eq!(run(Some(windows.len()), None), Some(C11Failure::Cancelled));
            for panics in [false, true] {
                for at in [0, windows.len() / 2, windows.len() - 1] {
                    assert_eq!(
                        run(None, Some((at, panics))),
                        Some(C11Failure::OrtExecution)
                    );
                }
            }
        }
    }

    #[test]
    fn results_are_merged_in_window_order_however_they_finish() {
        let (mut merged, count) = (Vec::new(), 24);
        parallel::in_order(
            count,
            8,
            &AtomicBool::new(false),
            |i| {
                std::thread::sleep(std::time::Duration::from_millis(
                    ((count - i) % 8) as u64 * 3,
                ));
                Ok(i)
            },
            |_| {},
            |i, value| {
                assert_eq!(i, value);
                merged.push(value);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(merged, (0..count).collect::<Vec<_>>());
    }

    #[test]
    fn a_window_that_does_not_fit_wins_over_a_later_failure() {
        let mut seen = Vec::new();
        parallel::in_order(
            40,
            8,
            &AtomicBool::new(false),
            |i| match i {
                5 => Ok(false),
                6.. => Err(C11Failure::CandidateContract),
                _ => Ok(true),
            },
            |_| {},
            |i, fits| {
                seen.push(i);
                if fits {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            },
        )
        .unwrap();
        assert_eq!(seen, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn half_the_processors_at_most_eight_and_never_more_than_the_windows() {
        let count = parallel::thread_count;
        assert_eq!(count(None, 20, 122), 8);
        assert_eq!(count(None, 6, 122), 3);
        assert_eq!(count(None, 1, 122), 1);
        assert_eq!(count(None, 20, 3), 3);
        assert_eq!(count(None, 20, 0), 1);
        assert_eq!(count(Some(1), 20, 122), 1);
        assert_eq!(count(Some(12), 20, 122), 12);
    }

    /// Real pinned model: one thread against several, on an invented text.
    /// Run with `scripts/test-desktop-from-wsl.sh --package anonym-core
    /// --features nemo-c11 --ignored real_model`.
    #[test]
    #[ignore = "needs the local C11 pack and onnxruntime.dll"]
    fn one_and_several_threads_agree_bit_for_bit_with_the_real_model() {
        use std::path::PathBuf;
        let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let graph = variable("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR").unwrap_or_else(|| {
            variable("USERPROFILE")
                .or_else(|| variable("HOME"))
                .expect("a home directory")
                .join(".pseudocraft")
                .join("models")
                .join("gliner25-c11")
                .join("v1")
        });
        let ort = variable("PSEUDOCRAFT_NEMO_TEST_ORT_DLL")
            .expect("set PSEUDOCRAFT_NEMO_TEST_ORT_DLL to assets\\onnxruntime.dll");
        let text: String = (0..220)
            .map(|i| {
                format!(
                    "Article {i}. Mme Solène Quermel, domiciliée 12 allée des Fougères à Valbrume, \
                     écrit à M. Gaspard Vernet. Téléphone 09.12.34.56.78, courriel \
                     solene.quermel@exemple.invalid. La société Azuline Services facture {i} euros.\n"
                )
            })
            .collect();
        let run = |threads: Option<usize>| {
            let started = std::time::Instant::now();
            let (raw, nominal, windows) = observe_decoded(
                &text,
                &graph,
                &ort,
                &AtomicBool::new(false),
                threads,
                |_| {},
            )
            .unwrap();
            println!(
                "C11 windows={windows} threads={} seconds={:.1}",
                parallel::thread_count(threads, parallel::available(), windows),
                started.elapsed().as_secs_f32()
            );
            let rows: Vec<_> = raw
                .into_iter()
                .map(|(key, e)| (key, e.utf8, e.score.to_bits()))
                .collect();
            (rows, nominal.finish(&EntityMap::new()))
        };
        let result = analyze(&text, &graph, &ort, &AtomicBool::new(false), |_| {}).unwrap();
        let timings = result
            .2
            .and_then(|ledger| ledger.timings)
            .expect("stage durations");
        println!("C11 {}", serde_json::to_string(&timings).unwrap());
        let one = run(Some(1));
        assert!(!one.0.is_empty());
        for threads in [None, Some(2), Some(8)] {
            let several = run(threads);
            assert!(
                one.0 == several.0,
                "observations differ with {threads:?} threads"
            );
            assert!(
                one.1 == several.1,
                "nominal ledger differs with {threads:?} threads"
            );
        }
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
