//! A proposal which takes a field heading in no longer refuses the whole
//! document: the heading stays readable and nothing masked before shows.
//! Every value here is invented.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]

use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        Category, ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, analyze_names, inspect_standard_review, prepare_export,
        },
    },
};
use sha2::{Digest, Sha256};

/// The copy when the model proposes `rows`, every question answered "hide",
/// checked to restore exactly, also once reopened.
fn copy(text: &str, rows: &[(&str, &str)]) -> Result<String, TxtError> {
    let mut session = TxtSession::with_seed([7; 32]);
    let chars = |byte: usize| text[..byte].chars().count();
    let rows: Vec<_> = rows
        .iter()
        .map(|&(label, written)| {
            let start = text.find(written).unwrap();
            let end = start + written.len();
            serde_json::json!({"label": label, "score": 0.96, "utf8": [start, end],
                "chars": [chars(start), chars(end)]})
        })
        .collect();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": rows.len(),
        "rows": rows,
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[])
        .map_err(|_| TxtError::StaleReport)?;
    let names = analyze_names(input, &report)?;
    let base = names.base(input)?;
    let decisions: Vec<_> = base
        .keys
        .iter()
        .enumerate()
        .filter(|(_, key)| {
            base.pending
                .iter()
                .any(|span| text[span.start..span.end].to_lowercase() == key.key)
        })
        .map(|(at, _)| Decision {
            revision: base.revision,
            name: NameDecision::IsName { key: KeyId(at) },
        })
        .collect();
    let (standard, _) = inspect_standard_review(&session, input, &report, &decisions)?;
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|row| {
            if matches!(row.category(), Category::Person | Category::Organization) {
                ReviewDecision::Separate
            } else {
                ReviewDecision::Substitute
            }
        })
        .collect();
    let ready = prepare_export(&session, input, &report, &decisions, &answers)?;
    let output = session.rewrite(input, ready)?;
    let copy = String::from_utf8(output.bytes.clone()).unwrap();
    assert_eq!(output.restore(&copy).plain_text, text);
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(&copy).plain_text, text);
    Ok(copy)
}

/// `proposed` over `text`: the headings stay readable and no secret shows.
fn holds(text: &str, proposed: &[(&str, &str)], headings: &[&str], secrets: &[&str]) {
    let written = copy(text, proposed).unwrap_or_else(|e| panic!("{text:?}: {e:?}"));
    for heading in headings {
        assert!(written.contains(heading), "{heading} in {written:?}");
    }
    for secret in secrets {
        assert!(!written.contains(secret), "{secret} in {written:?}");
    }
}

#[test]
fn a_heading_taken_with_its_value_stays_readable() {
    for (heading, value, label) in [
        ("Téléphone :", "01 99 00 04 76", "phone_number"),
        ("E-mail :", "azur@example.invalid", "email"),
        ("IBAN :", "FR76 3000 6000 0112 3456 7890 189", "iban"),
        ("SIRET :", "732 829 320 00074", "government_id"),
        ("Matricule :", "45712", "employee_id"),
    ] {
        let line = format!("{heading} {value}");
        let text = format!("Fiche\n{line}\nFin\n");
        holds(
            &text,
            &[(label, &line)],
            &["Fiche\n", heading, "\nFin\n"],
            &[value],
        );
    }
}

#[test]
fn what_stands_beside_the_field_is_still_hidden() {
    // An amount beside the field, taken in by the same proposal.
    holds(
        "Fiche\nTéléphone : 01 99 00 04 76 4821\nFin\n",
        &[("phone_number", "Téléphone : 01 99 00 04 76 4821")],
        &["Téléphone :"],
        &["01 99 00 04 76", "4821"],
    );
    // Two fields in one proposal.
    holds(
        "Fiche\nTéléphone : 01 99 00 04 76\nE-mail : azur@example.invalid\nFin\n",
        &[(
            "phone_number",
            "Téléphone : 01 99 00 04 76\nE-mail : azur@example.invalid",
        )],
        &["Téléphone :", "E-mail :"],
        &["01 99 00 04 76", "azur@example.invalid"],
    );
    // A social security number wrong by one digit, and an IBAN cut in two lines.
    holds(
        "Fiche\nMatricule : 1 84 12 75 123 456 75\nFin\n",
        &[("employee_id", "Matricule : 1 84 12 75 123 456 75")],
        // No rule reads it, so the whole proposal is one question, heading
        // included: as before.
        &[],
        &["1 84 12 75 123 456 75"],
    );
    holds(
        "Fiche\nIBAN : FR76 3000 6000 0112\n3456 7890 189\nFin\n",
        &[("iban", "IBAN : FR76 3000 6000 0112\n3456 7890 189")],
        &["IBAN :"],
        &["3000 6000 0112", "3456 7890 189"],
    );
}

#[test]
fn a_field_taken_in_part_hides_no_less_than_the_rules_do() {
    let text = "Fiche\nTéléphone : 01 99 00 04 76\nFin\n";
    for part in [
        "phone : 01 99",
        "Téléphone : 01 99 00",
        "00 04 76\nFin",
        ": 01 99 00 04 76",
    ] {
        holds(
            text,
            &[("phone_number", part)],
            &["Téléphone :"],
            &["01 99 00 04 76"],
        );
    }
}

#[test]
fn punctuation_beside_a_value_refuses_nothing() {
    let text = "Fiche\nE-mail : azur@example.invalid.\nFin\n";
    let written = copy(text, &[("email", "E-mail : azur@example.invalid.")]).unwrap();
    assert!(written.starts_with("Fiche\nE-mail : "), "{written}");
    assert!(written.ends_with(".\nFin\n"), "{written}");
    assert!(!written.contains("azur@example.invalid"), "{written}");
}
