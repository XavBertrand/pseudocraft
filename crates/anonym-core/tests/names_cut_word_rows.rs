#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! A detection which cuts a word, on invented text: the whole word is hidden,
//! or asked about, and the copy is made.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

/// Every occurrence of the town is what the model saw, inside words too. Each
/// question takes `answer`.
fn copy_of(text: &str, answer: ReviewDecision) -> String {
    let rows: Vec<_> = text
        .match_indices("Brumanges")
        .map(|(at, value)| {
            let end = at + value.len();
            let chars = [text[..at].chars().count(), text[..end].chars().count()];
            json!({"label":"city","score":0.96,"utf8":[at,end],"chars":chars})
        })
        .collect();
    let capture = serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap();
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(text.as_bytes(), &capture, &session, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
    let answers = vec![answer; standard.identifier_reviews().len()];
    let ready = prepare_export(&session, text.as_bytes(), &report, &[], &answers)
        .unwrap_or_else(|error| panic!("{text}: {}", error.code()));
    let mut session = TxtSession::with_seed([42; 32]);
    let result = session
        .rewrite(text.as_bytes(), ready)
        .unwrap_or_else(|error| panic!("{text}: {}", error.code()));
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert_eq!(result.restore(&output).plain_text, text);
    output
}

#[test]
fn a_word_cut_by_a_detection_is_hidden_whole() {
    for (text, word) in [
        (
            "Mot de passe : Brumanges2026. Elle attend.\r\n",
            "Brumanges2026",
        ),
        (
            "Mot de passe : Brumanges2026!. Elle habite à Brumanges.\r\n",
            "Brumanges2026",
        ),
        (
            "Code XBrumanges, elle habite à Brumanges.\r\n",
            "XBrumanges",
        ),
        (
            "Mot de passe : Brumanges-2026. Elle habite à Brumanges.\r\n",
            "Brumanges-2026",
        ),
        (
            "Mot de passe : Brumanges_2026. Elle habite à Brumanges.\r\n",
            "Brumanges_2026",
        ),
    ] {
        let output = copy_of(text, ReviewDecision::Substitute);
        assert!(!output.contains(word), "{output}");
        assert!(!output.contains("Brumanges"), "{output}");
    }
}
