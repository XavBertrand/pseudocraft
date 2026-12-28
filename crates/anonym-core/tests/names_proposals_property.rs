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
        Category, ReviewDecision, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, inspect_names, inspect_standard_review, prepare_export,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

/// The copy, every question answered as the screen allows: a word is a name, a
/// person or a company
/// is masked, anything else replaced. None where it is refused.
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
    let plan = inspect_names(input, &report, &[]).ok()?;
    let names: Vec<_> = plan
        .keys
        .iter()
        .enumerate()
        .filter(|(_, key)| key.question)
        .map(|(at, _)| Decision {
            revision: plan.revision,
            name: NameDecision::IsName { key: KeyId(at) },
        })
        .collect();
    let (standard, _) = inspect_standard_review(&session, input, &report, &names).ok()?;
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    let ready = prepare_export(&session, input, &report, &names, &answers).ok()?;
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

/// The places the model may propose around a value: the value itself, with its
/// label, only the half of it, and only its first group.
fn shapes(field: &str, between: &str, value: &str) -> [String; 4] {
    let half = value.len().div_ceil(2);
    let half = (half..=value.len())
        .find(|&at| value.is_char_boundary(at))
        .unwrap();
    [
        value.to_owned(),
        format!("{field}{between}{value}"),
        value[..half].trim_end().to_owned(),
        value.split(' ').next().unwrap().to_owned(),
    ]
}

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
            for proposed in shapes(field, between, value) {
                for label in &labels {
                    match copy_of(&text, &proposed, Some(label)) {
                        Some(copy) if copy.contains(value) => {
                            broken.push((field, between, label, proposed.clone()));
                        }
                        Some(_) => {}
                        None => refused.push((field, between, label.clone(), proposed.clone())),
                    }
                }
            }
        }
    }
    assert!(broken.is_empty(), "{} {broken:#?}", broken.len());
    // What the rules alone leave in clear cannot be hidden less by a proposal,
    // and a proposal never leaves the user without a copy.
    assert_eq!(shown_alone, SHOWN_ALONE, "shown without a proposal");
    assert!(refused.is_empty(), "{} {refused:#?}", refused.len());
}

#[test]
fn two_fields_in_a_row_stay_hidden_under_any_proposal() {
    let labels: Vec<String> =
        serde_json::from_str(include_str!("../src/nemo_s2_labels.json")).unwrap();
    let mut found = Vec::new();
    for pair in VALUES.windows(2) {
        let [(first, one), (second, other)] = [pair[0], pair[1]];
        let text = format!("Fiche\n{first}\n{one}\n{second}\n{other}\nSuite du texte.\n");
        let alone = copy_of(&text, one, None).expect("a copy without a proposal");
        for value in [one, other] {
            if alone.contains(value) {
                continue;
            }
            for label in &labels {
                match copy_of(&text, value, Some(label)) {
                    Some(copy) if !copy.contains(value) => {}
                    copy => found.push((first, second, label.clone(), value, copy)),
                }
            }
        }
    }
    assert!(found.is_empty(), "{} {found:#?}", found.len());
}

#[test]
fn a_company_named_with_figures_is_still_proposed() {
    for company in ["Atelier 47", "3 Rivières"] {
        let text = format!("La prestation de {company} est due.\n");
        let copy = copy_of(&text, company, Some("organization_name"));
        // Asked about as before, and replaced on that answer or by its name.
        assert!(copy.is_none_or(|copy| !copy.contains(company)), "{company}");
    }
}
