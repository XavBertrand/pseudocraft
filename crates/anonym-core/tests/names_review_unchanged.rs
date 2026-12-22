#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

//! The bytes of a names export, its questions and the seal of its plan, on
//! invented text. The golden file was written before the review learnt to
//! report word positions, kept categories and rejected names: what is shown to
//! the user may grow, what is exported may not move.
//! `UPDATE_GOLDEN=1` rewrites it, only for a deliberate change of the output.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, Category, ReviewDecision, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, inspect_names, inspect_standard_review, prepare_export,
        },
    },
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const GOLDEN: &str = "tests/fixtures/names_review_unchanged.json";

const TEXT: &str = "M.\u{a0}Armand\u{a0}Solvaret, né le 3 mars 1981, demeurant à Quimper.\r\n\
Mme Élise Martel-Durand signe. Élise Martel-Durand confirme pour É. Martel.\r\n\
La note d'Hervé Tanguy cite Mme Lœtitia Vœrman et l’avis d’Hervé.\r\n\
M. J.-P. Quorlan revient à Quimper le 4 mai 2020 avec Anne-Sophie Le Xzarvec.\r\n\
Élise et Armand Solvaret relisent. Puis Zorvany signe pour Brumelle Conseil.\r\n\
Dossier 4521 ouvert. Service 7348 avec Rose, vers zarbu.\r\n";

const PEOPLE: [&str; 8] = [
    "Armand\u{a0}Solvaret",
    "Élise Martel-Durand",
    "Hervé Tanguy",
    "Lœtitia Vœrman",
    "J.-P. Quorlan",
    "Anne-Sophie Le Xzarvec",
    "Armand Solvaret",
    "Rose",
];

fn capture(text: &str) -> Vec<u8> {
    let labeled = PEOPLE.iter().map(|&p| ("person", p)).chain([
        ("date_of_birth", "3 mars 1981"),
        ("city", "Quimper"),
        ("organization_name", "Brumelle Conseil"),
        ("date", "4 mai 2020"),
        ("employee_id", "4521"),
        ("employee_id", "7348"),
        ("city", "zarbu"),
    ]);
    let mut rows: Vec<_> = labeled
        .flat_map(|(label, value)| {
            text.match_indices(value).map(move |(at, _)| {
                let end = at + value.len();
                let chars = [text[..at].chars().count(), text[..end].chars().count()];
                (
                    at,
                    json!({"label":label,"score":0.96,"utf8":[at,end],"chars":chars}),
                )
            })
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    let rows: Vec<_> = rows.into_iter().map(|row| row.1).collect();
    serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap()
}

#[derive(Clone, Copy)]
enum Choice {
    Keep(&'static str),
    Reject(&'static str),
    Declare(&'static str),
}

/// One whole review: every open name question answered "it is a name", every
/// other one with the protective answer.
fn run(choices: &[Choice]) -> Value {
    let input = TEXT.as_bytes();
    let mut session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(input, &capture(TEXT), &session, &[]).unwrap();
    let base = inspect_names(input, &report, &[]).unwrap();
    let key = |name: &str| {
        KeyId(
            base.keys
                .iter()
                .position(|k| k.key == name)
                .unwrap_or_else(|| panic!("no key {name}")),
        )
    };
    let span = |value: &str| {
        let start = TEXT.find(value).unwrap();
        ByteSpan {
            start,
            end: start + value.len(),
        }
    };
    let chosen: Vec<NameDecision> = choices
        .iter()
        .map(|&choice| match choice {
            Choice::Keep(value) => NameDecision::KeepValue { span: span(value) },
            Choice::Reject(name) => NameDecision::NotAName { key: key(name) },
            Choice::Declare(value) => NameDecision::DeclarePlace { span: span(value) },
        })
        .collect();
    let rejected: Vec<KeyId> = choices
        .iter()
        .filter_map(|&choice| match choice {
            Choice::Reject(name) => Some(key(name)),
            _ => None,
        })
        .collect();
    let affirmed = base
        .keys
        .iter()
        .enumerate()
        .filter(|(i, k)| k.question && !rejected.contains(&KeyId(*i)))
        .map(|(i, _)| NameDecision::IsName { key: KeyId(i) });
    let decisions: Vec<Decision> = chosen
        .into_iter()
        .chain(affirmed)
        .map(|name| Decision {
            revision: base.revision,
            name,
        })
        .collect();
    let (standard, _) = inspect_standard_review(&session, input, &report, &decisions).unwrap();
    let questions: Vec<Value> = standard
        .identifier_reviews()
        .iter()
        .map(|item| {
            json!([
                &TEXT[item.span().start..item.span().end],
                format!("{:?}", item.category())
            ])
        })
        .collect();
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    let seal: String = base.revision.iter().map(|b| format!("{b:02x}")).collect();
    let exported = prepare_export(&session, input, &report, &decisions, &answers)
        .and_then(|ready| session.rewrite(input, ready));
    match exported {
        Ok(result) => {
            let output = String::from_utf8(result.bytes.clone()).unwrap();
            assert_eq!(result.restore(&output).plain_text, TEXT);
            json!({"seal":seal,"questions":questions,"output":output})
        }
        Err(error) => json!({"seal":seal,"questions":questions,"error":error.code()}),
    }
}

#[test]
fn what_is_exported_has_not_moved() {
    use Choice::{Declare, Keep, Reject};
    let actual = json!({
        "no choice": run(&[]),
        "kept values": run(&[Keep("Quimper"), Keep("3 mars 1981")]),
        "rejected names": run(&[Reject("élise"), Reject("solvaret")]),
        "declared place": run(&[Declare("Zorvany")]),
    });
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(&actual).unwrap() + "\n";
        std::fs::write(GOLDEN, pretty).unwrap();
        return;
    }
    let golden: Value = serde_json::from_slice(&std::fs::read(GOLDEN).unwrap()).unwrap();
    assert_eq!(actual, golden);
}
