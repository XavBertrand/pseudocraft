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

/// One observation over an invented page, its copy saved and restored.
#[cfg(feature = "ocr-preview")]
struct Noted {
    store: Store,
    case: String,
    folder: tempfile::TempDir,
    /// What the last review asked.
    asked: std::cell::RefCell<Vec<String>>,
}

#[cfg(feature = "ocr-preview")]
impl Noted {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut store = open(&folder.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        Self {
            store,
            case,
            folder,
            asked: Default::default(),
        }
    }

    /// The review of `text` when the model reads `part` as `label`: nothing it
    /// shows touches a note, and the copy keeps every note.
    fn copy(&self, text: &str, part: &str, label: &str) -> (TxtDraft, String) {
        let role = ["person", "full_name", "first_name", "last_name"]
            .iter()
            .find(|&&name| name == label)
            .map_or("", |_| label);
        // With no `part`, the model proposes the person alone.
        let mut seen = vec![("Zyrelle Vorzan", "person", "person")];
        if !part.is_empty() {
            seen.push((
                String::leak(part.into()),
                String::leak(label.into()),
                String::leak(role.into()),
            ));
        }
        let seen: &'static [(&'static str, &'static str, &'static str)] = seen.leak();
        let mut draft = scanned(
            &self.store,
            &self.case,
            &self.folder.path().join("scan.pdf"),
            vec![OcrReviewedPage::Transcribed(text.into())],
            &mut Injected(seen, None),
        );
        let why = format!("{label} {part:?} in {text:?}");
        let review = self
            .store
            .names_review(&draft, &[])
            .unwrap_or_else(|e| panic!("{why}: {e:?}"));
        let shown = draft.text().to_owned();
        let notes = note_ranges(&shown);
        *self.asked.borrow_mut() = review
            .map
            .candidates
            .iter()
            .flat_map(|c| &c.occurrences)
            .copied()
            .chain(
                review
                    .standard
                    .identifier_reviews()
                    .iter()
                    .map(|d| d.span()),
            )
            .map(|span| shown[span.start..span.end].to_owned())
            .collect();
        let spans = review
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
        for span in spans {
            assert!(
                !notes
                    .iter()
                    .any(|n| span.start < n.end && n.start < span.end),
                "{why}: {:?} is shown",
                &shown[span.start..span.end]
            );
        }
        let copy = prepared(&self.store, &mut draft);
        for note in OCR_MARKERS {
            assert_eq!(
                shown.matches(note).count(),
                copy.matches(note).count(),
                "{why}: {copy:?}"
            );
        }
        assert!(
            !copy.contains("Zyrelle") && !copy.contains("Vorzan"),
            "{why}: {copy:?}"
        );
        (draft, copy)
    }
}

#[cfg(feature = "ocr-preview")]
fn note_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    OCR_MARKERS
        .iter()
        .flat_map(|note| text.match_indices(note))
        .map(|(at, note)| at..at + note.len())
        .collect()
}

/// A proposal of the model which holds a note, cuts into it or lies in it is
/// cut around it: the note stays, and what stands beside it is hidden as it
/// would be without the note.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_proposal_touching_a_page_note_is_cut_around_it() {
    let labels: Vec<String> = serde_json::from_str(include_str!(
        "../../../../../anonym-core/src/nemo_s2_labels.json"
    ))
    .unwrap();
    let every: Vec<&str> = labels.iter().map(String::as_str).collect();
    let few = [
        "person",
        "last_name",
        "organization_name",
        "city",
        "address",
        "date",
        "government_id",
    ];
    let bench = Noted::new();
    for (number, note) in OCR_MARKERS.into_iter().enumerate() {
        let inner = &note[1..note.len() - 1];
        let (head, tail) = inner.split_at(inner.find(' ').unwrap());
        let text = format!("Mme Zyrelle Vorzan signe avec Brumelot {note} Solvaret ensuite.");
        let parts = [
            note.to_owned(),
            inner.to_owned(),
            format!("Brumelot {note}"),
            format!("{note} Solvaret"),
            format!("Brumelot {note} Solvaret"),
            format!("Brumelot [{head}"),
            format!("{}] Solvaret", tail.trim_start()),
        ];
        // Every label on one note, the telling ones on the others.
        let labels: &[&str] = if number == 3 { &every } else { &few };
        for &label in labels {
            // What the same label does of a name with no note beside it.
            let alone = ["Brumelot", "Solvaret"].map(|name| {
                let (_, copy) = bench.copy(&text, name, label);
                !copy.contains(name)
            });
            for part in &parts {
                let (_, copy) = bench.copy(&text, part, label);
                for (name, hidden) in ["Brumelot", "Solvaret"].into_iter().zip(alone) {
                    let proposed = part.contains(name);
                    assert!(
                        !(proposed && hidden && copy.contains(name)),
                        "{label} {part:?}: {name} is left in {copy:?}"
                    );
                }
            }
        }
        // Across lines, beside an address and beside a date.
        let text = format!(
            "Mme Zyrelle Vorzan signe.\nCabinet\n{note}\nOrvalis, 12 rue des Ormes {note}\n\
             38000 Grenoble. Né le 12/03/1979 {note} fin."
        );
        for part in [
            format!("Cabinet\n{note}\nOrvalis"),
            format!("Cabinet\n[{head}"),
            format!("12 rue des Ormes {note}\n38000 Grenoble"),
            format!("12/03/1979 {note}"),
        ] {
            for label in few {
                let (_, copy) = bench.copy(&text, &part, label);
                assert!(
                    !copy.contains("rue des Ormes"),
                    "{label} {part:?}: {copy:?}"
                );
                assert!(!copy.contains("12/03/1979"), "{label} {part:?}: {copy:?}");
                if label == "address" {
                    // The copy restores exactly what the user approved.
                    let mut other = Noted::new();
                    let (draft, _) = other.copy(&text, &part, label);
                    let (case, revision) = (other.case.clone(), draft.revision_id.clone());
                    let projection = draft.text().to_owned();
                    let target = other.folder.path().join("copie.md");
                    other
                        .store
                        .export_ocr_markdown(&case, &revision, draft, &target)
                        .unwrap();
                    let written = fs::read_to_string(&target).unwrap();
                    let restored = other.store.restore_pasted(&case, &written).unwrap();
                    assert!(restored.plain_text.contains(&projection));
                }
            }
        }
    }
}

/// An address parted by notes, wherever they fall, is hidden on both sides
/// without a question, whichever side the model proposes.
#[cfg(feature = "ocr-preview")]
#[test]
fn an_address_parted_by_notes_is_hidden_whole() {
    const WORDS: [&str; 6] = ["17", "Allée", "Brancin", "70000", "Vesoul", ""];
    let bench = Noted::new();
    let mut other = Noted::new();
    for note in OCR_MARKERS {
        // Before each word of the address, then before two of them.
        let places = (0..5).map(|at| vec![at]).chain([vec![2, 3], vec![1, 4]]);
        for at in places {
            for gap in [" ", "\n"] {
                let mut address = String::new();
                for (index, word) in WORDS.iter().enumerate().take(5) {
                    if at.contains(&index) {
                        address.push_str(note);
                        address.push_str(gap);
                    }
                    address.push_str(word);
                    // Line breaks stand around the notes.
                    if index < 4 {
                        address.push_str(if at.contains(&(index + 1)) { gap } else { " " });
                    }
                }
                let text = format!("Mme Zyrelle Vorzan demeurant {address}, a déposé plainte.");
                let first = address.find(note).unwrap();
                let left = address[..first].trim_end();
                let right = address[first + note.len()..].trim_start();
                for (part, label) in [
                    ("", ""),
                    (left, "street_address"),
                    (right, "address"),
                    (address.as_str(), "address"),
                ] {
                    // A note before the whole address leaves no left side.
                    let (_, copy) = bench.copy(&text, part, label);
                    let why = format!("{label} {part:?} in {text:?}: {copy:?}");
                    for word in ["Allée Brancin", "Brancin", "70000", "Vesoul"] {
                        assert!(!copy.contains(word), "{why}");
                    }
                    assert!(!copy.contains("17 Allée"), "{why}");
                    let asked = bench.asked.borrow();
                    assert!(asked.is_empty(), "{why}: {asked:?} is asked");
                }
                // The copy restores exactly what the user approved.
                let (draft, _) = other.copy(&text, "", "");
                let (case, revision) = (other.case.clone(), draft.revision_id.clone());
                let projection = draft.text().to_owned();
                let target = other.folder.path().join("copie.md");
                let _ = fs::remove_file(&target);
                other
                    .store
                    .export_ocr_markdown(&case, &revision, draft, &target)
                    .unwrap();
                let written = fs::read_to_string(&target).unwrap();
                let restored = other.store.restore_pasted(&case, &written).unwrap();
                assert!(restored.plain_text.contains(&projection), "{text:?}");
                other = Noted::new();
            }
        }
    }
}

/// An invented line, what the model proposes there, what the review asks and
/// what the copy must hide or keep.
#[cfg(feature = "ocr-preview")]
struct Line {
    text: &'static str,
    proposed: &'static [(&'static str, &'static str, &'static str)],
    asked: &'static [&'static str],
    hidden: &'static [&'static str],
    kept: &'static [&'static str],
}

/// The false names of a list of exhibits and of a parent's submissions: the
/// words which say what something is stay readable without a question, and the
/// name or the town beside them stays hidden.
#[cfg(feature = "ocr-preview")]
#[test]
fn words_which_say_what_something_is_are_neither_asked_nor_hidden() {
    const LINES: [Line; 32] = [
        // A capital without its accent, on the line after a name.
        Line {
            text: "Courrier de Me Ollivrin\n4. Echanges de courriels",
            proposed: &[
                ("Ollivrin", "last_name", "last_name"),
                ("Echanges de courriels", "email", ""),
            ],
            asked: &[],
            hidden: &["Ollivrin"],
            kept: &["4. Echanges de courriels"],
        },
        Line {
            text: "Les enfants étaient inscrits au Lycée de Vesoul.",
            proposed: &[("Lycée de Vesoul", "organization_name", "")],
            asked: &[],
            hidden: &["Vesoul"],
            kept: &["au Lycée de "],
        },
        Line {
            text: "Elle a été suivie au CHU de\nDole.",
            proposed: &[("CHU de\nDole", "organization_name", "")],
            asked: &[],
            hidden: &["Dole"],
            kept: &["au CHU de\n"],
        },
        Line {
            text: "Pièce 4 : Echanges de courriels Collège de Dole",
            proposed: &[("Echanges de courriels Collège de Dole", "email", "")],
            asked: &[],
            hidden: &["Dole"],
            kept: &["Echanges de courriels Collège de "],
        },
        Line {
            text: "Pièce 5 : Courrier de Me\nOllivrin",
            proposed: &[("Courrier de Me\nOllivrin", "email", "")],
            asked: &[],
            hidden: &["Ollivrin"],
            kept: &["Courrier de Me\n"],
        },
        Line {
            text: "Pièce 3 : Lettre au Procureur",
            proposed: &[("Lettre au Procureur", "email", "")],
            asked: &[],
            hidden: &[],
            kept: &["Lettre au Procureur"],
        },
        Line {
            text: "Pièce 8 : Lettre simple",
            proposed: &[("Lettre simple", "email", "")],
            asked: &[],
            hidden: &[],
            kept: &["Lettre simple"],
        },
        Line {
            text: "Pièce 9 : lettre simple avril 2021",
            proposed: &[("lettre simple avril 2021", "email", "")],
            asked: &[],
            hidden: &[],
            kept: &["lettre simple avril 2021"],
        },
        Line {
            text: "Pôle du Tribunal – Greffe 2",
            proposed: &[("Pôle du Tribunal – Greffe", "organization_name", "")],
            asked: &[],
            hidden: &[],
            kept: &["Pôle du Tribunal – Greffe 2"],
        },
        Line {
            text: "Il est parti au mois de Mars, sans prévenir.",
            proposed: &[],
            asked: &[],
            hidden: &[],
            kept: &["au mois de Mars"],
        },
        Line {
            text: "Il est sergent au 41e RBX de Dole.",
            proposed: &[("41e RBX de Dole", "organization_name", "")],
            asked: &["41e"],
            hidden: &["Dole"],
            kept: &[" RBX de "],
        },
        Line {
            text: "Il est sergent au 57ème du BQT.",
            proposed: &[("57ème du BQT", "organization_name", "")],
            asked: &["57ème"],
            hidden: &[],
            kept: &[" du BQT."],
        },
        Line {
            text: "Pièce 5 : Courrier du Président Mars",
            proposed: &[("Courrier du Président Mars", "email", "")],
            asked: &["Courrier du Président Mars"],
            hidden: &[],
            kept: &[],
        },
        Line {
            text: "Entendu par le Juge Avril.",
            proposed: &[("Juge Avril", "email", "")],
            asked: &["Juge Avril"],
            hidden: &[],
            kept: &[],
        },
        Line {
            text: "Pièce 6 : Lettre de Mars",
            proposed: &[("Lettre de Mars", "email", "")],
            asked: &[],
            hidden: &[],
            kept: &["Lettre de Mars"],
        },
        Line {
            text: "Pièce 4 : Courrier de Mme Mars",
            proposed: &[("Mme Mars", "email", "")],
            asked: &["Mars"],
            hidden: &[],
            kept: &["Courrier de Mme "],
        },
        Line {
            text: "Il sert au 41ème RIMa de Vesoul.",
            proposed: &[("41ème RIMa de Vesoul", "address", "")],
            asked: &["41ème"],
            hidden: &["Vesoul"],
            kept: &[" RIMa de "],
        },
        Line {
            text: "Reçu au CSA du 41ème RIMa. Il sert au 41ème RIMa.",
            proposed: &[("CSA du 41ème RIMa", "organization_name", "")],
            asked: &["41ème", "41ème"],
            hidden: &[],
            kept: &["Reçu au CSA du ", " RIMa. Il sert au "],
        },
        Line {
            text: "Sylvie Vorzan est là. Un courrier du Collège de Sylvie.",
            proposed: &[
                ("Sylvie Vorzan", "person", ""),
                ("Collège de Sylvie", "organization_name", ""),
            ],
            asked: &[],
            hidden: &["Sylvie"],
            kept: &["Collège de "],
        },
        Line {
            text: "Sylvie Vorzan est là. Le Lycée de Sylvie a appelé.",
            proposed: &[
                ("Sylvie Vorzan", "person", ""),
                ("Lycée de Sylvie", "organization_name", ""),
            ],
            asked: &[],
            hidden: &["Sylvie"],
            kept: &["Lycée de "],
        },
        Line {
            text: "Vu avec Mme Lycée hier.",
            proposed: &[("Mme Lycée", "person", "")],
            asked: &[],
            hidden: &[],
            kept: &[],
        },
        Line {
            text: "Mme Vorzan a écrit au conseil départemental de Haute Saône.\nLe conseil départemental de la Haute-Saône a répondu.\nLe conseil départemental de Loire Atlantique a fixé un rendez-vous.",
            proposed: &[
                ("conseil départemental de Haute Saône", "email", ""),
                (
                    "conseil départemental de la Haute-Saône",
                    "organization_name",
                    "",
                ),
                (
                    "conseil départemental de Loire Atlantique",
                    "organization_name",
                    "",
                ),
            ],
            asked: &[],
            hidden: &["Haute Saône", "Haute-Saône", "Loire Atlantique"],
            kept: &[
                "au conseil départemental de ",
                "Le conseil départemental de",
            ],
        },
        Line {
            text: "Le CMP et le CMPP ont répondu.",
            proposed: &[
                ("CMPP", "organization_name", ""),
                ("CMP", "organization_name", ""),
            ],
            asked: &[],
            hidden: &[],
            kept: &["CMP et le CMPP"],
        },
        Line {
            text: "Suivi par le CMP BRANCIN depuis.",
            proposed: &[("CMP BRANCIN", "organization_name", "")],
            asked: &[],
            hidden: &["BRANCIN"],
            kept: &["le CMP "],
        },
        Line {
            text: "La société CMP Services SARL a écrit.",
            proposed: &[("CMP Services SARL", "organization_name", "")],
            asked: &[],
            hidden: &["CMP Services"],
            kept: &[],
        },
        Line {
            text: "Elle tombe du 4ème étage, une 3ème fois.",
            proposed: &[("4ème étage", "address", ""), ("3ème fois", "date", "")],
            asked: &[],
            hidden: &[],
            kept: &["4ème étage, une 3ème fois"],
        },
        Line {
            text: "La garde des en-\nfants est fixée.",
            proposed: &[("fants", "person", "")],
            asked: &[],
            hidden: &[],
            kept: &["en-\nfants"],
        },
        Line {
            text: "La résidence des en\nfants, chez la mère.",
            proposed: &[("fants,", "person", "")],
            asked: &[],
            hidden: &[],
            kept: &["en\nfants"],
        },
        Line {
            text: "Pôle du Tribunal – Greffe\nCONCLUSIONS\nPOUR\nMonsieur Gaspard Lormeyne",
            proposed: &[
                ("Pôle du Tribunal – Greffe", "organization_name", ""),
                ("Gaspard Lormeyne", "person", "person"),
            ],
            asked: &[],
            hidden: &["Lormeyne"],
            kept: &["Greffe\nCONCLUSIONS\nPOUR\n"],
        },
        // No unit after these ranks: "BC" is asked as any unknown capitals.
        Line {
            text: "Voir les numéros 3e RG et 2e BC.",
            proposed: &[],
            asked: &["BC"],
            hidden: &[],
            kept: &["3e RG et 2e BC"],
        },
        Line {
            text: "Il est affecté au 132e régiment, à sa demande.",
            proposed: &[("132e régiment", "organization_name", "")],
            asked: &["132e"],
            hidden: &[],
            kept: &[" régiment,"],
        },
        Line {
            text: "Affaire suivie.\nCabinet B\nN° RG 23/01234",
            proposed: &[],
            asked: &[],
            hidden: &["23/01234"],
            kept: &["Cabinet B\nN° RG"],
        },
    ];
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    for (number, line) in LINES.into_iter().enumerate() {
        let case = store
            .create_case(&format!("synthetique {number}"))
            .unwrap()
            .id;
        // One person in every text, so that a copy has something to replace.
        let text = format!("Mme Zyrelle Vorzan signe.\n{}", line.text);
        let mut proposed = vec![("Zyrelle Vorzan", "person", "person")];
        proposed.extend_from_slice(line.proposed);
        let mut draft = scanned(
            &store,
            &case,
            &temp.path().join("scan.pdf"),
            vec![OcrReviewedPage::Transcribed(text)],
            &mut Injected(proposed.leak(), None),
        );
        let review = store.names_review(&draft, &[]).unwrap();
        let shown = draft.text().to_owned();
        let asked: Vec<&str> = review
            .map
            .candidates
            .iter()
            .flat_map(|c| &c.occurrences)
            .copied()
            .chain(
                review
                    .standard
                    .identifier_reviews()
                    .iter()
                    .map(|d| d.span()),
            )
            .map(|span| &shown[span.start..span.end])
            .collect();
        assert_eq!(asked, line.asked, "{:?}", line.text);
        let copy = prepared(&store, &mut draft);
        for hidden in line.hidden {
            assert!(!copy.contains(hidden), "{hidden:?} in {copy:?}");
        }
        for kept in line.kept {
            assert!(copy.contains(kept), "{kept:?} not in {copy:?}");
        }
    }
}

#[cfg(feature = "ocr-preview")]
#[test]
fn a_surname_which_is_a_month_is_not_left_where_it_names_the_sender() {
    let bench = Noted::new();
    let text = "Mme Zyrelle Vorzan signe avec M. Paul Mars.\nPièce 6 : Lettre de Mars";
    let (_, copy) = bench.copy(text, "Paul Mars", "person");
    let asked = bench.asked.borrow();
    assert!(
        !copy.contains("Lettre de Mars") || asked.iter().any(|a| a.contains("Mars")),
        "{copy:?} {asked:?}"
    );
}

/// A surname which is also an office, after a given name the model reads as a
/// person's, is hidden there; elsewhere the word stays the office.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_surname_which_is_an_office_is_hidden_after_its_given_name() {
    let mut bench = Noted::new();
    for (text, part, kept, readable) in [
        (
            "Mme Zyrelle Vorzan signe avec Monsieur Gaspard Juge. Le Juge aux affaires \
             familiales entend le juge.",
            "Gaspard Juge",
            "Le Juge aux affaires familiales entend le juge.",
            false,
        ),
        (
            "Mme Zyrelle Vorzan signe avec Monsieur Gaspard Brumelot, juge.",
            "Gaspard Brumelot",
            ", juge.",
            true,
        ),
        (
            "Mme Zyrelle Vorzan signe avec le Juge Brumelot.",
            "Juge Brumelot",
            "le Juge ",
            true,
        ),
    ] {
        let (draft, copy) = bench.copy(text, part, "person");
        assert!(copy.contains(kept), "{copy:?}");
        assert!(!copy.contains("Gaspard Juge"), "{copy:?}");
        if !readable {
            assert_eq!(copy.matches("Juge").count(), 1, "{copy:?}");
        }
        let (case, revision) = (bench.case.clone(), draft.revision_id.clone());
        let projection = draft.text().to_owned();
        let target = bench.folder.path().join("copie.md");
        let _ = fs::remove_file(&target);
        bench
            .store
            .export_ocr_markdown(&case, &revision, draft, &target)
            .unwrap();
        let written = fs::read_to_string(&target).unwrap();
        let restored = bench.store.restore_pasted(&case, &written).unwrap();
        assert!(restored.plain_text.contains(&projection), "{text:?}");
        bench = Noted::new();
    }
}

/// A header of conclusions: the names of the firms, then headings.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_header_of_firm_names_is_asked_and_its_headings_stay_readable() {
    const HEADER: &str = concat!(
        "Tancrède OLLIVRIN MARSOUDE\n",
        "SELARL XK-WZ\n",
        "12 avenue des Lilas\n",
        "70000 VESOUL\n",
        "Tél : 03.84.00.00.00\n",
        "RESEAU ORVALIS\n",
        "BRANCIN - OLLIVRIN MARSOUDE\n",
        "PELVOZAN - DRUSSET\n",
        "TRIBUNAL JUDICIAIRE DE VESOUL\n",
        "Affaire : LORMEYNE/VASTREL - 2214 - ABC -\n",
        "N/Réf. : 21.10432/TOM\n",
        "V/Réf : TJ – JAF VESOUL\n",
        "Pôle du Tribunal – Greffe\n",
        "CONCLUSIONS\n",
        "POUR\n",
        "Monsieur\n",
        "Gaspard\n",
        "LORMEYNE,\n",
        "né\n",
        "le\n",
        "12/03/1980\n",
        "à\n",
        "DOLE,\n",
        "demeurant 7 rue des Noyers 39100 DOLE,\n",
        "Ayant pour avocat Maître Tancrède OLLIVRIN MARSOUDE\n",
        "CONTRE\n",
        "Madame Ornella VASTREL, née le 04/04/1981, demeurant 12 Impasse [NOMBRE À VÉRIFIER]\n",
        "Brancin 70000 VESOUL,\n",
        "Ayant pour avocat Maître Romane QUINTREC\n",
    );
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let mut draft = scanned(
        &store,
        &case,
        &temp.path().join("scan.pdf"),
        vec![OcrReviewedPage::Transcribed(HEADER.into())],
        &mut Injected(
            &[
                ("Tancrède OLLIVRIN MARSOUDE", "person_name", "person"),
                ("ORVALIS\nBRANCIN", "organization_name", ""),
                ("TRIBUNAL JUDICIAIRE DE VESOUL", "organization_name", ""),
                ("Pôle du Tribunal – Greffe", "organization_name", ""),
                ("Monsieur\nGaspard\nLORMEYNE", "person_name", "person"),
                ("7 rue des Noyers", "street_address", ""),
                ("Madame Ornella VASTREL", "person_name", "person"),
                ("Romane QUINTREC", "person_name", "person"),
            ],
            None,
        ),
    );
    let review = store.names_review(&draft, &[]).unwrap();
    let shown = draft.text().to_owned();
    let asked: Vec<&str> = review
        .map
        .candidates
        .iter()
        .flat_map(|c| &c.occurrences)
        .copied()
        .chain(
            review
                .standard
                .identifier_reviews()
                .iter()
                .map(|d| d.span()),
        )
        .map(|span| &shown[span.start..span.end])
        .collect();
    let asked_once = asked.iter().filter(|&&word| word == "DRUSSET").count();
    assert_eq!(asked_once, 1, "{asked:?}");
    let copy = prepared(&store, &mut draft);
    assert!(!copy.contains("PELVOZAN"), "{copy:?}");
    assert!(copy.contains("\nCONCLUSIONS\nPOUR\n"), "{copy:?}");
    assert!(copy.contains("\nCONTRE\n"), "{copy:?}");
}

/// One unit written three times: one answer for its number, everywhere.
#[cfg(feature = "ocr-preview")]
#[test]
fn one_answer_for_a_unit_applies_wherever_it_is_written() {
    let bench = Noted::new();
    let text = "Mme Zyrelle Vorzan signe. Reçu au CSA du 41ème RIMa. Par le CSA du 41ème RIMa. \
                Il sert au 41ème RIMa.";
    let (_, copy) = bench.copy(text, "CSA du 41ème RIMa", "organization_name");
    assert_eq!(*bench.asked.borrow(), ["41ème"; 3], "{copy:?}");
    assert!(!copy.contains("41ème"), "{copy:?}");
    assert_eq!(copy.matches(" RIMa").count(), 3, "{copy:?}");
}

/// What the screen sends once the unit's one question is answered, "leave" or
/// another category, applies wherever the unit is written.
#[cfg(feature = "ocr-preview")]
#[test]
fn leaving_or_recategorizing_a_unit_applies_wherever_it_is_written() {
    const TEXT: &str = "Mme Zyrelle Vorzan signe. Reçu au CSA du 41ème RIMa. Par le CSA du \
                        41ème RIMa. Il sert au 41ème RIMa.";
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    for (number, leave) in [true, false].into_iter().enumerate() {
        let case = store
            .create_case(&format!("synthetique {number}"))
            .unwrap()
            .id;
        let mut draft = scanned(
            &store,
            &case,
            &temp.path().join("scan.pdf"),
            vec![OcrReviewedPage::Transcribed(TEXT.into())],
            &mut Injected(
                &[
                    ("Zyrelle Vorzan", "person", "person"),
                    ("CSA du 41ème RIMa", "organization_name", ""),
                ],
                None,
            ),
        );
        let start = draft.text().find("41ème").unwrap();
        let actions: Vec<NameAction> = if leave {
            Vec::new()
        } else {
            vec![
                serde_json::from_value(serde_json::json!({"action": "recategorize",
                "start": start, "end": start + "41ème".len(), "category": "person"}))
                .unwrap(),
            ]
        };
        let review = store.names_review(&draft, &actions).unwrap();
        let answers: Vec<_> = review
            .standard
            .identifier_reviews()
            .iter()
            .map(|_| {
                if leave {
                    ReviewDecision::Keep
                } else {
                    ReviewDecision::Mask
                }
            })
            .collect();
        *draft.report_mut() = store
            .prepare_names_actions(&draft, &actions, &answers)
            .unwrap();
        let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
        let copy = store
            .preview_txt(&case, &revision, &mut draft)
            .unwrap()
            .text;
        let left = if leave { 3 } else { 0 };
        assert_eq!(copy.matches("41ème").count(), left, "{copy:?}");
        assert_eq!(copy.matches(" RIMa").count(), 3, "{copy:?}");
    }
}

/// A word of a note which is also taken for a name: the note is not rewritten,
/// and the last control, which reads the whole copy, refuses it.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_name_the_note_also_writes_is_refused_with_its_code() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let note = anonym_core::txt::PAGE_OMITTED_NOTE;
    let text = format!("Mme Zyrelle Vorzan voit Page\n\nRoux {note}");
    let mut draft = scanned(
        &store,
        &case,
        &temp.path().join("s.pdf"),
        vec![OcrReviewedPage::Transcribed(text)],
        &mut Injected(&[("Page\n\nRoux", "person", "person")], None),
    );
    let names = affirm(&draft.names_plan().unwrap());
    *draft.report_mut() = store.prepare_names_export(&draft, &names, &[]).unwrap();
    assert!(
        draft
            .report()
            .entities
            .iter()
            .all(|d| !draft.text()[d.span().start..d.span().end].contains("PAGE"))
    );
    let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
    assert!(matches!(
        store.preview_txt(&case, &revision, &mut draft),
        Err(ExportError::Txt(TxtError::NameResidual))
    ));
}

/// A passage the user hides or declares across a note is hidden around it.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_passage_the_user_adds_across_a_page_note_is_cut_around_it() {
    let bench = Noted::new();
    let note = anonym_core::txt::CHECK_NUMBER_NOTE;
    let text = format!("Mme Zyrelle Vorzan signe avec brumelot {note} solvaret ensuite.");
    let draft = scanned(
        &bench.store,
        &bench.case,
        &bench.folder.path().join("scan.pdf"),
        vec![OcrReviewedPage::Transcribed(text.clone())],
        &mut Injected(&[("Zyrelle Vorzan", "person", "person")], None),
    );
    let start = draft.text().find("brumelot").unwrap();
    let end = draft.text().find("solvaret").unwrap() + "solvaret".len();
    for action in [
        NameAction::AddName { start, end },
        NameAction::HidePassage { start, end },
    ] {
        let mut draft = draft.clone();
        let review = bench
            .store
            .names_review(&draft, std::slice::from_ref(&action))
            .unwrap();
        let prepared = bench
            .store
            .prepare_names_actions(
                &draft,
                std::slice::from_ref(&action),
                &review
                    .standard
                    .identifier_reviews()
                    .iter()
                    .map(|_| ReviewDecision::Mask)
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        *draft.report_mut() = prepared;
        let (case, revision) = (bench.case.clone(), draft.revision_id.clone());
        let copy = bench
            .store
            .preview_txt(&case, &revision, &mut draft)
            .unwrap()
            .text;
        assert!(
            copy.contains(note) && !copy.contains("brumelot") && !copy.contains("solvaret"),
            "{copy:?}"
        );
    }
}

/// A surname which is also a month or a grammatical word never stays readable
/// after a civil title without a question, whatever the model proposes.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_surname_which_is_an_ordinary_word_is_asked_after_a_title() {
    const TITLE: &[(&str, &str, &str)] = &[("Mme Le", "person", "person")];
    for (text, name, rows) in [
        ("Mme Le Du signe.", "Du", &[][..]),
        ("Mme Le Du signe.", "Du", TITLE),
        ("Mme Le\nDu signe.", "Du", &[]),
        ("Mme Le\nDu signe.", "Du", TITLE),
        ("Mme LE DU signe.", "DU", &[]),
        ("Mme Du signe.", "Du", &[]),
        ("M. Mars signe.", "Mars", &[]),
        ("Mme Le Mars signe.", "Mars", TITLE),
        ("M. Mars signe.", "Mars", &[("Mars", "person", "person")]),
        ("M. Yann Le Du signe.", "Du", &[]),
        ("Mme Le Du signe. Le Du confirme.", "Du", &[]),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        let pages = vec![OcrReviewedPage::Transcribed(text.into())];
        let mut draft = scanned(
            &store,
            &case,
            &temp.path().join("s.pdf"),
            pages,
            &mut Injected(rows, None),
        );
        prepared(&store, &mut draft);
        let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
        let copy = store
            .preview_txt(&case, &revision, &mut draft)
            .unwrap()
            .text;
        assert!(
            !copy
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == name),
            "{text:?} {rows:?} {copy:?}"
        );
    }
}

/// A function written after a title is nobody's name.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_function_after_a_title_asks_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let text = "M. Le Président et Mme Le Juge statuent en mars. M. Xavier Vorzan signe.";
    let draft = scanned(
        &store,
        &case,
        &temp.path().join("s.pdf"),
        vec![OcrReviewedPage::Transcribed(text.into())],
        &mut Injected(&[], None),
    );
    let names = affirm(&draft.names_plan().unwrap());
    let (standard, _) = store.inspect_names_standard_review(&draft, &names).unwrap();
    assert!(standard.identifier_reviews().is_empty());
}

/// A name and the date after it, proposed as one block, are parted: the name
/// is hidden everywhere, and the date follows the rule of dates.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_name_proposed_with_its_date_is_parted_from_it() {
    for (text, block, label, role, gone) in [
        (
            "Il voit Brumelot 31/12/2015 puis Brumelot revient.",
            "Brumelot 31/12/2015",
            "person",
            "person",
            &["Brumelot"][..],
        ),
        (
            "Il voit Brumelot né le 12/03/1979 puis Brumelot revient.",
            "Brumelot né le 12/03/1979",
            "person",
            "person",
            &["Brumelot", "12/03/1979"],
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        let rows: &'static [(&str, &str, &str)] = Box::leak(Box::new([(block, label, role)]));
        let mut draft = scanned(
            &store,
            &case,
            &temp.path().join("s.pdf"),
            vec![OcrReviewedPage::Transcribed(text.into())],
            &mut Injected(rows, None),
        );
        let copy = prepared(&store, &mut draft);
        assert!(
            gone.iter().all(|value| !copy.contains(value)),
            "{label}: {copy:?}"
        );
    }
}

/// A proposal made only of functions, legal forms, months or institutions asks
/// nothing and stays readable; a title or a given name beside it keeps the
/// question.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_proposal_which_names_nobody_asks_nothing() {
    let asked = |text: &str, rows: &'static [(&'static str, &'static str, &'static str)]| {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        let draft = scanned(
            &store,
            &case,
            &temp.path().join("s.pdf"),
            vec![OcrReviewedPage::Transcribed(text.into())],
            &mut Injected(rows, None),
        );
        let names = affirm(&draft.names_plan().unwrap());
        let (standard, _) = store.inspect_names_standard_review(&draft, &names).unwrap();
        standard.identifier_reviews().len()
    };
    let text = "La SELARL saisit le Procureur de la République. Echanges sur facebook en Mars.";
    for rows in [
        &[("SELARL", "organization_name", "")][..],
        &[("SELARL", "person", "person")],
        &[("Procureur de la République", "person", "person")],
        &[("facebook", "person", "person")],
        &[("Mars", "person", "person")],
    ] {
        assert_eq!(asked(text, rows), 0, "{rows:?}");
    }
    assert_eq!(
        asked("Il voit M. Mars ce soir.", &[("Mars", "person", "person")]),
        1
    );
}

/// A named establishment is asked and hidden by default: only its type stays.
#[cfg(feature = "ocr-preview")]
#[test]
fn a_named_establishment_keeps_only_its_type() {
    for (text, name, rows) in [
        (
            "Il va au Collège de Zorvany chaque jour.",
            "Zorvany",
            &[("Collège de", "organization_name", "")][..],
        ),
        ("Elle est au lycée de\nZorvany depuis peu.", "Zorvany", &[]),
        ("Il travaille au CHU de Zorvany.", "Zorvany", &[]),
        ("Suivi à l'hôpital Clairval ce mois.", "Clairval", &[]),
        ("Affecté au 132e régiment depuis mai.", "132e", &[]),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        let mut draft = scanned(
            &store,
            &case,
            &temp.path().join("s.pdf"),
            vec![OcrReviewedPage::Transcribed(text.into())],
            &mut Injected(rows, None),
        );
        let copy = prepared(&store, &mut draft);
        assert!(!copy.contains(name), "{text:?} {copy:?}");
    }
}
