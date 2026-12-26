//! The employer's name in capitals is asked, though the model proposes nothing.
//! Invented values only.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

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
