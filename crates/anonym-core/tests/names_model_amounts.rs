//! A model proposal over amounts is no identifier, and the user has the last
//! word on an ill-formed one. Invented values only.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

const AMOUNTS: &str = "Retenue\n24,50\n99,03\n165,04\n288,57\n2 249,27\n148,30\n";

/// The questions asked about `text` when the model proposes `value` as
/// `label`, whether each may stay in clear, and the copy under `answer`.
fn review(
    text: &str,
    label: &str,
    value: &str,
    answer: ReviewDecision,
) -> (Vec<(String, bool)>, Result<String, TxtError>) {
    let start = text.find(value).unwrap();
    let end = start + value.len();
    let mut session = TxtSession::with_seed([7; 32]);
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 1,
        "rows": [{"label": label, "score": 0.96, "utf8": [start, end],
            "chars": [text[..start].chars().count(), text[..end].chars().count()]}],
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[])
        .unwrap_or_else(|e| panic!("{label} {value:?} {e:?}"));
    let (standard, plan) = inspect_standard_review(&session, input, &report, &[]).unwrap();
    let pending = serde_json::to_value(&plan.pending).unwrap();
    let asked = standard
        .identifier_reviews()
        .iter()
        .zip(pending.as_array().unwrap())
        .map(|(row, item)| {
            let span = row.span();
            let keep = item["canKeepInClear"].as_bool().unwrap();
            (text[span.start..span.end].to_owned(), keep)
        })
        .collect::<Vec<_>>();
    let answers = vec![answer; asked.len()];
    let copy = prepare_export(&session, input, &report, &[], &answers)
        .map(|ready| String::from_utf8(session.rewrite(input, ready).unwrap().bytes).unwrap());
    (asked, copy)
}

#[test]
fn a_proposal_made_of_amounts_is_dropped_without_a_question() {
    for label in ["phone_number", "iban", "bank_account", "card_number"] {
        for value in [
            "03\n165,04\n288",
            "99,03\n165,04\n288,57",
            "165,04",
            "04\n288,57\n2 249,27\n148",
        ] {
            let (asked, copy) = review(AMOUNTS, label, value, ReviewDecision::Automatic);
            assert_eq!(asked, [], "{label} {value:?}");
            assert_eq!(copy.unwrap(), AMOUNTS, "{label} {value:?}");
        }
    }
    // Amounts, rates and totals, one to three on a line.
    for text in [
        "Salaire de base 151,67 14,8300 2 249,27\nCumul 29 634,00 24 013,44\n",
        "Taux\n4,010\t99,03\t148,43\n6,800\t165,04\nTotal 288,57\n",
    ] {
        for value in [
            "67 14,8300 2",
            "634,00 24",
            "010\t99,03\t148",
            "800\t165,04\nTotal",
        ] {
            if !text.contains(value) || value.ends_with("Total") {
                continue;
            }
            let (asked, copy) = review(text, "phone_number", value, ReviewDecision::Automatic);
            assert_eq!(asked, [], "{value:?}");
            assert_eq!(copy.unwrap(), text, "{value:?}");
        }
    }
}

/// With something else than amounts, the proposal is asked about whole
/// numbers, and may stay.
#[test]
fn a_proposal_holding_more_than_amounts_is_asked_and_may_stay() {
    let text = "Contact Tel 165,04 ici\n";
    let (asked, copy) = review(text, "phone_number", "Tel 165", ReviewDecision::Keep);
    assert_eq!(asked, [("Tel 165,04".to_owned(), true)]);
    assert_eq!(copy.unwrap(), text);
    let text = "Lot 165,04 77 ici\n";
    let (asked, copy) = review(text, "phone_number", "04 77", ReviewDecision::Keep);
    assert_eq!(asked, [("165,04 77".to_owned(), true)]);
    assert_eq!(copy.unwrap(), text);
}

#[test]
fn only_a_model_proposal_of_an_invalid_form_may_stay() {
    for (label, value) in [
        ("phone_number", "12 34"),
        ("phone_number", "2026 118"),
        ("iban", "99 88 77"),
    ] {
        let text = format!("Code {value} noté.\n");
        let (asked, copy) = review(&text, label, value, ReviewDecision::Keep);
        assert_eq!(asked, [(value.to_owned(), true)], "{label}");
        assert_eq!(copy.unwrap(), text, "{label}");
        // Without the explicit choice it is replaced, as before.
        let (_, copy) = review(&text, label, value, ReviewDecision::Automatic);
        assert!(!copy.unwrap().contains(value), "{label}");
    }
    // A valid form stays mandatory, whoever found it.
    for (label, value) in [
        ("phone_number", "01 99 00 00 54"),
        ("iban", "FR76 3000 6000 0112 3456 7890 189"),
        ("card_number", "4111 1111 1111 1111"),
    ] {
        let text = format!("Code {value} noté.\n");
        let (asked, copy) = review(&text, label, value, ReviewDecision::Keep);
        assert!(asked.iter().all(|(_, keep)| !keep), "{label}: {asked:?}");
        assert!(copy.map_or(true, |copy| !copy.contains(value)), "{label}");
    }
}
