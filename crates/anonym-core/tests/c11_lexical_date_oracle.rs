#![cfg(all(
    feature = "lexical-review-cp4-v5",
    feature = "nemo-replay",
    feature = "nemo-c11",
    feature = "identity-diagnostics"
))]

//! Independently adjudicated synthetic dates: identical literals do not
//! justify identical protection decisions across different uses.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_lexical_before_s2,
    txt::{
        ByteSpan, TxtError, TxtSession,
        lexical_components::{inspect_standard_review, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

const DATE: &str = "12 mars 1990";
const SOURCE: &str = "Pièce fictive n° 12\r\nAudience publique du 12 mars 1990.\r\nDate de naissance : 12 mars 1990\r\n";

fn spans(source: &str) -> Vec<ByteSpan> {
    source
        .match_indices(DATE)
        .map(|(start, s)| ByteSpan {
            start,
            end: start + s.len(),
        })
        .collect()
}

fn sealed(source: &str, labels: &[&str]) -> Vec<u8> {
    let offsets = spans(source);
    assert_eq!(offsets.len(), labels.len());
    let rows: Vec<_> = offsets
        .iter()
        .zip(labels)
        .map(|(r, label)| {
            json!({
                "label": label, "score": 0.97, "utf8": [r.start, r.end],
                "chars": [source[..r.start].chars().count(), source[..r.end].chars().count()]
            })
        })
        .collect();
    serde_json::to_vec(&json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(source.as_bytes())),
        "complete": true, "window_count": 1, "decoded_unique_rows": rows.len(), "rows": rows
    }))
    .unwrap()
}

#[test]
fn public_hearing_and_explicit_birth_field_use_different_decisions_for_same_literal() {
    let input = SOURCE.as_bytes();
    let capture = sealed(SOURCE, &["date_of_birth", "date_of_birth"]);
    let mut session = TxtSession::with_seed([42; 32]);
    let b = replay_c11_lexical_before_s2(input, &capture, &session, &[]).unwrap();
    let (_, review) = inspect_standard_review(&session, input, &b).unwrap();
    assert!(
        review.pending.is_empty(),
        "both exact contexts should need no action"
    );
    let staged = prepare_export(&session, input, &b, &[], &[]).unwrap();
    let out = session.rewrite(input, staged).unwrap();

    let [edit] = out.replacement_spans() else {
        panic!("one protected birth date, no other edit");
    };
    assert_eq!(edit.source, spans(SOURCE)[1]);
    assert_eq!(&out.bytes[..edit.output.start], &input[..edit.source.start]);
    assert_eq!(&out.bytes[edit.output.end..], &input[edit.source.end..]);
    assert_ne!(
        &out.bytes[edit.output.start..edit.output.end],
        DATE.as_bytes()
    );
    assert!(edit.output.start < edit.output.end);
    let snap = serde_json::from_slice(&serde_json::to_vec(&session.snapshot()).unwrap()).unwrap();
    assert_eq!(
        TxtSession::from_snapshot(snap)
            .unwrap()
            .restore(std::str::from_utf8(&out.bytes).unwrap())
            .plain_text
            .as_bytes(),
        input
    );
}

#[test]
fn procedural_certificate_cannot_waive_a_persons_birth_date_in_prose() {
    let source = "La requérante est née le 12 mars 1990.\r\n";
    let input = source.as_bytes();
    let capture = sealed(source, &["date_of_birth"]);
    let mut session = TxtSession::with_seed([42; 32]);
    let b = replay_c11_lexical_before_s2(input, &capture, &session, &[]).unwrap();
    // Policy allows existing automatic protection or a mandatory review, but
    // never an authorized output that leaves the birth date untouched.
    match prepare_export(&session, input, &b, &[], &[]) {
        Err(
            TxtError::ReviewRequired | TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive,
        ) => {}
        Err(e) => panic!("unrelated guard failure: {e:?}"),
        Ok(staged) => {
            let out = session.rewrite(input, staged).unwrap();
            assert!(
                out.replacement_spans()
                    .iter()
                    .any(|r| r.source == spans(source)[0])
            );
            assert_eq!(
                TxtSession::from_snapshot(session.snapshot())
                    .unwrap()
                    .restore(std::str::from_utf8(&out.bytes).unwrap())
                    .plain_text
                    .as_bytes(),
                input
            );
        }
    }
}
