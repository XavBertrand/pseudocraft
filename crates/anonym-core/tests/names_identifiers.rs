//! A social security number stays hidden however it is written, and an
//! ordinary number does not become one. Invented values only.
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

const NUMBER: &str = "1841275123456";

/// The copy under rules alone, and each question with whether it may stay.
fn ruled(text: &str, answer: ReviewDecision) -> (Vec<(String, bool)>, String) {
    proposals(text, &[], answer).unwrap_or_else(|e| panic!("{text:?}: {e:?}"))
}

fn hidden(copy: &str) -> bool {
    let digits: String = copy.chars().filter(char::is_ascii_digit).collect();
    !digits.contains(&NUMBER[..10])
}

#[test]
fn a_labelled_number_is_hidden_whatever_its_key_and_writing() {
    for label in [
        "N° SECURITE SOCIALE ",
        "N° Sécurité Sociale : ",
        "N° SECURITE S0CIALE ",
        "N° SECUR1TE SOCIA1E : ",
        "N° SECURITESOCIALE ",
        "Sécu : ",
        "N° S.S. ",
        "NIR ",
        "Numéro de sécurité sociale de test : ",
    ] {
        for writing in [
            "1841275123456/40",
            "1841275123456 / 40",
            "1841275123456 40",
            "1841275123456-11",
            "184127512345611",
            "1 84 12 75 123 456/11",
            "1841275123456",
        ] {
            let text = format!("{label}{writing}\n");
            // Keeping is never offered for a labelled number.
            for answer in [ReviewDecision::Automatic, ReviewDecision::Keep] {
                match proposals(&text, &[], answer) {
                    Ok((asked, copy)) => {
                        assert!(hidden(&copy), "{text:?}: {copy}");
                        assert!(asked.iter().all(|(_, keep)| !keep), "{text:?}");
                    }
                    Err(e) => assert!(matches!(e, TxtError::UnmaskedCritical), "{text:?} {e:?}"),
                }
            }
        }
    }
}

#[test]
fn an_unlabelled_number_is_hidden_with_its_key_and_asked_without() {
    for writing in [
        "1841275123456/40",
        "1841275123456 / 40",
        "1841275123456 40",
        "1841275123456-40",
        "184127512345640",
        "1 84 12 75 123 456/40",
    ] {
        let text = format!("Dossier de {writing} reçu\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        assert!(
            hidden(&copy) && asked.is_empty(),
            "{text:?}: {copy} {asked:?}"
        );
    }
    for writing in [
        "1841275123456/11",
        "1841275123456 11",
        "1 84 12 75 123 456/11",
    ] {
        let text = format!("Dossier de {writing} reçu\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        assert_eq!(asked, [(writing.to_owned(), true)], "{text:?}");
        assert!(hidden(&copy), "{copy}");
        assert_eq!(ruled(&text, ReviewDecision::Keep).1, text, "{text:?}");
    }
}

#[test]
fn an_ordinary_number_is_no_social_security_number() {
    for text in [
        "Cumul 1 841 275,12 3 456,40\n",
        "SIRET 732 829 320 00074 / 8411Z\n",
        "Base 184127 512345,40\n",
        "Référence 9912345678901/23\n",
        "Sécurité sociale plafonnée 3 925,00 6,900 270,83\n",
    ] {
        let (asked, copy) = ruled(text, ReviewDecision::Automatic);
        assert!(!copy.contains("NIR"), "{text:?}: {copy}");
        assert!(
            asked.iter().all(|(value, _)| !value.contains('/')),
            "{text:?} {asked:?}"
        );
    }
}

/// The other identifiers written with a stroke or a misread label.
#[test]
fn other_identifiers_survive_a_stroke_and_a_misread_label() {
    for (text, secret) in [
        ("SIREN/732829320\n", "732829320"),
        ("S1REN 732829320\n", "732829320"),
        ("SIRET 732829320/00074\n", "732829320"),
        ("Siret : 732 829 320 / 00074\n", "732 829 320"),
        ("Tél 01/99/00/00/54\n", "99/00/00"),
        ("Te1 01/99/00/00/54\n", "99/00/00"),
        ("Joindre 01/99/00/00/54\n", "99/00/00"),
    ] {
        let (_, copy) = ruled(text, ReviewDecision::Automatic);
        assert!(!copy.contains(secret), "{text:?}: {copy}");
    }
}

/// The words of a payslip are no names, with or without their accents.
#[test]
fn the_words_of_a_payslip_stay() {
    for word in [
        "Chômage",
        "Chomage",
        "Cotisation",
        "Prévoyance",
        "Prevoyance",
        "Retraite",
        "Mutuelle",
        "Tranche",
        "Plafonnée",
        "Déplafonnée",
        "Deplafonnee",
        "Famille",
        "Santé",
        "Sante",
        "Exonération",
        "Complementaire",
        "Sécurité",
    ] {
        for (text, value) in [
            (
                format!("ASSURANCE {} 2,40\n", word.to_uppercase()),
                word.to_uppercase(),
            ),
            (format!("Assurance {word} 2,40\n"), word.to_owned()),
            (format!("{word}\n"), word.to_owned()),
        ] {
            let start = text.find(&value).unwrap();
            let rows = [("last_name", start, start + value.len())];
            for rows in [&[][..], &rows] {
                let (asked, copy) = proposals(&text, rows, ReviewDecision::Automatic)
                    .unwrap_or_else(|e| panic!("{text:?} {rows:?}: {e:?}"));
                assert_eq!(copy, text, "{rows:?} {asked:?}");
            }
        }
    }
}

/// The same word after a title or a first name is still a name, and a name
/// after such a word still an organization's.
#[test]
fn a_name_among_the_words_of_a_payslip_is_still_replaced() {
    for (text, name) in [
        ("Vu par M. Chômage ce jour\n", "Chômage"),
        ("Vu par Mme Santé ce jour\n", "Santé"),
        ("Vu par Pauline Chomage ce jour\n", "Chomage"),
        ("Son assurance Zarvil répond\n", "Zarvil"),
        ("Assurance Chômage Zarvil\n", "Zarvil"),
        ("ASSURANCE SANTE ZARVIL\n", "ZARVIL"),
    ] {
        let (_, copy) = proposals(text, &[], ReviewDecision::Automatic)
            .unwrap_or_else(|e| panic!("{text:?}: {e:?}"));
        assert!(!copy.contains(name), "{text:?}: {copy}");
    }
}

/// A right key is enough, whatever stands before or after on the line; a wrong
/// one of the usual shape is asked in the same places.
#[test]
fn a_key_decides_wherever_the_number_stands() {
    let mut visible = Vec::new();
    for (key, right) in [("40", true), ("11", false)] {
        for separator in ["/", " / ", " ", "-", ""] {
            for number in [
                format!("{NUMBER}{separator}{key}"),
                format!("1 84 12 75 123 456{separator}{key}"),
            ] {
                for (prefix, suffix) in [
                    ("", ""),
                    ("Matricule ", ""),
                    ("Dossier ", ""),
                    ("Réf. ", ""),
                    ("compte ", ""),
                    ("Montant ", ""),
                    ("SS : ", ""),
                    ("Lot 12 ", ""),
                    ("", " 151,67"),
                    ("", " 12345"),
                    ("", " €"),
                    ("Matricule ", " 2 450,00"),
                ] {
                    let text = format!("{prefix}{number}{suffix}\n");
                    let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
                    let asked_here = asked.iter().any(|(value, keep)| *value == number && *keep);
                    // Written together, this one also reads as a payment card,
                    // already recognized: asked, and not to be kept.
                    let card = number == "184127512345611"
                        && asked.iter().any(|(value, keep)| *value == number && !*keep);
                    if !hidden(&copy) || right == asked_here && !card {
                        visible.push(format!("{text:?} {asked:?}"));
                    }
                }
            }
        }
    }
    assert!(visible.is_empty(), "{}: {visible:?}", visible.len());
}

/// Part of a longer number or of a decimal amount, it is no number of its own.
#[test]
fn a_part_of_a_number_or_an_amount_is_left() {
    for text in [
        "Réf 184127512345640123\n",
        "Total 184127512345640,50\n",
        "Total 12,184127512345640\n",
        "Total 184127512345611,50\n",
    ] {
        let (asked, copy) = ruled(text, ReviewDecision::Automatic);
        assert!(!copy.contains("NIR"), "{text:?}: {copy} {asked:?}");
    }
}

#[test]
fn a_trade_register_number_is_hidden_or_asked_without_the_word_number() {
    for city in ["Paris", "La Roche-sur-Yon", "Aix en Provence B"] {
        let text = format!("RCS {city} 732 829 320\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        assert!(!copy.contains("732 829 320"), "{copy}");
        assert!(
            asked.iter().all(|(value, _)| !value.contains("732")),
            "{asked:?}"
        );
        let text = format!("RCS {city} 732 829 321\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        let about: Vec<_> = asked.iter().filter(|(v, _)| v.contains("732")).collect();
        assert_eq!(about, [&("732 829 321".to_owned(), true)], "{text:?}");
        assert!(!copy.contains("732 829 321"));
        assert_eq!(ruled(&text, ReviewDecision::Keep).1, text);
    }
}

#[test]
fn a_staff_number_is_asked_everywhere_it_is_written() {
    for label in ["Matricule", "Personal Number", "N° salarié", "Corporate ID"] {
        let text = format!("{label} 004172\nBase 151,67\nDe 004172 à ce jour\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        assert_eq!(
            asked,
            [("004172".to_owned(), true), ("004172".to_owned(), true)],
            "{label}"
        );
        assert!(!copy.contains("004172"), "{copy}");
        assert_eq!(ruled(&text, ReviewDecision::Keep).1, text, "{label}");
    }
    for text in [
        "Matricule 123\n",
        "Matricule 1234,50\n",
        "Effectif 004172\n",
    ] {
        assert_eq!(ruled(text, ReviewDecision::Automatic).0, [], "{text:?}");
    }
}

/// Cells an OCR glues: a label met against its value, and a value against the
/// next label.
#[test]
fn a_staff_number_is_read_from_glued_cells() {
    for text in [
        "MATRICULE12345CORPORATE ID 12345\n",
        "Matricule12345Corporate ID12345\n",
        "CORPORATE ID12345MATRICULE 12345\n",
        "N° salarié12345Personal Number12345\n",
    ] {
        let (asked, copy) = ruled(text, ReviewDecision::Automatic);
        assert_eq!(asked.len(), 2, "{text:?} {asked:?}");
        assert!(
            asked
                .iter()
                .all(|(value, keep)| *keep && value.contains("12345")),
            "{asked:?}"
        );
        assert!(!copy.contains("12345"), "{text:?} {copy}");
        assert_eq!(ruled(text, ReviewDecision::Keep).1, text);
    }
    for text in ["ABMATRICULE12345\n", "ÉMATRICULE 12345\n"] {
        assert_eq!(ruled(text, ReviewDecision::Automatic).0, [], "{text:?}");
    }
}

/// Only a line of the form of an address goes on an address.
#[test]
fn a_line_after_a_street_stays_unless_it_has_the_form_of_an_address() {
    for head in ["Siege soc. : ", "Siege social : ", "Adresse : ", ""] {
        for next in [
            "TOTAL BRUT 6.834,46",
            "TOTAL BRUT",
            "BULLETIN DE PAIE",
            "Salaire de base 151,67",
            "NET A PAYER",
            "Matricule",
        ] {
            let text = format!("{head}17 rue des Tilleuls\n{next}\nFin\n");
            let (_, copy) = ruled(&text, ReviewDecision::Automatic);
            assert!(!copy.contains("Tilleuls\n"), "{copy}");
            assert!(
                copy.ends_with(&format!("\n{next}\nFin\n")),
                "{text:?} {copy:?}"
            );
        }
    }
    let (_, copy) = ruled(
        "Siege soc. : 17 rue des Tilleuls\nBULLETIN DE PAIE\nCODE SIRET 73282932000074\n",
        ReviewDecision::Automatic,
    );
    assert!(copy.contains("\nBULLETIN DE PAIE\nCODE SIRET "), "{copy}");
}

#[test]
fn the_following_lines_of_an_address_stay_hidden() {
    for lines in [
        vec!["BP 3153", "74200 MONTCLAIR"],
        vec!["CS 40012", "74200 MONTCLAIR CEDEX 9"],
        vec!["Bâtiment C", "74200 Montclair"],
        vec!["Lieu-dit les Grands Prés", "74200 MONTCLAIR", "FRANCE"],
        vec!["ZA du Levant", "74200 MONTCLAIR"],
        vec!["Les Hauts Ormels", "74200 MONTCLAIR"],
        vec!["74200 MONTCLAIR"],
    ] {
        let text = format!("17 rue des Tilleuls\n{}\nSalaire 12,00\n", lines.join("\n"));
        let (_, copy) = ruled(&text, ReviewDecision::Automatic);
        for line in &lines {
            assert!(!copy.contains(line), "{text:?} {copy:?}");
        }
        assert!(copy.ends_with("\nSalaire 12,00\n"), "{copy:?}");
    }
    // A street name cut by the break is still the street.
    let (_, copy) = ruled("17 rue des\nTilleuls\nFin\n", ReviewDecision::Automatic);
    assert!(
        !copy.contains("Tilleuls") && copy.ends_with("Fin\n"),
        "{copy:?}"
    );
}

/// A line which may be a place name, with nothing to say so, is asked.
#[test]
fn a_doubtful_line_after_a_street_is_asked_not_masked() {
    let text = "17 rue des Tilleuls\nLes Hauts Ormels\nFin\n";
    let (asked, copy) = ruled(text, ReviewDecision::Automatic);
    assert_eq!(asked, [("Les Hauts Ormels".to_owned(), true)]);
    assert!(!copy.contains("Ormels"), "{copy}");
    assert!(
        ruled(text, ReviewDecision::Keep)
            .1
            .contains("\nLes Hauts Ormels\nFin\n")
    );
}

const HEADS: [&str; 4] = [
    "Adresse : 17 rue des Tilleuls",
    "Adresse : 17 rue des Tilleuls\nBP 3153",
    "Siege soc. : 17 rue des Tilleuls",
    "Adresse : 17 rue des Tilleuls\nBâtiment C",
];

#[test]
fn a_town_under_a_street_is_never_left_in_clear_without_a_question() {
    for head in HEADS {
        for (town, sure) in [
            ("MONTCLAIR", false),
            ("Montclair", false),
            ("SAINT-VORNE", false),
            ("Saint-Vorne-sur-Aulne", false),
            ("MONTCLAIR DU LAC", false),
            ("Montclair du Lac", false),
            ("MONTCLAIR CEDEX 3", true),
            ("Montclair Cedex", true),
            ("MONTCLAIR (74)", true),
            ("F-74200 MONTCLAIR", true),
            ("B-1050 Vornelles", true),
        ] {
            let text = format!("{head}\n{town}\nSalaire 12,00\n");
            let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
            assert!(!copy.contains(town), "{text:?} {copy:?}");
            assert!(copy.ends_with("\nSalaire 12,00\n"), "{text:?} {copy:?}");
            let question = asked.iter().any(|(value, _)| value == town);
            assert_eq!(question, !sure, "{text:?} {asked:?}");
            if question {
                let (_, kept) = ruled(&text, ReviewDecision::Keep);
                assert!(kept.contains(&format!("\n{town}\n")), "{text:?} {kept:?}");
            }
        }
    }
}

#[test]
fn a_label_under_a_street_stays_readable() {
    for head in HEADS {
        for label in [
            "TOTAL BRUT",
            "Observations",
            "NOVEMBRE 2028",
            "BULLETIN DE PAIE",
            "NET A PAYER",
            "Cotisations",
            "Désignation",
            "Quantité",
            "Montant HT",
            "Total TTC",
            "Conditions de règlement",
            "Échéance",
            "Mode de paiement",
            "Rubriques",
            "Retenues",
            "Part patronale",
            "Congés payés",
            "Cumuls",
            "Heures travaillées",
            "FACTURE",
        ] {
            let text = format!("{head}\n{label}\nFin du document.\n");
            let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
            assert!(asked.is_empty(), "{text:?} {asked:?}");
            assert!(
                copy.ends_with(&format!("\n{label}\nFin du document.\n")),
                "{text:?} {copy:?}"
            );
        }
    }
}

#[test]
fn the_town_which_opens_a_line_under_a_street_is_judged_alone() {
    for head in [
        "Adresse : 17 rue des Tilleuls",
        "Adresse : 17 rue des Tilleuls,",
        "Le requérant, demeurant 17 rue des Tilleuls",
    ] {
        for (line, town) in [
            ("Montclair, né le 3 mars 1980.", "Montclair"),
            ("MONTCLAIR, représentée par son gérant.", "MONTCLAIR"),
            ("Montclair.", "Montclair"),
            ("PARIS 15", "PARIS"),
            ("74 MONTCLAIR", "MONTCLAIR"),
            ("MONTCLAIR - FRANCE", "MONTCLAIR"),
            ("MONTCLAIR - 74", "MONTCLAIR"),
            ("CH 1204 VORNELLES", "VORNELLES"),
            ("Montclair-les-Bains (Savoie)", "Montclair"),
            ("MONTCLAIR SUR AULNE LES BAINS VIEUX", "MONTCLAIR"),
            ("Montclair et environs", "Montclair"),
        ] {
            let text = format!("{head}\n{line}\nSalaire 12,00\n");
            let (_, copy) = ruled(&text, ReviewDecision::Automatic);
            assert!(!copy.contains(town), "{text:?} {copy:?}");
            assert!(copy.ends_with("\nSalaire 12,00\n"), "{text:?} {copy:?}");
            // What follows the comma stays.
            if let Some((_, rest)) = line.split_once(", ") {
                // A date there is still replaced as a date.
                let opening: Vec<_> = rest.split(' ').take(2).collect();
                let opening = format!(", {}", opening.join(" "));
                assert!(copy.contains(&opening), "{text:?} {copy:?}");
            }
        }
        // Between a street and a postcode, common words are the address too.
        for name in ["Beau Site", "Le Moulin", "Ferme du Haut", "Grande Rivière"] {
            let text = format!("{head}\n{name}\n74200 VORNELLES\nSalaire 12,00\n");
            let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
            assert!(asked.is_empty(), "{text:?} {asked:?}");
            for part in [name, "74200", "VORNELLES"] {
                assert!(!copy.contains(part), "{text:?} {copy:?}");
            }
            assert!(copy.ends_with("\nSalaire 12,00\n"), "{text:?} {copy:?}");
        }
    }
}

#[test]
fn a_district_and_a_town_which_opens_a_sentence_are_asked_under_a_street() {
    let street = "Adresse : 17 rue des Tilleuls";
    for town in [
        "Paris 1er",
        "Paris 2e",
        "Paris 2ème",
        "PARIS 15EME",
        "Paris 15ème",
    ] {
        let text = format!("{street}\n{town}\nSalaire 12,00\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        assert_eq!(asked, [(town.to_owned(), true)], "{text:?}");
        assert!(!copy.contains(town), "{copy}");
    }
    for (line, town) in [
        (
            "Montclair et exerçant la profession de comptable.",
            "Montclair",
        ),
        ("Montclair du Lac depuis son mariage.", "Montclair du Lac"),
        ("SAINT-VORNE où il est artisan.", "SAINT-VORNE"),
    ] {
        let text = format!("{street}\n{line}\nFin\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        assert_eq!(asked, [(town.to_owned(), true)], "{text:?}");
        let rest = &line[town.len()..];
        assert!(
            !copy.contains(town) && copy.contains(rest),
            "{text:?} {copy:?}"
        );
    }
    for line in [
        "Il expose que les faits sont anciens.",
        "Ci-après dénommé le salarié.",
        "A comparu devant nous ce jour.",
        "Le Tribunal constate que rien n'est dû.",
        "Nous certifions que tout est exact.",
        "Fait à la demande des parties.",
        "Conformément à la loi, il est prévu.",
    ] {
        let text = format!("{street}\n{line}\nFin\n");
        let (asked, copy) = ruled(&text, ReviewDecision::Automatic);
        assert!(asked.is_empty(), "{text:?} {asked:?}");
        assert!(copy.contains(&format!("\n{line}\n")), "{text:?} {copy:?}");
    }
    // After a street in the middle of a line, the next line is another.
    let text = "Il loge 17 rue des Tilleuls, et saisit le juge.\nVornel confirme.\n";
    let (asked, copy) = ruled(text, ReviewDecision::Automatic);
    assert!(
        asked.is_empty() && copy.ends_with("\nVornel confirme.\n"),
        "{asked:?} {copy}"
    );
}

/// The review of the names asks about a wrong key of the usual shape: the
/// ordinary route no longer does.
#[test]
fn a_wrong_key_is_asked_by_the_review_of_the_names() {
    let value = "2 90 01 75 000 100 00";
    for text in [
        format!("Bulletin de paie\nLot SS : {value}\n"),
        format!("Bulletin de paie\nSS : {value} €\n"),
        format!("Bulletin de paie\nSS : {value}/002\n"),
        format!("Bulletin de paie\nDossier SS : {value}\n"),
        format!("Bulletin de paie\nSS : \nMontant : {value}\n"),
        format!("Facture\nSS : {value}\n"),
        format!("Bulletin de paie\nIBAN : FR00 0000 {value}\nSS :"),
        format!("Bulletin de paie\n\nSS : autre colonne\n{value}"),
        format!("Bulletin de paie\nSS : décalage\n{value} 98765\n"),
        format!("Bulletin de salaire\nCotisations sociales\nNet à payer\n{value} 14452\n"),
    ] {
        let (asked, _) = ruled(&text, ReviewDecision::Substitute);
        assert!(
            asked.iter().any(|(written, _)| written.contains(value)),
            "{text:?}: {asked:?}"
        );
    }
}
