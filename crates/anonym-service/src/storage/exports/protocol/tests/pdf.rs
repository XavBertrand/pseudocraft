use super::*;
use crate::{PdfInspectionError, pdf::Refusal};
use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};

const PDF: &[u8] = include_bytes!("../../../../../tests/fixtures/case.pdf");
const MIXED: &[u8] = include_bytes!("../../../../../../../tools/m5b-native-pdf/fixtures/mixed.pdf");
const TXT: &str = "Mme Éloïse Brumelle écrit. Mme Brumelle signe.\r\n";
const IDENTIFIER: &str = "FR00 0000 0000 0000 0000 0000 000";

struct Model;
impl InferenceEngine for Model {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok([("Éloïse Brumelle", "person"), (IDENTIFIER, "iban")]
            .into_iter()
            .filter_map(|(surface, label)| {
                let start = input.text.find(surface)?;
                Some(EntitySpan {
                    start,
                    end: start + surface.len(),
                    label: label.into(),
                    score: 0.99,
                })
            })
            .collect())
    }
}

fn inspect(store: &Store, case: &str, head: &str, path: &Path) -> PdfDraft {
    store
        .txt_inspection(case, head)
        .unwrap()
        .inspect_pdf(path, &mut Model)
        .unwrap()
}

#[test]
fn same_case_reuses_person_and_alias_across_formats_in_both_orders() {
    for pdf_first in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join(DB);
        let pdf = root.path().join("input.pdf");
        let txt = root.path().join("input.txt");
        fs::write(&pdf, PDF).unwrap();
        fs::write(&txt, TXT).unwrap();
        let mut store = open(&db);
        let case = store.create_case("Synthetic mixed-format case").unwrap();
        let other_case = store.create_case("Independent case").unwrap();
        let mut head = case.active_revision;
        let sources = if pdf_first {
            [&pdf, &txt]
        } else {
            [&txt, &pdf]
        };
        let mut history = Vec::new();
        for (index, source) in sources.into_iter().enumerate() {
            let is_pdf = source == &pdf;
            let target = root.path().join(format!("export-{index}.txt"));
            let (published, preview, original, projection_sha256) = if is_pdf {
                let mut draft = inspect(&store, &case.id, &head, source);
                let plan = store
                    .prepare_pdf_review(&case.id, &head, &mut draft)
                    .unwrap();
                assert!(plan.pending.is_empty());
                assert!(draft.report().entities.iter().any(|entity| {
                    entity.category() == anonym_core::txt::Category::Iban
                        && draft.text().get(entity.span().start..entity.span().end)
                            == Some(IDENTIFIER)
                }));
                assert!(!target.exists());
                assert_eq!(store.case(&case.id).unwrap().active_revision, head);
                let original = draft.text().to_owned();
                let evidence = draft.evidence();
                assert!(!evidence.spans.is_empty());
                assert_eq!(
                    evidence.projection_sha256,
                    <[u8; 32]>::from(Sha256::digest(original.as_bytes()))
                );
                let projection_sha256 = Some(evidence.projection_sha256);
                assert!(matches!(
                    store.preview_pdf_txt(
                        &other_case.id,
                        &other_case.active_revision,
                        &mut draft.clone()
                    ),
                    Err(ExportError::Store(StoreError::Conflict))
                ));
                let preview = store.preview_pdf_txt(&case.id, &head, &mut draft).unwrap();
                assert!(!preview.text.contains(IDENTIFIER));
                let stale = draft.clone();
                let published = store
                    .export_pdf_txt(&case.id, &head, draft, &target)
                    .unwrap();
                assert!(matches!(
                    store.export_pdf_txt(&case.id, &head, stale, &root.path().join("stale.txt")),
                    Err(ExportError::Store(StoreError::Conflict))
                ));
                (published, preview, original, projection_sha256)
            } else {
                let mut draft = store
                    .txt_inspection(&case.id, &head)
                    .unwrap()
                    .inspect_txt(source, &mut Model)
                    .unwrap();
                let plan = store
                    .prepare_txt_review(&case.id, &head, &mut draft)
                    .unwrap();
                assert!(plan.pending.is_empty());
                let original = draft.text().to_owned();
                let preview = store.preview_txt(&case.id, &head, &mut draft).unwrap();
                let published = store.export_txt(&case.id, &head, draft, &target).unwrap();
                (published, preview, original, None)
            };
            assert_eq!(
                published.document.format,
                if is_pdf { "pdf" } else { "txt" }
            );
            assert_eq!(published.document.projection_sha256, projection_sha256);
            assert_eq!(
                published.document.source_sha256,
                <[u8; 32]>::from(Sha256::digest(fs::read(source).unwrap()))
            );
            assert_eq!(fs::read_to_string(&target).unwrap(), preview.text);
            assert!(!preview.text.contains("Brumelle"));
            head = published.revision_id;
            history.push((
                published.id,
                head.clone(),
                preview.text,
                original,
                projection_sha256,
            ));
        }
        assert_eq!(fs::read(&pdf).unwrap(), PDF);
        assert_eq!(fs::read_to_string(&txt).unwrap(), TXT);
        assert_eq!(
            fs::read_dir(root.path())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "txt"))
                .count(),
            3
        );
        drop(store);

        let store = open(&db);
        let mut identity_keys = Vec::new();
        for (id, revision, output, original, projection_sha256) in history {
            let record = store.export_record(&id).unwrap();
            assert_eq!(record.document.projection_sha256, projection_sha256);
            store.verify_export(&id).unwrap();
            let producing = store.revision(&case.id, &revision).unwrap().dictionary;
            let restored = producing.restore(&output);
            assert_eq!(restored.plain_text, original);
            assert_eq!(
                store
                    .revision(&case.id, &head)
                    .unwrap()
                    .dictionary
                    .restore(&output)
                    .plain_text,
                original
            );
            assert_eq!(
                store
                    .revision(&other_case.id, &other_case.active_revision)
                    .unwrap()
                    .dictionary
                    .restore(&output)
                    .plain_text,
                output
            );
            identity_keys.push(
                restored
                    .segments
                    .into_iter()
                    .filter(|segment| {
                        ["Éloïse Brumelle", "Brumelle"].contains(&segment.text.as_str())
                    })
                    .map(|segment| segment.original_pseudonym.unwrap())
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(identity_keys[0].len(), 2);
        assert_eq!(identity_keys[0], identity_keys[1]);
    }
}

#[test]
fn pdf_refusal_source_changes_and_original_aliases_cannot_publish() {
    let root = tempfile::tempdir().unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic PDF guards").unwrap();
    let head = &case.active_revision;
    let source = root.path().join("native.pdf");
    let unsupported = root.path().join("mixed.pdf");
    let alias = root.path().join("source-alias.txt");
    let target = root.path().join("export.txt");
    fs::write(&source, PDF).unwrap();
    fs::write(&unsupported, MIXED).unwrap();
    assert!(matches!(
        store
            .txt_inspection(&case.id, head)
            .unwrap()
            .inspect_pdf(&unsupported, &mut Model),
        Err(PdfInspectionError::Refused(Refusal::ImageContent {
            page: 0
        }))
    ));
    let mut draft = inspect(&store, &case.id, head, &source);
    store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    store
        .resolve_pdf_review(&case.id, head, &mut draft, &[])
        .unwrap();
    store.preview_pdf_txt(&case.id, head, &mut draft).unwrap();

    fs::hard_link(&source, &alias).unwrap();
    assert!(matches!(
        store.export_pdf_txt(&case.id, head, draft.clone(), &alias),
        Err(ExportError::File(files::Error::OriginalDestination))
    ));
    assert!(matches!(
        store.export_pdf_txt(&case.id, head, draft.clone(), &source),
        Err(ExportError::File(files::Error::UnsupportedFile))
    ));
    assert_eq!(fs::read(&source).unwrap(), PDF);
    let mut pending = inspect(&store, &case.id, head, &source);
    store
        .prepare_pdf_review(&case.id, head, &mut pending)
        .unwrap();
    let mut changed = PDF.to_vec();
    *changed.last_mut().unwrap() = b' ';
    fs::write(&source, changed).unwrap();
    assert!(matches!(
        store.resolve_pdf_review(&case.id, head, &mut pending, &[]),
        Err(ExportError::SourceChanged)
    ));
    assert!(matches!(
        store.prepare_pdf_review(&case.id, head, &mut draft),
        Err(ExportError::SourceChanged)
    ));
    assert!(matches!(
        store.preview_pdf_txt(&case.id, head, &mut draft),
        Err(ExportError::SourceChanged)
    ));
    assert!(matches!(
        store.export_pdf_txt(&case.id, head, draft, &target),
        Err(ExportError::SourceChanged)
    ));
    assert_eq!(store.case(&case.id).unwrap().active_revision, *head);
    assert!(store.list_exports(&case.id).unwrap().is_empty());
    assert!(!target.exists());
}

#[test]
fn recovers_an_interrupted_pdf_export_without_materializing_the_projection() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join(DB);
    let source = root.path().join("source.pdf");
    let destination = root.path().join("source.anon.txt");
    fs::write(&source, PDF).unwrap();
    let mut store = open(&database);
    let case = store.create_case("Synthetic PDF recovery").unwrap();
    let head = &case.active_revision;
    let mut draft = inspect(&store, &case.id, head, &source);
    store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    store
        .resolve_pdf_review(&case.id, head, &mut draft, &[])
        .unwrap();
    let projection = draft.text().to_owned();
    let expected = store
        .preview_pdf_txt(&case.id, head, &mut draft)
        .unwrap()
        .text;
    let token = draft.operation_id().to_owned();
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.export_txt_at(&case.id, head, draft.draft, &destination, |boundary| {
            if boundary == Boundary::Ready {
                std::panic::panic_any("synthetic checkpoint");
            }
        })
    }));
    assert!(interrupted.is_err());
    assert!(!destination.exists());
    let ready = store.export_record(&token).unwrap();
    assert_eq!(ready.state, ExportState::Ready);
    assert_ne!(expected, projection);
    assert_eq!(
        fs::read_to_string(temporary_path(&ready).unwrap()).unwrap(),
        expected
    );
    drop(store);

    let mut store = open(&database);
    assert!(store.recover_exports().unwrap().iter().any(|result| {
        result.operation_id == token && result.outcome == Ok(ExportState::Published)
    }));
    let record = store.export_record(&token).unwrap();
    assert_eq!(record.document.format, "pdf");
    assert_eq!(fs::read(&source).unwrap(), PDF);
    assert_eq!(fs::read_to_string(&destination).unwrap(), expected);
    assert_eq!(
        store
            .revision(&case.id, &record.revision_id)
            .unwrap()
            .dictionary
            .restore(&expected)
            .plain_text,
        projection
    );
}

#[test]
fn fresh_pdf_requires_a_current_matching_preview_and_protects_the_source() {
    let root = tempfile::tempdir().unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic fresh PDF guards").unwrap();
    let head = &case.active_revision;
    let source = root.path().join("source-marker.pdf");
    let alias = root.path().join("alias.pdf");
    let target = root.path().join("result.pdf");
    fs::write(&source, PDF).unwrap();
    let mut draft = inspect(&store, &case.id, head, &source);
    let plan = store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    assert!(plan.pending.is_empty());
    assert!(matches!(
        store.export_pdf(&case.id, head, draft.clone(), &target),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    store
        .resolve_pdf_review(&case.id, head, &mut draft, &[])
        .unwrap();
    assert!(matches!(
        store.export_pdf(&case.id, head, draft.clone(), &target),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    let preview = store.preview_pdf_txt(&case.id, head, &mut draft).unwrap();
    let mut tampered = draft.clone();
    tampered.draft.preview_digest = Some([0; 32]);
    assert!(matches!(
        store.export_pdf(&case.id, head, tampered, &target),
        Err(ExportError::Txt(TxtError::Integrity))
    ));
    let mut resumed = draft.clone();
    store
        .prepare_pdf_review(&case.id, head, &mut resumed)
        .unwrap();
    assert!(matches!(
        store.export_pdf(&case.id, head, resumed, &target),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    fs::hard_link(&source, &alias).unwrap();
    for path in [&source, &alias] {
        assert!(matches!(
            store.export_pdf(&case.id, head, draft.clone(), path),
            Err(ExportError::File(files::Error::OriginalDestination))
        ));
        assert_eq!(fs::read(path).unwrap(), PDF);
    }
    fs::write(&target, b"occupied").unwrap();
    assert!(matches!(
        store.export_pdf(&case.id, head, draft.clone(), &target),
        Err(ExportError::DestinationOccupied)
    ));
    assert_eq!(fs::read(&target).unwrap(), b"occupied");
    fs::remove_file(&target).unwrap();
    fs::write(&source, [PDF, b" "].concat()).unwrap();
    assert!(matches!(
        store.export_pdf(&case.id, head, draft.clone(), &target),
        Err(ExportError::SourceChanged)
    ));
    fs::write(&source, PDF).unwrap();
    assert!(store.list_exports(&case.id).unwrap().is_empty());
    assert_eq!(store.case(&case.id).unwrap().active_revision, *head);

    let stale = draft.clone();
    let record = store.export_pdf(&case.id, head, draft, &target).unwrap();
    assert_eq!(
        record.document.preview_sha256,
        Some(Sha256::digest(preview.text.as_bytes()).into())
    );
    assert_eq!(
        record.document.source_sha256,
        <[u8; 32]>::from(Sha256::digest(PDF))
    );
    assert_eq!(record.document.output_format.as_deref(), Some("pdf"));
    assert_eq!(store.read_pdf_export(&record.id).unwrap(), preview.text);
    assert_ne!(*head, record.revision_id);
    assert!(matches!(
        store.export_pdf(&case.id, head, stale, &root.path().join("stale.pdf")),
        Err(ExportError::Store(StoreError::Conflict))
    ));
    let emitted = fs::read(&target).unwrap();
    assert_eq!(
        record.document.export_sha256,
        <[u8; 32]>::from(Sha256::digest(&emitted))
    );
    assert_ne!(emitted, PDF);
    fs::write(&target, b"changed").unwrap();
    assert!(matches!(
        store.read_pdf_export(&record.id),
        Err(ExportError::ArtifactChanged)
    ));
}

#[test]
fn fresh_pdf_recovers_staged_bytes_and_restores_with_a_historical_dictionary() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join(DB);
    let source = root.path().join("source.pdf");
    let target = root.path().join("result.pdf");
    fs::write(&source, PDF).unwrap();
    let mut store = open(&database);
    let case = store.create_case("Synthetic PDF history").unwrap();
    let head = &case.active_revision;
    let mut draft = inspect(&store, &case.id, head, &source);
    store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    store
        .resolve_pdf_review(&case.id, head, &mut draft, &[])
        .unwrap();
    let projection = draft.text().to_owned();
    let digest = draft.evidence().projection_sha256;
    let preview = store.preview_pdf_txt(&case.id, head, &mut draft).unwrap();
    let id = draft.operation_id().to_owned();
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.export_at(
            &case.id,
            head,
            draft.draft,
            &target,
            OutputFormat::Pdf,
            |boundary| {
                if boundary == Boundary::Ready {
                    std::panic::panic_any("synthetic checkpoint");
                }
            },
        )
    }));
    assert!(interrupted.is_err());
    let ready = store.export_record(&id).unwrap();
    assert_eq!(ready.state, ExportState::Ready);
    assert!(!target.exists());
    let staged = fs::read(temporary_path(&ready).unwrap()).unwrap();
    assert_eq!(
        pdf_output::extract_generated(&staged).unwrap(),
        preview.text
    );
    drop(store);

    let mut store = open(&database);
    assert!(store.recover_exports().unwrap().iter().any(|result| {
        result.operation_id == id && result.outcome == Ok(ExportState::Published)
    }));
    let record = store.export_record(&id).unwrap();
    assert_eq!(record.document.projection_sha256, Some(digest));
    assert_eq!(fs::read(&target).unwrap(), staged);
    assert_eq!(fs::read(&source).unwrap(), PDF);

    let later_source = root.path().join("later.txt");
    fs::write(
        &later_source,
        TXT.replace(
            "signe.",
            "signe avec contact statutaire (contact@example.com).",
        ),
    )
    .unwrap();
    let head = &record.revision_id;
    let mut later = store
        .txt_inspection(&case.id, head)
        .unwrap()
        .inspect_txt(&later_source, &mut Model)
        .unwrap();
    let plan = store
        .prepare_txt_review(&case.id, head, &mut later)
        .unwrap();
    assert!(plan.pending.is_empty());
    store.preview_txt(&case.id, head, &mut later).unwrap();
    let newer = store
        .export_txt(&case.id, head, later, &root.path().join("later.anon.txt"))
        .unwrap();
    assert_ne!(newer.revision_id, *head);

    drop(store);
    let store = open(&database);
    let extracted = store.read_pdf_export(&id).unwrap();
    let producing = store.revision(&case.id, head).unwrap().dictionary;
    let restored = producing.restore(&extracted);
    assert_eq!(restored.restored_count, preview.substitutions);
    assert_eq!(restored.plain_text, projection);
    assert!(matches!(
        store.read_pdf_export(&newer.id),
        Err(ExportError::File(files::Error::UnsupportedFile))
    ));
}

#[test]
fn unsupported_output_text_does_not_create_a_stage_or_dictionary_revision() {
    // M5B admits the single visible Hebrew glyph. M5C.1 has a left-to-right layout.
    const UNSUPPORTED: &[u8] =
        include_bytes!("../../../../../tests/fixtures/output-unsupported.pdf");
    let root = tempfile::tempdir().unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store
        .create_case("Synthetic unsupported PDF output")
        .unwrap();
    let head = &case.active_revision;
    let source = root.path().join("source.pdf");
    let target = root.path().join("result.pdf");
    fs::write(&source, UNSUPPORTED).unwrap();
    let mut draft = inspect(&store, &case.id, head, &source);
    let plan = store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    assert!(plan.pending.is_empty());
    assert!(
        store
            .preview_pdf_txt(&case.id, head, &mut draft)
            .unwrap()
            .text
            .contains('א')
    );
    assert!(matches!(
        store.export_pdf(&case.id, head, draft, &target),
        Err(ExportError::PdfOutput(PdfOutputError::UnsupportedText))
    ));
    assert!(!target.exists());
    assert!(store.list_exports(&case.id).unwrap().is_empty());
    assert_eq!(store.case(&case.id).unwrap().active_revision, *head);
    assert_eq!(fs::read(&source).unwrap(), UNSUPPORTED);
    assert!(fs::read_dir(root.path()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")
    }));
}

#[test]
fn generated_pdf_preserves_structural_whitespace_inside_a_dictionary_key() {
    struct LocationModel;
    impl InferenceEngine for LocationModel {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(vec![EntitySpan {
                start: 0,
                end: input.text.len(),
                label: "location".into(),
                score: 0.99,
            }])
        }
    }

    let original = "Grand\n\tBois";
    let mut dictionary = TxtSession::with_seed([34; 32]);
    let report = dictionary
        .detect(original.as_bytes(), &mut LocationModel)
        .unwrap();
    let output = dictionary.rewrite(original.as_bytes(), report).unwrap();
    let emitted = std::str::from_utf8(&output.bytes).unwrap();
    assert!(emitted.ends_with("\n\t"));
    let bytes = verified_pdf_bytes(&output.bytes, &dictionary, output.substitution_count).unwrap();
    let extracted = pdf_output::extract_generated(&bytes).unwrap();
    assert_eq!(extracted, emitted);
    assert_eq!(dictionary.restore(&extracted).plain_text, original);
}

#[cfg(windows)]
#[test]
fn fresh_pdf_reconciles_a_rename_to_a_recently_freed_windows_name() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join(DB);
    let source = root.path().join("source.pdf");
    let target = root.path().join("result.pdf");
    fs::write(&source, PDF).unwrap();
    fs::write(&target, b"old destination").unwrap();
    let mut store = open(&database);
    let case = store.create_case("Synthetic Windows PDF recovery").unwrap();
    let head = &case.active_revision;
    let mut draft = inspect(&store, &case.id, head, &source);
    store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    store
        .resolve_pdf_review(&case.id, head, &mut draft, &[])
        .unwrap();
    let preview = store.preview_pdf_txt(&case.id, head, &mut draft).unwrap();
    let id = draft.operation_id().to_owned();
    fs::remove_file(&target).unwrap();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            store.export_at(
                &case.id,
                head,
                draft.draft,
                &target,
                OutputFormat::Pdf,
                |boundary| {
                    if boundary == Boundary::Published {
                        std::panic::panic_any("synthetic checkpoint after rename");
                    }
                },
            )
        }))
        .is_err()
    );
    let record = store.export_record(&id).unwrap();
    assert_eq!(record.state, ExportState::Ready);
    assert!(!temporary_path(&record).unwrap().exists());
    drop(store);

    let mut store = open(&database);
    assert!(store.recover_exports().unwrap().iter().any(|result| {
        result.operation_id == id && result.outcome == Ok(ExportState::Published)
    }));
    assert_eq!(store.read_pdf_export(&id).unwrap(), preview.text);
}

#[test]
fn remapped_pdf_enters_the_normal_document_review() {
    let source = include_bytes!("../../../../../tests/fixtures/producers/writer.pdf");
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("synthetic-writer.pdf");
    fs::write(&path, source).unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic writer PDF").unwrap();
    let draft = store
        .txt_inspection(&case.id, &case.active_revision)
        .unwrap()
        .inspect_document(&path, &mut Model)
        .unwrap();
    assert!(
        draft
            .text()
            .contains("Pièce\tObjet\tMontant\n1\tAffiche créée\t250 €")
    );
    assert!(draft.text().contains("Éloïse Brumelle"));
    assert_eq!(fs::read(path).unwrap(), source);
}

#[test]
fn linearized_pdf_uses_the_normal_document_review() {
    let source = include_bytes!("../../../../../tests/fixtures/linearized/legal-stream.pdf");
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("linearized.pdf");
    fs::write(&path, source).unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic linearized document").unwrap();
    let draft = store
        .txt_inspection(&case.id, &case.active_revision)
        .unwrap()
        .inspect_document(&path, &mut Model)
        .unwrap();
    assert!(
        draft
            .text()
            .contains("Pièce\tObjet\tMontant\n1\tAffiche créée\t250 €")
    );
    assert_eq!(fs::read(path).unwrap(), source);
}

#[test]
#[ignore = "requires unmodified rotation.pdf from the pinned Apache PDFBox fixture corpus"]
fn adobe_distiller_sample_enters_the_normal_document_review() {
    let source = fs::read(std::env::var_os("PSEUDOCRAFT_ADOBE_TEXT_FIXTURE").unwrap()).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&source)),
        "5087c2afe763d145537d652bb3bc6c321ace3a267b2679ae2c178add3ba7f1d9",
    );
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("rotation.pdf");
    fs::write(&path, &source).unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic Distiller document").unwrap();
    let mut draft = inspect(&store, &case.id, &case.active_revision, &path);
    store
        .prepare_pdf_review(&case.id, &case.active_revision, &mut draft)
        .unwrap();
    let page_break = draft
        .evidence()
        .spans
        .iter()
        .find(|s| s.origin == crate::pdf::Origin::PageBreak)
        .unwrap()
        .start;
    let normalize = |text: &str| {
        text.lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
    };
    // Transcribed from the rendered pages, cross-checked with the fixture's
    // reference. Ignore blank lines and multiple layout spaces only.
    assert_eq!(
        normalize(&draft.text()[..page_break]),
        [
            "This is my first page with normal layout.",
            "This is the second line on the page.",
        ]
    );
    assert_eq!(
        normalize(&draft.text()[page_break..]),
        [
            "This is my second page. It will have a landscape layout.",
            "Second line here.",
        ]
    );
    assert_eq!(
        draft
            .evidence()
            .warnings
            .iter()
            .filter(|w| matches!(w, crate::pdf::Warning::StandardFontSubstitution { .. }))
            .count(),
        2
    );
    assert_eq!(fs::read(path).unwrap(), source);
}

#[test]
fn rule_only_structured_identifiers_in_native_pdf_are_substituted_and_restore_exactly() {
    struct NoModel;
    impl InferenceEngine for NoModel {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(Vec::new())
        }
    }

    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("input.pdf");
    let target = root.path().join("export.txt");
    let fixture = include_bytes!("../../../../../tests/fixtures/identifier-review.pdf");
    fs::write(&source, fixture).unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic identifier review").unwrap();
    let head = &case.active_revision;
    let mut draft = store
        .txt_inspection(&case.id, head)
        .unwrap()
        .inspect_pdf(&source, &mut NoModel)
        .unwrap();
    let original = draft.text().to_owned();
    let plan = store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    assert!(plan.pending.is_empty());
    assert_eq!(
        draft
            .report()
            .entities
            .iter()
            .filter(|entity| matches!(
                entity.category(),
                anonym_core::txt::Category::Iban | anonym_core::txt::Category::Nir
            ))
            .count(),
        3
    );
    assert!(!target.exists());
    let preview = store.preview_pdf_txt(&case.id, head, &mut draft).unwrap();
    let published = store
        .export_pdf_txt(&case.id, head, draft, &target)
        .unwrap();
    let output = fs::read_to_string(&target).unwrap();
    assert_eq!(output, preview.text);
    assert!(!output.contains("2 90 01 75\n000 100 00"));
    assert!(!output.contains(IDENTIFIER));
    assert!(output.contains("Montant : 420 500 €"));
    assert_eq!(output.lines().count(), original.lines().count());
    assert_eq!(fs::read(source).unwrap(), fixture);
    let revision = store.revision(&case.id, &published.revision_id).unwrap();
    assert_eq!(revision.dictionary.restore(&output).plain_text, original);
}

#[test]
fn incomplete_native_pdf_iban_still_blocks_until_explicitly_resolved() {
    struct Partial;
    const VALUE: &str = "FR00 0000 0000";
    impl InferenceEngine for Partial {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let start = input.text.find(VALUE).unwrap();
            Ok(vec![EntitySpan {
                start,
                end: start + VALUE.len(),
                label: "iban".into(),
                score: 0.99,
            }])
        }
    }

    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("partial.pdf");
    let target = root.path().join("export.txt");
    let fixture = include_bytes!("../../../../../tests/fixtures/identifier-partial.pdf");
    fs::write(&source, fixture).unwrap();
    let mut store = open(&root.path().join(DB));
    let case = store.create_case("Synthetic partial PDF IBAN").unwrap();
    let head = &case.active_revision;
    let mut draft = store
        .txt_inspection(&case.id, head)
        .unwrap()
        .inspect_pdf(&source, &mut Partial)
        .unwrap();
    let original = draft.text().to_owned();
    let plan = store
        .prepare_pdf_review(&case.id, head, &mut draft)
        .unwrap();
    assert!(matches!(
        plan.pending.as_slice(), [item]
        if matches!(item.reason, anonym_core::txt::ReviewReason::Identifier)
    ));
    assert!(matches!(
        store.preview_pdf_txt(&case.id, head, &mut draft),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    assert!(matches!(
        store.export_pdf_txt(&case.id, head, draft.clone(), &target),
        Err(ExportError::Txt(TxtError::ReviewRequired))
    ));
    assert!(!target.exists());
    assert_eq!(store.case(&case.id).unwrap().active_revision, *head);
    store
        .resolve_pdf_review(&case.id, head, &mut draft, &[ReviewDecision::Substitute])
        .unwrap();
    let preview = store.preview_pdf_txt(&case.id, head, &mut draft).unwrap();
    let record = store
        .export_pdf_txt(&case.id, head, draft, &target)
        .unwrap();
    let output = fs::read_to_string(&target).unwrap();
    assert_eq!(output, preview.text);
    assert!(!output.contains(VALUE));
    assert_eq!(fs::read(&source).unwrap(), fixture);
    let revision = store.revision(&case.id, &record.revision_id).unwrap();
    assert_eq!(revision.dictionary.restore(&output).plain_text, original);
}
