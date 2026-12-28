#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

//! A label of a field, alone on its line: what it is and what it announces.
//! Read on the copy produced, every question answered "replace". Invented
//! values only.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn copy_of(text: &str, proposals: &[(&str, &str)]) -> String {
    let rows: Vec<_> = proposals
        .iter()
        .map(|(value, label)| {
            let start = text.find(value).unwrap();
            let end = start + value.len();
            json!({"label": label, "score": 0.97, "utf8": [start, end],
                "chars": [text[..start].chars().count(), text[..end].chars().count()]})
        })
        .collect();
    let archive = serde_json::to_vec(&json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": rows.len(), "rows": rows
    }))
    .unwrap();
    let mut session = TxtSession::with_seed([7; 32]);
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, input, &report, &[]).unwrap();
    let answers = vec![ReviewDecision::Substitute; standard.identifier_reviews().len()];
    let ready = prepare_export(&session, input, &report, &[], &answers).unwrap();
    String::from_utf8(session.rewrite(input, ready).unwrap().bytes).unwrap()
}

#[test]
fn a_label_below_a_company_is_neither_its_town_nor_its_name() {
    for head in ["La société Valdorme SARL", "Employeur : Valdorme SAS"] {
        for label in [
            "SIRET",
            "SIREN",
            "Matricule",
            "Téléphone",
            "Emploi",
            "Nom",
            "RCS",
            "Date de naissance",
            "Code APE",
            "Qualification",
        ] {
            let below = format!("\n{label}\nSuite du texte.\n");
            let copy = copy_of(&format!("{head}{below}"), &[]);
            assert!(copy.ends_with(&below), "{head} / {label}: {copy:?}");
        }
    }
}

#[test]
fn a_town_or_a_company_below_a_company_stays_hidden() {
    for rows in [&[][..], &[("Villaret", "city")]] {
        let copy = copy_of("La société Valdorme SARL\nVillaret\n", rows);
        assert!(!copy.contains("Villaret"), "{copy:?}");
    }
    // A company named on the line after its legal form is still one.
    let copy = copy_of("Contrat avec la SARL\nValdorme Services\n", &[]);
    assert!(!copy.contains("Valdorme"), "{copy:?}");
}

#[test]
fn an_employee_number_under_its_label_is_replaced() {
    for label in ["Matricule", "N° matricule", "Matricule salarié"] {
        for between in ["\n", "\n\n", "\r\n"] {
            for (value, proposed) in [
                ("004817", None),
                ("004817", Some("date")),
                ("2019", Some("date")),
                ("EMP-0042", None),
            ] {
                let text = format!("Fiche\n{label}{between}{value}\nSuite du texte.\n");
                let rows: Vec<_> = proposed.map(|p| (value, p)).into_iter().collect();
                let copy = copy_of(&text, &rows);
                assert!(!copy.contains(value), "{label:?} {value}: {copy:?}");
            }
        }
    }
    // A word under the label is no number.
    let text = "Matricule\nAbsent\n";
    assert_eq!(copy_of(text, &[]), text);
}
