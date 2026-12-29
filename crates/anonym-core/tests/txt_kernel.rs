use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, TxtSession, process},
};

struct Predictions<'a>(&'a [(&'a str, &'a str)]);

impl InferenceEngine for Predictions<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(self
            .0
            .iter()
            .map(|&(surface, label)| {
                let start = input.text.find(surface).expect("fixture surface");
                EntitySpan {
                    start,
                    end: start + surface.len(),
                    label: label.to_owned(),
                    score: 0.98,
                }
            })
            .collect())
    }
}

fn output(result: &anonym_core::txt::ProcessingResult) -> &str {
    std::str::from_utf8(&result.bytes).expect("UTF-8")
}

#[test]
fn explicit_given_name_fields_reuse_the_full_name_alias_on_each_occurrence() {
    let source = include_str!("fixtures/txt-kernel/identites.txt");
    let mut session = TxtSession::with_seed([103; 32]);
    let result = process(
        source.as_bytes(),
        &mut Predictions(&[("Maëlys Fougérive", "person")]),
        &mut session,
    )
    .unwrap();
    let full = session
        .mappings()
        .find(|m| m.original == "Maëlys Fougérive")
        .unwrap();
    let given = full.pseudonym.split_whitespace().next().unwrap();
    assert_eq!(
        output(&result),
        format!(
            "Bénéficiaire : {}\nPrénom du bénéficiaire : {given}\nPrénom de la bénéficiaire : {given}\nObjet : demande de rendez-vous\n",
            full.pseudonym
        )
    );
    assert_eq!(result.substitution_count, 3);
    assert_eq!(result.restore(output(&result)).plain_text, source);
}

#[test]
fn model_fragment_of_a_registered_hyphenated_organization_masks_the_whole_name() {
    let source = include_str!("fixtures/txt-kernel/organisation.txt");
    let mut session = TxtSession::with_seed([104; 32]);
    let result = process(
        source.as_bytes(),
        &mut Predictions(&[("SAS Orbe", "organization")]),
        &mut session,
    )
    .unwrap();
    let name = session
        .mappings()
        .find(|m| m.original == "SAS Orbe-Verrière")
        .unwrap();
    assert_eq!(name.category, Category::Organization);
    assert_eq!(
        output(&result),
        format!(
            "{} accompagne le dossier.\nLa société {} confirme.\nRéférence : ORBE-2026\n",
            name.pseudonym, name.pseudonym
        )
    );
    assert_eq!(result.restore(output(&result)).plain_text, source);
}

#[test]
fn labeled_wrapped_phone_and_international_variant_share_one_replacement() {
    let source = include_str!("fixtures/txt-kernel/coordonnees.txt").replace('\n', "\r\n");
    let mut session = TxtSession::with_seed([105; 32]);
    let result = process(source.as_bytes(), &mut Predictions(&[]), &mut session).unwrap();
    let entries: Vec<_> = session.mappings().collect();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|m| m.category == Category::PhoneNumber));
    let local = entries
        .iter()
        .find(|m| m.original.starts_with("01"))
        .unwrap();
    let intl = entries
        .iter()
        .find(|m| m.original.starts_with("+33"))
        .unwrap();
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    assert_eq!(digits(&local.pseudonym)[2..], digits(&intl.pseudonym)[4..]);
    assert!(local.pseudonym.contains("\r\n  "));
    assert_eq!(result.substitution_count, 2);
    assert!(output(&result).ends_with("Stock : 0199000429\r\nPoste : 0199000430\r\n"));
    assert_eq!(result.restore(output(&result)).plain_text, source);
}

#[test]
fn multiple_possible_owners_do_not_claim_the_same_given_name() {
    let source = "Bénéficiaire : Maëlys Fougérive\nTémoin : Maëlys Boréaline\nPrénom du bénéficiaire : Maëlys\nTitre du projet : Maëlys\n";
    let mut session = TxtSession::with_seed([106; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Predictions(&[
                ("Maëlys Fougérive", "person"),
                ("Maëlys Boréaline", "person"),
            ]),
        )
        .unwrap();
    let review = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(review.pending.len(), 1);
    let at = report.identifier_reviews()[0].span();
    assert_eq!(at.start, source.find(" : Maëlys\nTitre").unwrap() + 3);
    assert_eq!(&source[at.start..at.end], "Maëlys");
    let category = report.identifier_reviews()[0].category();
    assert_eq!(category, Category::Person);
    assert!(matches!(
        session.rewrite(source.as_bytes(), report),
        Err(anonym_core::txt::TxtError::ReviewRequired)
    ));
}

#[test]
fn phone_rule_does_not_join_unlabeled_lines_or_consume_the_next_cell() {
    let source = concat!(
        "Stock : 01 99 00\n  04 29\n",
        "Téléphone : 01 99 00\n\n  04 29\n",
        "Téléphone : 01 99 00\n  04\t29\n",
        "Téléphone : 01 99 00\n  04 29 €\n",
        "Téléphone : 01 99 00\n  04 29 03\n",
        "Téléphone : 01 99 00\n  04 29.03\n",
    );
    let report = anonym_core::txt::detect(source.as_bytes(), &mut Predictions(&[])).unwrap();
    assert!(report.entities.is_empty());
    assert!(report.identifier_reviews().is_empty());
}

#[test]
fn wrapped_iban_is_neutralized_and_partial_iban_stays_in_mandatory_review() {
    // All-zero fictional bank/branch identifiers. The first pair satisfies
    // mod 97; the second is only a fragment and cannot be verified.
    let valid = "FR09 0000 0000\n  0000 0000 0000 042";
    let partial = "FR64 0000 0100";
    let source = format!("IBAN : {valid}\nIBAN : {partial}\tTotal : 1 270,48 €\n");
    let mut session = TxtSession::with_seed([107; 32]);
    let mut report = session
        .detect(source.as_bytes(), &mut Predictions(&[(partial, "iban")]))
        .unwrap();
    assert_eq!(report.entities.len(), 1);
    assert_eq!(report.identifier_reviews().len(), 1);
    assert_eq!(report.identifier_reviews()[0].category(), Category::Iban);
    assert!(matches!(
        session.rewrite(source.as_bytes(), report.clone()),
        Err(anonym_core::txt::TxtError::ReviewRequired)
    ));
    report.resolve_identifier_reviews(&[true]).unwrap();
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    assert_eq!(result.substitution_count, 2);
    assert!(output(&result).ends_with("\tTotal : 1 270,48 €\n"));
    assert!(!output(&result).contains("FR09"));
    assert!(!output(&result).contains("FR64"));
    assert_eq!(output(&result).matches("FR00").count(), 2);
    assert_eq!(result.restore(output(&result)).plain_text, source);
}

#[test]
fn an_organization_fragment_does_not_absorb_a_hyphenated_reference() {
    let source = "Référence de contrôle : SAS Orbe-2026";
    let mut session = TxtSession::with_seed([108; 32]);
    let report = session
        .detect(
            source.as_bytes(),
            &mut Predictions(&[("SAS Orbe", "organization")]),
        )
        .unwrap();
    let candidate = report.entities[0].span();
    assert_eq!(&source[candidate.start..candidate.end], "SAS Orbe");
    assert!(matches!(
        session.rewrite(source.as_bytes(), report),
        Err(anonym_core::txt::TxtError::IntegrityAt(_))
    ));
    assert_eq!(session.mappings().count(), 0);
}

#[test]
fn legacy_kernel_iban_and_amount_share_the_independent_safety_boundary() {
    // Synthetic bank numbers only; the fallback path uses injected empty predictions.
    use anonym_core::txt::TxtError;
    let iban = "FR09 0000 0000 0000 0000 0000 042";
    let source = format!("IBAN : {iban}\u{202f}1\u{a0}200,42 €");
    let mut session = TxtSession::with_seed([107; 32]);
    let result = process(source.as_bytes(), &mut Predictions(&[]), &mut session).unwrap();
    assert_eq!(result.substitution_count, 1);
    assert!(!output(&result).contains(iban));
    assert!(output(&result).ends_with("\u{202f}1\u{a0}200,42 €"));
    assert_eq!(result.restore(output(&result)).plain_text, source);
    let ambiguous = format!("IBAN : {iban} 123 12 EUR");
    assert!(matches!(
        session.detect(ambiguous.as_bytes(), &mut Predictions(&[])),
        Err(TxtError::UnmaskedCritical)
    ));
}
