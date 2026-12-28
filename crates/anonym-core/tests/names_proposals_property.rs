#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

//! A proposal of the model never shows a value which is hidden without it.
//! Invented values only.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

/// The copy, every question answered "replace". None where it is refused.
fn copy_of(text: &str, value: &str, proposed: Option<&str>) -> Option<String> {
    let rows: Vec<_> = proposed
        .iter()
        .map(|label| {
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
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).ok()?;
    let (standard, _) = inspect_standard_review(&session, input, &report, &[]).ok()?;
    let answers = vec![ReviewDecision::Substitute; standard.identifier_reviews().len()];
    let ready = prepare_export(&session, input, &report, &[], &answers).ok()?;
    let copy = session.rewrite(input, ready).ok()?;
    Some(String::from_utf8(copy.bytes).unwrap())
}

const VALUES: [(&str, &str); 14] = [
    ("SIRET", "999 004 179 00027"),
    ("SIREN", "999 004 179"),
    ("RG n°", "24/01234"),
    ("N° RG", "24/01234"),
    ("Matricule", "004817"),
    ("Téléphone", "01 99 00 41 27"),
    ("N° de sécurité sociale", "2 84 05 29 178 042 18"),
    ("IBAN", "FR76 3000 6000 0112 3456 7890 189"),
    ("Date de naissance", "12/03/1981"),
    ("Né le", "12 mars 1981"),
    ("Courriel", "solveig.marcadec@exemple.invalid"),
    ("Passeport n°", "24AB12345"),
    ("Permis de conduire", "990412300817"),
    ("Adresse", "12 rue des Ormes 74200 Villaret"),
];

const SHOWN_ALONE: [(&str, &str); 0] = [];
/// Known: a company proposed on a number is refused at export (`InvalidSpan`).
/// A refusal to look into, no leak.
const REFUSED: [(&str, &str, &str); 12] = [
    ("SIRET", "\n", "company_name"),
    ("SIRET", "\n", "organization_name"),
    ("SIREN", "\n", "company_name"),
    ("SIREN", "\n", "organization_name"),
    ("RG n°", "\n", "company_name"),
    ("RG n°", "\n", "organization_name"),
    ("N° RG", "\n", "company_name"),
    ("N° RG", "\n", "organization_name"),
    ("Matricule", "\n", "company_name"),
    ("Matricule", "\n", "organization_name"),
    ("Matricule", " ", "company_name"),
    ("Matricule", " ", "organization_name"),
];

#[test]
fn a_proposal_never_shows_what_is_hidden_without_it() {
    let labels: Vec<String> =
        serde_json::from_str(include_str!("../src/nemo_s2_labels.json")).unwrap();
    let (mut broken, mut shown_alone, mut refused) = (Vec::new(), Vec::new(), Vec::new());
    for (field, value) in VALUES {
        for between in [" : ", "\n", " "] {
            let text = format!("Fiche\n{field}{between}{value}\nSuite du texte.\n");
            let Some(alone) = copy_of(&text, value, None) else {
                panic!("refused without a proposal: {field:?} {between:?}");
            };
            if alone.contains(value) {
                shown_alone.push((field, between));
                continue;
            }
            for label in &labels {
                match copy_of(&text, value, Some(label)) {
                    Some(copy) if copy.contains(value) => broken.push((field, between, label)),
                    Some(_) => {}
                    None => refused.push((field, between, label.as_str())),
                }
            }
        }
    }
    assert!(broken.is_empty(), "{} {broken:#?}", broken.len());
    // The exceptions, written out. What the rules alone leave in clear cannot
    // be hidden less by a proposal; a refusal produces no copy at all.
    assert_eq!(shown_alone, SHOWN_ALONE, "shown without a proposal");
    assert_eq!(refused, REFUSED, "refused under a proposal");
}
