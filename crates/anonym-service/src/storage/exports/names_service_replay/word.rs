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
