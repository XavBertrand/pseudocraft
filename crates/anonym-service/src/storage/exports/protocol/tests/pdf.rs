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
                assert!(
                    matches!(plan.pending.as_slice(), [item] if matches!(item.reason, anonym_core::txt::ReviewReason::Identifier))
                );
                assert_eq!(draft.report().identifier_reviews().len(), 1);
                assert!(matches!(
                    store.preview_pdf_txt(&case.id, &head, &mut draft),
                    Err(ExportError::Txt(TxtError::ReviewRequired))
                ));
                assert!(matches!(
                    store.export_pdf_txt(&case.id, &head, draft.clone(), &target),
                    Err(ExportError::Txt(TxtError::ReviewRequired))
                ));
                assert!(!target.exists());
                assert_eq!(store.case(&case.id).unwrap().active_revision, head);
                let decision = if pdf_first {
                    ReviewDecision::Keep
                } else {
                    ReviewDecision::Substitute
                };
                store
                    .resolve_pdf_review(&case.id, &head, &mut draft, &[decision])
                    .unwrap();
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
                assert_eq!(preview.text.contains(IDENTIFIER), pdf_first);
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
        .resolve_pdf_review(&case.id, head, &mut draft, &[ReviewDecision::Substitute])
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
        store.resolve_pdf_review(&case.id, head, &mut pending, &[ReviewDecision::Keep]),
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
        .resolve_pdf_review(&case.id, head, &mut draft, &[ReviewDecision::Substitute])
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
