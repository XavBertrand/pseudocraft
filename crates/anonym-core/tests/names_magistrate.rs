#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! A surname which is also a word, after a title of a court. Invented text.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{TxtSession, nominal_dictionary::inspect_standard_review},
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn asked(text: &str) -> Vec<String> {
    let capture = serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":0,"rows":[]
    }))
    .unwrap();
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(text.as_bytes(), &capture, &session, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
    standard
        .identifier_reviews()
        .iter()
        .map(|d| text[d.span().start..d.span().end].to_owned())
        .collect()
}

#[test]
fn a_surname_which_is_a_word_is_asked_after_a_title_of_a_court() {
    for (text, name) in [
        ("Audience présidée par le Président Mars.\n", "Mars"),
        ("La Présidente Mars statue.\n", "Mars"),
        ("Mme la juge Avril a siégé.\n", "Avril"),
        ("M. le Président Mars statue.\n", "Mars"),
        ("Le juge Petit statue.\n", "Petit"),
    ] {
        assert_eq!(asked(text), [name], "{text}");
    }
}

#[test]
fn a_date_or_a_word_of_the_office_is_not_asked() {
    for text in [
        "le Président mars 2024\n",
        "Le Président Mars 2024\n",
        "l'audience du Président, mars 2024\n",
        "Le Président Directeur Général Adjoint signe.\n",
        "Le Président Social du tribunal répond.\n",
        "Le juge Ordonne la réouverture.\n",
    ] {
        assert_eq!(asked(text), Vec::<String>::new(), "{text}");
    }
}
