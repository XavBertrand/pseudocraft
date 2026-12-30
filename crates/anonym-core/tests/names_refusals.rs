//! What used to refuse a whole document is asked instead: hidden until the
//! user answers, who may leave it. Every value here is invented.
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

/// The copy and what was asked, when the model proposes `rows`: every question
/// about a name is answered "a name", every other one hidden unless `keep`.
/// The copy is checked to restore exactly, also once reopened.
fn run(text: &str, rows: &[(&str, &str)], keep: bool) -> Result<(String, Vec<String>), TxtError> {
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
            if keep {
                ReviewDecision::Keep
            } else if matches!(row.category(), Category::Person | Category::Organization) {
                ReviewDecision::Separate
            } else {
                ReviewDecision::Substitute
            }
        })
        .collect();
    let asked = standard
        .identifier_reviews()
        .iter()
        .map(|row| text[row.span().start..row.span().end].to_owned())
        .collect();
    let ready = prepare_export(&session, input, &report, &decisions, &answers)?;
    let output = session.rewrite(input, ready)?;
    let copy = String::from_utf8(output.bytes.clone()).unwrap();
    assert_eq!(output.restore(&copy).plain_text, text);
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(&copy).plain_text, text);
    Ok((copy, asked))
}

/// Both answers export; each expected question hides its writing by default and
/// leaves it when the user says so, without showing anything else.
fn asked_not_refused(text: &str, rows: &[(&str, &str)], writing: &str, hidden: &[&str]) {
    let (copy, asked) = run(text, rows, false).unwrap();
    assert!(asked.iter().any(|a| a == writing), "{asked:?}");
    assert!(!copy.contains(writing), "{copy}");
    let (kept, _) = run(text, rows, true).unwrap();
    assert!(kept.contains(writing), "{kept}");
    for value in hidden {
        assert!(!copy.contains(value), "{copy}");
        let outside = kept.replace(writing, "");
        assert!(!outside.contains(value), "{kept}");
    }
}

#[test]
fn a_replaced_postcode_written_alone_is_asked() {
    for (text, code) in [
        (
            "Adresse : 3 rue des Lilas, 75000 Paris\nRéférence 75000 du dossier.\n",
            "75000",
        ),
        ("Siège à 75000 Paris.\n75000\n", "75000"),
        ("Siège : 69001 Lyon.\nPrime de 69001 euros.\n", "69001"),
    ] {
        let (copy, asked) = run(text, &[], false).unwrap();
        assert_eq!(asked, [code]);
        assert!(!copy.contains(code), "{copy}");
        let (kept, _) = run(text, &[], true).unwrap();
        assert_eq!(kept.matches(code).count(), 1, "{kept}");
    }
}

#[test]
fn a_replaced_organization_inside_a_longer_writing_is_asked_whole() {
    asked_not_refused(
        "L'association XYZ signe.\nLe site XYZ-4 ferme.\n",
        &[("organization_name", "XYZ")],
        "XYZ-4",
        &["XYZ"],
    );
    asked_not_refused(
        "Société XYZ, siège social.\nContrat XYZ-4 en cours.\n",
        &[],
        "XYZ-4",
        &["XYZ"],
    );
    asked_not_refused(
        "La mutuelle QZK couvre.\nOption QZK-4 retenue.\n",
        &[("organization_name", "QZK")],
        "QZK-4",
        &["QZK"],
    );
}

#[test]
fn what_follows_punctuation_beside_a_value_refuses_nothing() {
    for (text, label, proposed) in [
        (
            "Contact : x@exemple.invalid. L’identifiant de version 1100 désigne le formulaire.\n",
            "employee_id",
            "x@exemple.invalid. L’identifiant de version 1100",
        ),
        (
            "Dossier:x@exemple.invalid;reste libre.\n",
            "person",
            "x@exemple.invalid;reste libre",
        ),
    ] {
        for keep in [false, true] {
            let (copy, _) = run(text, &[(label, proposed)], keep).unwrap();
            assert!(!copy.contains("x@exemple.invalid"), "{copy}");
        }
    }
    let (copy, asked) = run(
        "Contact : x@exemple.invalid. L’identifiant de version 1100 désigne le formulaire.\n",
        &[(
            "employee_id",
            "x@exemple.invalid. L’identifiant de version 1100",
        )],
        false,
    )
    .unwrap();
    assert_eq!(asked, ["L’identifiant de version 1100"]);
    assert!(copy.ends_with(" désigne le formulaire.\n"), "{copy}");
}

#[test]
fn a_proposal_over_a_heading_and_its_prose_is_asked() {
    let text = "SPEAKER_01 : vous pouvez m’appeler au 01 99 00 00 01.\n";
    for label in ["person", "phone_number", "company_name"] {
        let proposed = [(label, text.trim_end())];
        let (copy, asked) = run(text, &proposed, false).unwrap();
        assert_eq!(asked, ["vous pouvez m’appeler au"]);
        assert!(copy.starts_with("SPEAKER_01 : "), "{copy}");
        assert!(!copy.contains("appeler"), "{copy}");
        let (kept, _) = run(text, &proposed, true).unwrap();
        assert!(kept.contains("vous pouvez m’appeler au"), "{kept}");
        assert!(!kept.contains("01 99 00 00 01"), "{kept}");
    }
}

#[test]
fn no_mask_is_glued_to_a_name_a_proposal_takes_in() {
    for (text, label) in [
        (
            "POUR : ÉLISA BRUMÉCAILLE, assisté de Me Lila Dorlierre.\n",
            "company_name",
        ),
        ("Mandataire : Maël d’Ormeflot\n", "iban"),
        ("Dest. : Rémi D’Ailesève, 01.99.00.00.51\n", "person"),
    ] {
        for keep in [false, true] {
            let (copy, _) = run(text, &[(label, text.trim_end())], keep).unwrap();
            for name in ["BRUMÉCAILLE", "Ormeflot", "Ailesève", "Maël", "Rémi"] {
                assert!(!copy.contains(name), "{copy}");
            }
            // The elided particle of a name is no mask of its own.
            if text.starts_with("Dest.") {
                assert!(copy.contains(" D’"), "{copy}");
            }
        }
    }
}

#[test]
fn a_name_in_a_replaced_street_belongs_to_the_address() {
    for text in [
        "Il habite 11 rue Victor Hugo.\n",
        "Adresse : 11 rue du Docteur Roux\n",
        "11 rue Victor Hugo 74200 Vornelles\n",
        "11 rue du Cristal Bleu\n",
    ] {
        let (copy, _) = run(text, &[], false).unwrap();
        for value in ["Hugo", "Roux", "Cristal"] {
            assert!(!copy.contains(value), "{copy}");
        }
    }
    // The same name as a person of the file is still replaced elsewhere.
    let text = "M. Victor Hugo signe.\nIl habite 11 rue Victor Hugo.\nVictor Hugo confirme.\n";
    let (copy, _) = run(text, &[("full_name", "Victor Hugo")], false).unwrap();
    assert!(!copy.contains("Victor") && !copy.contains("Hugo"), "{copy}");
}

#[test]
fn two_streets_above_the_same_town_ask_once() {
    for text in [
        "17 rue des Tilleuls et 9 avenue des Ormes\nMontclair\n",
        "17 rue des Tilleuls\n9 avenue des Ormes\nMontclair\n",
    ] {
        for keep in [false, true] {
            let (copy, asked) = run(text, &[], keep).unwrap();
            assert!(
                !copy.contains("Tilleuls") && !copy.contains("Ormes"),
                "{copy}"
            );
            assert!(asked.len() <= 1, "{asked:?}");
        }
    }
}

/// The two refusals seen with the two-list detector: a postal code written again
/// away from its town, and a company's letters opening a reference.
#[test]
fn a_value_written_again_in_another_shape_is_asked_not_refused() {
    for (text, rows, again) in [
        (
            "Mme Lise Arborin, 12 rue des Aulnes, 75000 Paris\nSecteur 75000 concerné.",
            vec![],
            "75000",
        ),
        (
            "La société XYZ a écrit.\nDossier XYZ-4",
            vec![("organization_name", "XYZ")],
            "XYZ-4",
        ),
    ] {
        let (output, asked) = run(text, &rows, false).unwrap();
        assert_eq!(asked, [again]);
        assert!(!output.contains(again), "{output}");
    }
}
