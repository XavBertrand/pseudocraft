//! The links the restoration relies on, as anonymizing a document leaves them.
//! Every name here is invented.
#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        DictionarySnapshot, ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_names, inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

fn anonymized(session: &mut TxtSession, text: &str) -> String {
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)), "complete": true,
        "window_count": 1, "decoded_unique_rows": 0, "rows": []
    }))
    .unwrap();
    let report = replay_c11_hybrid_before_s2(text.as_bytes(), &archive, session, &[]).unwrap();
    assert!(
        inspect_names(text.as_bytes(), &report, &[])
            .unwrap()
            .pending
            .is_empty()
    );
    let review = inspect_standard_review(session, text.as_bytes(), &report, &[]).unwrap();
    let kept = vec![ReviewDecision::Substitute; review.0.identifier_reviews().len()];
    let ready = prepare_export(session, text.as_bytes(), &report, &[], &kept).unwrap();
    String::from_utf8(session.rewrite(text.as_bytes(), ready).unwrap().bytes).unwrap()
}

#[test]
fn an_initial_already_there_gets_its_own_replacement_and_a_linked_one_is_sure() {
    let mut session = TxtSession::with_seed([7; 32]);
    let copy = anonymized(
        &mut session,
        "M. Tibor Quellanec signe.\nVu par D. Quellanec.\n",
    );
    let lines: Vec<&str> = copy.lines().collect();
    // The copy does not keep the real initial before the fake surname.
    let kept = lines[1]
        .strip_prefix("Vu par ")
        .unwrap()
        .trim_end_matches('.');
    assert!(
        !kept.starts_with("D.") && !copy.contains("Quellanec"),
        "{copy}"
    );

    // The links survive saving the dictionary.
    let snapshot = serde_json::to_vec(&session.snapshot()).unwrap();
    let snapshot: DictionarySnapshot = serde_json::from_slice(&snapshot).unwrap();
    let session = TxtSession::from_snapshot(snapshot).unwrap();
    let search = session.restore_search(false);
    let found = search.find(&format!("Vu par {kept}."));
    assert_eq!(found.places[0].original, "D. Quellanec", "{found:?}");
    assert!(found.doubtful.is_empty(), "{found:?}");

    // An initial the copy never wrote, for the person it names in full.
    let mut words = lines[0].split_whitespace().skip(1);
    let (given, surname) = (words.next().unwrap(), words.next().unwrap());
    let initial = &given[..1];
    if !kept.starts_with(initial) {
        let found = search.find(&format!("{initial}. {surname}"));
        assert_eq!(found.places[0].original, "T. Quellanec", "{found:?}");
        assert!(found.doubtful.is_empty(), "{found:?}");
    }
}

#[test]
fn a_comma_or_a_table_cell_links_no_given_name_to_a_surname() {
    let mut session = TxtSession::with_seed([7; 32]);
    let copy = anonymized(
        &mut session,
        "M. Quellanec signe.\nM. Tibor a signé.\nQUELLANEC, Tibor\nNom | Prénom\nQuellanec\tTibor\n",
    );
    assert!(
        !copy.contains("Tibor") && !copy.contains("Quellanec"),
        "{copy}"
    );
    let saved = serde_json::to_value(session.snapshot()).unwrap();
    assert_eq!(saved["pairs"], serde_json::json!([]), "{copy}");
}
