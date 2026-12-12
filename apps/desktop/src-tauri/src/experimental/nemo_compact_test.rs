// Fixed qualification on the two N7/N8 synthetic witnesses. The labels
// below are used after inference, never supplied to the model.
use anonym_core::nemo_runtime::NemoPromptProfile;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

type ExpectedSensitive<'a> = &'a [(&'a str, &'a [&'a str])];

fn compact_metrics(
    report: &nemo_runtime::NemoAnalysis,
    source: &str,
    sensitive: ExpectedSensitive<'_>,
) -> Value {
    let ev = &report.evidence;
    let (mut required, mut decided, mut duplicate, mut unknown) = (0, 0, 0, 0);
    let (mut assessed, mut appropriate, mut inappropriate) = (0, 0, 0);
    let responses = ev["validator_responses"]
        .as_array()
        .expect("validation responses");
    for inventory in ev["_validation_request_inventories"]
        .as_array()
        .expect("validation inventories")
    {
        let entries = inventory["entries"].as_array().expect("validation entries");
        let mut assigned = BTreeMap::new();
        for entry in entries {
            let alias = entry["alias"].as_str().expect("entry alias");
            assigned.insert(alias, (entry, 0, false));
            required += 1;
        }
        for response in responses
            .iter()
            .filter(|r| r["request_id"] == inventory["request_id"])
        {
            for choice in response["decisions"]
                .as_array()
                .expect("validation choices")
            {
                let Some((entry, seen, valid)) =
                    choice["id"].as_str().and_then(|id| assigned.get_mut(id))
                else {
                    unknown += 1;
                    continue;
                };
                *seen += 1;
                let label = match choice["decision"].as_str() {
                    Some("keep") => {
                        *valid = true;
                        entry["label"].as_str()
                    }
                    Some("drop") => {
                        *valid = true;
                        None
                    }
                    Some("reclass") => {
                        let label = choice["proposed_label"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty());
                        *valid = label.is_some();
                        label
                    }
                    _ => None,
                };
                if let Some((_, allowed)) = sensitive
                    .iter()
                    .find(|(value, _)| entry["value"].as_str() == Some(*value))
                {
                    assessed += 1;
                    if label.is_some_and(|l| allowed.contains(&l)) {
                        appropriate += 1;
                    } else {
                        inappropriate += 1;
                    }
                }
            }
        }
        for (_, seen, valid) in assigned.into_values() {
            duplicate += usize::from(seen > 1);
            decided += usize::from(seen == 1 && valid);
        }
    }

    let offsets: Vec<_> = source
        .char_indices()
        .map(|(i, _)| i)
        .chain([source.len()])
        .collect();
    let seeds = ev["_seed_detection_result"]["observations"]
        .as_array()
        .expect("model seeds");
    let regex = ev["_regex_detection_results"]
        .as_array()
        .expect("regex seeds");
    let augmentations = ev["_augmentation_detection_result"]["observations"]
        .as_array()
        .expect("grounded augmentations");
    let (mut grounded_sensitive, mut grounded_sensitive_new) = (0, 0);
    for obs in augmentations {
        let start = obs["start_position"].as_u64().expect("augmentation start") as usize;
        let end = obs["end_position"].as_u64().expect("augmentation end") as usize;
        let value = source
            .get(offsets[start]..offsets[end])
            .expect("exact source span");
        assert!(
            obs["value"].as_str() == Some(value),
            "augmentation did not match source bytes"
        );
        let label = obs["label"].as_str().expect("augmentation label");
        if sensitive
            .iter()
            .any(|(literal, labels)| *literal == value && labels.contains(&label))
        {
            grounded_sensitive += 1;
            // "New" means not already contained in any independent raw span.
            let covers = |seed: &Value| {
                seed["start_position"]
                    .as_u64()
                    .is_some_and(|i| i <= start as u64)
                    && seed["end_position"]
                        .as_u64()
                        .is_some_and(|i| i >= end as u64)
            };
            let independently_covered = seeds.iter().any(covers)
                || regex
                    .iter()
                    .filter_map(|r| r["observations"].as_array())
                    .flatten()
                    .any(covers);
            grounded_sensitive_new += usize::from(!independently_covered);
        }
    }
    json!({
        "required":required, "decided":decided, "missing":required-decided, "unknown":unknown,
        "duplicate":duplicate, "judged_validation":assessed, "appropriate_validation":appropriate,
        "inappropriate_validation":inappropriate, "grounded":augmentations.len(),
        "grounded_sensitive":grounded_sensitive, "grounded_sensitive_new":grounded_sensitive_new,
        "validation_calls":report.validation_calls, "augmentation_calls":report.augmentation_calls,
    })
}

struct CompactEngine<'a> {
    models: NemoModelPaths,
    sensitive: ExpectedSensitive<'a>,
    names: &'a [&'a str],
    qwen3: bool,
    metrics: Option<Value>,
}

impl InferenceEngine for CompactEngine<'_> {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("compact qualification cannot fall back to another detector")
    }

    fn final_nemo_entities(&mut self, source: &str) -> Result<Option<NemoOutput>, InferenceError> {
        let started = Instant::now();
        let profile = if self.qwen3 {
            NemoLlmProfile::qwen3_compact()
        } else {
            NemoLlmProfile {
                prompt_profile: NemoPromptProfile::QwenCompact,
                ..NemoLlmProfile::default()
            }
        };
        let result = nemo_runtime::analyze_with_failure_report(
            source,
            &self.models,
            &profile,
            &AtomicBool::new(false),
            |_| {},
            |reason| {
                eprintln!(
                    "Windows NeMo synthetic qualification: compact_failure_context={reason:?}"
                )
            },
        );
        if let Ok(ref report) = result {
            let mut metrics = compact_metrics(report, source, self.sensitive);
            metrics["elapsed_ms"] = json!(started.elapsed().as_millis());
            if self.qwen3 {
                metrics["mentions"] = mention_stages(report, source, self.names);
            }
            self.metrics = Some(metrics);
        }
        finish_native_analysis(NemoProfile::LegalFr, result)
    }
}

// Synthetic test evidence only: report spans and booleans, never strings or
// raw model completions. A cover means every alphabetic byte of the annotation
// is covered; non-letter joiners are treated as in the longstanding criterion.
fn covered_letters(source: &str, span: ByteSpan, covers: &[ByteSpan]) -> bool {
    source[span.start..span.end]
        .char_indices()
        .filter(|&(_, c)| c.is_alphabetic())
        .all(|(i, c)| {
            covers
                .iter()
                .any(|s| s.start <= span.start + i && span.start + i + c.len_utf8() <= s.end)
        })
}

fn mention_stages(report: &nemo_runtime::NemoAnalysis, source: &str, names: &[&str]) -> Value {
    let offsets: Vec<_> = source
        .char_indices()
        .map(|(i, _)| i)
        .chain([source.len()])
        .collect();
    let spans = |rows: Vec<&Value>| -> Vec<ByteSpan> {
        rows.into_iter()
            .filter_map(|row| {
                Some(ByteSpan {
                    start: *offsets.get(row["start_position"].as_u64()? as usize)?,
                    end: *offsets.get(row["end_position"].as_u64()? as usize)?,
                })
            })
            .collect()
    };
    let rows = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let model_rows = rows(&report.evidence["_seed_detection_result"]["observations"]);
    let inventory_rows: Vec<_> = rows(&report.evidence["_validation_request_inventories"])
        .iter()
        .flat_map(|inv| rows(&inv["entries"]))
        .collect();
    let admitted_rows = rows(&report.evidence["_admitted_candidates"]["candidates"]);
    let augmented_rows = rows(&report.evidence["_augmentation_detection_result"]["observations"]);
    let admitted_aug_rows = rows(&report.evidence["_augmented_candidates"]["candidates"]);
    let reconciled_rows = rows(&report.evidence["_reconciled_candidates"]["candidates"]);
    let finals: Vec<_> = report
        .entities
        .iter()
        .map(|e| ByteSpan {
            start: e.start,
            end: e.end,
        })
        .collect();
    let coverages = [
        ("raw_gliner2", spans(model_rows.iter().collect())),
        (
            "validation_inventory",
            spans(inventory_rows.iter().collect()),
        ),
        ("admitted_initial", spans(admitted_rows.iter().collect())),
        (
            "grounded_augmentation",
            spans(augmented_rows.iter().collect()),
        ),
        (
            "admitted_augmentation",
            spans(admitted_aug_rows.iter().collect()),
        ),
        ("reconciled", spans(reconciled_rows.iter().collect())),
        ("final_nemo", finals),
    ];
    Value::Array(
        names
            .iter()
            .enumerate()
            .map(|(i, literal)| {
                let start = source.find(*literal).expect("fixed synthetic annotation");
                let span = ByteSpan {
                    start,
                    end: start + literal.len(),
                };
                let mut row = json!({"ordinal": i + 1, "start":span.start, "end":span.end});
                for (stage, spans) in &coverages {
                    row[*stage] = json!(covered_letters(source, span, spans));
                }
                row
            })
            .collect(),
    )
}

fn process_usage() -> Option<(u64, u64)> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };
    // These Win32 calls write only into the supplied process accounting structures.
    unsafe {
        let process = GetCurrentProcess();
        let mut creation: FILETIME = std::mem::zeroed();
        let (mut exit, mut kernel, mut user) = (creation, creation, creation);
        let micro = |time: FILETIME| {
            ((u64::from(time.dwHighDateTime) << 32) + u64::from(time.dwLowDateTime)) / 10
        };
        let cpu = (GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) != 0)
            .then(|| micro(kernel) + micro(user))?;
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        (GetProcessMemoryInfo(process, &mut counters, counters.cb) != 0)
            .then_some((cpu, counters.PeakWorkingSetSize as u64))
    }
}

fn run_compact_measured(
    input: &str,
    email: &str,
    amount: &str,
    names: &[&str],
    sensitive: ExpectedSensitive<'_>,
    qwen3: bool,
) -> Value {
    let cpu_before = qwen3.then(|| process_usage().expect("Windows process counters").0);
    let mut result = run_compact(input, email, amount, names, sensitive, qwen3);
    if let Some(before) = cpu_before {
        let (after, peak) = process_usage().expect("Windows process counters");
        result["cpu_ms"] = json!(after.saturating_sub(before) / 1000);
        result["process_peak_working_set_bytes"] = json!(peak);
    }
    result
}

fn run_compact(
    input: &str,
    email: &str,
    amount: &str,
    names: &[&str],
    sensitive: ExpectedSensitive<'_>,
    qwen3: bool,
) -> Value {
    let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
    let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");
    let models = NemoModelPaths {
        tokenizer: graph_dir.join("tokenizer.json"),
        graph_dir,
        ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
        qwen: Some(path(if qwen3 {
            "PSEUDOCRAFT_NEMO_TEST_QWEN3"
        } else {
            "PSEUDOCRAFT_NEMO_TEST_QWEN"
        })),
    };
    let root = require_qualification(tempfile::tempdir(), "temporary directory");
    let db = root.path().join("cases.db");
    let mut store = require_qualification(Store::open_test_native(&db), "native store");
    let case = require_qualification(store.create_case("Synthetic compact Qwen"), "create case");
    let source = root.path().join("synthetic.txt");
    let destination = root.path().join("export.txt");
    require_qualification(fs::write(&source, input), "write source");
    let mut engine = CompactEngine {
        models,
        sensitive,
        names,
        qwen3,
        metrics: None,
    };
    let started = Instant::now();
    let inspection = require_qualification(
        store.txt_inspection(&case.id, &case.active_revision),
        "open inspection",
    );
    let Ok(mut draft) = inspection.inspect_txt(&source, &mut engine) else {
        return json!({"completed":false, "exported":false, "no_write":!destination.exists(),
            "export_records":store.list_exports(&case.id).map(|r| r.len()).ok(),
            "metrics":engine.metrics, "elapsed_ms":started.elapsed().as_millis()});
    };
    let mut result = engine.metrics.expect("compact metrics");
    result["completed"] = json!(true);
    result["exported"] = json!(false);
    macro_rules! stage {
        ($attempt:expr, $name:literal) => {
            match $attempt {
                Ok(value) => value,
                Err(_) => {
                    result["blocked_stage"] = json!($name);
                    result["no_write"] = json!(!destination.exists());
                    return result;
                }
            }
        };
    }

    let known = draft.report().clone();
    let email_start = input.find(email).expect("critical synthetic email");
    let email_span = ByteSpan {
        start: email_start,
        end: email_start + email.len(),
    };
    let email_rule = known
        .entities
        .iter()
        .chain(known.identifier_reviews())
        .any(|d| {
            d.span() == email_span
                && d.category() == Category::Email
                && d.source() == DetectionSource::Rule
        });
    let plan = stage!(
        store.prepare_txt_review(&case.id, &case.active_revision, &mut draft),
        "prepare_review"
    );
    let decisions: Vec<_> = draft
        .report()
        .identifier_reviews()
        .iter()
        .map(|d| {
            if matches!(d.category(), Category::Person | Category::Organization) {
                ReviewDecision::Mask
            } else {
                ReviewDecision::Substitute
            }
        })
        .collect();
    let guards = stage!(
        draft
            .report_mut()
            .resolve_export_review(input.as_bytes(), &plan, &decisions, &known),
        "resolve_review"
    );
    let preview = stage!(
        store.preview_txt(&case.id, &case.active_revision, &mut draft),
        "preview"
    );
    let email_masked = email_rule
        && wrote_replacement(&preview, input, email_span)
        && !preview.text.contains(email);
    let covered: Vec<_> = draft
        .report()
        .entities
        .iter()
        .map(|d| d.span())
        .filter(|s| wrote_replacement(&preview, input, *s))
        .collect();
    let amount_start = input.find(amount).expect("fixed synthetic amount");
    let amount_preserved = preview.text.contains(amount)
        && !covered
            .iter()
            .any(|span| span.start < amount_start + amount.len() && amount_start < span.end);
    let covered_names = names
        .iter()
        .filter(|name| {
            let at = input.find(**name).expect("fixed synthetic annotation");
            name.char_indices()
                .filter(|(_, c)| c.is_alphabetic())
                .all(|(i, c)| {
                    covered
                        .iter()
                        .any(|s| s.start <= at + i && at + i + c.len_utf8() <= s.end)
                })
        })
        .count();
    result["email_masked"] = json!(email_masked);
    result["amount_preserved"] = json!(amount_preserved);
    result["names_checked"] = json!(names.len());
    result["names_covered"] = json!(covered_names);
    if let Some(rows) = result["mentions"].as_array_mut() {
        let mapped: Vec<_> = known
            .entities
            .iter()
            .chain(known.identifier_reviews())
            .map(|d| d.span())
            .collect();
        for row in rows {
            let span = ByteSpan {
                start: row["start"].as_u64().expect("expected start") as usize,
                end: row["end"].as_u64().expect("expected end") as usize,
            };
            row["mapped_candidate_or_review"] = json!(covered_letters(input, span, &mapped));
            row["prepared_preview"] = json!(covered_letters(input, span, &covered));
        }
    }
    result["guard_additions"] = json!(guards);
    if !(email_masked && amount_preserved && covered_names == names.len()) {
        result["blocked_stage"] = json!("synthetic_acceptance_before_write");
        result["no_write"] = json!(!destination.exists());
        return result;
    }

    let record = stage!(
        store.export_txt(&case.id, &case.active_revision, draft, &destination),
        "export"
    );
    result["exported"] = json!(true);
    let written = stage!(fs::read(&destination), "read_export");
    drop(store);
    let reopened = stage!(Store::open_test_native(&db), "reopen_store");
    let revision = stage!(
        reopened.revision(&case.id, &record.revision_id),
        "load_dictionary"
    );
    let written_text = stage!(std::str::from_utf8(&written), "utf8_export");
    let exact = written == preview.text.as_bytes();
    result["preview_exact"] = json!(exact);
    if let Some(rows) = result["mentions"].as_array_mut() {
        for row in rows {
            let covered = exact && row["prepared_preview"] == true;
            row["written_protection_confirmed"] = json!(covered);
        }
    }
    result["restore_exact"] = json!(
        revision
            .dictionary
            .restore(written_text)
            .plain_text
            .as_bytes()
            == input.as_bytes()
    );
    result
}

#[test]
#[ignore = "requires verified GLiNER2 graphs, ONNX Runtime and real Qwen"]
fn native_nemo_qwen_compact_qualification() {
    const SHORT: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../scripts/windows-nemo-e2e/short-source.txt"
    ));
    const FIRST: &[&str] = &["first_name"];
    const LAST: &[&str] = &["last_name"];
    let qwen3 = std::env::var_os("PSEUDOCRAFT_NEMO_TEST_QWEN3").is_some();
    let short = run_compact_measured(
        SHORT,
        "temoin@example.invalid",
        "36,40 euros",
        &["Alice Martin"],
        &[
            ("Alice", FIRST),
            ("Martin", LAST),
            ("temoin@example.invalid", &["email"]),
        ],
        qwen3,
    );
    let long = run_compact_measured(
        TRUNCATED_AUGMENTATION_WITNESS,
        "aicha.lemarrec@example.test",
        "6,40 €",
        &["Aïcha Lemarrec", "Émile de Vauclaire", "Vigie d’Orbe"],
        &[
            ("Aïcha", FIRST),
            ("Lemarrec", LAST),
            ("Émile", FIRST),
            ("Vauclaire", LAST),
            ("de Vauclaire", LAST),
            ("Vigie d’Orbe", &["company_name", "organization_name"]),
            ("aicha.lemarrec@example.test", &["email"]),
        ],
        qwen3,
    );
    let acceptable = |case: &Value| {
        case["completed"] == true
            && case["exported"] == true
            && case["preview_exact"] == true
            && case["restore_exact"] == true
            && case["required"].as_u64().unwrap_or(0) > 0
            && case["validation_calls"].as_u64().unwrap_or(0) > 0
            && case["augmentation_calls"].as_u64().unwrap_or(0) > 0
            && case["missing"] == 0
            && case["unknown"] == 0
            && case["duplicate"] == 0
    };
    let go = acceptable(&short)
        && acceptable(&long)
        && long["grounded_sensitive"].as_u64().unwrap_or(0) > 0;
    println!(
        "native_nemo_qwen_compact_verdict={}",
        json!({"go":go,"short":short,"long":long})
    );
    println!("native_nemo_qwen_compact_qualification: measured both witnesses");
}
