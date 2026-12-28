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
pub(super) fn prepared(store: &Store, draft: &mut TxtDraft) -> String {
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

/// The notes the review writes where it could not read are no text of the
/// document: nothing in them is asked, offered, replaced or remembered, even
/// when the case knows their words as names.
#[cfg(feature = "ocr-preview")]
#[test]
fn the_words_of_the_page_notes_are_never_names() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    // The case learns surnames which the notes also write.
    let first = temp.path().join("premier.txt");
    fs::write(&first, "M. Paul Page et Mme Lise Passage signent.\n").unwrap();
    let expected = store.case(&case).unwrap().active_revision;
    let mut draft = store
        .txt_inspection(&case, &expected)
        .unwrap()
        .inspect_loaded_names(
            text_input(&first),
            &mut Injected(&[("Paul Page", "person", "person")], None),
        )
        .unwrap();
    prepared(&store, &mut draft);
    store
        .export_txt(
            &case,
            &expected,
            draft,
            &temp.path().join("premier.anon.txt"),
        )
        .unwrap();

    let pages = vec![
        OcrReviewedPage::Transcribed(format!(
            "Mme Zyrelle Vorzan signe.\n{OCR_UNREADABLE}\n{OCR_MANUSCRIPT}\n469,50 {CHECK}\n{UNREAD}",
            CHECK = anonym_core::txt::CHECK_NUMBER_NOTE,
            UNREAD = anonym_core::txt::UNREAD_NUMBER_NOTE
        )),
        OcrReviewedPage::Omitted,
    ];
    let mut engine = Injected(&[("Zyrelle Vorzan", "person", "person")], None);
    let draft = scanned(
        &store,
        &case,
        &temp.path().join("scan.pdf"),
        pages,
        &mut engine,
    );
    let text = draft.text().to_owned();
    let notes: Vec<_> = OCR_MARKERS
        .iter()
        .flat_map(|note| text.match_indices(note))
        .map(|(at, note)| at..at + note.len())
        .collect();
    assert_eq!(notes.len(), 5);
    let review = store.names_review(&draft, &[]).unwrap();
    let shown = review
        .map
        .names
        .iter()
        .flat_map(|name| &name.occurrences)
        .chain(review.map.candidates.iter().flat_map(|c| &c.occurrences))
        .chain(review.map.replaced.iter().flat_map(|v| &v.occurrences))
        .chain(review.map.kept.iter().flat_map(|v| &v.occurrences))
        .copied()
        .chain(review.standard.entities.iter().map(|d| d.span()))
        .chain(
            review
                .standard
                .identifier_reviews()
                .iter()
                .map(|d| d.span()),
        );
    for span in shown {
        assert!(
            !notes
                .iter()
                .any(|n| span.start < n.end && n.start < span.end),
            "{:?}",
            &text[span.start..span.end]
        );
    }
    let written = published_as_markdown_only(&mut store, draft, temp.path());
    for note in OCR_MARKERS {
        assert!(written.contains(note), "{written}");
    }
    let memory = store.open_case(&case).unwrap().revision.dictionary;
    for word in [
        "TRANSCRITE",
        "ILLISIBLE",
        "MANUSCRITE",
        "TRANSCRIBED",
        "VÉRIFIER",
        "NOMBRE",
    ] {
        assert!(!memory.mappings().any(|m| m.original.contains(word)));
    }
}

/// Save as the desktop does, keeping the review so that it can be corrected.
pub(super) fn keep(
    store: &mut Store,
    mut draft: TxtDraft,
    actions: &[NameAction],
    to: &Path,
) -> String {
    let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
    let review = store.names_review(&draft, actions).unwrap();
    let answers: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    let prepared = store
        .prepare_names_actions(&draft, actions, &answers)
        .unwrap();
    let basis = anonym_core::txt::ReviewBasis::capture_names(draft.report()).unwrap();
    draft
        .record_review(basis, zeroize::Zeroizing::new("edits".into()))
        .unwrap();
    *draft.report_mut() = prepared;
    store.preview_txt(&case, &revision, &mut draft).unwrap();
    if to.exists() {
        draft.confirm_replacement(to).unwrap();
    }
    store
        .export_ocr_markdown(&case, &revision, draft, to)
        .unwrap()
        .id
}

/// A saved copy of a PDF is corrected, written over, listed and restored after
/// a restart; a PDF changed meanwhile is refused.
fn corrected_after_a_restart(
    original: &[u8],
    word: &str,
    draft: impl Fn(&Store, &str, &Path) -> TxtDraft,
) {
    let temp = tempfile::tempdir().unwrap();
    let database = temp.path().join("cases.db");
    let mut store = open(&database);
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("piece.pdf");
    fs::write(&source, original).unwrap();
    let first_draft = draft(&store, &case, &source);
    let projection = first_draft.text().to_owned();
    let target = temp.path().join("piece.anon.md");
    let first = keep(&mut store, first_draft, &[], &target);
    let first_copy = fs::read_to_string(&target).unwrap();

    drop(store);
    let mut store = open(&database);
    let active = store.case(&case).unwrap().active_revision;
    assert!(store.has_review_snapshot(&first).unwrap());
    assert_eq!(
        store.readable_since(&case, &first).unwrap(),
        Vec::<String>::new()
    );
    let (again, _, edits) = store.reopen_review(&case, &active, &first).unwrap();
    assert!(again.is_names() && again.is_pdf());
    assert_eq!(edits.as_str(), "edits");
    assert_eq!(again.text(), projection);
    assert_eq!(again.corrects(), Some(target.as_path()));
    // One more word hidden, written over the first copy.
    let at = projection.find(word).unwrap();
    let hide = [NameAction::HidePassage {
        start: at,
        end: at + word.len(),
    }];
    let second = keep(&mut store, again, &hide, &target);
    let second_copy = fs::read_to_string(&target).unwrap();
    assert!(first_copy.contains(word) && !second_copy.contains(word));
    assert_eq!(
        store.replaced_exports(&case).unwrap().get(&first),
        Some(&Some(second.clone()))
    );

    drop(store);
    let store = open(&database);
    for copy in [&first_copy, &second_copy] {
        let restored = store.restore_pasted(&case, copy).unwrap().plain_text;
        assert!(restored.contains(&projection), "{restored}");
    }

    // The PDF changed, then disappeared: refused, with its own reason.
    let active = store.case(&case).unwrap().active_revision;
    for change in [Some(&b"%PDF-1.4 autre"[..]), None] {
        match change {
            Some(bytes) => fs::write(&source, bytes).unwrap(),
            None => fs::remove_file(&source).unwrap(),
        }
        let (stale, _, _) = store.reopen_review(&case, &active, &second).unwrap();
        assert_eq!(
            store.names_review(&stale, &[]).err(),
            Some(ExportError::SourceChanged)
        );
    }
}

#[test]
fn a_saved_copy_of_a_native_pdf_is_corrected_after_a_restart() {
    corrected_after_a_restart(NATIVE, "confirme", |store, case, source| {
        let mut engine = Injected(&[("Éloïse Brumelle", "person", "person")], None);
        native(store, case, source, &mut engine)
    });
}

#[cfg(feature = "ocr-preview")]
#[test]
fn a_saved_copy_of_a_scan_is_corrected_after_a_restart() {
    let signed = include_bytes!("../../../../tests/fixtures/ocr-review/signed.pdf");
    corrected_after_a_restart(signed, "gabarit", |store, case, source| {
        let pages = vec![
            OcrReviewedPage::Transcribed("Mme Zyrelle Vorzan décrit le gabarit bleu.".into()),
            OcrReviewedPage::Omitted,
        ];
        let mut engine = Injected(&[("Zyrelle Vorzan", "person", "person")], None);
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
            .inspect_ocr_names(original, pages, &mut engine)
            .unwrap()
    });
}

/// A town the official list does not have, announced by a label or a signature
/// line in an invented scan, is replaced and restored.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_town_off_the_list_is_hidden_in_a_scan() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("scan.pdf");
    let pages = vec![OcrReviewedPage::Transcribed(
        "Mme Zyrelle Vorzan, à Zorvaque-en-Bréhaigne ;\nVille : Rocbruyant\nFait à Zorvaque-en-Bréhaigne, le 3 mars 2026."
            .into(),
    )];
    let mut engine = Injected(&[("Zyrelle Vorzan", "person", "person")], None);
    let draft = scanned(&store, &case, &source, pages, &mut engine);
    let written = published_as_markdown_only(&mut store, draft, temp.path());
    assert!(
        !written.contains("Zorvaque") && !written.contains("Rocbruyant"),
        "{written}"
    );
}
