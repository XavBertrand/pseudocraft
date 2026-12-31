//! Every choice the menu of the review offers, on every item of a TXT, a PDF
//! and a Word document: the engine accepts it, the copy is written and it
//! restores what was reviewed. Invented documents only.
use super::*;
use crate::{document::Loaded, word::fixtures::*};
use std::collections::BTreeSet;

/// Surface, model label, and the name role: only a person has one.
type Seen = &'static [(&'static str, &'static str, &'static str)];
const SEEN: Seen = &[
    ("Zyrelle Vorzan", "person", "person"),
    ("Quorlune", "city", ""),
    ("06 12 34 56 78", "phone_number", ""),
    ("zyrelle@exemple.invalid", "email", ""),
    ("Brumelle", "organization_name", ""),
];
const IN_PDF: Seen = &[("Éloïse Brumelle", "person", "person")];
const LINES: [&str; 4] = [
    "Mme Zyrelle Vorzan habite au 12 rue des Lilas à Quorlune.",
    "Dossier 4521 ouvert le 3 mars 2024 pour Brumelle.",
    "Appeler le 06 12 34 56 78 ou écrire à zyrelle@exemple.invalid.",
    "La porte bleue reste close.",
];
const KINDS: [WordKind; 10] = [
    WordKind::Person,
    WordKind::Place,
    WordKind::Organization,
    WordKind::Address,
    WordKind::Date,
    WordKind::Phone,
    WordKind::Email,
    WordKind::Reference,
    WordKind::OfficialNumber,
    WordKind::Other,
];
const PDF: &[u8] = include_bytes!("../../../../tests/fixtures/case.pdf");

fn load(store: &Store, case: &str, path: &Path, seen: Seen) -> TxtDraft {
    #[allow(irrefutable_let_patterns)]
    let Loaded::Review(input) = document::load(path).unwrap() else {
        panic!("the document is reviewed directly")
    };
    let expected = store.case(case).unwrap().active_revision;
    store
        .txt_inspection(case, &expected)
        .unwrap()
        .inspect_loaded_names(input, &mut Injected(seen, None))
        .unwrap()
}

/// What the menu sends for each item of the review, and one undone state.
fn choices(review: &NamesReview) -> Vec<Vec<NameAction>> {
    let map = &review.map;
    let pair = |span: ByteSpan| (span.start, span.end);
    let mut places = BTreeSet::new();
    let mut all = vec![vec![]];
    for name in &map.names {
        places.insert(pair(name.parts[0]));
        all.push(vec![NameAction::NotAName {
            key: name.key.clone(),
        }]);
    }
    let mut sensitive = Vec::new();
    for value in &map.replaced {
        let (start, end) = pair(value.occurrences[0]);
        places.insert((start, end));
        if value.can_keep {
            all.push(vec![NameAction::KeepValue { start, end }]);
        } else {
            sensitive.push((start, end));
        }
    }
    let rows = review.standard.entities.iter();
    for row in rows.chain(review.standard.identifier_reviews()) {
        places.insert(pair(row.span()));
        sensitive.push(pair(row.span()));
    }
    let names: Vec<ByteSpan> = map
        .names
        .iter()
        .flat_map(|n| n.occurrences.clone())
        .collect();
    let sensitive_spans: Vec<ByteSpan> = sensitive
        .iter()
        .map(|&(start, end)| ByteSpan { start, end })
        .chain(map.replaced.iter().flat_map(|v| v.occurrences.clone()))
        .collect();
    for (start, end) in sensitive {
        if !names.iter().any(|n| n.start < end && start < n.end) {
            all.push(vec![NameAction::LeaveSensitive { start, end }]);
        }
    }
    let clear = map
        .kept
        .iter()
        .map(|k| k.occurrences[0])
        .chain(map.candidates.iter().map(|c| c.occurrences[0]));
    // A word listed as left in clear and hidden by another rule is hidden:
    // the screen then offers no hiding.
    let held: Vec<ByteSpan> = sensitive_spans.into_iter().chain(names).collect();
    for span in clear.filter(|c| !held.iter().any(|h| h.start < c.end && c.start < h.end)) {
        let (start, end) = pair(span);
        places.insert((start, end));
        all.push(vec![NameAction::HidePassage { start, end }]);
    }
    for (start, end) in places {
        for category in KINDS {
            all.push(vec![NameAction::Recategorize {
                start,
                end,
                category,
            }]);
        }
    }
    all
}

fn every_choice_writes_a_copy_which_restores(file: &str, bytes: &[u8], seen: Seen) {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join(file);
    fs::write(&source, bytes).unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let first = store.create_case("synthetique").unwrap().id;
    let draft = load(&store, &first, &source, seen);
    let offered = choices(&store.names_review(&draft, &[]).unwrap());
    assert!(offered.len() > KINDS.len(), "{file}: nothing to choose");
    let mut refused = Vec::new();
    for (at, actions) in offered.iter().enumerate() {
        let case = store.create_case("synthetique").unwrap().id;
        let draft = load(&store, &case, &source, seen);
        let projection = draft.text().to_owned();
        if let Err(error) = store.names_review(&draft, actions) {
            refused.push(format!("{actions:?}: {error:?}"));
            continue;
        }
        let text = !draft.is_pdf() && !draft.is_word();
        let extension = if text { "txt" } else { "md" };
        let target = temp.path().join(format!("{at}.anon.{extension}"));
        let written = if text {
            String::from_utf8(save(&mut store, draft, actions.clone(), &target).bytes).unwrap()
        } else {
            pdf::keep(&mut store, draft, actions, &target);
            fs::read_to_string(&target).unwrap()
        };
        let restored = store.restore_pasted(&case, &written).unwrap().plain_text;
        let restored = restored.trim_start_matches('\u{feff}');
        assert!(restored.contains(&projection), "{actions:?}: {restored}");
    }
    assert!(refused.is_empty(), "{file}: {refused:#?}");
}

#[test]
fn every_choice_on_a_text_document() {
    every_choice_writes_a_copy_which_restores("note.txt", LINES.join("\n").as_bytes(), SEEN);
}

#[test]
fn every_choice_on_a_word_document() {
    let body: String = LINES.iter().map(|line| paragraph(line)).collect();
    every_choice_writes_a_copy_which_restores("note.docx", &docx(&body), SEEN);
}

#[test]
fn every_choice_on_a_pdf_document() {
    every_choice_writes_a_copy_which_restores("note.pdf", PDF, IN_PDF);
}

// What a message adds to the dossier leaves the copies already saved as they
// were: each still restores, and its review reopens.
#[test]
fn a_message_leaves_saved_copies_to_restore_and_correct() {
    let body: String = LINES.iter().map(|line| paragraph(line)).collect();
    let word = docx(&body);
    let text = LINES.join("\n");
    for (file, bytes, seen) in [
        ("note.txt", text.as_bytes(), SEEN),
        ("note.docx", word.as_slice(), SEEN),
        ("note.pdf", PDF, IN_PDF),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join(file);
        fs::write(&source, bytes).unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        let draft = load(&store, &case, &source, seen);
        let target = temp.path().join(if file == "note.txt" {
            "note.anon.txt"
        } else {
            "note.anon.md"
        });
        let written = if file == "note.txt" {
            String::from_utf8(save(&mut store, draft, Vec::new(), &target).bytes).unwrap()
        } else {
            pdf::keep(&mut store, draft, &[], &target);
            fs::read_to_string(&target).unwrap()
        };
        let before = store.restore_pasted(&case, &written).unwrap().plain_text;
        let exports = store.list_exports(&case).unwrap();

        let typed = "Écris à Mme Tessier pour Vorzan, Brumelle et Éloïse Brumelle.";
        let expected = store.case(&case).unwrap().active_revision;
        let mut answers: Vec<crate::MessageAnswer> = Vec::new();
        let message = loop {
            let message = store
                .message_text(&case, &expected, typed, &answers)
                .unwrap();
            if message.questions.is_empty() {
                break message;
            }
            answers.extend(message.questions.iter().map(|q| crate::MessageAnswer {
                id: q.id.clone(),
                yes: true,
            }));
        };
        let mut draft = store
            .txt_inspection(&case, &expected)
            .unwrap()
            .inspect_message(&message, &mut Injected(&[], None))
            .unwrap();
        let actions = store.message_actions(&draft, &message).unwrap();
        let review = store.names_review(&draft, &actions).unwrap();
        let answers: Vec<_> = review
            .standard
            .identifier_reviews()
            .iter()
            .map(|item| match item.category() {
                Category::Person | Category::Organization => ReviewDecision::Mask,
                _ => ReviewDecision::Substitute,
            })
            .collect();
        *draft.report_mut() = store
            .prepare_names_actions(&draft, &actions, &answers)
            .unwrap();
        store.preview_txt(&case, &expected, &mut draft).unwrap();
        store.commit_message(&case, &expected, &draft).unwrap();
        let now = store.case(&case).unwrap().active_revision;
        assert_ne!(now, expected, "{file}: the message saved nothing");

        assert_eq!(
            store.restore_pasted(&case, &written).unwrap().plain_text,
            before,
            "{file}"
        );
        store
            .reopen_review(&case, &now, &exports[0])
            .unwrap_or_else(|error| panic!("{file}: {error:?}"));
    }
}
