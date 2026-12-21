#![cfg(all(
    feature = "lexical-review-cp4-v2",
    feature = "nemo-replay",
    feature = "nemo-c11",
    feature = "identity-diagnostics"
))]

//! SynthDoc-FR only. The independent oracle must be fixed before running either
//! arm. It never uses the engine's predictions to establish ground truth.
use anonym_core::{
    nemo_replay::{
        ProductPhase,
        c11_archive::{replay_c11_before_s2, replay_c11_lexical_before_s2},
    },
    txt::{
        ByteSpan, Category, ProcessingResult, ReviewDecision, TxtError, TxtSession,
        lexical_components::{ComponentClass, inspect_revision, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

// Deliberately malformed (extra digit); the entire bounded field is still sensitive.
const ACCOUNT: &str = "FR76 8419 2978 9175 8031 3145 8120";
const SOURCE: &str = concat!(
    "Pièce synthétique n° 12
",
    "Nom déclaré : Virel
",
    "Nom déclaré : Virel
",
    "IBAN : FR76 8419 2978 9175 8031 3145 8120
",
    "Montant : 92,50 €
",
);
const SEED: [u8; 32] = [42; 32];

fn literal(lexeme: &str, occurrence: usize) -> ByteSpan {
    let start = SOURCE.match_indices(lexeme).nth(occurrence).unwrap().0;
    ByteSpan {
        start,
        end: start + lexeme.len(),
    }
}

fn capture() -> Vec<u8> {
    let rows = [
        ("Virel", 0, "person"),
        ("Virel", 1, "person"),
        (ACCOUNT, 0, "iban"),
    ]
    .map(|(value, index, label)| {
        let ByteSpan { start, end } = literal(value, index);
        json!({
            "label": label, "score": 0.97, "utf8": [start, end],
            "chars": [SOURCE[..start].chars().count(), SOURCE[..end].chars().count()]
        })
    });
    serde_json::to_vec(&json!({
        "schema": 1,
        "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(SOURCE.as_bytes())),
        "complete": true,
        "window_count": 1,
        "decoded_unique_rows": rows.len(),
        "rows": rows,
    }))
    .unwrap()
}

fn check_output<'a>(session: &TxtSession, output: &'a ProcessingResult) -> [&'a str; 2] {
    // Mapped byte ranges, not just absence of source strings, prove that all
    // sensitive bytes and only those bytes were replaced. Compare unchanged
    // bytes in between, including accents, amount, and CRLF.
    let sensitive = [
        literal("Virel", 0),
        literal("Virel", 1),
        literal(ACCOUNT, 0),
    ];
    let replacements = output.replacement_spans();
    assert_eq!(
        replacements.iter().map(|r| r.source).collect::<Vec<_>>(),
        sensitive
    );
    assert_eq!(output.substitution_count, sensitive.len());
    let mut previous = (0, 0);
    for range in replacements {
        assert_eq!(
            &SOURCE.as_bytes()[previous.0..range.source.start],
            &output.bytes[previous.1..range.output.start],
        );
        assert_ne!(
            &SOURCE.as_bytes()[range.source.start..range.source.end],
            &output.bytes[range.output.start..range.output.end],
        );
        previous = (range.source.end, range.output.end);
    }
    assert_eq!(
        &SOURCE.as_bytes()[previous.0..],
        &output.bytes[previous.1..]
    );
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    // A snapshot round trip also exercises the persisted data representation.
    let snapshot =
        serde_json::from_slice(&serde_json::to_vec(&session.snapshot()).unwrap()).unwrap();
    assert_eq!(
        TxtSession::from_snapshot(snapshot)
            .unwrap()
            .restore(rendered)
            .plain_text
            .as_bytes(),
        SOURCE.as_bytes()
    );
    [0, 1].map(|i| &rendered[replacements[i].output.start..replacements[i].output.end])
}

#[test]
fn cp4_paired_replay_exercises_real_review_and_restores_exactly() {
    // One immutable, source-bound synthetic C11 capture for both branches.
    let input = SOURCE.as_bytes();
    let sealed = capture();
    let mut a_session = TxtSession::with_seed(SEED);
    let ProductPhase::Ready { report: a, review } =
        replay_c11_before_s2(input, &sealed, &a_session, &[]).unwrap()
    else {
        panic!("arm A did not reach review")
    };
    let a_oracle = [
        (literal("Virel", 0), Category::Person),
        (literal("Virel", 1), Category::Person),
    ];
    let a_decisions: Vec<_> = a
        .identifier_reviews()
        .iter()
        .map(|r| {
            if a_oracle.contains(&(r.span(), r.category())) {
                // No evidence of a holder needed to protect the name in A.
                ReviewDecision::Mask
            } else if (r.span(), r.category()) == (literal(ACCOUNT, 0), Category::SensitiveData) {
                ReviewDecision::Substitute
            } else {
                panic!(
                    "a row outside the independent oracle: {:?} {:?}",
                    r.span(),
                    r.category()
                )
            }
        })
        .collect();
    assert_eq!(a_decisions.len(), 3);
    let mut a_approved = (*a).clone();
    a_approved
        .resolve_export_review(input, &review, &a_decisions, &a)
        .unwrap();
    let a_out = a_session.rewrite(input, a_approved).unwrap();
    check_output(&a_session, &a_out);

    let mut b_session = TxtSession::with_seed(SEED);
    let b = replay_c11_lexical_before_s2(input, &sealed, &b_session, &[]).unwrap();
    let (b_plan, ticket) = inspect_revision(input, &b).unwrap();
    assert_eq!(
        b_plan.review_scopes,
        vec![vec![literal("Virel", 0), literal("Virel", 1)]]
    );
    let other: Vec<_> = b
        .identifier_reviews()
        .iter()
        .filter(|r| r.category() != Category::Person)
        .map(|r| (r.span(), r.category()))
        .collect();
    assert_eq!(other, vec![(literal(ACCOUNT, 0), Category::SensitiveData)]);
    assert!(matches!(
        prepare_export(&b_session, input, &b, &[], &[ReviewDecision::Substitute]),
        Err(TxtError::ReviewRequired)
    ));
    let approvals = [ticket.confirm(0, ComponentClass::Surname)];
    assert!(matches!(
        prepare_export(&b_session, input, &b, &approvals, &[ReviewDecision::Keep]),
        Err(TxtError::UnmaskedCritical)
    ));
    let b_decisions = [ReviewDecision::Substitute];
    assert_eq!(approvals.len() + b_decisions.len(), 2);
    let b_ready = prepare_export(&b_session, input, &b, &approvals, &b_decisions).unwrap();
    let b_out = b_session.rewrite(input, b_ready).unwrap();
    let [first, second] = check_output(&b_session, &b_out);
    assert_eq!(first, second);
}
