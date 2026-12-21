fn s2_test_models() -> NemoModelPaths {
    let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
    let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");
    NemoModelPaths {
        tokenizer: graph_dir.join("tokenizer.json"),
        graph_dir,
        ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
        qwen: None,
    }
}

fn inspect_s2_test(
    store: &Store,
    case: &str,
    revision: &str,
    source: &std::path::Path,
    profile: NemoProfile,
) -> TxtDraft {
    let last = Cell::new(None);
    let diagnostic = Cell::new(None);
    #[cfg(feature = "s2-portable")]
    let c11_review_evidence = Cell::new(None);
    let cancel = AtomicBool::new(false);
    let mut cpu_detected = false;
    let draft = store
        .txt_inspection(case, revision)
        .unwrap()
        .inspect_txt(
            source,
            &mut Engine {
                models: s2_test_models(),
                profile,
                #[cfg(feature = "s2-portable")]
                use_c11: false,
                #[cfg(feature = "s2-portable")]
                c11_review_evidence: &c11_review_evidence,
                #[cfg(feature = "s2-portable")]
                c11_functional_nominal: Default::default(),
                llm: None,
                detection_device: anonym_core::inference::device::DevicePreference::Cpu,
                cancel: &cancel,
                progress: |p: NemoProgress| {
                    last.set(Some(p));
                    cpu_detected |= p.stage == NemoStage::Detection
                        && p.backend == Some(anonym_core::nemo_runtime::NemoBackend::Cpu);
                    assert!(!matches!(
                        p.stage,
                        NemoStage::Validation | NemoStage::Augmentation
                    ));
                },
                last_progress: &last,
                diagnostic: &diagnostic,
            },
        )
        .expect("live Windows product inspection");
    assert!(cpu_detected);
    assert_eq!(draft.report().nemo_profile(), Some(profile));
    assert_eq!(draft.report().nemo_llm_enabled(), Some(false));
    draft
}

#[test]
#[ignore = "requires pinned local GLiNER2 and ONNX Runtime"]
fn s2_portable_live_cpu_publish_and_restore() {
    let settings = model_preferences::ModelPreferences::default();
    assert_eq!(
        settings.nemo_profile,
        model_preferences::NemoProfile::ExperimentalS2
    );
    assert!(!settings.nemo_llm_enabled);
    assert!(!settings.automatic_downloads);
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("cases.db");
    let source = root.path().join("source.txt");
    let target = root.path().join("export.txt");
    let original = "Courriel : contact@example.invalid\r\n";
    fs::write(&source, original).unwrap();
    let mut store = Store::open_test_native(&db).unwrap();
    let case = store.create_case("Synthetic S2 qualification").unwrap();
    let mut draft = inspect_s2_test(
        &store,
        &case.id,
        &case.active_revision,
        &source,
        NemoProfile::ExperimentalS2,
    );
    let plan = store
        .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    assert!(
        plan.pending.is_empty(),
        "the deterministic email witness unexpectedly requires review"
    );
    let preview = store
        .preview_txt(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    assert!(!preview.text.contains("contact@example.invalid"));
    let record = store
        .export_txt(&case.id, &case.active_revision, draft, &target)
        .unwrap();
    store.verify_export(&record.id).unwrap();
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert_eq!(fs::read_to_string(&target).unwrap(), preview.text);
    drop(store);
    let store = Store::open_test_native(&db).unwrap();
    let restored = store
        .revision(&case.id, &record.revision_id)
        .unwrap()
        .dictionary
        .restore(&preview.text);
    assert_eq!(restored.plain_text, original);
}

#[derive(serde::Deserialize)]
struct PublicSpan {
    start: usize,
    end: usize,
    status: String,
    critical: bool,
    surface: String,
}

#[test]
#[ignore = "known failing confidentiality regression; run explicitly with the checked SynthDoc-Juridique-FR v0.1 corpus"]
fn s2_portable_known_critical_regression_reg04() {
    let corpus = PathBuf::from(
        std::env::var_os("PSEUDOCRAFT_S2_TEST_CORPUS").expect("checked synthetic corpus"),
    );
    let source = corpus.join("regression/REG-04.txt");
    let oracle: serde_json::Value =
        serde_json::from_slice(&fs::read(corpus.join("regression/REG-04.json")).unwrap()).unwrap();
    let spans: Vec<PublicSpan> = serde_json::from_value(oracle["spans"].clone()).unwrap();
    let target = spans
        .iter()
        .find(|row| row.critical && row.surface == "VAL ‑ RONCE")
        .expect("pinned synthetic omission witness");
    let root = tempfile::tempdir().unwrap();
    let mut store = Store::open_test_native(&root.path().join("cases.db")).unwrap();
    let mut masks = Vec::new();
    for (profile, output) in [
        (NemoProfile::LegalFr, "s0.txt"),
        (NemoProfile::ExperimentalS2, "s2.txt"),
    ] {
        let case = store.create_case(output).unwrap();
        let mut draft = inspect_s2_test(&store, &case.id, &case.active_revision, &source, profile);
        let plan = store
            .prepare_txt_review(&case.id, &case.active_revision, &mut draft)
            .unwrap();
        let decisions: Vec<_> = draft
            .report()
            .identifier_reviews()
            .iter()
            .map(|item| {
                let item = item.span();
                let position = spans
                    .iter()
                    .find(|row| row.start <= item.start && item.end <= row.end)
                    .expect("guarded synthetic review is explicitly annotated");
                match position.status.as_str() {
                    "sensitive" => ReviewDecision::Automatic,
                    "preserve" => ReviewDecision::Keep,
                    _ => panic!("guarded synthetic review is indeterminate"),
                }
            })
            .collect();
        let mut edited = draft.report().clone();
        draft
            .resolve_safe_export_review(&mut edited, &plan, &decisions)
            .unwrap();
        *draft.report_mut() = edited;
        let preview = store
            .preview_txt(&case.id, &case.active_revision, &mut draft)
            .unwrap();
        let record = store
            .export_txt(
                &case.id,
                &case.active_revision,
                draft,
                &root.path().join(output),
            )
            .unwrap();
        store.verify_export(&record.id).unwrap();
        let original = fs::read_to_string(&source).unwrap();
        let restored = store
            .revision(&case.id, &record.revision_id)
            .unwrap()
            .dictionary
            .restore(&preview.text);
        assert_eq!(restored.plain_text, original);
        assert_eq!(original.matches(&target.surface).count(), 1);
        let published = fs::read_to_string(root.path().join(output)).unwrap();
        assert_eq!(published, preview.text);
        masks.push(!published.contains(&target.surface));
    }
    assert!(
        masks[0],
        "S0 no longer reproduces the pinned synthetic comparator"
    );
    assert!(masks[1], "known critical REG-04 omission in the S2 export");
}
