//! CP3/CP4 paired diagnostics. Inputs must be used locally; only counts leave stdout.
#[cfg(all(feature = "lexical-components-v1", feature = "nemo-replay"))]
fn run() -> Result<(), &'static str> {
    use anonym_core::{
        nemo_replay::{
            ProductPhase,
            c11_archive::{replay_c11_before_s2, replay_c11_lexical_before_s2},
        },
        txt::{
            Category, ReviewDecision, TxtError, TxtSession,
            lexical_components::{ComponentClass, plan, prepare_export, qualify},
        },
    };
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    let mut args = std::env::args_os().skip(1);
    let source = std::path::PathBuf::from(args.next().ok_or("source missing")?);
    let reference =
        std::path::PathBuf::from(args.next().ok_or("reference missing")?).join("acquisition");
    let mut trial = false;
    let mut private_path = None;
    while let Some(arg) = args.next() {
        if arg == "--essai-technique" && !trial {
            trial = true;
        } else if arg == "--audit-local" && private_path.is_none() {
            private_path = Some(std::path::PathBuf::from(
                args.next().ok_or("audit path missing")?,
            ));
        } else {
            return Err("unexpected argument");
        }
    }
    fn read(path: &std::path::Path, limit: u64) -> Result<Vec<u8>, &'static str> {
        if std::fs::metadata(path).map_err(|_| "input missing")?.len() > limit {
            return Err("input too large");
        }
        std::fs::read(path).map_err(|_| "input unreadable")
    }
    let input = read(&source, 16 << 20)?;
    let bytes = read(&reference.join("capture.json"), 64 << 20)?;
    let seal: Value =
        serde_json::from_slice(&read(&reference.join("capture.provenance.json"), 16384)?)
            .map_err(|_| "invalid seal")?;
    let marker: Value =
        serde_json::from_slice(&read(&reference.join(".c11-capture.started"), 16384)?)
            .map_err(|_| "invalid marker")?;
    let sha = |v: &[u8]| format!("{:x}", Sha256::digest(v));
    let hex = |field: &str, len| {
        seal[field].as_str().is_some_and(|s| {
            s.len() == len && s.bytes().all(|c| matches!(c,b'0'..=b'9'|b'a'..=b'f'))
        })
    };
    if seal["schema"] != 1
        || marker["schema"] != 1
        || seal["c11_profile"] != "c11_experimental_s2_cpu_fp32"
        || seal["source_sha256"] != sha(&input)
        || seal["capture_sha256"] != sha(&bytes)
        || seal["capture_bytes"] != bytes.len()
        || seal["labels_sha256"] != sha(include_bytes!("../src/nemo_s2_labels.json"))
        || !hex("capture_build_sha", 40)
        || !hex("capture_executable_sha256", 64)
        || !hex("model_manifest_sha256", 64)
        || !hex("ort_sha256", 64)
        || [
            "capture_build_sha",
            "source_sha256",
            "model_manifest_sha256",
            "ort_sha256",
        ]
        .iter()
        .any(|k| seal[k] != marker[k])
    {
        return Err("seal does not bind source, capture, configuration and one-shot marker");
    }
    let session = TxtSession::with_seed([42; 32]);
    let tick = std::time::Instant::now();
    let ProductPhase::Ready { report, review } =
        replay_c11_before_s2(&input, &bytes, &session, &[]).map_err(|_| "A replay error")?
    else {
        return Err("A blocked before review");
    };
    let a_us = tick.elapsed().as_micros();
    let tick = std::time::Instant::now();
    let b = replay_c11_lexical_before_s2(&input, &bytes, &session, &[])
        .map_err(|_| "B blocked before review")?;
    let q = qualify(&input, &b).map_err(|_| "B qualification error")?;
    let p = plan(&input, &b).map_err(|_| "B plan error")?;
    let b_us = tick.elapsed().as_micros();
    let nominal = |r: &anonym_core::txt::DetectionReport| {
        r.identifier_reviews()
            .iter()
            .filter(|v| v.category() == Category::Person)
            .count()
    };
    let b_non_nominal = b.identifier_reviews().len() - nominal(&b);
    let (review_nature_audit, private) =
        anonym_core::txt::lexical_components::nature_audit(&input, &b)
            .map_err(|_| "exhaustive local review audit failed")?;
    if let Some(path) = private_path {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
            .open(path)
            .map_err(|_| "private audit file exists or cannot be opened")?;
        serde_json::to_writer_pretty(file, &private).map_err(|_| "cannot write private audit")?;
    }
    let scope_kind = p
        .residual
        .iter()
        .map(|r| (r.span, r.kind))
        .collect::<std::collections::BTreeMap<_, _>>();
    let lexical_scopes = p
        .review_scopes
        .iter()
        .filter(|scope| {
            scope.iter().all(|span| {
                scope_kind.get(span)
                    == Some(&anonym_core::txt::lexical_components::LexicalKind::ReviewNature)
            })
        })
        .count();
    let mut a_trial = Value::Null;
    let mut b_trial = Value::Null;
    if trial {
        fn details(
            session: &mut TxtSession,
            input: &[u8],
            report: anonym_core::txt::DetectionReport,
            actions: usize,
        ) -> Value {
            let (_, guard) = report.guard_additions();
            let start = std::time::Instant::now();
            let make = match session.rewrite(input, report) {
                Ok(out) => {
                    let restored = TxtSession::from_snapshot(session.snapshot())
                        .ok()
                        .zip(std::str::from_utf8(&out.bytes).ok())
                        .is_some_and(|(reader, text)| {
                            reader.restore(text).plain_text.as_bytes() == input
                        });
                    json!({"status":"export_in_memory","restored_exact":restored,"replacement_spans":out.replacement_spans().len()})
                }
                Err(TxtError::ReviewRequired) => json!({"status":"review_required"}),
                Err(TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive) => {
                    json!({"status":"coverage_guard"})
                }
                Err(
                    TxtError::IdentityConflict
                    | TxtError::PseudonymCollision
                    | TxtError::PseudonymExhausted,
                ) => json!({"status":"alias_conflict"}),
                Err(_) => json!({"status":"other_technical_failure"}),
            };
            json!({"outcome":make,"rust_decisions_applied":actions,"guard_additions":guard,
                "rewrite_us":start.elapsed().as_micros(),"human_gestures":null})
        }
        let mut a_session = TxtSession::with_seed([42; 32]);
        let mut known = (*report).clone();
        let a_actions = vec![ReviewDecision::Automatic; review.pending.len()];
        a_trial = match known.resolve_export_review(&input, &review, &a_actions, &report) {
            Ok(_) => details(&mut a_session, &input, known, a_actions.len()),
            Err(_) => json!({"outcome":{"status":"guard_blocked"},"rust_decisions_applied":null}),
        };
        let mut b_session = TxtSession::with_seed([42; 32]);
        let decisions = vec![ReviewDecision::Automatic; b_non_nominal];
        b_trial = match prepare_export(&b_session, &input, &b, &[], &decisions) {
            Ok(staged) => details(&mut b_session, &input, staged, decisions.len()),
            Err(TxtError::ReviewRequired) => {
                json!({"outcome":{"status":"review_required"},"rust_decisions_applied":null})
            }
            Err(TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive) => {
                json!({"outcome":{"status":"coverage_guard"},"rust_decisions_applied":null})
            }
            Err(_) => {
                json!({"outcome":{"status":"guard_or_technical_block"},"rust_decisions_applied":null})
            }
        };
    }
    println!(
        "{}",
        json!({
            "schema":1,"measurement":if trial {"CP4_neutral_technical_trial_not_a_human_workflow"}else{"CP3_plan_only_not_an_export_or_human_workflow"},
            "source_bytes":input.len(),"capture_c11_windows":serde_json::from_slice::<Value>(&bytes).ok().and_then(|v|v["window_count"].as_u64()),
            "native_nominal_observations":b.c11_functional_nominal().observations().len(),
            "a":{"automatic_rows":review.proposed.iter().filter(|p|p.pseudonym.is_some()).count(),
                 "review_lines":review.pending.len(),"person_lines":nominal(&report),"elapsed_us":a_us},
            "b":{"qualified_dispositions":q.counts(),"lexical_keys":p.keys.len(),
                 "given":p.keys.iter().filter(|k|k.class==ComponentClass::Given).count(),
                 "surname":p.keys.iter().filter(|k|k.class==ComponentClass::Surname).count(),
                 "mixed":p.keys.iter().filter(|k|k.class==ComponentClass::Mixed).count(),
                 "nominal_qualified_occurrences":p.occurrences.len(),
                 "propagated_occurrences":p.occurrences.iter().filter(|o|o.propagated).count(),
                 "unresolved_nominal_spans":p.residual.len(),"proposed_review_scopes":p.review_scopes.len(),
                 "lexical_confirmation_scopes":lexical_scopes,
                 "boundary_or_critical_scopes":p.review_scopes.len()-lexical_scopes,
                 "inherited_non_person_review_lines":b_non_nominal,
                 "review_nature_audit":review_nature_audit,
                 "new_contextual_proofs":cfg!(feature="lexical-review-cp4-v2"),
                 "new_generic_certificates":p.certified_generic.len(),
                 "elapsed_us":b_us},
            "a_trial":a_trial,"b_trial":b_trial,"b_human_actions_measured":null,"inferences":0
        })
    );
    Ok(())
}
#[cfg(all(feature = "lexical-components-v1", feature = "nemo-replay"))]
fn main() {
    if let Err(message) = run() {
        eprintln!("{message}");
        std::process::exit(2);
    }
}
#[cfg(not(all(feature = "lexical-components-v1", feature = "nemo-replay")))]
fn main() {
    eprintln!("features lexical-components-v1,nemo-replay required");
    std::process::exit(2);
}
