//! A word the user hides is hidden however it is capitalized.
use super::*;

const TEXT: &str = "Le projet porte sur l’apiculture. Apiculture et élevage.\r\n\
                    APICULTURE : un rucher. Mme Zarvil habite à Brumanges, dit-on à brumanges.\r\n";
const SEEN: &[(&str, &str, &str)] = &[
    ("Zarvil", "person_name", "full_name"),
    ("Brumanges", "city", ""),
];
const WRITINGS: [&str; 3] = ["apiculture", "Apiculture", "APICULTURE"];

fn span_of(word: &str) -> (usize, usize) {
    let start = TEXT.find(word).unwrap();
    (start, start + word.len())
}

fn both_ways(word: &str) -> [NameAction; 2] {
    let (start, end) = span_of(word);
    [
        NameAction::HidePassage { start, end },
        NameAction::Recategorize {
            start,
            end,
            category: WordKind::Other,
        },
    ]
}

fn setup(folder: &Path) -> (Store, String, TxtDraft) {
    let mut store = open(&folder.join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let draft = names_draft(&mut store, &case, folder, "un.txt", TEXT, SEEN);
    (store, case, draft)
}

#[test]
fn every_writing_is_hidden_and_comes_back_as_it_was() {
    for chosen in WRITINGS {
        for action in both_ways(chosen) {
            let temp = tempfile::tempdir().unwrap();
            let (mut store, case, draft) = setup(temp.path());
            let actions = [action.clone()];
            let review = store.names_review(&draft, &actions).unwrap();
            let masked: Vec<_> = review
                .map
                .replaced
                .iter()
                .filter(|value| value.kind == "masked")
                .map(|value| value.occurrences.len())
                .collect();
            assert_eq!(masked, [3], "{action:?}");
            let output = names_export(&mut store, &case, temp.path(), draft, &actions);
            assert!(
                !output.to_lowercase().contains("apiculture"),
                "{action:?}: {output}"
            );
            assert_eq!(restored(&mut store, &case, &output), TEXT, "{action:?}");
        }
    }
}

#[test]
fn what_will_be_hidden_is_announced() {
    let temp = tempfile::tempdir().unwrap();
    let (store, _, draft) = setup(temp.path());
    let (start, end) = span_of("Apiculture");
    let found = store.names_hidden_passage(&draft, &[], start, end).unwrap();
    let written: Vec<_> = found.iter().map(|s| &TEXT[s.start..s.end]).collect();
    assert_eq!(written, WRITINGS);
}

#[test]
fn a_writing_the_user_leaves_stays() {
    for action in both_ways("brumanges") {
        let temp = tempfile::tempdir().unwrap();
        let (mut store, case, draft) = setup(temp.path());
        let (start, end) = span_of("Brumanges");
        let actions = [NameAction::KeepValue { start, end }, action.clone()];
        let output = names_export(&mut store, &case, temp.path(), draft, &actions);
        assert!(output.contains("Brumanges"), "{action:?}: {output}");
        assert!(!output.contains("brumanges"), "{action:?}: {output}");
        assert_eq!(restored(&mut store, &case, &output), TEXT);
    }
}

/// A case which already hides one writing: the others take their own
/// replacement, and the earlier copy still comes back.
#[test]
fn an_earlier_copy_still_comes_back() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let earlier = "Le projet porte sur l’apiculture.\r\n";
    let draft = names_draft(&mut store, &case, temp.path(), "avant.txt", earlier, &[]);
    let start = earlier.find("apiculture").unwrap();
    let hide = [NameAction::HidePassage {
        start,
        end: start + "apiculture".len(),
    }];
    let first = names_export(&mut store, &case, temp.path(), draft, &hide);
    let draft = names_draft(&mut store, &case, temp.path(), "un.txt", TEXT, SEEN);
    let [hide, _] = both_ways("Apiculture");
    let second = names_export(&mut store, &case, temp.path(), draft, &[hide]);
    assert!(!second.to_lowercase().contains("apiculture"), "{second}");
    assert_eq!(restored(&mut store, &case, &second), TEXT);
    assert_eq!(restored(&mut store, &case, &first), earlier);
}
