// Fixed qualification on the two N7/N8 synthetic witnesses. The labels
// below are used after inference, never supplied to the model.
use anonym_core::nemo_runtime::NemoPromptProfile;
use anonym_core::txt::{ByteSpan, DetectionSource};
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
    metrics: Option<Value>,
}

impl InferenceEngine for CompactEngine<'_> {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("compact qualification cannot fall back to another detector")
    }

    fn final_nemo_entities(&mut self, source: &str) -> Result<Option<NemoOutput>, InferenceError> {
        let started = Instant::now();
        let profile = NemoLlmProfile {
            prompt_profile: NemoPromptProfile::QwenCompact,
            ..NemoLlmProfile::default()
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
            self.metrics = Some(metrics);
        }
        finish_native_analysis(NemoProfile::LegalFr, result)
    }
}

fn run_compact(
    input: &str,
    email: &str,
    amount: &str,
    names: &[&str],
    sensitive: ExpectedSensitive<'_>,
) -> Value {
    let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
    let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");
    let models = NemoModelPaths {
        tokenizer: graph_dir.join("tokenizer.json"),
        graph_dir,
        ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
        qwen: path("PSEUDOCRAFT_NEMO_TEST_QWEN"),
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
    result["preview_exact"] = json!(written == preview.text.as_bytes());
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
    let short = run_compact(
        SHORT,
        "temoin@example.invalid",
        "36,40 euros",
        &["Alice Martin"],
        &[
            ("Alice", FIRST),
            ("Martin", LAST),
            ("temoin@example.invalid", &["email"]),
        ],
    );
    let long = run_compact(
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
