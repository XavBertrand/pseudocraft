//! A Word document under the names review. Every document and value is invented.
use super::*;
use crate::{document::Loaded, word::fixtures::*};

mod readings;
mod restoring;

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
        passages: vec![0..cut, cut..length],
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

/// The name in a paragraph, a table cell, a footnote, the target of a link and
/// the description of an image.
fn rich(folder: &Path) -> std::path::PathBuf {
    let cell = |text: &str| format!("<w:tc>{}</w:tc>", paragraph(text));
    let body = paragraph(&format!("Mme {NAME} est entendue."))
        + &format!(
            "<w:tbl><w:tr>{}{}</w:tr></w:tbl>",
            cell("Témoin"),
            cell(NAME)
        )
        + r#"<w:p><w:hyperlink r:id="x1"><w:r><w:t>écrire</w:t></w:r></w:hyperlink><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#
        + &format!(
            r#"<w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:docPr id="1" name="i" descr="Portrait de {NAME}"/></wp:inline></w:drawing></w:r></w:p>"#
        );
    let notes = format!(
        r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:id="1">{}</w:footnote></w:footnotes>"#,
        paragraph(&format!("Pièce remise par {NAME}."))
    );
    let link = "mailto:zyrelle.vorzan@exemple.invalid";
    let path = folder.join("piece.docx");
    fs::write(
        &path,
        package(
            &body,
            &[
                (
                    "footnotes.xml",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml",
                    "footnotes",
                    &notes,
                ),
                (link, "", "hyperlink", ""),
            ],
        ),
    )
    .unwrap();
    path
}

#[test]
fn a_word_copy_is_markdown_with_no_trace_of_what_was_replaced() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = rich(temp.path());
    let draft = native(&store, &case, &path);
    let projection = draft.text().to_owned();
    assert_eq!(projection.matches(NAME).count(), 3, "{projection}");

    // Without a preview nothing is written.
    let revision = store.case(&case).unwrap().active_revision;
    let target = temp.path().join("piece.anon.md");
    assert!(
        store
            .export_ocr_markdown(&case, &revision, draft.clone(), &target)
            .is_err()
    );
    assert!(!target.exists());

    let id = pdf::keep(&mut store, draft, &[], &target);
    let written = fs::read_to_string(&target).unwrap();
    for word in ["Zyrelle", "Vorzan", "zyrelle", "vorzan"] {
        assert!(!written.contains(word), "{word} in {written}");
    }
    assert!(written.starts_with("# Document pseudonymisé"), "{written}");
    assert!(
        written.contains("<table>") && written.contains("<sup>[1]</sup>"),
        "{written}"
    );
    let record = store.export_record(&id).unwrap();
    assert_eq!(record.document.format, "docx");
    assert_eq!(record.document.output_format.as_deref(), Some("md"));
    store.verify_export(&id).unwrap();
    let restored = store.restore_pasted(&case, &written).unwrap().plain_text;
    assert_eq!(restored, projection);
}

#[test]
fn a_changed_source_or_another_reading_stops_the_copy() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = source(temp.path());
    let mut draft = native(&store, &case, &path);
    pdf::prepared(&store, &mut draft);
    assert!(draft.reread_word().is_ok());

    // As a later reader giving another text would.
    let mut other = draft.clone();
    other.input = std::sync::Arc::new(zeroize::Zeroizing::new(b"Autre texte".to_vec()));
    assert_eq!(
        other.reread_word().err(),
        Some(ExportError::ReimportRequired)
    );

    fs::write(&path, docx(&paragraph("Remplacé."))).unwrap();
    let revision = store.case(&case).unwrap().active_revision;
    let target = temp.path().join("piece.anon.md");
    assert_eq!(
        store
            .export_ocr_markdown(&case, &revision, draft, &target)
            .err(),
        Some(ExportError::SourceChanged)
    );
    assert!(!target.exists());
}

#[test]
fn a_saved_copy_of_a_word_document_is_corrected_after_a_restart() {
    let temp = tempfile::tempdir().unwrap();
    let database = temp.path().join("cases.db");
    let mut store = open(&database);
    let case = store.create_case("synthetique").unwrap().id;
    let path = source(temp.path());
    let draft = native(&store, &case, &path);
    let projection = draft.text().to_owned();
    let warnings = draft.word_warnings().to_vec();
    let target = temp.path().join("piece.anon.md");
    let first = pdf::keep(&mut store, draft, &[], &target);
    let first_copy = fs::read_to_string(&target).unwrap();

    drop(store);
    let mut store = open(&database);
    let active = store.case(&case).unwrap().active_revision;
    assert!(store.has_review_snapshot(&first).unwrap());
    let (again, _, edits) = store.reopen_review(&case, &active, &first).unwrap();
    assert!(again.is_word() && again.is_names() && !again.is_pdf());
    assert_eq!(edits.as_str(), "edits");
    assert_eq!(again.text(), projection);
    assert_eq!(again.word_warnings(), warnings);
    assert_eq!(again.corrects(), Some(target.as_path()));
    let at = projection.find("dossier").unwrap();
    let hide = [NameAction::HidePassage {
        start: at,
        end: at + "dossier".len(),
    }];
    let second = pdf::keep(&mut store, again, &hide, &target);
    let second_copy = fs::read_to_string(&target).unwrap();
    assert!(first_copy.contains("dossier") && !second_copy.contains("dossier"));
    assert_eq!(
        store.replaced_exports(&case).unwrap().get(&first),
        Some(&Some(second.clone()))
    );

    drop(store);
    let store = open(&database);
    for copy in [&first_copy, &second_copy] {
        let restored = store.restore_pasted(&case, copy).unwrap().plain_text;
        assert_eq!(restored, projection);
    }

    // Changed, then gone: the review opens nothing without its source.
    let active = store.case(&case).unwrap().active_revision;
    for change in [Some(docx(&paragraph("Autre."))), None] {
        match change {
            Some(bytes) => fs::write(&path, bytes).unwrap(),
            None => fs::remove_file(&path).unwrap(),
        }
        let (stale, _, _) = store.reopen_review(&case, &active, &second).unwrap();
        assert_eq!(
            store.names_review(&stale, &[]).err(),
            Some(ExportError::SourceChanged)
        );
    }
}

const MAIL: &str = "zyrelle.vorzan@courrier.invalid";

/// An answer which rewrote its Markdown, and what a Word case restores of it.
fn answer(name: &str, mail: &str) -> (String, String) {
    let escaped = mail.replace('.', r"\.").replace('@', r"\@");
    let written = format!(
        "## Note sur `{mail}`\n- {escaped}\n\n<table><tr><td>{name}</td></tr></table>\n\
         {name}<br>`{mail}`\\\nfin \\_ &amp;\n"
    );
    let restored = format!(
        "## Note sur {MAIL}\n- {MAIL}\n\n<table><tr><td>Vorzan</td></tr></table>\n\
         Vorzan<br>{MAIL}\\\nfin \\_ &amp;\n"
    );
    (written, restored)
}

fn pseudonym(store: &mut Store, case: &str, original: &str) -> String {
    let dictionary = store.open_case(case).unwrap().revision.dictionary;
    dictionary
        .mappings()
        .find(|m| m.original == original)
        .unwrap()
        .pseudonym
        .clone()
}

#[test]
fn an_answer_to_a_word_copy_is_restored_through_its_markdown() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = temp.path().join("piece.docx");
    fs::write(
        &path,
        docx(&paragraph(&format!("Mme {NAME} écrit de {MAIL}."))),
    )
    .unwrap();
    let draft = native(&store, &case, &path);
    let target = temp.path().join("piece.anon.md");
    pdf::keep(&mut store, draft, &[], &target);
    let (name, mail) = (
        pseudonym(&mut store, &case, "Vorzan"),
        pseudonym(&mut store, &case, MAIL),
    );
    let (written, restored) = answer(&name, &mail);
    assert_eq!(
        store.restore_pasted(&case, &written).unwrap().plain_text,
        restored
    );
}

/// A case without a Word copy reads an answer exactly as before.
#[test]
fn an_answer_to_a_txt_copy_is_restored_as_before() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = temp.path().join("piece.txt");
    fs::write(&path, format!("Mme {NAME} écrit de {MAIL}.\n")).unwrap();
    let expected = store.case(&case).unwrap().active_revision;
    let mut engine = Injected(&[(NAME, "person", "person")], None);
    let draft = store
        .txt_inspection(&case, &expected)
        .unwrap()
        .inspect_loaded_names(text_input(&path), &mut engine)
        .unwrap();
    export(&mut store, draft, &temp.path().join("piece.anon.txt"));
    let mail = pseudonym(&mut store, &case, MAIL);
    let (written, _) = answer(&pseudonym(&mut store, &case, "Vorzan"), &mail);
    let dictionary = store.open_case(&case).unwrap().revision.dictionary;
    let before = dictionary.restore_pasted(&written).plain_text;
    assert_ne!(dictionary.restore_markdown(&written).plain_text, before);
    assert_eq!(
        store.restore_pasted(&case, &written).unwrap().plain_text,
        before
    );
    assert!(before.contains(&format!("`{MAIL}`")));
}

#[test]
fn an_answer_to_a_pdf_copy_is_restored_as_before() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = temp.path().join("piece.pdf");
    fs::write(&path, include_bytes!("../../../../tests/fixtures/case.pdf")).unwrap();
    let expected = store.case(&case).unwrap().active_revision;
    let mut engine = Injected(&[("Éloïse Brumelle", "person", "person")], None);
    let draft = store
        .txt_inspection(&case, &expected)
        .unwrap()
        .inspect_loaded_names(text_input(&path), &mut engine)
        .unwrap();
    pdf::keep(&mut store, draft, &[], &temp.path().join("piece.anon.md"));
    let name = pseudonym(&mut store, &case, "Brumelle");
    let written = format!("## `{name}`\n- {name}<br>&#66; \\_\n");
    let dictionary = store.open_case(&case).unwrap().revision.dictionary;
    assert_eq!(
        store.restore_pasted(&case, &written).unwrap().plain_text,
        dictionary.restore_pasted(&written).plain_text
    );
}

/// Two parts of a street name in two paragraphs, or in two cells.
fn split_address(folder: &Path, table: bool) -> std::path::PathBuf {
    let parts = ["Il habite 14 rue", "des Aulnes à Zorvany"];
    let body = if table {
        let cells: String = parts
            .iter()
            .map(|p| format!("<w:tc>{}</w:tc>", paragraph(p)))
            .collect();
        format!("<w:tbl><w:tr>{cells}</w:tr></w:tbl>")
    } else {
        parts.iter().map(|p| paragraph(p)).collect()
    };
    let path = folder.join("piece.docx");
    fs::write(&path, docx(&body)).unwrap();
    path
}

/// A proposal running from one passage into the next is cut there: each part
/// is asked about or hidden, and the copy can still be saved and corrected.
#[test]
fn a_proposal_across_two_passages_is_cut_at_their_edge() {
    for table in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        let path = split_address(temp.path(), table);
        let expected = store.case(&case).unwrap().active_revision;
        let mut engine = Injected(&[("14 rue\n\ndes Aulnes", "address", "")], None);
        let draft = store
            .txt_inspection(&case, &expected)
            .unwrap()
            .inspect_loaded_names(input(&path), &mut engine)
            .unwrap();
        let edge = draft.text().find("\n\n").unwrap();
        let review = store.names_review(&draft, &[]).unwrap();
        let asked: Vec<&str> = review
            .standard
            .identifier_reviews()
            .iter()
            .map(|d| &draft.text()[d.span().start..d.span().end])
            .collect();
        assert!(
            asked.contains(&"14 rue") && asked.contains(&"des Aulnes"),
            "{asked:?}"
        );
        for d in review.standard.identifier_reviews() {
            assert!(d.span().end <= edge || d.span().start >= edge + 2);
        }
        let target = temp.path().join("piece.anon.md");
        let id = pdf::keep(&mut store, draft, &[], &target);
        let written = fs::read_to_string(&target).unwrap();
        assert!(
            !written.contains("14 rue") && !written.contains("Aulnes"),
            "{written}"
        );
        let active = store.case(&case).unwrap().active_revision;
        let (again, _, _) = store.reopen_review(&case, &active, &id).unwrap();
        pdf::keep(&mut store, again, &[], &target);
        let restored = store.restore_pasted(&case, &written).unwrap().plain_text;
        assert!(restored.contains("14 rue\n\ndes Aulnes"), "{restored}");
    }
}

/// A town the official list does not have, in the cells of a table: under its
/// label and under the heading of its column.
#[test]
fn a_town_off_the_list_is_hidden_in_a_word_table() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let row = |cells: [&str; 2]| {
        let cells: String = cells
            .iter()
            .map(|text| format!("<w:tc>{}</w:tc>", paragraph(text)))
            .collect();
        format!("<w:tr>{cells}</w:tr>")
    };
    let body = paragraph(&format!("Mme {NAME} est entendue."))
        + &format!(
            "<w:tbl>{}{}</w:tbl>",
            row(["Nom", "Ville"]),
            row([NAME, "Zorvaque-en-Bréhaigne"])
        )
        + &format!("<w:tbl>{}</w:tbl>", row(["Commune", "Rocbruyant"]));
    let path = temp.path().join("piece.docx");
    fs::write(&path, docx(&body)).unwrap();
    let draft = native(&store, &case, &path);
    let projection = draft.text().to_owned();
    let target = temp.path().join("piece.anon.md");
    pdf::keep(&mut store, draft, &[], &target);
    let written = fs::read_to_string(&target).unwrap();
    assert!(
        !written.contains("Zorvaque") && !written.contains("Rocbruyant"),
        "{written}"
    );
    let restored = store.restore_pasted(&case, &written).unwrap().plain_text;
    assert_eq!(restored, projection);
}
