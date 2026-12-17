use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, TxtSession, detect, process},
};

struct NoPredictions;

impl InferenceEngine for NoPredictions {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(Vec::new())
    }
}

#[test]
fn attaches_birth_dates_to_bounded_personal_fields_and_round_trips() {
    let source = concat!(
        "État civil : salariée né(e) le 29/02/2000 ; embauchée le 20/03/2020.\r\n",
        "Date de naissance du titulaire :\r\n  1982-05-04\r\n",
        "Échéance : 19/02/2025. Signature : 06/04/2021.\r\n",
        "Échéance : 29/02/2000.\r\n",
    );
    let report = detect(source.as_bytes(), &mut NoPredictions).unwrap();
    let dates: Vec<_> = report
        .entities
        .iter()
        .filter(|item| item.category() == Category::Date)
        .map(|item| &source[item.span().start..item.span().end])
        .collect();
    assert_eq!(dates, ["29/02/2000", "1982-05-04"]);
    let mut session = TxtSession::with_seed([72; 32]);
    let rewritten = process(source.as_bytes(), &mut NoPredictions, &mut session).unwrap();
    let output = std::str::from_utf8(&rewritten.bytes).unwrap();
    assert!(output.contains("Échéance : 29/02/2000."));
    assert_eq!(output.matches("29/02/2000").count(), 1);
    assert!(!output.contains("1982-05-04"));
    for term in ["20/03/2020", "19/02/2025", "06/04/2021"] {
        assert!(output.contains(term));
    }
    assert_eq!(session.restore(output).plain_text, source);
}

#[test]
fn does_not_confuse_birth_fields_with_business_dates_or_empty_form_fields() {
    let source = concat!(
        "Date de naissance : ; licenciement le 01/06/2023.\n",
        "L’association fictive est née le 12/08/2012.\n",
        "Le service est né le 01/02/2020.\n",
        "Date de naissance : [non renseignée] ; ancienneté au 20/03/2021.\n",
        "Date de naissance :\r\n\r\n17/04/2017 : ordonnance du tribunal.\n",
        "Jugement du 12/05/2024. Date de prise d'effet du contrat 20/05/2024.\n",
        "Salariée née le 29/02/2003.\n",
    );
    let report = detect(source.as_bytes(), &mut NoPredictions).unwrap();
    assert!(
        !report
            .entities
            .iter()
            .any(|item| item.category() == Category::Date)
    );
}

#[test]
fn requires_registry_binding_luhn_and_the_entire_siren_value() {
    let source = concat!(
        "Société fictive inscrite au RCS d’Étape-Synthétique sous le numéro 638\u{202f}274\u{202f}910.\n",
        "SIREN : 684726136 ; RCS sous le numéro 672 873 172.\n",
        "SIREN : 638 274 910 12345 ; référence RCS de la facture 684726136.\n",
        "RCS de Cité-Fictive facture numéro 684726136.\n",
        "RCS : échéance du 13/04/2025 ; numéro de facture 672873171.\n",
        "Facture : 684 726 136,00 €.\n",
    );
    let report = detect(source.as_bytes(), &mut NoPredictions).unwrap();
    let numbers: Vec<_> = report
        .entities
        .iter()
        .filter(|item| item.category() == Category::Siren)
        .map(|item| &source[item.span().start..item.span().end])
        .collect();
    assert_eq!(numbers, ["638\u{202f}274\u{202f}910", "684726136"]);
}

#[test]
fn rejects_partial_grouped_siren_values_and_round_trips_verified_fields() {
    let source = concat!(
        "RCS sous le numéro 638\u{202f}274\u{202f}910.\n",
        "SIREN : 684726136 - 12345 ; facture n° 421083926.\n",
        "Commande n° 684726136 ; prix 52,80 €.\n",
    );
    let mut session = TxtSession::with_seed([71; 32]);
    let result = process(source.as_bytes(), &mut NoPredictions, &mut session).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("SIREN : 684726136 - 12345 ; facture n° 421083926."));
    assert!(output.contains("Commande n° 684726136 ; prix 52,80 €."));
    let mappings: Vec<_> = session
        .mappings()
        .filter(|m| m.category == Category::Siren)
        .collect();
    assert_eq!(mappings.len(), 1);
    assert_eq!(mappings[0].original, "638\u{202f}274\u{202f}910");
    assert_eq!(mappings[0].pseudonym.matches('\u{202f}').count(), 2);
    assert_eq!(session.restore(output).plain_text, source);
}
