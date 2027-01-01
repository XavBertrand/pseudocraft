//! No question leaves "change" or "hide" as the only answer, unless a rule
//! proves an identifier. Every text here is invented.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]

use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        Category, DetectionReport, ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

const LABELS: [&str; 15] = [
    "person",
    "employee_id",
    "postal_code",
    "government_id",
    "national_id_number",
    "bank_account",
    "account_number",
    "email",
    "license_plate",
    "passport_number",
    "phone_number",
    "iban",
    "city",
    "company_name",
    "date_of_birth",
];

fn replay(text: &str, value: &str, label: &str, session: &TxtSession) -> DetectionReport {
    let start = text.find(value).unwrap();
    let end = start + value.len();
    let chars = |byte: usize| text[..byte].chars().count();
    let rows = vec![serde_json::json!({
        "label": label, "score": 0.96,
        "utf8": [start, end], "chars": [chars(start), chars(end)],
    })];
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 1, "rows": rows,
    }))
    .unwrap();
    replay_c11_hybrid_before_s2(text.as_bytes(), &archive, session, &[]).unwrap()
}

/// The questions asked, with what each one offers.
fn questions(text: &str, value: &str, label: &str) -> Vec<(Category, bool, bool)> {
    let session = TxtSession::with_seed([7; 32]);
    let report = replay(text, value, label, &session);
    let (standard, plan) =
        inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
    let pending = serde_json::to_value(&plan.pending).unwrap();
    standard
        .identifier_reviews()
        .iter()
        .zip(pending.as_array().unwrap())
        .map(|(asked, offered)| {
            (
                asked.category(),
                offered["canKeepInClear"] == true,
                offered["canReclassifyIdentity"] == true,
            )
        })
        .collect()
}

/// The text exported under one answer to every question, checked to restore
/// exactly, also once reopened.
fn export(
    text: &str,
    value: &str,
    label: &str,
    answer: impl Fn(Category) -> ReviewDecision,
) -> Result<String, TxtError> {
    let mut session = TxtSession::with_seed([7; 32]);
    let report = replay(text, value, label, &session);
    let (standard, _) = inspect_standard_review(&session, text.as_bytes(), &report, &[])?;
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|asked| answer(asked.category()))
        .collect();
    let ready = prepare_export(&session, text.as_bytes(), &report, &[], &answers)?;
    let output = session.rewrite(text.as_bytes(), ready)?;
    let copy = String::from_utf8(output.bytes.clone()).unwrap();
    assert_eq!(output.restore(&copy).plain_text, text);
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(&copy).plain_text, text);
    Ok(copy)
}

fn hide(category: Category) -> ReviewDecision {
    if matches!(category, Category::Person | Category::Organization) {
        ReviewDecision::Separate
    } else {
        ReviewDecision::Substitute
    }
}

#[test]
fn what_the_model_alone_asks_can_be_left_or_given_another_category() {
    for (text, value) in [
        ("COTISATIONS\n/101\nTOTAL BRUT\n", "101"),
        ("Il passe par ENS 2 ce soir.\n", "ENS 2"),
        ("Il passe par Lyon 2 Sud ce soir.\n", "Lyon 2 Sud"),
        ("Code ZX-41-B ici.\n", "ZX-41-B"),
    ] {
        for label in LABELS {
            for (category, keep, change) in questions(text, value, label) {
                assert!(keep && change, "{label} {value} {category:?}");
            }
            let left = export(text, value, label, |_| ReviewDecision::Keep);
            if !questions(text, value, label).is_empty() {
                assert!(left.is_ok(), "{label} {value} {left:?}");
            }
            for target in [Category::Person, Category::Location, Category::Organization] {
                let changed = export(text, value, label, |category| {
                    if category == target {
                        hide(category)
                    } else {
                        ReviewDecision::ReclassifyIdentity { category: target }
                    }
                });
                assert!(changed.is_ok(), "{label} {value} {target:?} {changed:?}");
            }
        }
    }
}

/// The model alone would make these leavable otherwise: their form or their
/// check key proves them. Under a few labels (a town, a company) they could
/// already be left before, and still can.
#[test]
fn an_identifier_of_proven_form_cannot_be_left() {
    for value in [
        "2 85 05 75 116 001 09",
        "FR76 3000 6000 0112 3456 7890 189",
        "4111 1111 1111 1111",
        "412 587 362 00010",
        "lea.vornel@example.invalid",
        "06 12 34 56 78",
    ] {
        let text = format!("Dossier : {value}\nFin.\n");
        for label in LABELS {
            if matches!(label, "city" | "company_name" | "phone_number" | "iban") {
                continue;
            }
            for (category, keep, _) in questions(&text, value, label) {
                assert!(!keep, "{label} {value} {category:?}");
            }
        }
    }
}
