#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

//! An elided pronoun and its verb are no name, whatever the model proposes.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{TxtSession, nominal_dictionary::inspect_names},
};
use serde_json::json;
use sha2::{Digest, Sha256};

/// How many writings are replaced or asked as names when the model proposes
/// `value` as a person.
fn names(value: &str) -> usize {
    let text = format!("Il a dit oui. {value} tout.\n");
    let start = text.find(value).unwrap();
    let end = start + value.len();
    let rows = [
        json!({"label": "first_name", "score": 0.97, "utf8": [start, end],
        "chars": [text[..start].chars().count(), text[..end].chars().count()]}),
    ];
    let archive = serde_json::to_vec(&json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(&text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 1, "rows": rows
    }))
    .unwrap();
    let session = TxtSession::with_seed([7; 32]);
    let report = replay_c11_hybrid_before_s2(text.as_bytes(), &archive, &session, &[]).unwrap();
    let names = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    names.automatic.len() + names.pending.len()
}

#[test]
fn an_elided_pronoun_is_no_name() {
    for apostrophe in ["'", "’"] {
        for written in [
            "C'est", "C'était", "C'EST", "Qu'est", "D'accord", "L'un", "J'ai", "S'il", "N'est",
            "M'a", "T'as",
        ] {
            let written = written.replace('\'', apostrophe);
            assert_eq!(names(&written), 0, "{written}");
        }
        // A name which holds an apostrophe stays one.
        for written in ["N'Diaye", "M'Barek"] {
            let written = written.replace('\'', apostrophe);
            assert_eq!(names(&written), 1, "{written}");
        }
    }
}
