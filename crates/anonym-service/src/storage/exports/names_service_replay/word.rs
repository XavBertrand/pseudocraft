//! A Word document under the names review. Every document and value is invented.
use super::*;
use crate::{document::Loaded, word::fixtures::*};

const NAME: &str = "Zyrelle Vorzan";

fn source(folder: &Path) -> std::path::PathBuf {
    let image = r#"<w:p><w:r><w:drawing/></w:r></w:p>"#;
    let body = paragraph(&format!("Mme {NAME} est entendue."))
        + &paragraph("Le dossier est clos.")
        + image
        + r#"<w:p><w:r><w:del/></w:r><w:del><w:r><w:delText>retiré</w:delText></w:r></w:del></w:p>"#;
    let path = folder.join("piece.docx");
    fs::write(&path, docx(&body)).unwrap();
    path
}

fn input(path: &Path) -> ReviewInput {
    #[allow(irrefutable_let_patterns)]
    let Loaded::Review(input) = document::load(path).unwrap() else {
        panic!("a Word document is reviewed directly")
    };
    input
}

pub(super) fn native(store: &Store, case: &str, path: &Path) -> TxtDraft {
    let expected = store.case(case).unwrap().active_revision;
    let mut engine = Injected(&[(NAME, "person", "person")], None);
    store
        .txt_inspection(case, &expected)
        .unwrap()
        .inspect_loaded_names(input(path), &mut engine)
        .unwrap()
}

#[test]
fn a_word_draft_is_marked_warns_and_is_never_saved_as_text() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = source(temp.path());
    let mut draft = native(&store, &case, &path);
    assert!(draft.is_word() && draft.is_names() && !draft.is_pdf());
    assert!(draft.text().contains(NAME) && !draft.text().contains("retiré"));
    let warned: Vec<_> = draft
        .word_warnings()
        .iter()
        .map(|w| (w.kind, w.occurrences))
        .collect();
    assert!(warned.contains(&("deleted_text", 1)), "{warned:?}");

    let revision = store.case(&case).unwrap().active_revision;
    let mut engine = Injected(&[], None);
    let classic = store
        .txt_inspection(&case, &revision)
        .unwrap()
        .inspect_loaded(input(&path), &mut engine);
    assert_eq!(classic.err(), Some(ExportError::WordNeedsNames));

    pdf::prepared(&store, &mut draft);
    for name in ["copie.txt", "copie.pdf"] {
        let target = temp.path().join(name);
        assert!(
            store
                .export_txt(&case, &revision, draft.clone(), &target)
                .is_err()
        );
        assert!(!target.exists());
    }
}

/// Where a selection running from one paragraph into the next starts and ends.
fn across(draft: &TxtDraft) -> (usize, usize) {
    let text = draft.text();
    (
        text.find("entendue").unwrap(),
        text.find("dossier").unwrap() + "dossier".len(),
    )
}

#[test]
fn a_selection_across_two_passages_is_refused_in_the_review() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = source(temp.path());
    let draft = native(&store, &case, &path);
    let (start, end) = across(&draft);
    for action in [
        NameAction::HidePassage { start, end },
        NameAction::AddName { start, end },
        NameAction::DeclarePlace { start, end },
        NameAction::DeclareOrganization { start, end },
        NameAction::KeepValue { start, end },
        NameAction::ReplaceKept { start, end },
    ] {
        let actions = [action];
        assert_eq!(
            store.names_review(&draft, &actions).err(),
            Some(ExportError::AcrossPassages),
            "{actions:?}"
        );
        assert_eq!(
            store.prepare_names_actions(&draft, &actions, &[]).err(),
            Some(ExportError::AcrossPassages)
        );
    }
    assert_eq!(
        store.names_hidden_passage(&draft, &[], start, end).err(),
        Some(ExportError::AcrossPassages)
    );
    let at = draft.text().find("clos").unwrap();
    assert!(
        !store
            .names_hidden_passage(&draft, &[], at, at + 4)
            .unwrap()
            .is_empty()
    );
}

/// Whatever proposed it, a replacement over two passages stops the preview.
/// Here a passage is made to end in the middle of a detected name.
#[test]
fn a_replacement_across_two_passages_never_reaches_a_preview() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = source(temp.path());
    let mut draft = native(&store, &case, &path);
    let names = affirm(&draft.names_plan().unwrap());
    let (standard, _) = store.inspect_names_standard_review(&draft, &names).unwrap();
    let answers = vec![ReviewDecision::Mask; standard.identifier_reviews().len()];
    *draft.report_mut() = store
        .prepare_names_export(&draft, &names, &answers)
        .unwrap();
    let cut = draft.text().find("Vorzan").unwrap() + 3;
    let length = draft.text().len();
    draft.word = Some(std::sync::Arc::new(crate::word::Layout {
        passages: std::iter::once(0..cut).chain([cut..length]).collect(),
        warnings: Vec::new(),
    }));
    let case_revision = store.case(&case).unwrap().active_revision;
    let mut conflict = None;
    assert_eq!(
        store
            .preview_txt_with_conflict(&case, &case_revision, &mut draft, &mut conflict)
            .err(),
        Some(ExportError::AcrossPassages)
    );
    assert!(conflict.is_some());
}
