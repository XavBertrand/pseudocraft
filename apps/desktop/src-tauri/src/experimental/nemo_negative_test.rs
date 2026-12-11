// The long synthetic witness is identical to the one Qwen failed on in
// 8a4f5d6. The synthetic replay tests the failure deterministically, without
// having to rely on the model emitting the same invalid response again.
const TRUNCATED_AUGMENTATION_WITNESS: &str = "FORMULAIRE FICTIF • Demande de communication. La signataire, Mme Aïcha Lemarrec, demande à Maître Émile de Vauclaire une copie du registre de la société Vigie d’Orbe. Une copie est adressée à aicha.lemarrec@example.test. Le délai de recours est de deux mois à compter de la réception. Le prix de la copie est fixé à 6,40 €.";

struct TruncatedAugmentationEngine {
    models: NemoModelPaths,
    failure_contexts: Vec<nemo_runtime::NemoFailureContext>,
}

impl InferenceEngine for TruncatedAugmentationEngine {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("the negative NeMo witness must not fall back to another detector");
    }

    fn final_nemo_entities(&mut self, source: &str) -> Result<Option<NemoOutput>, InferenceError> {
        assert!(source == TRUNCATED_AUGMENTATION_WITNESS);
        let result =
            nemo_runtime::analyze_truncated_augmentation_witness(source, &self.models, |context| {
                self.failure_contexts.push(context);
            });
        finish_native_analysis(NemoProfile::LegalFr, result)
    }
}

#[test]
#[ignore = "requires verified GLiNER2 graphs and ONNX Runtime; Qwen is replayed"]
fn native_nemo_truncated_augmentation_refuses_export() {
    use nemo_runtime::NemoFailureContext;

    let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
    let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");

    let root = tempfile::tempdir().unwrap();
    let mut store = Store::open_test_native(&root.path().join("cases.db")).unwrap();
    let case = store
        .create_case("Synthetic NeMo truncated augmentation")
        .unwrap();
    let source = root.path().join("synthetic.txt");
    fs::write(&source, TRUNCATED_AUGMENTATION_WITNESS).unwrap();
    let export_dir = root.path().join("exports");
    fs::create_dir(&export_dir).unwrap();
    let destination = export_dir.join("export.txt");
    let mut engine = TruncatedAugmentationEngine {
        models: NemoModelPaths {
            tokenizer: graph_dir.join("tokenizer.json"),
            graph_dir,
            ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
            qwen: root.path().join("must-not-load-qwen.gguf"),
        },
        failure_contexts: Vec::new(),
    };

    let result = store
        .txt_inspection(&case.id, &case.active_revision)
        .unwrap()
        .inspect_txt(&source, &mut engine)
        .and_then(|draft| store.export_txt(&case.id, &case.active_revision, draft, &destination));

    assert!(matches!(
        result,
        Err(ExportError::Txt(anonym_core::txt::TxtError::Inference(
            InferenceError::IncompleteAnalysis
        )))
    ));
    assert_eq!(
        engine.failure_contexts,
        [
            NemoFailureContext::AugmentationTruncated,
            NemoFailureContext::AugmentationSchema,
        ],
    );
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(export_dir).unwrap().count(), 0);
    assert!(store.list_exports(&case.id).unwrap().is_empty());
    assert!(fs::read(&source).unwrap() == TRUNCATED_AUGMENTATION_WITNESS.as_bytes());
    println!("native_nemo_truncated_augmentation_refuses_export: refused without writing");
}

// This measurement is independent of the deterministic refusal test. Do not
// assert that a real model must reproduce a particular failure under replay.
#[test]
#[ignore = "requires verified GLiNER2 graphs, ONNX Runtime and real Qwen"]
fn native_nemo_long_qwen_diagnostic() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect("qualification asset path"));
    let graph_dir = path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR");
    let result = nemo_runtime::analyze_with_failure_report(
        TRUNCATED_AUGMENTATION_WITNESS,
        &NemoModelPaths {
            tokenizer: graph_dir.join("tokenizer.json"),
            graph_dir,
            ort_library: path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL"),
            qwen: path("PSEUDOCRAFT_NEMO_TEST_QWEN"),
        },
        &NemoLlmProfile::default(),
        &AtomicBool::new(false),
        |_| {},
        |reason| eprintln!("Windows NeMo synthetic qualification: failure_context={reason:?}"),
    );
    match result {
        Ok(report) => {
            assert!(report.validation_calls > 0 && report.augmentation_calls > 0);
            eprintln!(
                "Windows NeMo synthetic qualification: completed genuine long witness; final_grounding_rejections={}",
                report.grounding_rejections
            );
        }
        Err(error) => {
            eprintln!("Windows NeMo synthetic qualification: long_witness_runtime_error={error:?}");
            assert!(
                matches!(
                    error,
                    NemoRuntimeError::InvalidOutput
                        | NemoRuntimeError::ContextLimit
                        | NemoRuntimeError::TimedOut
                ),
                "genuine long witness failed before usable Qwen diagnostics"
            );
        }
    }
    println!("native_nemo_long_qwen_diagnostic: measured without exporting");
}
