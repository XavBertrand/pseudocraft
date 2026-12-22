//! A dictionary written by the removed lexical route (CP4) keeps loading and
//! restoring. The fixture is synthetic and was produced by that route.
use anonym_core::txt::{DictionarySnapshot, TxtSession};

#[derive(serde::Deserialize)]
struct Dossier {
    source: String,
    export: String,
    dictionary: serde_json::Value,
}

#[test]
fn a_dictionary_of_the_lexical_route_still_loads_and_restores() {
    let dossier: Dossier =
        serde_json::from_str(include_str!("fixtures/cp4/dossier.json")).unwrap();
    assert!(dossier.dictionary["lexical_bases"].is_object());
    let snapshot: DictionarySnapshot =
        serde_json::from_value(dossier.dictionary.clone()).unwrap();
    let session = TxtSession::from_snapshot(snapshot).unwrap();
    assert_ne!(dossier.export, dossier.source);
    assert_eq!(session.restore(&dossier.export).plain_text, dossier.source);
    // Written again, it says the same: nothing of it is dropped.
    assert_eq!(
        serde_json::to_value(session.snapshot()).unwrap(),
        dossier.dictionary
    );
}
