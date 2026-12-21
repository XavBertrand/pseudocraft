use anonym_core::txt::{ByteSpan, DetectionReport, DetectionSource, NemoDisposition};
use anonym_service::TxtPreview;

fn require_qualification<T, E>(result: Result<T, E>, phase: &str) -> T {
    result.unwrap_or_else(|_| panic!("native NeMo short qualification failed at {phase}"))
}

#[derive(Clone, Copy)]
enum PlannedRoute {
    Automatic { has_proposed_alias: bool },
    ExplicitReview,
}

fn genuine_nemo_span(known: &DetectionReport, span: ByteSpan, category: Category) -> bool {
    known
        .entities
        .iter()
        .chain(known.identifier_reviews())
        .any(|item| {
            item.source() == DetectionSource::Nemo
                && item.span() == span
                && item.category() == category
        })
}

fn wrote_replacement(preview: &TxtPreview, input: &str, span: ByteSpan) -> bool {
    let Some(literal) = input.get(span.start..span.end) else {
        return false;
    };
    preview
        .rendered_replacement(span)
        .is_some_and(|replacement| replacement != literal)
}

#[test]
#[ignore = "requires verified GLiNER2 graphs, ONNX Runtime and real Qwen"]
fn native_nemo_export_restores_exactly() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
    let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");
    let models = NemoModelPaths {
        tokenizer: graph_dir.join("tokenizer.json"),
        graph_dir,
        ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
        qwen: Some(path("PSEUDOCRAFT_NEMO_TEST_QWEN")),
    };
    let root = require_qualification(tempfile::tempdir(), "temporary directory");
    let db = root.path().join("cases.db");
    let mut store = require_qualification(Store::open_test_native(&db), "open native storage");
    let case = require_qualification(
        store.create_case("Synthetic NeMo qualification"),
        "create case",
    );
    let input = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../scripts/windows-nemo-e2e/short-source.txt"
    ));
    let source = root.path().join("synthetic.txt");
    require_qualification(fs::write(&source, input), "write synthetic source");
    let cancel = AtomicBool::new(false);
    let mut stages = Vec::new();
    let last_progress = Cell::new(None);
    let diagnostic = Cell::new(None);
    #[cfg(feature = "s2-portable")]
    let c11_review_evidence = Cell::new(None);
    let inspection = require_qualification(
        store.txt_inspection(&case.id, &case.active_revision),
        "open inspection",
    );
    let mut draft = require_qualification(
        inspection.inspect_txt(
            &source,
            &mut Engine {
                models,
                profile: NemoProfile::LegalFr,
                #[cfg(feature = "s2-portable")]
                use_c11: false,
                #[cfg(feature = "s2-portable")]
                c11_review_evidence: &c11_review_evidence,
                #[cfg(feature = "s2-portable")]
                c11_functional_nominal: Default::default(),
                llm: Some(NemoLlmProfile::default()),
                detection_device: anonym_core::inference::device::DevicePreference::Cpu,
                cancel: &cancel,
                progress: |p: NemoProgress| {
                    last_progress.set(Some(p));
                    eprintln!(
                        "Windows NeMo synthetic qualification: stage={:?} completed={} total={:?}",
                        p.stage, p.completed, p.total
                    );
                    stages.push(p.stage);
                },
                last_progress: &last_progress,
                diagnostic: &diagnostic,
            },
        ),
        "run the genuine NeMo pipeline",
    );
    assert!(
        diagnostic.get().is_none(),
        "successful witness reported a diagnostic"
    );
    assert_eq!(draft.report().nemo_profile(), Some(NemoProfile::LegalFr));
    use anonym_core::nemo_runtime::NemoStage;
    assert!(stages.contains(&NemoStage::Detection));
    assert!(stages.contains(&NemoStage::Validation));
    assert!(stages.contains(&NemoStage::Augmentation));
    assert_eq!(stages.last(), Some(&NemoStage::Complete));
    let known = draft.report().clone();
    let email = "temoin@example.invalid";
    let email_start = input.find(email).expect("known critical synthetic email");
    let email_span = ByteSpan {
        start: email_start,
        end: email_start + email.len(),
    };
    assert!(
        known
            .entities
            .iter()
            .chain(known.identifier_reviews())
            .any(|d| {
                d.span() == email_span
                    && d.category() == Category::Email
                    && d.source() == DetectionSource::Rule
            }),
        "independent critical-email rule not observed"
    );

    let plan = require_qualification(
        store.prepare_txt_review(&case.id, &case.active_revision, &mut draft),
        "prepare native review plan",
    );
    let decisions: Vec<_> = draft
        .report()
        .identifier_reviews()
        .iter()
        .map(|item| {
            if matches!(item.category(), Category::Person | Category::Organization) {
                ReviewDecision::Mask
            } else {
                ReviewDecision::Substitute
            }
        })
        .collect();
    assert_eq!(plan.proposed.len(), draft.report().entities.len());
    assert_eq!(plan.pending.len(), decisions.len());
    let mut routes = std::collections::BTreeMap::new();
    for (item, proposed) in draft.report().entities.iter().zip(&plan.proposed) {
        if item.source() == DetectionSource::Nemo {
            routes.insert(
                (item.span(), item.category()),
                PlannedRoute::Automatic {
                    has_proposed_alias: proposed.pseudonym.is_some(),
                },
            );
        }
    }
    for (item, decision) in draft.report().identifier_reviews().iter().zip(&decisions) {
        if item.source() == DetectionSource::Nemo
            && matches!(decision, ReviewDecision::Mask | ReviewDecision::Substitute)
        {
            routes.insert((item.span(), item.category()), PlannedRoute::ExplicitReview);
        }
    }
    let guard_additions = require_qualification(
        draft
            .report_mut()
            .resolve_export_review(input.as_bytes(), &plan, &decisions, &known),
        "resolve review and apply the export guard",
    );
    assert!(
        draft.report().identifier_reviews().is_empty(),
        "review remains pending after explicit decisions"
    );
    let preview = require_qualification(
        store.preview_txt(&case.id, &case.active_revision, &mut draft),
        "render guarded preview",
    );
    assert!(
        wrote_replacement(&preview, input, email_span) && !preview.text.contains(email),
        "critical email not masked in the exact preview"
    );
    assert!(
        preview.text.contains("36,40 euros"),
        "legal-profile amount not preserved in the exact preview"
    );

    let mut planned_automatic = 0;
    let mut planned_automatic_with_alias = 0;
    let mut planned_review = 0;
    let mut masked_automatic = 0;
    let mut masked_after_review = 0;
    for obs in known.nemo_product_observations() {
        let span = ByteSpan {
            start: obs.raw.start,
            end: obs.raw.end,
        };
        let Some(category) = obs.mapped_category else {
            continue;
        };
        if !matches!(
            obs.disposition,
            NemoDisposition::Accepted | NemoDisposition::ReviewRequired
        ) || !genuine_nemo_span(&known, span, category)
        {
            // Profile-preserved spans and spans protected independently
            // are not substitutions attributable to NeMo.
            continue;
        }
        let Some(route) = routes.get(&(span, category)) else {
            continue;
        };
        let source = match route {
            PlannedRoute::Automatic { has_proposed_alias } => {
                planned_automatic += 1;
                planned_automatic_with_alias += usize::from(*has_proposed_alias);
                DetectionSource::Nemo
            }
            PlannedRoute::ExplicitReview => {
                planned_review += 1;
                DetectionSource::Manual
            }
        };
        // Resolving an explicit review relabels the item Manual. Attribute
        // only exact, originally-NeMo and actually rendered replacements.
        let protected = draft
            .report()
            .entities
            .iter()
            .any(|d| d.span() == span && d.category() == category && d.source() == source);
        if protected && wrote_replacement(&preview, input, span) {
            match route {
                PlannedRoute::Automatic { .. } => masked_automatic += 1,
                PlannedRoute::ExplicitReview => masked_after_review += 1,
            }
        }
    }

    let destination = root.path().join("export.txt");
    let record = require_qualification(
        store.export_txt(&case.id, &case.active_revision, draft, &destination),
        "publish guarded TXT",
    );
    let written = require_qualification(fs::read(destination), "read published TXT");
    assert!(
        written == preview.text.as_bytes(),
        "written bytes differ from the guarded preview"
    );
    assert_eq!(
        record.document.statistics.get("substitutions").copied(),
        Some(preview.substitutions as u64)
    );
    drop(store);
    let reopened = require_qualification(Store::open_test_native(&db), "reopen native storage");
    let revision = require_qualification(
        reopened.revision(&case.id, &record.revision_id),
        "read the persisted export dictionary",
    );
    let text = require_qualification(std::str::from_utf8(&written), "decode published TXT");
    let restored = revision.dictionary.restore(text);
    assert!(
        restored.plain_text.as_bytes() == input.as_bytes(),
        "persisted export dictionary did not restore the exact source"
    );

    let raw = known.nemo_product_observations();
    let count = |disposition| raw.iter().filter(|o| o.disposition == disposition).count();
    // In particular, zero real NeMo substitutions is a valid technical result,
    // not proof of detection gain. Publish no names, offsets or aliases.
    let attribution = serde_json::json!({
        "raw_entities": raw.len(),
        "profile_preserved": count(NemoDisposition::PreservedByProfile),
        "independently_covered": count(NemoDisposition::CoveredByIndependentRule),
        "nemo_planned_automatic": planned_automatic,
        "nemo_planned_automatic_with_alias": planned_automatic_with_alias,
        "nemo_planned_explicit_review": planned_review,
        "total_review_decisions": decisions.len(),
        "pending_after_resolution": 0,
        "guard_additions": guard_additions,
        "nemo_written_automatic": masked_automatic,
        "nemo_written_after_review": masked_after_review,
        "total_written": preview.substitutions,
        "total_restored": restored.restored_count,
        "critical_email_rule_masked": true,
        "legal_amount_preserved": true,
        "written_equals_preview": true,
        "restored_exactly": true,
    });
    println!("native_nemo_short_attribution={attribution}");
    println!("native_nemo_export_restores_exactly: preview, write, reopen and restore checked");
}
