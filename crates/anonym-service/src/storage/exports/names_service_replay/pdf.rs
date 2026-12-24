//! A PDF, with its own text or read by OCR, under the names review. Every
//! document and every value is invented.
use super::*;

const NATIVE: &[u8] = include_bytes!("../../../../tests/fixtures/case.pdf");

fn native(store: &Store, case: &str, source: &Path, engine: &mut Injected) -> TxtDraft {
    let expected = store.case(case).unwrap().active_revision;
    store
        .txt_inspection(case, &expected)
        .unwrap()
        .inspect_loaded_names(text_input(source), engine)
        .unwrap()
}

/// Answer every question in the most protective way and preview the copy.
fn prepared(store: &Store, draft: &mut TxtDraft) -> String {
    let names = affirm(&draft.names_plan().unwrap());
    let (standard, _) = store.inspect_names_standard_review(draft, &names).unwrap();
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    *draft.report_mut() = store.prepare_names_export(draft, &names, &answers).unwrap();
    let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
    store.preview_txt(&case, &revision, draft).unwrap().text
}

/// The copy of a PDF is Markdown: every other writer refuses it, and what is
/// written restores the projection the user approved.
fn published_as_markdown_only(store: &mut Store, mut draft: TxtDraft, folder: &Path) -> String {
    let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
    let projection = draft.text().to_owned();
    let preview = prepared(store, &mut draft);
    let refused = [
        store.export_txt(&case, &revision, draft.clone(), &folder.join("copie.txt")),
        store.export_ocr_pdf(&case, &revision, draft.clone(), &folder.join("copie.pdf")),
    ];
    for result in refused {
        assert!(result.is_err(), "a PDF was written in another format");
    }
    assert!(!folder.join("copie.txt").exists() && !folder.join("copie.pdf").exists());
    let target = folder.join("copie.md");
    store
        .export_ocr_markdown(&case, &revision, draft, &target)
        .unwrap();
    let written = fs::read_to_string(&target).unwrap();
    assert!(written.contains(&preview), "{written}");
    let restored = store.restore_pasted(&case, &written).unwrap().plain_text;
    assert!(restored.contains(&projection), "{restored}");
    written
}

#[test]
fn a_pdf_with_its_own_text_is_reviewed_by_name_and_saved_as_markdown() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("courrier.pdf");
    fs::write(&source, NATIVE).unwrap();
    let mut engine = Injected(&[("Éloïse Brumelle", "person", "person")], None);
    let draft = native(&store, &case, &source, &mut engine);
    assert!(draft.is_names() && draft.document_geometry().is_some());
    let written = published_as_markdown_only(&mut store, draft, temp.path());
    assert!(!written.contains("Brumelle"), "{written}");
}

/// The pages of an invented scan as the OCR review hands them over.
#[cfg(feature = "ocr-preview")]
fn scanned(
    store: &Store,
    case: &str,
    source: &Path,
    pages: Vec<OcrReviewedPage>,
    engine: &mut Injected,
) -> TxtDraft {
    fs::write(
        source,
        include_bytes!("../../../../tests/fixtures/ocr-review/signed.pdf"),
    )
    .unwrap();
    let (opened, bytes) = files::read_ocr_pdf_source(source).unwrap();
    let original = document::OcrReviewSource {
        source: opened,
        digest: Sha256::digest(&bytes).into(),
        page_count: pages.len(),
    };
    let expected = store.case(case).unwrap().active_revision;
    store
        .txt_inspection(case, &expected)
        .unwrap()
        .inspect_ocr_names(original, pages, engine)
        .unwrap()
}

#[cfg(feature = "ocr-preview")]
#[test]
fn a_scan_is_reviewed_by_name_and_saved_as_markdown() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("scan.pdf");
    let pages = vec![OcrReviewedPage::Transcribed(
        "Mme Zyrelle Vorzan écrit à zyrelle@exemple.invalid.".into(),
    )];
    let mut engine = Injected(&[("Zyrelle Vorzan", "person", "person")], None);
    let draft = scanned(&store, &case, &source, pages, &mut engine);
    assert!(draft.is_names() && draft.is_ocr());
    let written = published_as_markdown_only(&mut store, draft, temp.path());
    assert!(
        !written.contains("Vorzan") && !written.contains("zyrelle@"),
        "{written}"
    );
}
