//! The ten categories and "leave" through the store: recorded, shown with what
//! was chosen, and reopened. The saved review says which version reads it.
use super::*;
use crate::storage::exports::names::ChosenCategory;

const TEXT: &str = "M. Armand Kestrol, né le 4 mai 2020, habite 99410 Quorlune.\n\
                    La porte bleue reste close. Appeler le 06 12 34 56 78, Brumelle attend.\n";

const SEEN: [(&str, &str); 4] = [
    ("person", "Armand Kestrol"),
    ("city", "Quorlune"),
    ("phone_number", "06 12 34 56 78"),
    ("organization_name", "Brumelle"),
];

struct Case {
    temp: tempfile::TempDir,
    store: Store,
    id: String,
}

fn new_case() -> (Case, TxtDraft) {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let id = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("un.txt");
    fs::write(&source, TEXT).unwrap();
    let draft = import(&store, &id, &source, &capture(TEXT, &SEEN));
    (Case { temp, store, id }, draft)
}

fn at(word: &str) -> (usize, usize) {
    let start = TEXT.find(word).unwrap();
    (start, start + word.len())
}

fn say(word: &str, category: WordKind) -> NameAction {
    let (start, end) = at(word);
    NameAction::Recategorize {
        start,
        end,
        category,
    }
}

fn version(store: &Store, export: &str) -> u64 {
    let sealed: Vec<u8> = store
        .connection
        .query_row(
            "SELECT protected FROM review_snapshots WHERE export_id = ?1",
            [export],
            |row| row.get(0),
        )
        .unwrap();
    let plain = store.protector.unprotect(&sealed).unwrap();
    let envelope: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    envelope["payload"]["version"].as_u64().unwrap()
}

/// Saves under `actions`, reopens, and checks that the same review writes the
/// same copy under the same version.
fn saved_and_reopened(actions: Vec<NameAction>) -> (u64, String) {
    let (mut case, draft) = new_case();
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
    assert!(draft.is_names());
    let review = case.store.names_review(&draft, &first.actions).unwrap();
    assert_eq!(shown(&review), first.shown);
    let again = save(
        &mut case.store,
        draft,
        first.actions.clone(),
        &case.temp.path().join("copie-bis.txt"),
    );
    assert!(again.bytes == first.bytes, "{:?}", first.actions);
    let written = version(&case.store, &first.id);
    assert_eq!(version(&case.store, &again.id), written);
    let dictionary = case.store.open_case(&case.id).unwrap().revision.dictionary;
    let copy = String::from_utf8(first.bytes).unwrap();
    assert_eq!(dictionary.restore(&copy).plain_text, TEXT);
    (written, copy)
}

#[test]
fn what_an_earlier_version_reads_is_still_written_for_it() {
    let (start, end) = at("porte bleue");
    for actions in [
        vec![],
        vec![NameAction::HidePassage { start, end }],
        vec![say("Brumelle", WordKind::Place)],
    ] {
        assert_eq!(saved_and_reopened(actions.clone()).0, 2, "{actions:?}");
    }
}

#[test]
fn what_an_earlier_version_refuses_asks_for_a_newer_one() {
    let (start, end) = at("né");
    let (from, to) = at("06 12 34 56 78");
    for actions in [
        // A new category, a passage the review did not offer, a second choice.
        vec![say("porte bleue", WordKind::Other)],
        vec![say("porte bleue", WordKind::Place)],
        vec![
            say("Brumelle", WordKind::Place),
            say("Brumelle", WordKind::Organization),
        ],
        // A word which only the other label can hide.
        vec![NameAction::HidePassage { start, end }],
        vec![NameAction::LeaveSensitive {
            start: from,
            end: to,
        }],
    ] {
        let (version, copy) = saved_and_reopened(actions.clone());
        assert_eq!(version, 3, "{actions:?}: {copy}");
    }
}

#[test]
fn every_category_is_accepted_and_sent_back_with_what_was_chosen() {
    use WordKind as K;
    let (case, draft) = new_case();
    let (start, end) = at("porte bleue");
    for category in [
        K::Person,
        K::Place,
        K::Organization,
        K::Address,
        K::Date,
        K::Phone,
        K::Email,
        K::Reference,
        K::OfficialNumber,
        K::Other,
    ] {
        let actions = [say("porte bleue", category)];
        let review = case.store.names_review(&draft, &actions).unwrap();
        assert_eq!(
            review.map.chosen,
            [ChosenCategory {
                span: ByteSpan { start, end },
                category,
            }]
        );
    }
    // A town after its postcode becomes no name; what was said still shows.
    let town = [say("Quorlune", K::Person)];
    let review = case.store.names_review(&draft, &town).unwrap();
    let (start, end) = at("Quorlune");
    assert_eq!(
        review.map.chosen,
        [ChosenCategory {
            span: ByteSpan { start, end },
            category: K::Person,
        }]
    );
}

#[test]
fn what_leaving_a_value_would_show_is_said_before_it_is_left() {
    let (case, draft) = new_case();
    let (start, end) = at("06 12 34 56 78");
    let shown = case
        .store
        .names_left_value(&draft, &[], start, end)
        .unwrap();
    assert_eq!(shown.left, [ByteSpan { start, end }]);
    assert!(shown.hidden.is_empty());
    // Once left, nothing more would be shown, and a name is no value to leave.
    let left = [NameAction::LeaveSensitive { start, end }];
    assert!(
        case.store
            .names_left_value(&draft, &left, start, end)
            .is_err()
    );
    let (start, end) = at("Kestrol");
    assert!(
        case.store
            .names_left_value(&draft, &[], start, end)
            .is_err()
    );
}

#[test]
fn a_confirmed_value_is_listed_as_visible() {
    let (case, draft) = new_case();
    let (start, end) = at("06 12 34 56 78");
    let actions = [NameAction::LeaveSensitive { start, end }];
    let review = case.store.names_review(&draft, &actions).unwrap();
    let shown: Vec<_> = review
        .map
        .confirmed
        .iter()
        .map(|c| (c.span, &c.by))
        .collect();
    assert_eq!(shown, [(ByteSpan { start, end }, &vec![start])]);
    let wire = serde_json::to_value(&review.map).unwrap();
    assert_eq!(wire["confirmed"][0]["start"], start);
    let plain = case.store.names_review(&draft, &[]).unwrap();
    let wire = serde_json::to_value(&plain.map).unwrap();
    assert!(wire.get("confirmed").is_none() && wire.get("chosen").is_none());
}
