//! Words hidden as a category take a fictitious writing of it, however they are
//! written, keep it across the case and restore exactly.
use super::*;

const TEXT: &str = "Le dossier de Mazelin est complet.\n\
    Il faut voir Zorvany et la Grangette avant jeudi.\n\
    Le rendez-vous chez Trivalor est pris, dit Rose Quillan.\n\
    On passera par Le Mesnil-Aubrac puis par VERNOUX.\n\
    marcadec viendra aussi, avec Bo.\n\
    La porte bleue reste ouverte près du Pré Colvert.\n\
    Le code KX-4417 reste inscrit.\n";

/// Each word, and what of it must be gone.
const WORDS: [(&str, &str); 11] = [
    ("Mazelin", "Mazelin"),
    ("Zorvany", "Zorvany"),
    ("la Grangette", "Grangette"),
    ("Trivalor", "Trivalor"),
    ("Rose Quillan", "Quillan"),
    ("Le Mesnil-Aubrac", "Mesnil"),
    ("VERNOUX", "VERNOUX"),
    ("marcadec", "marcadec"),
    ("Bo", "Bo"),
    ("porte bleue", "porte bleue"),
    ("Pré Colvert", "Colvert"),
];

const KINDS: [WordKind; 4] = [
    WordKind::Person,
    WordKind::Place,
    WordKind::Organization,
    WordKind::Address,
];

struct Case {
    temp: tempfile::TempDir,
    store: Store,
    id: String,
}

fn new_case() -> Case {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let id = store.create_case("synthetique").unwrap().id;
    Case { temp, store, id }
}

/// A document of the case which the model reads as `seen`.
fn document(
    case: &Case,
    name: &str,
    text: &str,
    seen: &'static [(&'static str, &'static str, &'static str)],
) -> TxtDraft {
    let source = case.temp.path().join(name);
    fs::write(&source, text).unwrap();
    let expected = case.store.case(&case.id).unwrap().active_revision;
    case.store
        .txt_inspection(&case.id, &expected)
        .unwrap()
        .inspect_loaded_names(text_input(&source), &mut Injected(seen, None))
        .unwrap()
}

fn hide(text: &str, word: &str, category: WordKind) -> NameAction {
    let start = text.find(word).unwrap();
    NameAction::HideAs {
        start,
        end: start + word.len(),
        category,
    }
}

fn restored(case: &mut Case, copy: &str) -> String {
    let dictionary = case.store.open_case(&case.id).unwrap().revision.dictionary;
    dictionary.restore(copy).plain_text
}

/// The copy under `actions`, restored to the source.
fn copy(case: &mut Case, name: &str, text: &str, actions: Vec<NameAction>) -> String {
    let draft = document(case, &format!("{name}.txt"), text, &[]);
    let saved = save(
        &mut case.store,
        draft,
        actions,
        &case.temp.path().join(format!("{name}.copie.txt")),
    );
    let copy = String::from_utf8(saved.bytes).unwrap();
    assert_eq!(restored(case, &copy), text);
    copy
}

fn neutral(text: &str) -> bool {
    text.contains("DONNEE-PROTEGEE") || text.contains("SECRET-")
}

#[test]
fn every_writing_takes_a_fictitious_one_of_its_category() {
    for (word, gone) in WORDS {
        for category in KINDS {
            let mut case = new_case();
            let out = copy(&mut case, "un", TEXT, vec![hide(TEXT, word, category)]);
            assert!(!neutral(&out), "{word} {category:?}: {out}");
            assert!(
                !out.split(|c: char| !c.is_alphabetic() && c != ' ')
                    .any(|run| run.split(' ').any(|w| w == gone))
                    && !out.contains(&format!(" {gone} ")),
                "{word} {category:?}: {out}"
            );
            if word == "la Grangette" {
                assert!(out.contains("et la "), "{category:?}: {out}");
            }
            if word == "marcadec" {
                let line = out.lines().nth(4).unwrap();
                assert_eq!(line, line.to_lowercase().replace(" bo.", " Bo."));
            }
        }
    }
}

#[test]
fn a_code_with_digits_may_keep_a_neutral_label() {
    for category in [WordKind::Person, WordKind::Place] {
        let mut case = new_case();
        let out = copy(&mut case, "un", TEXT, vec![hide(TEXT, "KX-4417", category)]);
        assert!(neutral(&out) && !out.contains("4417"), "{out}");
    }
}

#[test]
fn a_choice_saved_before_keeps_its_replacement() {
    let start = TEXT.find("porte bleue").unwrap();
    let end = start + "porte bleue".len();
    for action in [
        NameAction::HidePassage { start, end },
        NameAction::Recategorize {
            start,
            end,
            category: WordKind::Person,
        },
    ] {
        let mut case = new_case();
        let out = copy(&mut case, "un", TEXT, vec![action]);
        assert!(neutral(&out), "{out}");
    }
}

#[test]
fn any_series_of_choices_stays_fictitious_and_restores() {
    let mut seed = 7_u64;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for _ in 0..30 {
        let mut case = new_case();
        let mut chosen: Vec<(&str, &str, WordKind)> = Vec::new();
        for _ in 0..4 {
            let (word, gone) = WORDS[next(WORDS.len())];
            chosen.retain(|c| c.0 != word);
            chosen.push((word, gone, KINDS[next(KINDS.len())]));
        }
        let actions = chosen.iter().map(|c| hide(TEXT, c.0, c.2)).collect();
        let out = copy(&mut case, "un", TEXT, actions);
        assert!(!neutral(&out), "{chosen:?}: {out}");
        for (_, gone, _) in &chosen {
            assert!(
                !out.split(|c: char| !c.is_alphabetic()).any(|w| w == *gone),
                "{chosen:?}: {out}"
            );
        }
    }
}

#[test]
fn a_second_document_of_the_case_writes_the_same_replacement() {
    let said = [
        ("porte bleue", WordKind::Person),
        ("marcadec", WordKind::Person),
        ("la Grangette", WordKind::Person),
        ("Zorvany", WordKind::Address),
        ("Pré Colvert", WordKind::Place),
    ];
    let actions = |text: &str| said.iter().map(|s| hide(text, s.0, s.1)).collect();
    let mut case = new_case();
    let first = copy(&mut case, "un", TEXT, actions(TEXT));
    let second = TEXT.replace("Le dossier", "Ce dossier");
    let out = copy(&mut case, "deux", &second, actions(&second));
    assert_eq!(first.replace("Le dossier", "Ce dossier"), out);
}

#[test]
fn a_saved_choice_reopens_to_the_same_copy_and_can_be_corrected() {
    let mut case = new_case();
    let actions = vec![
        hide(TEXT, "porte bleue", WordKind::Person),
        hide(TEXT, "Zorvany", WordKind::Address),
    ];
    let draft = document(&case, "un.txt", TEXT, &[]);
    let first = save(
        &mut case.store,
        draft,
        actions,
        &case.temp.path().join("copie.txt"),
    );
    let active = case.store.case(&case.id).unwrap().active_revision;
    let (draft, _, _) = case
        .store
        .reopen_review(&case.id, &active, &first.id)
        .unwrap();
    let review = case.store.names_review(&draft, &first.actions).unwrap();
    assert_eq!(shown(&review), first.shown);
    let again = save(
        &mut case.store,
        draft,
        first.actions.clone(),
        &case.temp.path().join("copie-bis.txt"),
    );
    assert!(again.bytes == first.bytes);

    // "Corriger": the person was a place.
    let (draft, _, _) = case
        .store
        .reopen_review(&case.id, &active, &first.id)
        .unwrap();
    let mut corrected = first.actions.clone();
    corrected[0] = hide(TEXT, "porte bleue", WordKind::Place);
    let third = save(
        &mut case.store,
        draft,
        corrected,
        &case.temp.path().join("copie-ter.txt"),
    );
    let out = String::from_utf8(third.bytes).unwrap();
    assert!(!neutral(&out) && !out.contains("porte bleue"), "{out}");
    assert_eq!(restored(&mut case, &out), TEXT);
}

#[test]
fn a_question_about_sensitive_data_says_what_the_model_saw() {
    const LINE: &str = "Le courrier cite Atelier Brumelle 99410 Quorlune hier.\n";
    let case = new_case();
    let draft = document(
        &case,
        "un.txt",
        LINE,
        &[("Atelier Brumelle 99410 Quorlune", "organization_name", "")],
    );
    let review = case.store.names_review(&draft, &[]).unwrap();
    let asked: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .filter(|row| row.category() == Category::SensitiveData)
        .map(|row| row.span())
        .collect();
    assert!(!asked.is_empty());
    assert!(
        review
            .map
            .suggested
            .iter()
            .any(|said| said.category == WordKind::Organization
                && said.span.start <= asked[0].start
                && asked[0].end <= said.span.end),
        "{:?}",
        review.map.suggested
    );
}
