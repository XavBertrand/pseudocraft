//! Messages against a case filled by invented documents, without inference: the
//! model is a capture which names what the test says.
use super::super::names::NameAction;
use super::*;
use crate::storage::tests::open;
use anonym_core::{nemo_replay::c11_archive::c11_replay_engine, txt::ReviewDecision};
use std::collections::BTreeSet;
use std::fs;

/// A capture naming each `(label, text)` at every place it is written.
fn capture(input: &str, seen: &[(&str, &str)]) -> Vec<u8> {
    let mut rows: Vec<_> = seen
        .iter()
        .flat_map(|&(label, text)| {
            input.match_indices(text).map(move |(at, _)| {
                let end = at + text.len();
                let chars = [input[..at].chars().count(), input[..end].chars().count()];
                (
                    at,
                    serde_json::json!({
                        "label": label, "score": 0.96, "utf8": [at, end], "chars": chars,
                    }),
                )
            })
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    let rows: Vec<_> = rows.into_iter().map(|row| row.1).collect();
    serde_json::to_vec(&serde_json::json!({
        "schema": 1,
        "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(input)),
        "complete": true,
        "window_count": 1,
        "decoded_unique_rows": rows.len(),
        "rows": rows,
    }))
    .unwrap()
}

struct Case {
    temp: tempfile::TempDir,
    store: Store,
    id: String,
}

fn head(case: &Case) -> String {
    case.store.case(&case.id).unwrap().active_revision
}

/// The most protective standard answers.
fn protect(report: &DetectionReport) -> Vec<ReviewDecision> {
    report
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect()
}

/// Review, approve and preview `draft` as the desktop does.
fn approve(case: &Case, draft: &mut TxtDraft, actions: &[NameAction]) -> String {
    let review = case.store.names_review(draft, actions).unwrap();
    let questions: Vec<_> = review
        .map
        .names
        .iter()
        .filter(|name| name.status == "ask")
        .map(|name| NameAction::IsName {
            key: name.key.clone(),
        })
        .collect();
    let actions: Vec<_> = actions.iter().cloned().chain(questions).collect();
    let answers = protect(&case.store.names_review(draft, &actions).unwrap().standard);
    let prepared = case
        .store
        .prepare_names_actions(draft, &actions, &answers)
        .unwrap();
    *draft.report_mut() = prepared;
    case.store
        .preview_txt(&case.id, &head(case), draft)
        .unwrap()
        .text
}

impl Case {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let id = store.create_case("synthetique").unwrap().id;
        Self { temp, store, id }
    }

    /// A document of the case, reviewed by name and exported.
    fn document(&mut self, name: &str, text: &str, seen: &[(&str, &str)]) -> String {
        let source = self.temp.path().join(format!("{name}.txt"));
        fs::write(&source, text).unwrap();
        let crate::document::Loaded::Review(input) = crate::document::load(&source).unwrap() else {
            panic!("a text file")
        };
        let mut draft = self
            .store
            .txt_inspection(&self.id, &head(self))
            .unwrap()
            .inspect_loaded_names(
                input,
                &mut c11_replay_engine(text.as_bytes(), &capture(text, seen)).unwrap(),
            )
            .unwrap();
        let out = approve(self, &mut draft, &[]);
        let revision = head(self);
        self.store
            .export_txt(
                &self.id,
                &revision,
                draft,
                &self.temp.path().join(format!("{name}.anon.txt")),
            )
            .unwrap();
        out
    }

    fn read(&self, typed: &str, answers: &[(&str, bool)]) -> Message {
        let answers: Vec<_> = answers
            .iter()
            .map(|&(id, yes)| MessageAnswer { id: id.into(), yes })
            .collect();
        self.store
            .message_text(&self.id, &head(self), typed, &answers)
            .unwrap()
    }

    fn inspect(&self, message: &Message, seen: &[(&str, &str)]) -> TxtDraft {
        let text = message.text.as_str();
        self.store
            .txt_inspection(&self.id, &head(self))
            .unwrap()
            .inspect_message(
                message,
                &mut c11_replay_engine(text.as_bytes(), &capture(text, seen)).unwrap(),
            )
            .unwrap()
    }

    /// The whole path of a message to its saved correspondences.
    fn send(&mut self, typed: &str, answers: &[(&str, bool)], seen: &[(&str, &str)]) -> String {
        let message = self.read(typed, answers);
        assert!(message.questions.is_empty(), "{:?}", message.questions);
        let mut draft = self.inspect(&message, seen);
        let actions = self.store.message_actions(&draft, &message).unwrap();
        let out = approve(self, &mut draft, &actions);
        let revision = head(self);
        self.store
            .commit_message(&self.id, &revision, &draft)
            .unwrap();
        out
    }

    fn restore(&self, text: &str) -> String {
        self.store
            .restore_pasted(&self.id, text)
            .unwrap()
            .plain_text
    }

    /// What the case writes instead of `original`.
    fn pseudonym(&self, original: &str) -> String {
        self.store
            .revision(&self.id, &head(self))
            .unwrap()
            .dictionary
            .mappings()
            .find(|m| m.original == original)
            .unwrap_or_else(|| panic!("no mapping for {original}"))
            .pseudonym
    }
}

const DOCUMENT: &str = "Mme Claire Dupont habite 12 rue des Lilas à Belrive. \
                        La société Zorvany emploie Mme Claire Dupont.\n";
const SEEN: &[(&str, &str)] = &[
    ("person", "Claire Dupont"),
    ("city", "Belrive"),
    ("company_name", "Zorvany"),
];

fn filled() -> Case {
    let mut case = Case::new();
    case.document("un", DOCUMENT, SEEN);
    case
}

fn revisions(case: &Case) -> usize {
    case.store
        .revision(&case.id, &head(case))
        .unwrap()
        .dictionary
        .mappings()
        .count()
}

// Rule 1: what the case knows is replaced as in its copies, however typed.
#[test]
fn a_known_name_takes_its_replacement_however_it_is_typed() {
    let mut case = Case::new();
    let copy = case.document(
        "un",
        "M. Gaël Lefèvre habite 12 rue des Lilas à Belrive. La société Zorvany emploie M. Gaël Lefèvre.\n",
        &[
            ("person", "Gaël Lefèvre"),
            ("city", "Belrive"),
            ("company_name", "Zorvany"),
        ],
    );
    let (given, family) = (case.pseudonym("Gaël"), case.pseudonym("Lefèvre"));
    let street = case.pseudonym("12 rue des Lilas");
    let (town, firm) = (case.pseudonym("Belrive"), case.pseudonym("Zorvany"));
    assert!(copy.contains(&family) && copy.contains(&street));
    let out = case.send(
        "gael lefevre, LEFÈVRE et Lefèvre : écris à zorvany, 12 rue des lilas, belrive.",
        &[],
        &[],
    );
    assert_eq!(
        out,
        format!(
            "{given} {family}, {} et {family} : écris à {firm}, {street}, {town}.",
            family.to_uppercase()
        )
    );
}

// Rule 2: almost a known name is a question, never a guess.
#[test]
fn almost_a_known_name_is_asked() {
    let mut case = filled();
    let family = case.pseudonym("Dupont");
    let asked = case.read("Que veut Dupond ?", &[]);
    assert_eq!(
        asked.questions,
        [MessageQuestion {
            id: "near:dupond".into(),
            kind: "near",
            typed: "Dupond".into(),
            known: Some("Dupont".into()),
        }]
    );
    let out = case.send("Que veut Dupond ?", &[("near:dupond", true)], &[]);
    assert_eq!(out, format!("Que veut {family} ?"));

    // "No": another name, which the model sees and the case does not merge.
    let out = case.send(
        "Que veut M. Dupond ?",
        &[("near:dupond", false)],
        &[("person", "Dupond")],
    );
    assert!(!out.contains("Dupond") && !out.contains(&family), "{out}");
    // Not seen by the model either, it is still not passed over in silence.
    let other = case.read("Que veut Dupons ?", &[("near:dupons", false)]);
    let draft = case.inspect(&other, &[]);
    let map = case.store.names_review(&draft, &[]).unwrap().map;
    assert_eq!(message_suspects(&map, &BTreeSet::new()), ["Dupons"]);
}

// Rule 3: new names.
#[test]
fn a_new_name_is_hidden_or_asked() {
    let mut case = filled();
    let out = case.send("Et M. Paul Girardot ?", &[], &[("person", "Paul Girardot")]);
    assert!(!out.contains("Girardot") && !out.contains("Paul"), "{out}");

    let asked = case.read("julien a appelé, et m. girardin aussi", &[]);
    let typed: Vec<_> = asked
        .questions
        .iter()
        .map(|q| (q.kind, q.typed.as_str()))
        .collect();
    assert_eq!(typed, [("lower", "julien"), ("lower", "girardin")]);
    // Left: it stays as typed.
    let out = case.send("julien a appelé", &[("lower:julien", false)], &[]);
    assert_eq!(out, "julien a appelé");
    let out = case.send("julien a appelé", &[("lower:julien", true)], &[]);
    assert!(!out.to_lowercase().contains("julien"), "{out}");
    // Now known to the case, and still a way to cut vegetables.
    let kinds: Vec<_> = case
        .read("julien a rappelé", &[])
        .questions
        .iter()
        .map(|q| q.kind)
        .collect();
    assert_eq!(kinds, ["near"]);
    // Ordinary words ask nothing.
    for text in [
        "comment calculer un préavis de deux mois ?",
        "Résume la pièce jointe.",
        "il y a un an, en mai, la mise en demeure est restée sans réponse.",
    ] {
        assert!(case.read(text, &[]).questions.is_empty(), "{text}");
    }
}

#[test]
fn a_name_the_model_saw_is_never_left_in_silence() {
    let case = filled();
    let message = case.read("Vu avec Zorglub hier.", &[]);
    let draft = case.inspect(&message, &[]);
    let map = case.store.names_review(&draft, &[]).unwrap().map;
    assert_eq!(message_suspects(&map, &BTreeSet::new()), ["Zorglub"]);
    // Once the user decides, it is no longer asked.
    let start = message.text.find("Zorglub").unwrap();
    let action = NameAction::AddName {
        start,
        end: start + "Zorglub".len(),
    };
    let map = case.store.names_review(&draft, &[action]).unwrap().map;
    assert!(
        message_suspects(&map, &BTreeSet::new()).is_empty(),
        "{:?}",
        message_suspects(&map, &BTreeSet::new())
    );
}

// Rule 4: a replacement typed back is not replaced a second time.
#[test]
fn a_typed_replacement_is_kept_as_written() {
    let mut case = filled();
    let (given, family) = (case.pseudonym("Claire"), case.pseudonym("Dupont"));
    let typed = format!("Que répondre à Mme {family} et à {given} {family} ?");
    let message = case.read(&typed, &[]);
    assert!(message.questions.is_empty());
    let mut kept = [family.clone(), given.clone()];
    kept.sort();
    assert_eq!(message.kept, kept);
    let before = revisions(&case);
    assert_eq!(case.send(&typed, &[], &[]), typed);
    assert_eq!(revisions(&case), before);
    assert_eq!(
        case.restore(&typed),
        "Que répondre à Mme Dupont et à Claire Dupont ?"
    );
}

#[test]
fn a_replacement_which_may_be_a_real_name_is_asked() {
    let mut case = filled();
    let family = case.pseudonym("Dupont");
    let typed = format!("Appelle Julien {family} demain.");
    let message = case.read(&typed, &[]);
    let kinds: Vec<_> = message.questions.iter().map(|q| q.kind).collect();
    assert_eq!(kinds, ["taken"]);
    let id = message.questions[0].id.clone();

    // "Yes, I mean Dupont": kept as written.
    let meant = case.read(&typed, &[(&id, true)]);
    assert_eq!(meant.kept, std::slice::from_ref(&family));
    // "No, someone else": a real name, hidden under one of its own.
    let out = case.send(
        &typed,
        &[(&id, false)],
        &[("person", &format!("Julien {family}"))],
    );
    assert!(!out.contains(&family) && !out.contains("Julien"), "{out}");
    assert!(case.restore(&out).contains(&format!("Julien {family}")));
}

// Rule 5: nothing to hide is copied; a document export keeps its refusal.
#[test]
fn a_message_with_nothing_to_hide_is_copied() {
    let mut case = filled();
    let before = head(&case);
    let typed = "comment calculer un préavis ?";
    assert_eq!(case.send(typed, &[], &[]), typed);
    assert_eq!(head(&case), before);
    let source = case.temp.path().join("vide.txt");
    fs::write(&source, typed).unwrap();
    let crate::document::Loaded::Review(input) = crate::document::load(&source).unwrap() else {
        panic!("a text file")
    };
    let mut draft = case
        .store
        .txt_inspection(&case.id, &head(&case))
        .unwrap()
        .inspect_loaded_names(
            input,
            &mut c11_replay_engine(typed.as_bytes(), &capture(typed, &[])).unwrap(),
        )
        .unwrap();
    let prepared = case.store.prepare_names_actions(&draft, &[], &[]).unwrap();
    *draft.report_mut() = prepared;
    assert!(matches!(
        case.store.preview_txt(&case.id, &head(&case), &mut draft),
        Err(ExportError::NoSubstitutions)
    ));
}

// Rules 6 and 7: saved only when committed, and only what was verified.
#[test]
fn nothing_is_saved_before_the_message_is_committed() {
    let mut case = filled();
    let (before, revision) = (revisions(&case), head(&case));
    let message = case.read("Et M. Paul Girardot ?", &[]);
    let mut draft = case.inspect(&message, &[("person", "Paul Girardot")]);
    // Not previewed: nothing to commit.
    assert!(
        case.store
            .commit_message(&case.id, &revision, &draft)
            .is_err()
    );
    let out = approve(&case, &mut draft, &[]);
    assert_eq!((revisions(&case), head(&case)), (before, revision.clone()));
    // A message is never written to a file.
    let path = case.temp.path().join("message.anon.txt");
    assert!(matches!(
        case.store
            .export_txt(&case.id, &revision, draft.clone(), &path),
        Err(ExportError::File(files::Error::UnsupportedFile))
    ));
    assert!(!path.exists());
    case.store
        .commit_message(&case.id, &revision, &draft)
        .unwrap();
    assert!(revisions(&case) > before && head(&case) != revision);
    assert!(case.restore(&out).contains("Paul Girardot"));
    // The case moved: the same draft saves nothing more.
    let stale = head(&case);
    assert!(
        case.store
            .commit_message(&case.id, &revision, &draft)
            .is_err()
    );
    assert!(case.store.commit_message(&case.id, &stale, &draft).is_err());
    assert_eq!(head(&case), stale);
}

#[test]
fn a_case_which_moved_saves_nothing() {
    let mut case = filled();
    let message = case.read("Et M. Paul Girardot ?", &[]);
    let mut draft = case.inspect(&message, &[("person", "Paul Girardot")]);
    let revision = head(&case);
    approve(&case, &mut draft, &[]);
    case.send("Et Mme Zoé Vasseur ?", &[], &[("person", "Zoé Vasseur")]);
    let moved = head(&case);
    assert!(
        case.store
            .commit_message(&case.id, &revision, &draft)
            .is_err()
    );
    assert!(case.store.commit_message(&case.id, &moved, &draft).is_err());
    assert_eq!(head(&case), moved);
}

// Rule 8: the answer comes back, and the next document keeps the same name.
#[test]
fn the_answer_is_restored_and_the_next_document_agrees() {
    let mut case = filled();
    let typed = "Résume ce que M. Paul Girardot reproche à Mme Claire Dupont.";
    let out = case.send(
        typed,
        &[],
        &[("person", "Paul Girardot"), ("person", "Claire Dupont")],
    );
    let replaced = case.pseudonym("Girardot");
    let given = case.pseudonym("Paul");
    let answer = format!(
        "{given} {replaced} reproche à {} {} un retard. Répondez à M. {replaced}.",
        case.pseudonym("Claire"),
        case.pseudonym("Dupont")
    );
    assert_eq!(
        case.restore(&answer),
        "Paul Girardot reproche à Claire Dupont un retard. Répondez à M. Girardot."
    );
    assert_eq!(case.restore(&out), typed);
    let copy = case.document(
        "deux",
        "M. Paul Girardot a signé.\n",
        &[("person", "Paul Girardot")],
    );
    assert_eq!(copy, format!("M. {given} {replaced} a signé.\n"));
}

// Rule 10: lines, lists and emojis are untouched.
#[test]
fn the_layout_of_a_message_is_kept() {
    let mut case = filled();
    let family = case.pseudonym("Dupont");
    let out = case.send("Bonjour 🙂\n\n- dupont\n\t- Dupont\n", &[], &[]);
    assert_eq!(out, format!("Bonjour 🙂\n\n- {family}\n\t- {family}\n"));
}

#[test]
fn a_message_too_long_or_empty_is_refused() {
    let case = filled();
    for text in [" \n ".to_owned(), "a".repeat(files::MAX_INPUT + 1)] {
        assert!(
            case.store
                .message_text(&case.id, &head(&case), &text, &[])
                .is_err()
        );
    }
    assert!(matches!(
        case.store.message_text(&case.id, "autre", "Bonjour", &[]),
        Err(ExportError::Store(StoreError::Conflict))
    ));
}

#[test]
fn a_short_company_name_and_a_doubled_letter_are_asked() {
    let mut case = Case::new();
    case.document(
        "un",
        "La société Zorvany Services emploie M. Gaël Quermel.\n",
        &[
            ("company_name", "Zorvany Services"),
            ("person", "Gaël Quermel"),
        ],
    );
    let firm = case.pseudonym("Zorvany Services");
    let family = case.pseudonym("Quermel");
    let asked = case.read("Contre zorvany et Quermelle", &[]);
    let found: Vec<_> = asked
        .questions
        .iter()
        .map(|q| (q.kind, q.typed.as_str(), q.known.as_deref()))
        .collect();
    assert_eq!(
        found,
        [
            ("near", "zorvany", Some("Zorvany Services")),
            ("near", "Quermelle", Some("Quermel")),
        ]
    );
    let out = case.send(
        "Contre Zorvany, pour Quermelle.",
        &[("near:zorvany", true), ("near:quermelle", true)],
        &[],
    );
    assert_eq!(out, format!("Contre {firm}, pour {family}."));
    // A generic word of the company is not the company.
    assert!(
        case.read("Les services sont fermés.", &[])
            .questions
            .is_empty()
    );
}

#[test]
fn a_word_is_asked_once_and_grammar_never() {
    let case = filled();
    let message = case.read("julien est venu", &[]);
    assert!(message.settled.contains("julien"));
    // Declined: the answer stands.
    let message = case.read("julien est venu", &[("lower:julien", false)]);
    assert!(message.questions.is_empty() && message.settled.contains("julien"));
    let message = case.read("Voir Zorglub à midi et demain.", &[]);
    let draft = case.inspect(&message, &[("person", "Zorglub à midi et")]);
    let map = case.store.names_review(&draft, &[]).unwrap().map;
    let suspects = message_suspects(&map, &message.settled);
    assert!(
        !suspects.iter().any(|w| w == "à" || w == "et"),
        "{suspects:?}"
    );
}

// Every value the case replaces, whatever its category and however typed.
const PIECE: &str = "Mme Claire Kerdraon, née le 12/03/1981 à Zorvany, demeurant \
14 rue des Tilleuls 29000 Quimper.\nTéléphone : 06 12 34 56 78. Courriel : \
claire.kerdraon@exemple.fr.\nM. Paul Petit, matricule AX-4471, est salarié de la société \
Brumelle Conseil.\nN° RG 24/01234. Contrat signé le 5 mai 2019.\nLa Grangette est fermée.\n\
IBAN FR76 3000 6000 0112 3456 7890 189, NIR 2 81 03 29 019 123 45, SIRET 552 100 554 00013.\n";

fn whole_piece() -> Case {
    let mut case = Case::new();
    let source = case.temp.path().join("piece.txt");
    fs::write(&source, PIECE).unwrap();
    let crate::document::Loaded::Review(input) = crate::document::load(&source).unwrap() else {
        panic!("a text file")
    };
    let seen = [
        ("person", "Claire Kerdraon"),
        ("person", "Paul Petit"),
        ("city", "Zorvany"),
        ("company_name", "Brumelle Conseil"),
    ];
    let mut draft = case
        .store
        .txt_inspection(&case.id, &head(&case))
        .unwrap()
        .inspect_loaded_names(
            input,
            &mut c11_replay_engine(PIECE.as_bytes(), &capture(PIECE, &seen)).unwrap(),
        )
        .unwrap();
    let hide = |word: &str| {
        let start = PIECE.find(word).unwrap();
        NameAction::HidePassage {
            start,
            end: start + word.len(),
        }
    };
    approve(&case, &mut draft, &[hide("Grangette"), hide("5 mai 2019")]);
    let revision = head(&case);
    case.store
        .export_txt(
            &case.id,
            &revision,
            draft,
            &case.temp.path().join("piece.anon.txt"),
        )
        .unwrap();
    case
}

#[test]
fn every_value_of_the_case_takes_its_replacement() {
    let mut case = whole_piece();
    for (typed, value) in [
        ("12/03/1981", "12/03/1981"),
        ("12 mars 1981", "12/03/1981"),
        ("5 mai 2019", "5 mai 2019"),
        ("05/05/2019", "5 mai 2019"),
        ("0612345678", "06 12 34 56 78"),
        ("+33 6 12 34 56 78", "06 12 34 56 78"),
        ("grangette", "Grangette"),
        ("AX-4471", "AX-4471"),
        ("ax 4471", "AX-4471"),
        ("24/01234", "24/01234"),
        ("29000", "29000"),
        (
            "FR7630006000011234567890189",
            "FR76 3000 6000 0112 3456 7890 189",
        ),
        ("281032901912345", "2 81 03 29 019 123 45"),
        ("55210055400013", "552 100 554 00013"),
        ("CLAIRE.KERDRAON@EXEMPLE.FR", "claire.kerdraon@exemple.fr"),
        ("claire.kerdraon@exemple.fr", "claire.kerdraon@exemple.fr"),
    ] {
        let written = case.pseudonym(value);
        let out = case.send(&format!("Voir : {typed} ."), &[], &[]);
        assert_eq!(out, format!("Voir : {written} ."), "{typed}");
    }
    // The possessive of a known name keeps its replacement.
    let family = case.pseudonym("Kerdraon");
    let out = case.send("Kerdraon's", &[], &[]);
    assert_eq!(out, format!("{family}'s"));
    assert_eq!(case.restore(&out), "Kerdraon's");
}

#[test]
fn a_part_of_an_address_or_an_unsure_date_is_asked() {
    let mut case = whole_piece();
    for (typed, id) in [
        ("rue des Tilleuls", "near:rue des tilleuls"),
        ("12/03/81", "near:12/03/81"),
    ] {
        let asked = case.read(&format!("Voir : {typed} ."), &[]);
        let ids: Vec<_> = asked.questions.iter().map(|q| q.id.as_str()).collect();
        assert_eq!(ids, [id]);
        let kept = case.send(&format!("Voir : {typed} ."), &[(id, false)], &[]);
        assert!(kept.contains(typed), "{kept}");
        // Once "yes", the case knows the writing too.
        let out = case.send(&format!("Voir : {typed} ."), &[(id, true)], &[]);
        assert!(!out.contains(typed), "{out}");
    }
}

#[test]
fn nothing_is_rewritten_inside_a_mail_an_address_or_a_file_name() {
    let case = whole_piece();
    let typed = "Voir kerdraon.pdf, https://exemple.fr/petit et paul.petit@exemple.fr.";
    let message = case.read(typed, &[]);
    assert_eq!(message.text.as_str(), typed);
    assert!(message.questions.is_empty(), "{:?}", message.questions);
    let draft = case.inspect(&message, &[]);
    let map = case.store.names_review(&draft, &[]).unwrap().map;
    assert_eq!(
        message_suspects(&map, &message.settled),
        Vec::<String>::new()
    );
}

#[test]
fn an_ordinary_request_asks_nothing() {
    let case = filled();
    for typed in [
        "Parle-moi du dossier.",
        "Peux-tu résumer les pièces ?",
        "Il me faut un plan, tu peux me rappeler la règle ?",
        "Pouvez-vous m'expliquer la procédure ?",
        "Synthétise les arguments.\n- Reformule la conclusion.",
        "Que dit le Code du travail, article L1234-9 ?",
        "ChatGPT, Claude ou Gemini : lequel choisir ?",
        "Le RPVA et le SMIC changent-ils ? Réponds au format Markdown.",
    ] {
        let message = case.read(typed, &[]);
        let draft = case.inspect(&message, &[]);
        let map = case.store.names_review(&draft, &[]).unwrap().map;
        assert!(
            message.questions.is_empty(),
            "{typed} {:?}",
            message.questions
        );
        assert_eq!(
            message_suspects(&map, &message.settled),
            Vec::<String>::new(),
            "{typed}"
        );
    }
}

#[test]
fn a_surname_which_is_also_a_word_is_asked_where_a_name_stands() {
    let case = filled();
    for (typed, names) in [
        (
            "Boulanger contre Vasseur : quels risques ?",
            &["Boulanger"][..],
        ),
        ("L'affaire Berger revient mardi.", &["Berger"]),
        ("Charpentier, mon voisin, a signé.", &["Charpentier"]),
        ("Couvreur n'a rien signé.", &["Couvreur"]),
        ("Pourquoi Forestier a-t-il été licencié ?", &["Forestier"]),
        ("tanguy delorme m'a appelé", &["tanguy", "delorme"]),
    ] {
        let asked = case.read(typed, &[]);
        let found: Vec<_> = asked.questions.iter().map(|q| q.typed.as_str()).collect();
        for name in names {
            assert!(found.contains(name), "{typed} {found:?}");
        }
    }
}
