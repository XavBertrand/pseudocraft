use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, TxtSession, process},
};

// Deliberately isolated from ASR, Mistral, and real model weights: these are
// deterministic checks of PseudoCraft's policies after a prediction arrives.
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
                    label: label.into(),
                    score: 0.99,
                }
            })
            .collect())
    }
}

#[test]
fn report_chronology_keeps_event_dates_and_durations_but_masks_birth_date() {
    let source = concat!(
        "SPEAKER_01 : Mme Alba Rochedor confirme le rendez-vous du 4 février 2023.\r\n",
        "SPEAKER_02 : L'entretien du 15/09/2023 a suivi la réunion du 2023-08-03.\r\n",
        "Le renouvellement est prévu le 18 avril 2024, sous 15 jours ou 3 semaines.\r\n",
        "Date de naissance : 29 février 2000\r\n",
    );
    let mut session = TxtSession::with_seed([81; 32]);
    let result = process(
        source.as_bytes(),
        &mut Predictions(&[("Alba Rochedor", "person"), ("SPEAKER_02", "username")]),
        &mut session,
    )
    .unwrap();
    let mappings: Vec<_> = session.mappings().collect();
    assert_eq!(mappings.len(), 2);
    let date = mappings
        .iter()
        .find(|m| m.category == Category::Date)
        .unwrap();
    let name = mappings
        .iter()
        .find(|m| m.category == Category::Person)
        .unwrap();
    assert_eq!(date.original, "29 février 2000");
    assert_eq!(name.original, "Alba Rochedor");
    assert_ne!(date.pseudonym, date.original);
    assert_ne!(name.pseudonym, name.original);
    let expected = source
        .replace(&name.original, &name.pseudonym)
        .replace(&date.original, &date.pseudonym);
    assert_eq!(result.bytes, expected.as_bytes());
    assert_eq!(session.restore(&expected).plain_text, source);
}

#[test]
fn restore_exact_mentions_in_rewritten_markdown_without_changing_list_structure() {
    let original = "Alba Rochedor";
    let mut session = TxtSession::with_seed([82; 32]);
    process(
        original.as_bytes(),
        &mut Predictions(&[(original, "person")]),
        &mut session,
    )
    .unwrap();
    let entry = session.mappings().next().unwrap();
    assert_eq!(entry.original, original);
    let full = &entry.pseudonym;
    let given = full.split_whitespace().next().unwrap();
    let unknown = format!("{given} Flèche-de-Verre");
    let changed = format!("{full}-bis");
    let response = format!(
        "## Décisions\r\n\r\n1. Mme {full} confirme.\r\n   - {unknown} répond.\r\n     - Étiquette : {changed}.\r\n2. Voir d’{full}.\r\n"
    );
    let expected = format!(
        "## Décisions\r\n\r\n1. Mme {original} confirme.\r\n   - {unknown} répond.\r\n     - Étiquette : {changed}.\r\n2. Voir d’{original}.\r\n"
    );
    let restored = session.restore(&response);
    assert_eq!(restored.plain_text, expected);
    assert_eq!(restored.restored_count, 2);
}

#[test]
fn near_spellings_are_not_merged_without_independent_identity_evidence() {
    let names = ["Alba Rochedor", "Alba Rochemor"];
    let source = "Alba Rochedor confirme. Ensuite, Alba Rochemor conteste.";
    let mut session = TxtSession::with_seed([83; 32]);
    let result = process(
        source.as_bytes(),
        &mut Predictions(&[(names[0], "person"), (names[1], "person")]),
        &mut session,
    )
    .unwrap();
    let mappings: Vec<_> = session.mappings().collect();
    assert_eq!(mappings.len(), 2);
    assert!(
        mappings
            .iter()
            .all(|m| names.contains(&m.original.as_str()))
    );
    assert_ne!(mappings[0].pseudonym, mappings[1].pseudonym);
    let rewritten = std::str::from_utf8(&result.bytes).unwrap();
    assert!(names.iter().all(|name| !rewritten.contains(name)));
    assert_eq!(session.restore(rewritten).plain_text, source);
}

#[test]
fn expanded_birth_formats_leave_professional_chronology_exactly_intact() {
    let source = concat!(
        "État civil : l’intéressé est né(e) le 29.02.1996.\r\n",
        "Date de naissance : 07 September 1977\r\n",
        "Date de naissance : 1er août 2000\r\n",
        "Date de naissance : 31.02.2020\r\n",
        "Date de naissance : 01.02.2020.123\r\n",
        "Date de naissance : [à compléter]\r\n",
        "Embauche le 04.03.2019 ; licenciement le 13 March 2023 ; ancienneté au 12.02.2012.\r\n",
        "Échéance le 1er juin 2024 ; jugement du 17 January 2018 ; contrat du 03.04.2005.\r\n",
        "Facture FA-30074 : 418,90 € ; référence dossier 761520000.\r\n",
    );
    let mut session = TxtSession::with_seed([113; 32]);
    let output = process(source.as_bytes(), &mut Predictions(&[]), &mut session).unwrap();
    let dates: Vec<_> = session
        .mappings()
        .filter(|m| m.category == Category::Date)
        .collect();
    assert_eq!(dates.len(), 3);
    let mut expected = source.to_owned();
    for value in ["29.02.1996", "07 September 1977", "1er août 2000"] {
        let mapping = dates.iter().find(|m| m.original == value).unwrap();
        assert_ne!(mapping.original, mapping.pseudonym);
        expected = expected.replace(value, &mapping.pseudonym);
    }
    assert_eq!(output.bytes, expected.as_bytes());
    assert_eq!(session.restore(&expected).plain_text, source);
}

#[test]
fn birth_date_snapshot_revalidates_exact_replacements_and_legacy_month_style() {
    use anonym_core::txt::TxtError;

    let source = "Date de naissance : 29.02.1996.\nDate de naissance : 07 September 1977.\n";
    let mut session = TxtSession::with_seed([114; 32]);
    let output = process(source.as_bytes(), &mut Predictions(&[]), &mut session).unwrap();
    let text = std::str::from_utf8(&output.bytes).unwrap();
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(text).plain_text, source);

    let mut corrupt = serde_json::to_value(session.snapshot()).unwrap();
    corrupt["substitutions"][0]["pseudonym"] = "04.05.1967".into();
    assert!(matches!(
        TxtSession::from_snapshot(serde_json::from_value(corrupt).unwrap()),
        Err(TxtError::Integrity)
    ));

    let mut legacy = serde_json::to_value(session.snapshot()).unwrap();
    legacy["date_shift"] = 366.into();
    legacy["substitutions"] = serde_json::json!([{
        "category": "date",
        "original": "29 Février 2000",
        "pseudonym": "01 mars 2001"
    }]);
    let reopened = TxtSession::from_snapshot(serde_json::from_value(legacy).unwrap()).unwrap();
    assert_eq!(
        reopened.restore("01 mars 2001").plain_text,
        "29 Février 2000"
    );
}
