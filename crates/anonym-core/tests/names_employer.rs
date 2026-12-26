//! The employer's name in capitals is asked, though the model proposes nothing.
//! Invented values only.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        Category, ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The copy of `text` under `answer` when the model proposes `rows`, and
/// whether each question may stay in clear.
fn proposals(
    text: &str,
    rows: &[(&str, usize, usize)],
    answer: ReviewDecision,
) -> Result<(Vec<(String, bool)>, String), TxtError> {
    let mut session = TxtSession::with_seed([7; 32]);
    let chars = |b: usize| text[..b].chars().count();
    let json: Vec<_> = rows
        .iter()
        .map(|&(label, s, e)| {
            serde_json::json!({"label": label, "score": 0.96, "utf8": [s, e],
                "chars": [chars(s), chars(e)]})
        })
        .collect();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": rows.len(),
        "rows": json,
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[])
        .map_err(|_| TxtError::StaleReport)?;
    let (standard, plan) = inspect_standard_review(&session, input, &report, &[])?;
    let pending = serde_json::to_value(&plan.pending).unwrap();
    let asked: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .zip(pending.as_array().unwrap())
        .map(|(row, item)| {
            let span = row.span();
            let keep = item["canKeepInClear"].as_bool().unwrap();
            (text[span.start..span.end].to_owned(), keep)
        })
        .collect();
    let answers = vec![answer; asked.len()];
    let ready = prepare_export(&session, input, &report, &[], &answers)?;
    let copy = String::from_utf8(session.rewrite(input, ready)?.bytes).unwrap();
    Ok((asked, copy))
}

fn ruled(text: &str, answer: ReviewDecision) -> (Vec<(String, bool)>, String) {
    proposals(text, &[], answer).unwrap_or_else(|e| panic!("{text:?}: {e:?}"))
}

const PAYSLIP: &str = "VORNEX INDUSTRIES  Etablissement de MONTCLAIR
Au capital de 2 040 310 Euros
Siege soc. : 4 rue Haute
BULLETIN DE PAIE
CODE SIRET 73282932000074
Salaire 2 040,31
Total 310,00
Vornex Industries vous informe.
";

#[test]
fn the_employer_in_capitals_is_asked_once_for_all_its_places() {
    let (asked, copy) = ruled(PAYSLIP, ReviewDecision::Automatic);
    let names: Vec<_> = asked
        .iter()
        .filter(|(value, _)| value.to_uppercase().contains("VORNEX"))
        .collect();
    assert_eq!(
        names,
        [
            &("VORNEX INDUSTRIES".to_owned(), true),
            &("Vornex Industries".to_owned(), true)
        ],
        "{asked:?}"
    );
    assert!(!copy.to_uppercase().contains("VORNEX"), "{copy}");
    assert!(!copy.contains("2 040 310"), "{copy}");
    // No other number moves.
    for kept in ["Salaire 2 040,31", "Total 310,00"] {
        assert!(copy.contains(kept), "{kept}: {copy}");
    }
    // Only the registry number, which its own rule asks, may not stay.
    assert!(
        asked
            .iter()
            .all(|(value, keep)| *keep || value == "73282932000074"),
        "{asked:?}"
    );
    // Without the registry number, which may not stay, the name and the
    // capital stay as written.
    let text = PAYSLIP.replace("CODE SIRET 73282932000074\n", "");
    let copy = ruled(&text, ReviewDecision::Keep).1;
    assert!(copy.lines().take(2).eq(text.lines().take(2)), "{copy}");
    assert!(copy.contains("Vornex Industries vous informe."), "{copy}");
}

#[test]
fn a_name_in_capitals_is_asked_beside_each_clue_of_a_company() {
    for clue in [
        "au capital de 1000 euros",
        "Siège social : Lyon",
        "Siege soc. : Lyon",
        "SARL",
        "Société par actions simplifiée",
        "Etablissement de Lyon",
        "SIRET 73282932000074",
        "RCS Lyon 732829320",
    ] {
        for text in [
            format!("ZORVANE  {clue}\n"),
            format!("ZORVANE\nligne\nligne\n{clue}\n"),
            format!("Paie\tZORVANE\n{clue}\n"),
        ] {
            let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
            assert!(
                asked
                    .iter()
                    .any(|(value, keep)| value == "ZORVANE" && *keep),
                "{text:?} {asked:?}"
            );
            assert!(!copy.contains("ZORVANE"), "{text:?} {copy}");
        }
    }
}

#[test]
fn titles_labels_and_lines_without_a_clue_are_no_names() {
    let clue = "SIRET 73282932000074";
    for first in [
        "BULLETIN DE PAIE",
        "BULLETIN DE SALAIRE",
        "CODE SIRET",
        "CODE APE",
        "MOIS DE PAIE",
        "CONTRAT DE TRAVAIL",
        "CONVENTION COLLECTIVE",
        "NET A PAYER",
        "SIEGE SOCIAL",
        "SARL",
        "MATRICULE",
        "CONSEIL DE PRUD’HOMMES — SECTION ENCADREMENT",
        "NIR",
        "PERIODE : DECEMBRE",
    ] {
        let text = format!("{first}\n{clue}\n");
        let (asked, _) = ruled(&text, ReviewDecision::Automatic);
        assert!(
            asked
                .iter()
                .all(|(value, _)| !first.contains(value.as_str())),
            "{first}: {asked:?}"
        );
    }
    for text in [
        "ZORVANE\n1\n2\n3\n4\nau capital de 1000 euros\n",
        "Vu par ZORVANE  au capital de 1000 euros\n",
        "ZORVANE\nSalaire 12,00\n",
    ] {
        let (asked, _) = ruled(text, ReviewDecision::Automatic);
        assert!(
            asked.iter().all(|(value, _)| value != "ZORVANE"),
            "{text:?} {asked:?}"
        );
    }
}

/// The questions alone: a name question about one of its words does not matter.
fn company_asked(name: &str, text: &str) -> bool {
    let session = TxtSession::with_seed([7; 32]);
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, input, &report, &[]).unwrap();
    standard.identifier_reviews().iter().any(|row| {
        let span = row.span();
        &text[span.start..span.end] == name
    })
}

/// The headings of deeds, contracts, invoices and payslips, above another
/// company and a registry number.
#[test]
fn a_heading_is_no_company() {
    let headings = [
        "NOVEMBRE 2028",
        "DECEMBRE",
        "CONCLUSIONS EN DEFENSE",
        "CONCLUSIONS RECAPITULATIVES",
        "ASSIGNATION EN REFERE",
        "PAR CES MOTIFS",
        "EXPOSE DES FAITS",
        "BORDEREAU DE PIECES",
        "MISE EN DEMEURE",
        "PROTOCOLE TRANSACTIONNEL",
        "CONTRAT DE PRESTATION",
        "CONDITIONS GENERALES DE VENTE",
        "CONDITIONS PARTICULIERES",
        "AVIS DE REGLEMENT",
        "BON DE COMMANDE",
        "DEVIS",
        "FACTURE ACQUITTEE",
        "RECAPITULATIF ANNUEL",
        "BULLETIN DE PAIE",
        "ELEMENTS DE REMUNERATION",
        "SOLDE DE TOUT COMPTE",
        "ORDONNANCE",
        "REQUETE",
        "PIECES JOINTES",
    ];
    let asked: Vec<_> = headings
        .iter()
        .filter(|heading| {
            company_asked(
                heading,
                &format!("{heading}\nPOUR : la SAS VORNEX\nCODE SIRET 73282932000074\n"),
            )
        })
        .collect();
    assert!(
        asked.is_empty(),
        "{}/{}: {asked:?}",
        asked.len(),
        headings.len()
    );
}

#[test]
fn a_company_is_asked_even_when_made_of_common_words() {
    // Made of common words: a strong clue beside them is needed.
    let common = [
        "LES TRANSPORTS REUNIS",
        "LA MAISON DU BOIS",
        "LES JARDINS DU LITTORAL",
        "SERVICES ET CONSEILS",
        "LA BOULANGERIE CENTRALE",
        "LES ATELIERS MODERNES",
        "LE COMPTOIR DES FLEURS",
        "GARAGE DE LA GARE",
        "LA COMPAGNIE DU NORD",
        "LES NOUVELLES IMPRIMERIES",
    ];
    // With a word of their own: the clue may be further.
    let proper = [
        "VORNEX INDUSTRIES",
        "ZORVANE",
        "TRANSPORTS KELMORA",
        "BRAVELIN FRERES",
        "ATELIER QUORVAN",
        "OSTRELLE CONSEIL",
        "DUVRAC ET FILS",
        "SOLMIRE",
        "GROUPE TAVERNIX",
        "LUDRONE SERVICES",
    ];
    let mut missed = Vec::new();
    for name in common {
        for text in [
            format!("{name}  au capital de 1000 euros\n"),
            format!("{name}\nSARL au capital de 1000 euros\n"),
            format!("{name}  SAS\n"),
            format!("{name}\nEtablissement de MONTCLAIR\n"),
        ] {
            if !company_asked(name, &text) {
                missed.push(text);
            }
        }
    }
    for name in proper {
        let text = format!("{name}\nligne\nSIRET 73282932000074\n");
        if !company_asked(name, &text) {
            missed.push(text);
        }
    }
    assert!(missed.is_empty(), "{}: {missed:?}", missed.len());
}

const HEAD: &str = "VERNOLLE OPERATIONS  Etablissement de MONTCLAIR
Au capital de 1 210 300 Euros
";

/// Hides every question of `text` under rules alone, and returns what was
/// asked as a company, the copy and whether it restores to the source.
fn companies_hidden(text: &str, keep: bool) -> (Vec<String>, String, bool) {
    let mut session = TxtSession::with_seed([7; 32]);
    let input = text.as_bytes();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, input, &report, &[]).unwrap();
    let mut asked = Vec::new();
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|row| {
            if row.category() == Category::Organization {
                asked.push(text[row.span().start..row.span().end].to_owned());
                if keep {
                    ReviewDecision::Keep
                } else {
                    ReviewDecision::Separate
                }
            } else {
                ReviewDecision::Substitute
            }
        })
        .collect();
    let ready = prepare_export(&session, input, &report, &[], &answers).unwrap();
    let done = session.rewrite(input, ready).unwrap();
    let copy = String::from_utf8(done.bytes.clone()).unwrap();
    // The dictionary restores it after being saved and reopened.
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    let restored =
        done.restore(&copy).plain_text == text && reopened.restore(&copy).plain_text == text;
    (asked, copy, restored)
}

/// The words of a company, lowercased and singly spaced.
fn name(written: &str) -> String {
    written
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The fictitious name written at the start of each line which held one.
fn pseudonyms(copy: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = copy;
    while let Some(at) = rest.find('<') {
        let end = at + rest[at..].find('>').unwrap();
        found.insert(name(&rest[at + 1..end]));
        rest = &rest[end + 1..];
    }
    found
}

#[test]
fn a_company_has_one_name_however_it_is_written() {
    for writing in [
        "VERNOLLE OPERATIONS",
        "Vernolle Operations",
        "VERNOLLE\u{a0}OPERATIONS",
        "VERNOLLE  OPERATIONS",
        "VERNOLLE\tOPERATIONS",
        "VERNOLLE\nOPERATIONS",
    ] {
        // Two pages: the header of each, and another writing in the body.
        let text = format!("{HEAD}\nLa societe <{writing}> est la.\n\n{HEAD}");
        let (asked, copy, restored) = companies_hidden(&text, false);
        assert_eq!(asked.len(), 3, "{writing:?}: {asked:?}");
        let written: BTreeSet<_> = asked.iter().map(|a| name(a)).collect();
        assert_eq!(written.len(), 1, "{writing:?}: {asked:?}");
        assert!(
            !copy.to_lowercase().contains("vernolle"),
            "{writing:?}: {copy}"
        );
        assert!(
            !copy.to_lowercase().contains("operations"),
            "{writing:?}: {copy}"
        );
        let headers: BTreeSet<_> = copy
            .lines()
            .filter_map(|line| line.split_once("  Etablissement"))
            .map(|(company, _)| name(company))
            .collect();
        assert_eq!(headers.len(), 1, "{writing:?}: {copy}");
        assert_eq!(pseudonyms(&copy), headers, "{writing:?}: {copy}");
        assert!(restored, "{writing:?}: {copy}");
        let (_, kept, _) = companies_hidden(&text, true);
        assert!(kept.contains(writing), "{writing:?}: {kept}");
    }
}

#[test]
fn two_spaces_everywhere_are_one_question_and_two_companies_two_names() {
    let text = "VERNOLLE  OPERATIONS  Etablissement de MONTCLAIR\nAu capital de 1 210 300 Euros\n";
    let (asked, copy, restored) = companies_hidden(text, false);
    assert_eq!(asked, ["VERNOLLE  OPERATIONS"], "{copy}");
    assert!(copy.contains("  Etablissement de ") && restored, "{copy}");

    let text = format!("{HEAD}\nTALMERE SERVICES  SAS au capital de 5 000 Euros\n\n{HEAD}");
    let (asked, copy, restored) = companies_hidden(&text, false);
    assert_eq!(asked.len(), 3, "{asked:?}");
    let names: BTreeSet<_> = copy
        .lines()
        .filter(|line| line.contains("Etablissement") || line.contains("SAS"))
        .map(|line| name(line.split("  ").next().unwrap()))
        .collect();
    assert_eq!(names.len(), 2, "{copy}");
    assert!(restored, "{copy}");
}

#[test]
fn a_place_or_company_question_may_become_any_of_the_two_others() {
    for surface in [
        "A&B",
        "(VRN)",
        "V.R.N.",
        "Vornel",
        "ormel",
        "VORNEL 3B",
        "Vornel/Sud",
        "Vornel-",
        "Vornel  Sud",
    ] {
        for (label, source) in [
            ("city", Category::Location),
            ("company_name", Category::Organization),
        ] {
            for target in [Category::Person, Category::Organization, Category::Location] {
                let text = format!("Il passe par {surface} ce soir. Puis par {surface} demain.\n");
                let mut session = TxtSession::with_seed([7; 32]);
                let input = text.as_bytes();
                let chars = |b: usize| text[..b].chars().count();
                let rows: Vec<_> = text
                    .match_indices(surface)
                    .map(|(s, m)| {
                        serde_json::json!({"label": label, "score": 0.96,
                            "utf8": [s, s + m.len()],
                            "chars": [chars(s), chars(s + m.len())]})
                    })
                    .collect();
                let archive = serde_json::to_vec(&serde_json::json!({
                    "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
                    "source_sha256": format!("{:x}", Sha256::digest(&text)),
                    "complete": true, "window_count": 1,
                    "decoded_unique_rows": rows.len(), "rows": rows,
                }))
                .unwrap();
                let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
                let (standard, plan) =
                    inspect_standard_review(&session, input, &report, &[]).unwrap();
                let pending = serde_json::to_value(&plan.pending).unwrap();
                let asked = standard.identifier_reviews();
                // The rules may hide it, or ask it in another category.
                if asked.is_empty() || asked.iter().any(|row| row.category() != source) {
                    continue;
                }
                if source == target {
                    continue;
                }
                for item in pending.as_array().unwrap() {
                    assert_eq!(item["canReclassifyIdentity"], true, "{surface:?}");
                }
                let answers =
                    vec![ReviewDecision::ReclassifyIdentity { category: target }; asked.len()];
                let ready = prepare_export(&session, input, &report, &[], &answers)
                    .unwrap_or_else(|e| panic!("{surface:?} {target:?}: {e:?}"));
                let done = session.rewrite(input, ready).unwrap();
                let copy = String::from_utf8(done.bytes.clone()).unwrap();
                assert!(!copy.contains(surface), "{copy}");
                assert_eq!(done.restore(&copy).plain_text, text);
                let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
                assert_eq!(reopened.restore(&copy).plain_text, text);
            }
        }
    }
}

/// Two spaces go on a name of one word only: after more, it is another column.
#[test]
fn a_column_beside_the_employer_never_hides_it_from_the_questions() {
    let mut wrong = Vec::new();
    for name in ["VERNOLLE OPERATIONS", "VERNOLLE  OPERATIONS"] {
        for column in [
            "SERVICE PAIE",
            "NOVEMBRE 2028",
            "LUMIVAL SERVICES",
            "PAUL VERNET",
            "MOIS DE PAIE",
            "RESSOURCES HUMAINES",
            "17 RUE DES TILLEULS",
        ] {
            for gap in ["  ", "   ", "    "] {
                let text = format!("{name}{gap}{column}\nAu capital de 1 210 300 Euros\n");
                let (asked, _, restored) = companies_hidden(&text, false);
                // Another company beside it is asked too, and so are common
                // words right above a capital.
                let expected: &[&str] =
                    if ["LUMIVAL SERVICES", "RESSOURCES HUMAINES"].contains(&column) {
                        &[name, column]
                    } else {
                        &[name]
                    };
                if asked != expected || !restored {
                    wrong.push(format!("{name:?}{gap:?}{column:?}: {asked:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}
