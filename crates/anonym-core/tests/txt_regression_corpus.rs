//! Annotated, standalone documents: exact coverage, no collateral edits, inverse.
use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{ByteSpan, Category, Detection, ReviewDecision, ReviewReason, TxtError, TxtSession},
};

const IDENTIFIERS: &str = include_str!("../../../tests/fixtures/txt-regression/identifiants.txt");
const IDENTITIES: &str = include_str!("../../../tests/fixtures/txt-regression/identites.txt");
const CONTEXT: &str = include_str!("../../../tests/fixtures/txt-regression/contexte.txt");

struct Predictions<'a>(&'a [(&'a str, &'a str)]);

impl InferenceEngine for Predictions<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(self
            .0
            .iter()
            .map(|&(surface, label)| {
                let start = input.text.find(surface).expect("annotated model input");
                EntitySpan {
                    start,
                    end: start + surface.len(),
                    label: label.to_owned(),
                    score: 0.99,
                }
            })
            .collect())
    }
}

type Annotation = (ByteSpan, Category);

fn occurrences(source: &str, surface: &str, category: Category) -> Vec<Annotation> {
    let found: Vec<_> = source
        .match_indices(surface)
        .map(|(start, _)| {
            (
                ByteSpan {
                    start,
                    end: start + surface.len(),
                },
                category,
            )
        })
        .collect();
    assert!(!found.is_empty(), "missing fixture text {surface:?}");
    found
}

fn annotations(source: &str, expected: &[(&str, Category)]) -> Vec<Annotation> {
    let mut spans: Vec<_> = expected
        .iter()
        .flat_map(|&(value, category)| occurrences(source, value, category))
        .collect();
    spans.sort_unstable();
    spans
}

fn observed(items: &[Detection]) -> Vec<Annotation> {
    items
        .iter()
        .map(|item| (item.span(), item.category()))
        .collect()
}

fn run_rewrite(
    session: &mut TxtSession,
    source: &str,
    report: anonym_core::txt::DetectionReport,
    expected: &[Annotation],
) -> String {
    use std::collections::BTreeMap;
    assert_eq!(observed(&report.entities), expected, "exact changed ranges");
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    let mappings: BTreeMap<_, _> = session
        .mappings()
        .map(|m| ((m.original, m.category), m.pseudonym))
        .collect();
    let mut rendered = String::new();
    let mut cursor = 0;
    for &(span, category) in expected {
        let original = &source[span.start..span.end];
        let substitute = &mappings[&(original.to_owned(), category)];
        assert_ne!(original, substitute);
        rendered.push_str(&source[cursor..span.start]);
        rendered.push_str(substitute);
        cursor = span.end;
    }
    rendered.push_str(&source[cursor..]);
    assert_eq!(output, rendered, "no edits outside annotated spans");
    assert_eq!(result.restore(&output).plain_text, source);
    output
}

#[test]
fn rule_only_catches_identifiers_without_crossing_cells_or_mutating_money() {
    // The same document also exercises CRLF and non-breaking group separators.
    for source in [
        IDENTIFIERS.to_owned(),
        IDENTIFIERS
            .replace('\n', "\r\n")
            .replace("9999 9999", "9999\u{202f}9999"),
    ] {
        let (newline, narrow) = if source.contains('\r') {
            ("\r\n", "\u{202f}")
        } else {
            ("\n", " ")
        };
        let nir = format!("1 00 01 00{newline}000 000 00");
        let iban = format!("FR00 9999{narrow}9999 0000 0000 0000 000");
        let expected = annotations(&source, &[(&nir, Category::Nir), (&iban, Category::Iban)]);
        assert_eq!(expected.len(), 4);
        let mut session = TxtSession::with_seed([71; 32]);
        let mut report = session
            .detect(source.as_bytes(), &mut Predictions(&[]))
            .unwrap();
        let plan = session
            .prepare_review(source.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(observed(report.identifier_reviews()), expected);
        assert!(
            plan.pending
                .iter()
                .all(|item| matches!(item.reason, ReviewReason::Identifier))
        );
        assert!(matches!(
            session.rewrite(source.as_bytes(), report.clone()),
            Err(TxtError::ReviewRequired)
        ));
        assert_eq!(session.mappings().count(), 0);
        report
            .resolve_review(&plan, &[ReviewDecision::Substitute; 4])
            .unwrap();
        let output = run_rewrite(&mut session, &source, report, &expected);
        let compact = |text: &str| {
            text.chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
        };
        for original in [&nir, &iban] {
            // Reject intact originals, without concatenating the deliberate negative TSV case.
            assert!(!output.contains(original));
        }
        assert!(!compact(&output).contains(&compact(&iban)));
        assert_eq!(output.matches('\t').count(), source.matches('\t').count());
        assert_eq!(
            output.matches(newline).count(),
            source.matches(newline).count()
        );
    }
}

#[test]
fn shared_surname_requires_review_and_exact_repetitions_stay_consistent() {
    let source = IDENTITIES;
    let mut expected = annotations(
        source,
        &[
            ("Maud Rochemont", Category::Person),
            ("Nina Rochemont", Category::Person),
            ("Avelune Conseil SAS", Category::Organization),
        ],
    );
    let start = source.find("Mme Rochemont").unwrap() + "Mme ".len();
    let alias = (
        ByteSpan {
            start,
            end: start + "Rochemont".len(),
        },
        Category::Person,
    );
    expected.push(alias);
    expected.sort_unstable();

    let mut session = TxtSession::with_seed([72; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Predictions(&[
                ("Maud Rochemont", "person"),
                ("Nina Rochemont", "person"),
                ("Avelune Conseil SAS", "organization"),
            ]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(observed(report.identifier_reviews()), [alias]);
    let issue = &plan.pending[0];
    assert!(matches!(
        issue.reason,
        ReviewReason::AmbiguousIdentity | ReviewReason::IdentityConflict
    ));
    assert_eq!(issue.candidates.len(), 2);
    let choice = issue
        .candidates
        .iter()
        .position(|candidate| candidate.original == "Maud Rochemont")
        .unwrap();
    assert!(matches!(
        session.rewrite(source.as_bytes(), report.clone()),
        Err(TxtError::ReviewRequired)
    ));
    report
        .resolve_review(&plan, &[ReviewDecision::Link { candidate: choice }])
        .unwrap();
    let output = run_rewrite(&mut session, source, report, &expected);
    let find = |original: &str| {
        session
            .mappings()
            .find(|item| item.original == original)
            .unwrap()
            .pseudonym
    };
    let maud = find("Maud Rochemont");
    let nina = find("Nina Rochemont");
    assert_ne!(maud, nina);
    assert_eq!(output.matches(&maud).count(), 2);
    assert_eq!(output.matches(&find("Avelune Conseil SAS")).count(), 2);
    assert_eq!(find("Rochemont"), maud.split_whitespace().last().unwrap());
    assert!(!output.contains("Rochemont"));
}

#[test]
fn misleading_model_predictions_do_not_change_labels_or_nearby_public_text() {
    let source = CONTEXT;
    let expected = annotations(
        source,
        &[
            ("registre-fictif@example.invalid", Category::Email),
            ("zoe.valande", Category::Username),
            ("Zoé Valande", Category::Person),
            ("Aubier Cargo SAS", Category::Organization),
        ],
    );
    let mut session = TxtSession::with_seed([73; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Predictions(&[
                ("dépôt principal", "organization"),
                ("agence régionale", "organization"),
                ("Entreprise de transport", "organization"),
                ("Zone d’intervention", "location"),
                ("Compte zoe.valande", "username"),
                ("2\u{202f}345,67", "bank_account"),
                ("Zoé Valande", "person"),
                ("Aubier Cargo SAS", "organization"),
            ]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert!(plan.pending.is_empty());
    let output = run_rewrite(&mut session, source, report, &expected);
    for (_, value) in [
        ("person", "Zoé Valande"),
        ("org", "Aubier Cargo SAS"),
        ("login", "zoe.valande"),
        ("email", "registre-fictif@example.invalid"),
    ] {
        assert!(!output.contains(value));
    }
}

#[test]
fn table_roles_outvote_partial_model_guesses_and_keep_cell_layout() {
    let source = concat!(
        "Entreprise de transport\tConducteur\tImmatriculation\tZone d’intervention\n",
        "Héliandre Fret Express\tÉloïse Vandel\tAZ-000-YW\tVillemare / Tosseciel\n",
        "Héliandre Fret Express\tNina Belrive\tBX-000-XV\tVallée des Forges\n",
        "\nNom complet\tTéléphone\tVille de rattachement\n",
        "Éloïse Vandel\t06 00 01 22 33\tVillemare\n",
        "Le quai n° 4 reste ouvert.\n",
        "Adresse : 42 avenue du Verger Clos, 00000 Tosseciel\n",
        "Identifiant interne RH : TEST-RH-001\n",
        "Permis de conduire n°\n00ZZ000000\n",
        "Référence de stock CZ-000-ZX hors tableau.\n"
    );
    let mut expected = annotations(
        source,
        &[
            ("Héliandre Fret Express", Category::Organization),
            ("Éloïse Vandel", Category::Person),
            ("Nina Belrive", Category::Person),
            ("BX-000-XV", Category::LicensePlate),
            ("Villemare", Category::Location),
            ("Tosseciel", Category::Location),
            ("Vallée des Forges", Category::Location),
            ("06 00 01 22 33", Category::PhoneNumber),
            ("TEST-RH-001", Category::EmployeeId),
            ("00ZZ000000", Category::DrivingLicence),
            (
                "42 avenue du Verger Clos, 00000 Tosseciel",
                Category::Address,
            ),
        ],
    );
    // The occurrence of the city inside the address must belong to that single
    // address range. The different plate-like stock code has no plate context.
    let address = source.find("42 avenue").unwrap();
    expected.retain(|(span, cat)| *cat != Category::Location || span.start < address);
    expected.push(occurrences(source, "AZ-000-YW", Category::LicensePlate)[0]);
    expected.sort_unstable();
    let mut session = TxtSession::with_seed([75; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Predictions(&[
                ("Ville de rattachement", "location"),
                ("Fret Express", "organization"),
                ("AZ-000-YW", "location"),
                ("quai n° 4", "location"),
            ]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert!(plan.pending.is_empty());
    let output = run_rewrite(&mut session, source, report, &expected);
    assert!(output.contains("avenue des "));
    assert!(output.contains(", 00000 "));
    assert!(output.contains("Référence de stock CZ-000-ZX hors tableau."));
}

#[test]
fn french_phone_forms_share_a_pseudonymous_number_without_merging_distinct_contacts() {
    let source = concat!(
        "Téléphone : +33 6 00 01 22 33\nTéléphone : 06 00 01 22 33\n",
        "Téléphone : 0033 (0)6 00 01 22 33\nMobile : 06 00 01 22 34\n",
        "Courriel : test.long@example.invalid\nRappel : test.long@example.invalid\nFacturation : autre.long@example.invalid\n"
    );
    let mut session = TxtSession::with_seed([76; 32]);
    let report = session
        .detect(source.as_bytes(), &mut Predictions(&[]))
        .unwrap();
    let expected = annotations(
        source,
        &[
            ("+33 6 00 01 22 33", Category::PhoneNumber),
            ("06 00 01 22 33", Category::PhoneNumber),
            ("0033 (0)6 00 01 22 33", Category::PhoneNumber),
            ("06 00 01 22 34", Category::PhoneNumber),
            ("test.long@example.invalid", Category::Email),
            ("autre.long@example.invalid", Category::Email),
        ],
    );
    let output = run_rewrite(&mut session, source, report, &expected);
    let lines: Vec<_> = output.lines().collect();
    let suffix = |line: &str| {
        let digits: String = line
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(char::from)
            .collect();
        digits[(digits.len() - 8)..].to_owned()
    };
    assert_eq!(suffix(lines[0]), suffix(lines[1]));
    assert_eq!(suffix(lines[1]), suffix(lines[2]));
    assert_ne!(suffix(lines[2]), suffix(lines[3]));
    assert_eq!(
        lines[4].split_once(": ").unwrap().1,
        lines[5].split_once(": ").unwrap().1
    );
    assert_ne!(
        lines[5].split_once(": ").unwrap().1,
        lines[6].split_once(": ").unwrap().1
    );
}
