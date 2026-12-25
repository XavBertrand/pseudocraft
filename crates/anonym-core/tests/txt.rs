use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{ByteSpan, Category, Detection, DetectionSource, TxtError, TxtSession, detect, process},
};

struct Fixture<'a>(&'a [(&'a str, &'a str, f32)]);

impl InferenceEngine for Fixture<'_> {
    fn infer(&mut self, request: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        assert_eq!(request.labels.len(), 13);
        assert_eq!(request.threshold, 0.55);
        Ok(self
            .0
            .iter()
            .map(|&(surface, label, score)| {
                let start = request
                    .text
                    .find(surface)
                    .expect("synthetic surface in fixture");
                EntitySpan {
                    start,
                    end: start + surface.len(),
                    label: label.into(),
                    score,
                }
            })
            .collect())
    }
}

fn session(seed: u8) -> TxtSession {
    TxtSession::with_seed([seed; 32])
}

fn spans(text: &str, report: &anonym_core::txt::DetectionReport) -> Vec<(Category, String)> {
    report
        .entities
        .iter()
        .map(|item| {
            let span = item.span();
            (item.category(), text[span.start..span.end].to_owned())
        })
        .collect()
}

#[test]
fn detects_every_structured_rule_and_preserves_protected_formatting() {
    let input = concat!(
        "📎\r\nContact : liaison+30@bureau.invalid\r\n",
        "Portable : +33 (0)6\u{202f}20.00-00 04\nAppelez au 06.20.00.00.05\n",
        "IBAN : FR14 2004 1010 0505 0001 3M02 606\n",
        "NIR : 2 90 01 75 000 100 74\nSIREN : 000 000 000\nSIRET : 000 000 000 00000\n",
        "date de naissance : 29 février 2000\nNée le 1/3/2000\n",
        "N° RG : 24/00235 ; dossier n° X-0409-ZZ\n",
        "Nom d’utilisateur : plaine.26 ; Pour ouvrir votre compte avec espace_72\n",
        "Immatriculation : AB-619-DE ; passeport 10AB43190\n",
        "Adresse : Bâtiment C\r\n12 bis rue du Verger Clos\r\n00000 Val-aux-Prés\n",
        "Échéance publique : 31/12/2030. Stock 0199000001. Code de test CD-197-EF.\n",
    );
    let bytes = [b"\xef\xbb\xbf".as_slice(), input.as_bytes()].concat();
    let mut active = session(1);
    let result = process(&bytes, &mut Fixture(&[]), &mut active).unwrap();
    let detected = spans(input, &result.detections);
    use Category::*;
    let expected = [
        (Email, "liaison+30@bureau.invalid"),
        (PhoneNumber, "+33 (0)6\u{202f}20.00-00 04"),
        (PhoneNumber, "06.20.00.00.05"),
        (Iban, "FR14 2004 1010 0505 0001 3M02 606"),
        (Nir, "2 90 01 75 000 100 74"),
        (Siren, "000 000 000"),
        (Siret, "000 000 000 00000"),
        (Date, "29 février 2000"),
        (Date, "1/3/2000"),
        (CaseId, "24/00235"),
        (CaseId, "X-0409-ZZ"),
        (Username, "plaine.26"),
        (Username, "espace_72"),
        (LicensePlate, "AB-619-DE"),
        (Passport, "10AB43190"),
        (
            Address,
            "Bâtiment C\r\n12 bis rue du Verger Clos\r\n00000 Val-aux-Prés",
        ),
    ];
    assert_eq!(detected, expected.map(|(c, t)| (c, t.to_owned())));
    assert!(result.bytes.starts_with(b"\xef\xbb\xbf"));
    let rewritten = std::str::from_utf8(&result.bytes).unwrap();
    assert_eq!(active.restore(rewritten).plain_text.as_bytes(), bytes);
    assert!(
        rewritten
            .contains("Échéance publique : 31/12/2030. Stock 0199000001. Code de test CD-197-EF.")
    );
    let whitespace = |value: &str| {
        value
            .chars()
            .filter(|c| c.is_whitespace())
            .collect::<String>()
    };
    // A neutral NIR marker need not keep spacing between digit groups.
    let dictionary: Vec<_> = active.mappings().collect();
    let nir = dictionary.iter().find(|m| m.category == Nir).unwrap();
    assert_eq!(
        whitespace(&rewritten.replace(&nir.pseudonym, &nir.original)),
        whitespace(input)
    );
    assert_eq!(dictionary.len(), expected.len());
    assert!(
        dictionary
            .iter()
            .all(|m| rewritten.contains(&m.pseudonym) && !input.contains(&m.pseudonym))
    );
    assert!(
        dictionary
            .iter()
            .any(|m| m.category == Iban && m.pseudonym.starts_with("FR00 "))
    );
    assert!(
        dictionary
            .iter()
            .any(|m| m.category == Email && m.pseudonym.ends_with(".invalid"))
    );
    assert!(
        dictionary
            .iter()
            .any(|m| m.category == Nir && m.pseudonym.starts_with("NIR FICTIF-"))
    );
}

#[test]
fn model_categories_threshold_and_rule_conflicts() {
    let text = "Mme Léonie Valette rencontre Vitrail Argenté à Lumerive. Cartes : 5555 5555 5555 4444, compte 12345678999. Site https://lieu.invalid/x. Adresse : info@bureau.invalid.";
    let mut model = Fixture(&[
        ("Mme Léonie Valette", "person", 0.95),
        ("Vitrail Argenté", "organization", 0.99),
        ("Vitrail", "location", 0.90),
        ("Lumerive", "location", 0.93),
        ("rencontre", "person", 0.55),
        ("5555 5555 5555 4444", "credit_card", 0.95),
        ("12345678999", "bank_account", 0.95),
        ("https://lieu.invalid/x", "url", 0.95),
        ("bureau", "organization", 0.99),
    ]);
    let mut active = session(2);
    let result = process(text.as_bytes(), &mut model, &mut active).unwrap();
    use Category::*;
    assert_eq!(
        spans(text, &result.detections),
        [
            (Person, "Léonie Valette"),
            (Organization, "Vitrail Argenté"),
            (Location, "Lumerive"),
            (CreditCard, "5555 5555 5555 4444"),
            (BankAccount, "12345678999"),
            (Url, "https://lieu.invalid/x"),
            (Email, "info@bureau.invalid"),
        ]
        .map(|(c, t)| (c, t.to_owned()))
    );
    assert_eq!(
        result.detections.entities.last().unwrap().source(),
        DetectionSource::Rule
    );
    assert_eq!(
        active
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        text
    );
}

#[test]
fn person_pseudonyms_preserve_known_given_name_gender_and_use_unisex_names_when_ambiguous() {
    let text = concat!(
        "Xanthé Vernière témoigne. Mme Xanthé Vernière confirme. Mme Vernière signe.\n",
        "M. Camille Fontelac rencontre Camille Clairbourg.\n",
        "Me E\u{301}lodie Brumelle consulte Jean-Marie Doral. Zoé Savel est présente.\n",
        "Ildarin Clavel répond auprès de Mme Paul Vandel.",
    );
    let names = [
        ("Xanthé Vernière", "person", 0.98),
        ("M. Camille Fontelac", "person", 0.98),
        ("Camille Clairbourg", "person", 0.98),
        ("Me E\u{301}lodie Brumelle", "person", 0.98),
        ("Jean-Marie Doral", "person", 0.98),
        ("Zoé Savel", "person", 0.98),
        ("Ildarin Clavel", "person", 0.98),
        ("Mme Paul Vandel", "person", 0.98),
    ];
    let feminine = "Alice Amandine Anne Aurélie Catherine Céline Chantal Chloé Christine Claire Delphine Diane Élise Élodie Emma Françoise Hélène Inès Isabelle Jeanne Juliette Laura Léa Léonie Lucie Manon Marguerite Marie Marion Marine Micheline Nathalie Nora Patricia Pauline Sandrine Sarah Sophie Sylvie Zoé";
    let masculine = "André Antoine Arthur Bastien Bernard Christophe Daniel David Éric Florian François Gustave Hugo Jacques Jean Julien Laurent Louis Lucas Marc Martin Mathieu Michel Nicolas Noé Olivier Paul Philippe Pierre Romain Sébastien Stéphane Thomas Vincent Xavier";
    let unisex = "Alix Ariel Camille Claude Dominique Morgan Sacha";

    for seed in [2, 15, 97] {
        let mut active = session(seed);
        let processed = process(text.as_bytes(), &mut Fixture(&names), &mut active).unwrap();
        let mappings: Vec<_> = active.mappings().collect();
        let pseudonym = |original| {
            &mappings
                .iter()
                .find(|item| item.original == original)
                .unwrap()
                .pseudonym
        };
        for (original, pool) in [
            ("Xanthé Vernière", feminine),
            ("Camille Fontelac", masculine),
            ("Camille Clairbourg", unisex),
            ("E\u{301}lodie Brumelle", feminine),
            ("Jean-Marie Doral", masculine),
            ("Zoé Savel", feminine),
            ("Ildarin Clavel", unisex),
            ("Paul Vandel", feminine),
        ] {
            let first = pseudonym(original).split_whitespace().next().unwrap();
            assert!(
                pool.split_whitespace().any(|entry| entry == first),
                "{original} -> {first}"
            );
            assert_ne!(first, original.split_whitespace().next().unwrap());
        }
        assert!(pseudonym("Xanthé Vernière").ends_with(pseudonym("Vernière").as_str()));
        assert_eq!(
            processed
                .restore(std::str::from_utf8(&processed.bytes).unwrap())
                .plain_text,
            text
        );
    }
}

#[test]
fn propagates_accent_and_case_variants_and_corroborated_aliases_once() {
    let text = "Élodie Brumelle ; E\u{301}lodie Brumelle ; ÉLODIE BRUMELLE ; xÉlodie Brumelle ; Pré-Élodie Brumelle.\nEn copie : Brumelle ; Mme Brumelle ; É. Brumelle ; la brumelle.\nVitrail Argenté (ci-après « VIA ») ; VIA reçoit le courrier ; VIAUX, via.";
    let mut model = Fixture(&[
        ("Élodie Brumelle", "person", 0.98),
        ("Vitrail Argenté", "organization", 0.98),
    ]);
    let mut active = session(15);
    let result = process(text.as_bytes(), &mut model, &mut active).unwrap();
    let found: Vec<_> = spans(text, &result.detections)
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    assert_eq!(
        found,
        [
            "Élodie Brumelle",
            "E\u{301}lodie Brumelle",
            "ÉLODIE BRUMELLE",
            "Brumelle",
            "Brumelle",
            "É. Brumelle",
            "Vitrail Argenté",
            "VIA",
            "VIA"
        ]
    );
    let mapping: Vec<_> = active.mappings().collect();
    let pseudo = |text| {
        mapping
            .iter()
            .find(|m| m.original == text)
            .unwrap()
            .pseudonym
            .as_str()
    };
    let base = pseudo("Élodie Brumelle");
    let surname = base.split_whitespace().last().unwrap();
    assert_eq!(pseudo("Brumelle"), surname);
    assert!(pseudo("É. Brumelle").ends_with(surname));
    assert_eq!(
        active
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        text
    );
}

#[test]
fn ambiguous_surnames_and_declarations_do_not_propagate() {
    let text = "Anne Clairbois et Aline Clairbois. Mme Clairbois et A. Clairbois. Vitrail Argenté (ci-après « VIA ») et Verrière Azurée (ci-après « VIA »). VIA.";
    let mut model = Fixture(&[
        ("Anne Clairbois", "person", 0.99),
        ("Aline Clairbois", "person", 0.65),
        ("Vitrail Argenté", "organization", 0.98),
        ("Verrière Azurée", "organization", 0.96),
    ]);
    assert_eq!(
        detect(text.as_bytes(), &mut model).unwrap().entities.len(),
        4
    );
}

#[test]
fn dictionary_snapshot_preserves_variants_reservations_and_date_shift() {
    let first = "Élodie Brumelle. Mme Brumelle. Date de naissance : 28/02/2000.";
    let mut model = Fixture(&[("Élodie Brumelle", "person", 0.98)]);
    let mut uninterrupted = session(15);
    let earlier = process(first.as_bytes(), &mut model, &mut uninterrupted).unwrap();
    let saved = serde_json::to_value(uninterrupted.snapshot()).unwrap();
    let mut reopened =
        TxtSession::from_snapshot(serde_json::from_value(saved.clone()).unwrap()).unwrap();
    assert!(reopened.preserves(&uninterrupted) && uninterrupted.preserves(&reopened));
    assert_eq!(
        reopened
            .restore(std::str::from_utf8(&earlier.bytes).unwrap())
            .plain_text,
        first
    );

    let second = "Élodie Brumelle rencontre Aline Clairbois. ÉLODIE BRUMELLE. Née le 01/03/2000.";
    let mut model = Fixture(&[
        ("Élodie Brumelle", "person", 0.98),
        ("Aline Clairbois", "person", 0.98),
    ]);
    let expected = process(second.as_bytes(), &mut model, &mut uninterrupted).unwrap();
    let actual = process(second.as_bytes(), &mut model, &mut reopened).unwrap();
    assert_eq!(expected.bytes, actual.bytes);
    assert_eq!(
        serde_json::to_value(uninterrupted.snapshot()).unwrap(),
        serde_json::to_value(reopened.snapshot()).unwrap()
    );

    let mut unknown = saved.clone();
    unknown["version"] = 42.into();
    let mut duplicate = saved.clone();
    let entries = duplicate["substitutions"].as_array_mut().unwrap();
    entries.push(entries[0].clone());
    let mut bad_date = saved;
    bad_date["date_shift"] = 1.into();
    assert!(matches!(
        TxtSession::from_snapshot(serde_json::from_value(unknown).unwrap()),
        Err(TxtError::UnsupportedDictionaryVersion)
    ));
    for corrupt in [duplicate, bad_date] {
        assert!(matches!(
            TxtSession::from_snapshot(serde_json::from_value(corrupt).unwrap()),
            Err(TxtError::Integrity)
        ));
    }
}

#[test]
fn editable_reports_validate_identity_spans_and_output_before_commit() {
    let input = "Éloïse Vermeil connaît Astrid.".as_bytes();
    let mut active = session(4);
    let mut report = detect(input, &mut Fixture(&[])).unwrap();
    report.entities.push(Detection::manual(
        ByteSpan {
            start: 0,
            end: "Éloïse Vermeil".len(),
        },
        Category::Person,
    ));
    assert!(matches!(
        active.rewrite(b"other input", report.clone()),
        Err(TxtError::StaleReport)
    ));
    let mut overlap = report.clone();
    overlap.entities.push(Detection::manual(
        ByteSpan { start: 2, end: 7 },
        Category::Person,
    ));
    assert!(matches!(
        active.rewrite(input, overlap),
        Err(TxtError::InvalidSpan)
    ));
    let mut invalid_utf8_boundary = detect(input, &mut Fixture(&[])).unwrap();
    invalid_utf8_boundary.entities.push(Detection::manual(
        ByteSpan { start: 1, end: 7 },
        Category::Person,
    ));
    assert!(matches!(
        active.rewrite(input, invalid_utf8_boundary),
        Err(TxtError::InvalidSpan)
    ));
    let mut embedded = detect(input, &mut Fixture(&[])).unwrap();
    embedded.entities.push(Detection::manual(
        ByteSpan { start: 2, end: 7 },
        Category::Person,
    ));
    assert!(matches!(
        active.rewrite(input, embedded),
        Err(TxtError::Integrity)
    ));
    assert_eq!(active.mappings().count(), 0);
    let valid = active.rewrite(input, report).unwrap();
    assert_eq!(valid.substitution_count, 1);
    assert_eq!(
        active
            .restore(std::str::from_utf8(&valid.bytes).unwrap())
            .plain_text
            .as_bytes(),
        input
    );
}

#[test]
fn repeatable_session_reserves_distinct_values_and_original_collisions() {
    let input = "Contact : brume@bureau.invalid. Autre : ciel@bureau.invalid. Contact : brume@bureau.invalid.";
    let mut active = session(5);
    let first = process(input.as_bytes(), &mut Fixture(&[]), &mut active).unwrap();
    assert_eq!(first.substitution_count, 3);
    assert_eq!(active.mappings().count(), 2);
    assert_eq!(
        process(input.as_bytes(), &mut Fixture(&[]), &mut active)
            .unwrap()
            .bytes,
        first.bytes
    );
    let mut separate = session(6);
    let second = process(input.as_bytes(), &mut Fixture(&[]), &mut separate).unwrap();
    assert_ne!(first.bytes, second.bytes);
    assert_eq!(
        separate
            .restore(std::str::from_utf8(&first.bytes).unwrap())
            .restored_count,
        0
    );
    let collision = active.mappings().next().unwrap().pseudonym;
    assert!(matches!(
        process(collision.as_bytes(), &mut Fixture(&[]), &mut active),
        Err(TxtError::PseudonymCollision)
    ));
    assert_eq!(active.mappings().count(), 2);
    let planted = format!("{input} Valeur littérale : {collision}.");
    let mut fresh = session(5);
    let rewritten = process(planted.as_bytes(), &mut Fixture(&[]), &mut fresh).unwrap();
    assert_eq!(
        fresh
            .restore(std::str::from_utf8(&rewritten.bytes).unwrap())
            .plain_text,
        planted
    );
    assert!(fresh.mappings().all(|m| m.pseudonym != collision));
}

#[test]
fn free_form_uses_longest_match_and_preserves_literal_segments() {
    let text = "Alice Ormière. Mme Ormière.";
    let mut model = Fixture(&[("Alice Ormière", "person", 0.98)]);
    let mut active = session(12);
    process(text.as_bytes(), &mut model, &mut active).unwrap();
    let mapping: Vec<_> = active.mappings().collect();
    let full = &mapping
        .iter()
        .find(|m| m.original == "Alice Ormière")
        .unwrap()
        .pseudonym;
    let short = &mapping
        .iter()
        .find(|m| m.original == "Ormière")
        .unwrap()
        .pseudonym;
    let input = format!("📎 «{full}»\r\n {short}, {full} et x{short}.");
    let restored = active.restore(&input);
    assert_eq!(restored.restored_count, 3);
    assert_eq!(
        restored.plain_text,
        format!("📎 «Alice Ormière»\r\n Ormière, Alice Ormière et x{short}.")
    );
    assert_eq!(
        restored.segments[1].original_pseudonym.as_deref(),
        Some(full.as_str())
    );
    assert!(!restored.segments[0].is_restored);
    assert_eq!(active.restore(&format!("{full}x")).restored_count, 0);
    assert_eq!(
        active
            .restore(&format!("Pré-{short} {short}-annexe"))
            .restored_count,
        0
    );
    assert_eq!(
        active.restore(&format!("d’{full}")).plain_text,
        "d’Alice Ormière"
    );
}

#[test]
fn date_displacement_preserves_day_intervals_and_fails_without_committing() {
    let mut active = session(3);
    let src = b"Date de naissance : 28/02/2000 ; date de naissance : 01/03/2000";
    process(src, &mut Fixture(&[]), &mut active).unwrap();
    let parse = |text: &str| {
        let fields: Vec<_> = text.split('/').map(|f| f.parse::<i32>().unwrap()).collect();
        time::Date::from_calendar_date(
            fields[2],
            time::Month::try_from(fields[1] as u8).unwrap(),
            fields[0] as u8,
        )
        .unwrap()
    };
    let dictionary: Vec<_> = active.mappings().collect();
    let a = dictionary
        .iter()
        .find(|m| m.original.starts_with("28/"))
        .unwrap();
    let b = dictionary
        .iter()
        .find(|m| m.original.starts_with("01/"))
        .unwrap();
    assert_eq!((parse(&b.pseudonym) - parse(&a.pseudonym)).whole_days(), 2);
    let mut report = detect(b"date inconnue", &mut Fixture(&[])).unwrap();
    report.entities.push(Detection::manual(
        ByteSpan { start: 0, end: 13 },
        Category::Date,
    ));
    assert!(matches!(
        active.rewrite(b"date inconnue", report),
        Err(TxtError::InvalidPseudonymSurface)
    ));
    assert_eq!(active.mappings().count(), 2);
}

struct Failure;
impl InferenceEngine for Failure {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Err(InferenceError::Execution)
    }
}

#[test]
fn invalid_encodings_and_mandatory_model_failure_block_output() {
    let mut active = session(3);
    for bytes in [b"\xff\xfeH\0".as_slice(), b"\x80", b"a\0b", b"\xef\xbb"] {
        assert!(matches!(
            process(bytes, &mut Failure, &mut active),
            Err(TxtError::InvalidEncoding)
        ));
    }
    assert!(matches!(
        process(b"qa@local.invalid", &mut Failure, &mut active),
        Err(TxtError::Inference(InferenceError::Execution))
    ));
    for model in [
        &[("abc", "unrecognized", 0.9)][..],
        &[("abc", "person", f32::NAN)][..],
    ] {
        assert!(matches!(
            process(b"abc", &mut Fixture(model), &mut active),
            Err(TxtError::Inference(InferenceError::InvalidOutput))
        ));
    }
    assert_eq!(active.mappings().count(), 0);
}

#[test]
fn reading_a_file_preserves_original_bytes() {
    let path = std::env::temp_dir().join(format!(
        "pseudocraft-txt-original-{}.txt",
        std::process::id()
    ));
    let source = b"\xef\xbb\xbfContact : original@exemple.invalid.\r\n";
    std::fs::write(&path, source).unwrap();
    let input = std::fs::read(&path).unwrap();
    let result = process(&input, &mut Fixture(&[]), &mut session(9));
    let after = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_ne!(result.unwrap().bytes, input);
    assert_eq!(after, source);
}

#[test]
fn artifacts_restore_with_the_revision_that_created_them() {
    let source = "Mme Aline Brumelle.";
    let mut control = session(92);
    process(
        source.as_bytes(),
        &mut Fixture(&[("Aline Brumelle", "person", 0.98)]),
        &mut control,
    )
    .unwrap();
    let later_pseudonym = control.mappings().next().unwrap().pseudonym;
    let earlier = format!("§ {later_pseudonym} §");
    let mut active = session(92);
    let artifact = process(earlier.as_bytes(), &mut Fixture(&[]), &mut active).unwrap();
    process(
        source.as_bytes(),
        &mut Fixture(&[("Aline Brumelle", "person", 0.98)]),
        &mut active,
    )
    .unwrap();
    assert_eq!(active.restore(&earlier).restored_count, 1);
    let previous = artifact.restore(std::str::from_utf8(&artifact.bytes).unwrap());
    assert_eq!(previous.restored_count, 0);
    assert_eq!(previous.plain_text, earlier);
}

#[test]
fn restores_at_most_once_even_when_a_restored_value_is_a_pseudonym() {
    let second = b"Contact : second@example.invalid.";
    let mut probe = session(7);
    process(second, &mut Fixture(&[]), &mut probe).unwrap();
    let future = probe.mappings().next().unwrap().pseudonym;
    let first = format!("Contact : {future}.");
    let mut active = session(7);
    let artifact = process(first.as_bytes(), &mut Fixture(&[]), &mut active).unwrap();
    process(second, &mut Fixture(&[]), &mut active).unwrap();
    assert!(active.mappings().any(|m| m.pseudonym == future));
    let restored = active.restore(std::str::from_utf8(&artifact.bytes).unwrap());
    assert_eq!(restored.restored_count, 1);
    assert_eq!(restored.plain_text, first);
}

#[test]
fn model_preserves_heading_labels_and_money_with_adjacent_entities() {
    let text = concat!(
        "\t##\u{a0}5.\u{202f}Éloïse Brumelle\r\n",
        "\tCabinet\u{202f}:\u{a0}Vitrail Argenté\r\n",
        "Honoraires\u{a0}: 42\u{202f}500,20\u{a0}euros;Clara Ormière\r\n",
    );
    let mut model = Fixture(&[
        ("5", "username", 0.99),
        ("5.\u{202f}Éloïse Brumelle", "person", 1.0),
        ("Éloïse Brumelle", "person", 0.95),
        ("Cabinet", "organization", 0.99),
        ("Cabinet\u{202f}:\u{a0}Vitrail Argenté", "organization", 1.0),
        ("Vitrail Argenté", "organization", 0.95),
        ("42\u{202f}500,20", "username", 0.99),
        ("euros", "organization", 0.99),
        ("Clara Ormière", "person", 0.95),
    ]);
    let mut active = session(31);
    let result = process(text.as_bytes(), &mut model, &mut active).unwrap();
    use Category::*;
    assert_eq!(
        spans(text, &result.detections),
        [
            (Person, "Éloïse Brumelle"),
            (Organization, "Vitrail Argenté"),
            (Person, "Clara Ormière")
        ]
        .map(|(category, surface)| (category, surface.to_owned()))
    );
    let output = std::str::from_utf8(&result.bytes).unwrap();
    let dictionary: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let expected = format!(
        "\t##\u{a0}5.\u{202f}{}\r\n\tCabinet\u{202f}:\u{a0}{}\r\nHonoraires\u{a0}: 42\u{202f}500,20\u{a0}euros;{}\r\n",
        dictionary["Éloïse Brumelle"], dictionary["Vitrail Argenté"], dictionary["Clara Ormière"]
    );
    assert_eq!(output, expected);
    assert_eq!(active.restore(output).plain_text, text);
}

#[test]
fn structural_ranges_also_block_propagation_and_preserve_bare_cabinet_role() {
    let text = concat!(
        "Cabinet Orphéon Conseil\r\n",
        "La société a réglé les Honoraires.\r\n",
        "Honoraires : 62 k€\r\n",
        "  2)\u{2003}Éloïse Brumelle\r\n",
        "SPEAKER_01 : Clara Ormière\r\n",
    );
    let mut model = Fixture(&[
        ("Cabinet Orphéon Conseil", "organization", 0.98),
        ("Honoraires", "location", 0.99),
        ("2)", "username", 0.98),
        ("SPEAKER_01", "username", 0.99),
        ("Éloïse Brumelle", "person", 0.95),
        ("Clara Ormière", "person", 0.95),
    ]);
    let report = detect(text.as_bytes(), &mut model).unwrap();
    assert_eq!(
        spans(text, &report),
        [
            (Category::Organization, "Orphéon Conseil"),
            (Category::Location, "Honoraires"),
            (Category::Person, "Éloïse Brumelle"),
            (Category::Person, "Clara Ormière"),
        ]
        .map(|(category, surface)| (category, surface.to_owned()))
    );
}

#[test]
fn names_emit_each_component_once_and_keep_multiline_separators() {
    let person = "Éloïse Jeanne Brumelle";
    let organization = "Vitrail\r\n\tArgenté Services";
    let text = format!("  {person} ;\r\n  {organization}.\r\n");
    let mut model = Fixture(&[
        (person, "person", 0.99),
        (organization, "organization", 0.99),
    ]);
    let mut active = session(32);
    let result = process(text.as_bytes(), &mut model, &mut active).unwrap();
    let dictionary: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let person_output = &dictionary[person];
    let org_output = &dictionary[organization];
    for emitted in [person_output, org_output] {
        let words: Vec<_> = emitted.split_whitespace().collect();
        assert_eq!(words.len(), 2);
        assert_ne!(words[0], words[1]);
    }
    assert!(org_output.contains("\r\n\t"));
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert_eq!(
        output,
        format!("  {person_output} ;\r\n  {org_output}.\r\n")
    );
    assert_eq!(active.restore(output).plain_text, text);
}

#[test]
fn rendered_multiline_keys_are_reserved_and_restore_after_snapshot_reload() {
    let source = "Vitrail\r\n\tArgenté\r\n Services";
    let mut active = session(33);
    let mut model = Fixture(&[(source, "organization", 0.99)]);
    let result = process(source.as_bytes(), &mut model, &mut active).unwrap();
    let emitted = std::str::from_utf8(&result.bytes).unwrap();
    let words: Vec<_> = emitted.split_whitespace().collect();
    assert_eq!(words.len(), 2);
    assert_eq!(emitted, format!("{}\r\n\t\r\n {}", words[0], words[1]));
    assert_eq!(active.mappings().next().unwrap().pseudonym, emitted);
    let restored = TxtSession::from_snapshot(active.snapshot()).unwrap();
    assert_eq!(restored.restore(emitted).plain_text, source);

    let with_literal = format!("{source}; témoin : {emitted}.");
    let mut fresh = session(33);
    let retried = process(with_literal.as_bytes(), &mut model, &mut fresh).unwrap();
    let retried_value = fresh.mappings().next().unwrap().pseudonym;
    assert_ne!(retried_value, emitted);
    let output = std::str::from_utf8(&retried.bytes).unwrap();
    assert_eq!(output, format!("{retried_value}; témoin : {emitted}."));
    assert_eq!(fresh.restore(output).plain_text, with_literal);
}

#[test]
fn single_component_multiline_replacement_keeps_structural_whitespace() {
    let source = "Grand\r\n\tBois";
    let text = format!("  {source}; fin.\r\n");
    let mut model = Fixture(&[(source, "location", 0.98)]);
    let mut active = session(34);
    let result = process(text.as_bytes(), &mut model, &mut active).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    let emitted = active.mappings().next().unwrap().pseudonym;
    assert_eq!(emitted.split_whitespace().count(), 1);
    assert!(emitted.ends_with("\r\n\t"));
    assert_eq!(output, format!("  {emitted}; fin.\r\n"));
    assert_eq!(active.restore(output).plain_text, text);
    let mut snapshot = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(snapshot["version"], 2);
    let restored =
        TxtSession::from_snapshot(serde_json::from_value(snapshot.clone()).unwrap()).unwrap();
    assert_eq!(restored.restore(output).plain_text, text);

    // The M4E.2B writer persisted this exact same key with the old version tag.
    snapshot["version"] = 1.into();
    let legacy =
        TxtSession::from_snapshot(serde_json::from_value(snapshot.clone()).unwrap()).unwrap();
    assert_eq!(legacy.restore(output).plain_text, text);
    assert!(legacy.preserves(&active) && active.preserves(&legacy));

    snapshot["substitutions"][0]["pseudonym"] = format!("{emitted}\t").into();
    assert!(matches!(
        TxtSession::from_snapshot(serde_json::from_value(snapshot).unwrap()),
        Err(TxtError::Integrity)
    ));
}

#[test]
fn unchanged_m4e_fixture_automatically_masks_a_complete_invalid_iban() {
    // Preserve the frozen source/baseline outputs. This test instead asserts
    // the intended policy for the same source with an invalid check pair.
    let source = include_str!("../../../tests/fixtures/m4e/document_B.txt");
    let invalid = "FR00 00000 00000 00000000000 00";
    let covered = "IBAN volontairement invalide : FR00 00000 00000 00000000000 00";
    let mut model = Fixture(&[
        (invalid, "iban", 0.96),
        (covered, "iban", 0.98),
        (invalid, "organization", 0.99),
    ]);
    let mut active = session(35);
    let report = detect(source.as_bytes(), &mut model).unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert!(report.entities.iter().any(|e| {
        let span = e.span();
        e.category() == Category::Iban
            && e.source() == DetectionSource::Rule
            && &source[span.start..span.end] == invalid
    }));
    let result = active.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.contains(invalid));
    assert!(output.contains("IBAN volontairement invalide : "));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn model_identifier_validation_distinguishes_valid_review_and_ordinary_text() {
    let valid_rule = "FR14 2004 1010 0505 0001 3M02 606";
    let valid_model = "FR14\u{2003}2004\u{202f}1010\u{a0}0505 0001 3M02 606";
    let invalid = "FR15\u{202f}2004 1010 0505 0001 3M02 606";
    let short = "FR14-2004";
    let text = format!(
        "\t## 5.\u{a0}Coordonnées\r\nIBAN\u{a0}:\u{202f}{valid_model}; 420\u{202f}500 euros\r\n\
         Autre IBAN : {invalid}; {valid_rule}.\r\nIBAN\u{a0}:\u{202f}{short}.\r\n\
         Contact : adresse@incomplete, 06 11 22 33, 5555 5555 5555 4445.\r\nUn texte ordinaire."
    );
    let mut model = Fixture(&[
        (valid_model, "iban", 0.96),
        (invalid, "iban", 0.96),
        (short, "iban", 0.98),
        ("Coordonnées", "iban", 0.98),
        ("420\u{202f}500 euros", "bank_account", 0.99),
        ("adresse@incomplete", "email", 0.96),
        ("06 11 22 33", "phone_number", 0.96),
        ("5555 5555 5555 4445", "credit_card", 0.96),
        ("Un texte ordinaire", "iban", 0.99),
        ("420\u{202f}500", "bank_account", 0.96),
        ("5.", "username", 0.98),
    ]);
    let mut report = detect(text.as_bytes(), &mut model).unwrap();
    assert_eq!(
        spans(&text, &report),
        [
            (Category::Iban, valid_model.to_owned()),
            (Category::Iban, invalid.to_owned()),
            (Category::Iban, valid_rule.to_owned())
        ]
    );
    assert_eq!(report.entities[0].source(), DetectionSource::Rule);
    assert_eq!(report.entities[1].source(), DetectionSource::Rule);
    let review: Vec<_> = report
        .identifier_reviews()
        .iter()
        .map(|item| {
            let span = item.span();
            &text[span.start..span.end]
        })
        .collect();
    assert_eq!(
        review,
        [
            short,
            "adresse@incomplete",
            "06 11 22 33",
            "5555 5555 5555 4445"
        ]
    );
    report
        .resolve_identifier_reviews(&[false, false, false, false])
        .unwrap();
    let mut active = session(36);
    let result = active.rewrite(text.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.starts_with("\t## 5.\u{a0}Coordonnées\r\nIBAN\u{a0}:\u{202f}"));
    assert!(output.contains("; 420\u{202f}500 euros\r\n"));
    assert!(!output.contains(invalid));
    assert_eq!(active.restore(output).plain_text, text);
}

#[test]
fn corroborated_complete_spans_beat_fragments_without_joining_people() {
    // The full person has a title and a bounded end. The organization has a
    // legal suffix. Neither outcome depends on the wider model score.
    let text = concat!(
        "Mme Éloïse Jeanne de Saint-Clair, avocate. Orphéon Conseil SAS, société.\r\n",
        "Amélie et Romain signent. Alice Varenne conteste.\r\n",
        "Mme Clara Ormière dossier@example.invalid. 42 500 euros."
    );
    let mut model = Fixture(&[
        ("Éloïse Jeanne de Saint-Clair", "person", 0.69),
        ("Saint-Clair", "person", 0.99),
        ("Orphéon Conseil SAS", "organization", 0.70),
        ("Orphéon", "organization", 0.99),
        ("Amélie et Romain", "person", 0.99),
        ("Amélie", "person", 0.76),
        ("Romain", "person", 0.76),
        ("Alice Varenne", "person", 0.82),
        ("Alice", "person", 0.82),
        ("Clara Ormière dossier", "person", 0.99),
        ("Clara Ormière", "person", 0.76),
        ("42 500", "bank_account", 0.99),
    ]);
    let mut active = session(37);
    let result = process(text.as_bytes(), &mut model, &mut active).unwrap();
    assert_eq!(
        spans(text, &result.detections),
        [
            (Category::Person, "Éloïse Jeanne de Saint-Clair"),
            (Category::Organization, "Orphéon Conseil SAS"),
            (Category::Person, "Amélie"),
            (Category::Person, "Romain"),
            (Category::Person, "Alice"),
            (Category::Person, "Clara Ormière"),
            (Category::Email, "dossier@example.invalid"),
        ]
        .map(|(category, surface)| (category, surface.to_owned()))
    );
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains(" et "));
    assert!(output.ends_with("42 500 euros."));
    assert_eq!(result.restore(output).plain_text, text);
}

#[test]
fn corroborated_person_spellings_and_middle_name_share_components() {
    let source = concat!(
        "Mme Éloïse Jeanne d’Aubrecourt‑Saint-Clair (également appelée Éloïse d’Aubrecourt‑Saint-Clair). ",
        "Eloise d'Aubrecourt Saint-Clair ; E\u{301}loïse\u{202f}d’Aubrecourt-Saint-Clair ; ",
        "Sophie Le Gall, avocate. Mme Le Gall ; Mme Le Gall. ",
        "Jean-Baptiste Lefèvre ; JEAN BAPTISTE LEFEVRE."
    );
    let spellings = [
        "Éloïse Jeanne d’Aubrecourt‑Saint-Clair",
        "Éloïse d’Aubrecourt‑Saint-Clair",
        "Eloise d'Aubrecourt Saint-Clair",
        "E\u{301}loïse\u{202f}d’Aubrecourt-Saint-Clair",
    ];
    let mut predictions: Vec<_> = spellings
        .iter()
        .map(|&name| (name, "person", 0.96))
        .collect();
    predictions.extend([
        ("Sophie Le Gall", "person", 0.96),
        ("Mme Le Gall", "person", 0.96),
        ("Jean-Baptiste Lefèvre", "person", 0.96),
        ("JEAN BAPTISTE LEFEVRE", "person", 0.96),
    ]);
    let mut active = session(38);
    let output = process(source.as_bytes(), &mut Fixture(&predictions), &mut active).unwrap();
    let output_text = std::str::from_utf8(&output.bytes).unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let first = &mappings[spellings[0]];
    let components: Vec<_> = first.split_whitespace().collect();
    assert_eq!(components.len(), 2);
    for spelling in spellings {
        let rendered = &mappings[spelling];
        let parts: Vec<_> = rendered.split_whitespace().collect();
        assert_eq!(parts.len(), 2);
        assert!(
            parts[0].eq_ignore_ascii_case(components[0])
                || parts[0].to_lowercase() == components[0].to_lowercase()
        );
        assert!(
            parts[1]
                .to_lowercase()
                .starts_with(&components[1].to_lowercase())
        );
        assert_eq!(output.restore(rendered).plain_text, spelling);
    }
    assert_eq!(
        spellings
            .iter()
            .map(|spelling| &mappings[*spelling])
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        spellings.len(),
    );
    assert_eq!(
        mappings["Sophie Le Gall"]
            .split_whitespace()
            .last()
            .unwrap(),
        mappings["Le Gall"]
    );
    assert_eq!(
        spans(source, &output.detections)
            .iter()
            .filter(|(_, surface)| surface == "Le Gall")
            .count(),
        2,
    );
    assert!(!output_text.contains("Mme Le Gall"));
    let surname = mappings["Jean-Baptiste Lefèvre"]
        .split_whitespace()
        .last()
        .unwrap()
        .to_uppercase();
    assert!(mappings["JEAN BAPTISTE LEFEVRE"].contains(&surname));
    assert_eq!(output.restore(output_text).plain_text, source);
    let snapshot = TxtSession::from_snapshot(active.snapshot()).unwrap();
    assert_eq!(snapshot.restore(output_text).plain_text, source);
}

#[test]
fn ambiguous_person_subsets_and_former_names_remain_distinct() {
    let text = concat!(
        "Anne Clairbois et Aline Clairbois. Mme Clairbois. ",
        "Élise Brumelle et Elisé Brumelle. ",
        "Éloïse Jeanne Ormière (également appelée Éloïse Ormière). Éloïse Marie Ormière. ",
        "Émilie Moreau, anciennement Émilie Durand. ",
        "M. André Sylvestre. Mme Andre Sylvestre."
    );
    let names = [
        "Anne Clairbois",
        "Aline Clairbois",
        "Élise Brumelle",
        "Elisé Brumelle",
        "Éloïse Jeanne Ormière",
        "Éloïse Ormière",
        "Éloïse Marie Ormière",
        "Émilie Moreau",
        "Émilie Durand",
        "André Sylvestre",
        "Andre Sylvestre",
    ];
    let predictions: Vec<_> = names.iter().map(|&name| (name, "person", 0.97)).collect();
    let mut active = session(39);
    let mut report = detect(text.as_bytes(), &mut Fixture(&predictions)).unwrap();
    assert_eq!(report.identifier_reviews().len(), 1);
    let flagged = report.identifier_reviews()[0].span();
    assert_eq!(&text[flagged.start..flagged.end], "Clairbois");
    assert!(matches!(
        active.rewrite(text.as_bytes(), report.clone()),
        Err(TxtError::ReviewRequired)
    ));
    report.resolve_identifier_reviews(&[false]).unwrap();
    let result = active.rewrite(text.as_bytes(), report).unwrap();
    let bases = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(bases["name_bases"].as_array().unwrap().len(), names.len());
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("Mme Clairbois."));
    assert_eq!(result.restore(output).plain_text, text);
}

#[test]
fn organization_variants_share_a_base_and_preserve_legal_forms_exactly() {
    let source = concat!(
        "Vitrail Argenté. Vitrail Argenté SAS, en mairie. ",
        "VITRAIL,   ARGENTÉ ; SAS\u{202f}Vitrail Argenté ; Vitrail Argenté\u{a0}(S.A.S.). ",
        "Valmont & Associés ; VALMONT et ASSOCIÉS ; Vitrail Argenté Conseil."
    );
    let positives = [
        "Vitrail Argenté",
        "Vitrail Argenté SAS",
        "VITRAIL,   ARGENTÉ",
        "SAS\u{202f}Vitrail Argenté",
        "Vitrail Argenté\u{a0}(S.A.S.)",
        "Valmont & Associés",
        "VALMONT et ASSOCIÉS",
        "Vitrail Argenté Conseil",
    ];
    let predictions: Vec<_> = positives
        .iter()
        .map(|&name| (name, "organization", 0.96))
        .collect();
    let mut active = session(40);
    let result = process(source.as_bytes(), &mut Fixture(&predictions), &mut active).unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let base = &mappings["Vitrail Argenté"];
    assert_eq!(base.split_whitespace().count(), 2);
    assert_eq!(mappings["Vitrail Argenté SAS"], format!("{base} SAS"));
    assert_eq!(
        mappings["SAS\u{202f}Vitrail Argenté"],
        format!("SAS\u{202f}{base}")
    );
    assert_eq!(
        mappings["Vitrail Argenté\u{a0}(S.A.S.)"],
        format!("{base}\u{a0}(S.A.S.)")
    );
    assert_eq!(
        mappings["VITRAIL,   ARGENTÉ"]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        base.to_uppercase()
    );
    assert!(mappings["VALMONT et ASSOCIÉS"].starts_with(&mappings["Valmont & Associés"]));
    assert_ne!(
        mappings["Valmont & Associés"],
        mappings["VALMONT et ASSOCIÉS"]
    );
    assert_ne!(base, &mappings["Vitrail Argenté Conseil"]);
    let snapshot = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(snapshot["name_bases"].as_array().unwrap().len(), 3);
    let restored = TxtSession::from_snapshot(serde_json::from_value(snapshot).unwrap()).unwrap();
    assert_eq!(
        restored
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        source
    );
    for original in positives {
        assert_eq!(result.restore(&mappings[original]).plain_text, original);
    }
}

#[test]
fn new_organizations_favor_unused_roots_without_rewriting_saved_aliases() {
    let source = "Vitrail Argenté SAS.";
    let fixture = [("Vitrail Argenté SAS", "organization", 0.98)];
    let mut slot = session(40);
    let first = process(source.as_bytes(), &mut Fixture(&fixture), &mut slot).unwrap();
    let saved = slot.snapshot();
    let first_export = std::str::from_utf8(&first.bytes).unwrap();
    let first_root = first_export.split_whitespace().next().unwrap();
    let mut reopened = TxtSession::from_snapshot(slot.snapshot()).unwrap();
    let mut roots = std::collections::BTreeSet::from([first_root.to_owned()]);
    let mut aliases = std::collections::BTreeSet::from([first_export.to_owned()]);

    for index in 0..52 {
        let designation = format!(
            "Opérateur{}{} Témoin SAS",
            char::from(b'A' + index / 26),
            char::from(b'a' + index % 26)
        );
        let source = format!("{designation}.");
        let rewritten = process(
            source.as_bytes(),
            &mut Fixture(&[(&designation, "organization", 0.98)]),
            &mut reopened,
        )
        .unwrap();
        let exported = std::str::from_utf8(&rewritten.bytes).unwrap();
        let unused = roots.insert(exported.split_whitespace().next().unwrap().to_owned());
        if index < 47 {
            assert!(unused, "prefer unused organization roots while available");
        } else {
            assert!(!unused, "reuse roots after the vocabulary is exhausted");
        }
        assert!(
            aliases.insert(exported.to_owned()),
            "whole aliases stay unique"
        );
        assert_eq!(rewritten.restore(exported).plain_text, source);
    }
    let repeat = process(source.as_bytes(), &mut Fixture(&fixture), &mut reopened).unwrap();
    assert_eq!(repeat.bytes, first.bytes);
    assert_eq!(reopened.restore(first_export).plain_text, source);
    let original = TxtSession::from_snapshot(saved).unwrap();
    assert_eq!(original.restore(first_export).plain_text, source);
}

#[test]
fn competing_organization_forms_and_shared_tokens_remain_distinct() {
    let source = "Atlas Orme ; Atlas Orme SAS ; Atlas Orme SARL ; Atlas Orme Finance SA.";
    let mut model = Fixture(&[
        ("Atlas Orme", "organization", 0.96),
        ("Atlas Orme SAS", "organization", 0.96),
        ("Atlas Orme SARL", "organization", 0.96),
        ("Atlas Orme Finance SA", "organization", 0.96),
    ]);
    let mut active = session(41);
    let result = process(source.as_bytes(), &mut model, &mut active).unwrap();
    let snapshot = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(snapshot["name_bases"].as_array().unwrap().len(), 4);
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains(" SAS ; "));
    assert!(output.contains(" SARL ; "));
    assert!(output.ends_with(" SA."));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn current_document_evidence_reuses_one_historical_base_without_reassigning_keys() {
    let old_name = "Eloise de Saint-Clair";
    let new_name = "Éloïse de Saint-Clair";
    let text = format!("{old_name} ; {new_name} ; Mme de Saint-Clair.");
    let mut active = session(42);
    let earlier = process(
        old_name.as_bytes(),
        &mut Fixture(&[(old_name, "person", 0.96)]),
        &mut active,
    )
    .unwrap();
    let prior = TxtSession::from_snapshot(active.snapshot()).unwrap();
    let later = process(
        text.as_bytes(),
        &mut Fixture(&[
            (old_name, "person", 0.96),
            (new_name, "person", 0.96),
            ("Mme de Saint-Clair", "person", 0.96),
        ]),
        &mut active,
    )
    .unwrap();
    let old_key = std::str::from_utf8(&earlier.bytes).unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    assert_eq!(mappings[old_name], old_key);
    assert!(mappings[new_name].starts_with(old_key));
    assert_ne!(mappings[new_name], old_key);
    assert_eq!(
        mappings["de Saint-Clair"],
        old_key.split_whitespace().last().unwrap()
    );
    assert!(active.preserves(&prior));
    assert_eq!(earlier.restore(old_key).plain_text, old_name);
    assert_eq!(
        later
            .restore(std::str::from_utf8(&later.bytes).unwrap())
            .plain_text,
        text
    );
}

#[test]
fn conflicting_historical_bases_do_not_claim_a_new_variant() {
    let names = [
        "Éloïse Brumelle",
        "Eloise Brumelle",
        "Éloïse\u{202f}Brumelle",
    ];
    let mut active = session(43);
    // Reproduce two historical owners created before revision-aware inspection.
    for name in &names[..2] {
        let report = detect(name.as_bytes(), &mut Fixture(&[(name, "person", 0.96)])).unwrap();
        active.rewrite(name.as_bytes(), report).unwrap();
    }
    let prior = serde_json::to_value(active.snapshot()).unwrap();
    let text = names.join(" ; ");
    let injected: Vec<_> = names.iter().map(|&name| (name, "person", 0.96)).collect();
    assert!(matches!(
        process(text.as_bytes(), &mut Fixture(&injected), &mut active),
        Err(TxtError::ReviewRequired)
    ));
    assert_eq!(serde_json::to_value(active.snapshot()).unwrap(), prior);
}

#[test]
fn observed_legal_prefix_disambiguates_times_the_model_detects_only_the_body() {
    let source = "SAS Atlas Argenté ; SARL Atlas Argenté.";
    let mut model = Fixture(&[
        ("Atlas Argenté", "organization", 0.96),
        ("SARL Atlas Argenté", "organization", 0.96),
    ]);
    let mut active = session(44);
    let result = process(source.as_bytes(), &mut model, &mut active).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.starts_with("SAS "));
    assert!(output.contains(" ; SARL "));
    assert_eq!(
        serde_json::to_value(active.snapshot()).unwrap()["name_bases"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn linked_full_spellings_keep_existing_initial_claims() {
    let source = "Éloïse Brumelle ; Eloise Brumelle ; E. Brumelle.";
    let mut model = Fixture(&[
        ("Éloïse Brumelle", "person", 0.96),
        ("Eloise Brumelle", "person", 0.96),
    ]);
    let mut active = session(45);
    let result = process(source.as_bytes(), &mut model, &mut active).unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let surname = mappings["Éloïse Brumelle"]
        .split_whitespace()
        .last()
        .unwrap();
    assert!(mappings["E. Brumelle"].ends_with(surname));
    assert_eq!(
        result
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        source
    );
}

#[test]
fn explicit_person_alias_lists_recover_missed_forms_and_reuse_one_base() {
    let source = concat!(
        "Les formes suivantes désignent la témoin :\r\n\r\n",
        "Éloïse Jeanne Varenne-Bois\r\n",
        "Eloise Varenne-Bois\r\n",
        "VARENNE-BOIS Éloïse\r\n",
        "Mme\u{202f}VARENNE-BOIS\r\n",
        "Eloise V.\r\n",
        "Éloïse\r\n",
        "EVB\r\n",
        "EJVB\r\n\r\n",
        "Les variantes suivantes servent à désigner le témoin :\r\n",
        "Jean-Louis Picard\r\n",
        "Jean Louis Picard\r\n",
        "Jean-Louis\r\n",
        "JLP\r\n",
    );
    let predictions = [
        ("Éloïse Jeanne Varenne-Bois", "person", 0.96),
        ("Eloise Varenne-Bois", "person", 0.96),
        ("Jean-Louis Picard", "person", 0.96),
        ("Jean Louis Picard", "person", 0.94),
    ];
    let mut active = session(53);
    let result = process(source.as_bytes(), &mut Fixture(&predictions), &mut active).unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let expected = [
        "VARENNE-BOIS Éloïse",
        "VARENNE-BOIS",
        "Eloise V.",
        "Éloïse",
        "EVB",
        "EJVB",
        "Jean-Louis",
        "JLP",
    ];
    for original in expected {
        let emitted = mappings
            .get(original)
            .unwrap_or_else(|| panic!("missing {original}"));
        assert_eq!(result.restore(emitted).plain_text, original);
    }
    let snapshot = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(snapshot["name_bases"].as_array().unwrap().len(), 2);
    assert_eq!(
        result
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        source
    );
}

#[test]
fn missed_person_initials_and_particle_surnames_expand_exact_source_spans() {
    let source = "Mme Jean-Louis de Montfort. Me de Montfort ; J.-L. de Montfort ; J.L. de Montfort ; JL de Montfort.";
    let predictions = [
        ("Jean-Louis de Montfort", "person", 0.97),
        ("L. de Montfort", "person", 0.68),
    ];
    let mut active = session(54);
    let result = process(source.as_bytes(), &mut Fixture(&predictions), &mut active).unwrap();
    assert_eq!(
        spans(source, &result.detections)
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>(),
        [
            "Jean-Louis de Montfort",
            "de Montfort",
            "J.-L. de Montfort",
            "J.L. de Montfort",
            "JL de Montfort"
        ]
    );
    assert_eq!(
        result
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        source
    );
}

#[test]
fn missed_organization_names_require_a_legal_form_or_explicit_context() {
    let source = concat!(
        "SAS Vitrail Argenté (ci-après « VIA »). ",
        "La société Vitrail a répondu. Vitrail Argenté SAS a écrit. ",
        "Un vitrail décoratif. Cabinet : VIA. VIA reçoit le courrier. Prix : 12 500 EUR."
    );
    let mut active = session(55);
    let result = process(
        source.as_bytes(),
        &mut Fixture(&[("SAS Vitrail Argenté", "organization", 0.98)]),
        &mut active,
    )
    .unwrap();
    assert_eq!(
        spans(source, &result.detections)
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>(),
        [
            "SAS Vitrail Argenté",
            "VIA",
            "Vitrail",
            "Vitrail Argenté SAS",
            "VIA",
            "VIA"
        ]
    );
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("Un vitrail décoratif. Cabinet : "));
    assert!(output.contains("Prix : 12 500 EUR."));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn shared_given_and_family_names_require_individual_decisions() {
    let source = concat!(
        "Camille Varenne et Camille Grenier. Zoé Varenne. ",
        "Bonjour Camille, merci de patienter. Mme Varenne confirme."
    );
    let predictions = [
        ("Camille Varenne", "person", 0.99),
        ("Camille Grenier", "person", 0.96),
        ("Zoé Varenne", "person", 0.65),
    ];
    let mut active = session(56);
    let mut report = detect(source.as_bytes(), &mut Fixture(&predictions)).unwrap();
    let flagged: Vec<_> = report
        .identifier_reviews()
        .iter()
        .map(|item| &source[item.span().start..item.span().end])
        .collect();
    assert_eq!(flagged, ["Camille", "Varenne"]);
    assert!(matches!(
        active.rewrite(source.as_bytes(), report.clone()),
        Err(TxtError::ReviewRequired)
    ));
    report.resolve_identifier_reviews(&[false, false]).unwrap();
    let result = active.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("Bonjour Camille, merci de patienter. Mme Varenne confirme."));
    assert_eq!(
        serde_json::to_value(active.snapshot()).unwrap()["name_bases"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn common_word_surnames_require_a_person_cue() {
    let source = concat!(
        "Thomas Petit, Patrick Blanc, Amélie Fontaine et Lucas Noël.\r\n",
        "M. Petit arrive. Mme\u{202f}Fontaine signe. Monsieur Blanc répond. M. Noël confirme.\r\n",
        "Petit complément, revêtement blanc, Fontaine décorative et congés de Noël.\r\n",
        "## 5. Conclusion\r\nTotal : 12 500,00 EUR.\r\n"
    );
    let predictions = [
        ("Thomas Petit", "person", 0.97),
        ("Patrick Blanc", "person", 0.97),
        ("Amélie Fontaine", "person", 0.97),
        ("Lucas Noël", "person", 0.97),
    ];
    let mut active = session(57);
    let result = process(source.as_bytes(), &mut Fixture(&predictions), &mut active).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("Petit complément, revêtement blanc, Fontaine décorative et congés de Noël.\r\n## 5. Conclusion\r\nTotal : 12 500,00 EUR."));
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    for (full, _, _) in predictions {
        let surname = full.split_whitespace().last().unwrap();
        assert_eq!(
            mappings[surname],
            mappings[full].split_whitespace().last().unwrap()
        );
    }
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn coordinated_people_and_conflicting_list_owners_stay_separate() {
    let source = concat!(
        "Jean-Louis Picard et Jean Louis Picard.\r\n\r\n",
        "Les formes suivantes désignent la témoin :\r\n",
        "Camille Varenne\r\nCamille\r\n\r\n",
        "Les appellations suivantes désignent la partie :\r\n",
        "Camille Grenier\r\nCamille\r\n"
    );
    let predictions = [
        ("Jean-Louis Picard", "person", 0.97),
        ("Jean Louis Picard", "person", 0.97),
        ("Camille Varenne", "person", 0.97),
        ("Camille Grenier", "person", 0.97),
    ];
    let mut active = session(58);
    let mut report = detect(source.as_bytes(), &mut Fixture(&predictions)).unwrap();
    assert_eq!(report.identifier_reviews().len(), 2);
    assert!(
        report
            .identifier_reviews()
            .iter()
            .all(|item| &source[item.span().start..item.span().end] == "Camille")
    );
    let mut substitute_both = report.clone();
    substitute_both
        .resolve_identifier_reviews(&[true, true])
        .unwrap();
    assert!(matches!(
        active.rewrite(source.as_bytes(), substitute_both),
        Err(TxtError::IdentityConflict)
    ));
    report.resolve_identifier_reviews(&[false, false]).unwrap();
    let result = active.rewrite(source.as_bytes(), report).unwrap();
    assert_eq!(
        serde_json::to_value(active.snapshot()).unwrap()["name_bases"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        result
            .restore(std::str::from_utf8(&result.bytes).unwrap())
            .plain_text,
        source
    );
}

#[test]
fn persisted_alias_ownership_blocks_reassignment_and_keeps_historical_restoration() {
    let first = "Camille Varenne. Bonjour Camille, je vous écoute.";
    let second = "Camille Grenier. Bonjour Camille, je vous écoute.";
    let mut active = session(59);
    let prior = process(
        first.as_bytes(),
        &mut Fixture(&[("Camille Varenne", "person", 0.98)]),
        &mut active,
    )
    .unwrap();
    let snapshot = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(snapshot["version"], 4);
    let mut invalid = snapshot.clone();
    invalid["alias_owners"][0]["owner"] = "missing base".into();
    assert!(TxtSession::from_snapshot(serde_json::from_value(invalid).unwrap()).is_err());
    let mut legacy = snapshot.clone();
    legacy["version"] = 3.into();
    for entry in legacy["alias_owners"].as_array_mut().unwrap() {
        entry.as_object_mut().unwrap().remove("form");
    }
    let mut reopened =
        TxtSession::from_snapshot(serde_json::from_value(legacy.clone()).unwrap()).unwrap();
    assert_eq!(serde_json::to_value(reopened.snapshot()).unwrap(), legacy);
    assert!(matches!(
        process(
            second.as_bytes(),
            &mut Fixture(&[("Camille Grenier", "person", 0.98)]),
            &mut reopened
        ),
        Err(TxtError::ReviewRequired)
    ));
    assert_eq!(serde_json::to_value(reopened.snapshot()).unwrap(), legacy);
    assert_eq!(
        reopened
            .restore(std::str::from_utf8(&prior.bytes).unwrap())
            .plain_text,
        first
    );
}

#[test]
fn newly_seen_full_forms_keep_historical_name_components_and_reverse_keys() {
    let a = "Mme Eloise Brumelle. SAS Vitrail & Fils.";
    let b = "Mme Éloïse Brumelle. Vitrail et Fils S.A.S.";
    let mut active = session(63);
    let first = process(
        a.as_bytes(),
        &mut Fixture(&[
            ("Eloise Brumelle", "person", 0.98),
            ("SAS Vitrail & Fils", "organization", 0.98),
        ]),
        &mut active,
    )
    .unwrap();
    let prior = TxtSession::from_snapshot(active.snapshot()).unwrap();
    let second = process(
        b.as_bytes(),
        &mut Fixture(&[
            ("Éloïse Brumelle", "person", 0.98),
            ("Vitrail et Fils S.A.S.", "organization", 0.98),
        ]),
        &mut active,
    )
    .unwrap();
    let snapshot = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(snapshot["version"], 4);
    assert_eq!(snapshot["name_bases"].as_array().unwrap().len(), 2);
    assert_eq!(snapshot["alias_owners"].as_array().unwrap().len(), 2);
    let mut invalid = snapshot.clone();
    invalid["alias_owners"][0]["form"] = "acronym".into();
    assert!(matches!(
        TxtSession::from_snapshot(serde_json::from_value(invalid).unwrap()),
        Err(TxtError::Integrity)
    ));
    let mut reopened =
        TxtSession::from_snapshot(serde_json::from_value(snapshot).unwrap()).unwrap();
    assert!(reopened.preserves(&prior));
    for (source, bytes) in [(a, &first.bytes), (b, &second.bytes)] {
        assert_eq!(
            reopened
                .restore(std::str::from_utf8(bytes).unwrap())
                .plain_text,
            source
        );
    }
    let again = process(
        b.as_bytes(),
        &mut Fixture(&[
            ("Éloïse Brumelle", "person", 0.98),
            ("Vitrail et Fils S.A.S.", "organization", 0.98),
        ]),
        &mut reopened,
    )
    .unwrap();
    assert_eq!(again.bytes, second.bytes);
}

#[test]
fn organization_alias_competitors_and_generic_roles_do_not_merge() {
    let source = concat!(
        "SAS Vitrail Argenté (ci-après dénommée « VIA »). ",
        "SARL Vitrail Boréal (ci-après « VIA »). ",
        "La société Vitrail a répondu. La société Vitrail Bleu reste indépendante. ",
        "Le groupe a répondu. Un vitrail intact.\r\nVIA : note de contrôle\r\n",
        "VIA reçoit le courrier."
    );
    let predictions = [
        ("SAS Vitrail Argenté", "organization", 0.99),
        ("SARL Vitrail Boréal", "organization", 0.65),
    ];
    let mut active = session(60);
    let mut report = detect(source.as_bytes(), &mut Fixture(&predictions)).unwrap();
    let flagged: Vec<_> = report
        .identifier_reviews()
        .iter()
        .map(|item| &source[item.span().start..item.span().end])
        .collect();
    assert_eq!(flagged, ["VIA", "VIA", "Vitrail", "VIA"]);
    assert_eq!(
        spans(source, &report)
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>(),
        ["SAS Vitrail Argenté", "SARL Vitrail Boréal"]
    );
    report
        .resolve_identifier_reviews(&[false, false, false, false])
        .unwrap();
    let result = active.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("VIA : note de contrôle"));
    assert!(output.contains("La société Vitrail Bleu reste indépendante"));
    assert_eq!(
        serde_json::to_value(active.snapshot()).unwrap()["name_bases"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn recovered_legal_variants_preserve_their_forms_and_full_name_base() {
    let source = concat!(
        "SAS Verrière & Associés (ci-après « VEA »). ",
        "Verrière et Associés, S.A.S. ; S.A.S.\u{202f}Verrière & Associés ; ",
        "Verrière & Associés (SAS). La société Verrière a écrit. ",
        "SARL Verrière & Associés reste indépendante."
    );
    let mut active = session(61);
    let result = process(
        source.as_bytes(),
        &mut Fixture(&[("SAS Verrière & Associés", "organization", 0.98)]),
        &mut active,
    )
    .unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    for (original, begin, end) in [
        ("SAS Verrière & Associés", "SAS ", ""),
        ("Verrière et Associés, S.A.S.", "", ", S.A.S."),
        ("S.A.S.\u{202f}Verrière & Associés", "S.A.S.\u{202f}", ""),
        ("Verrière & Associés (SAS)", "", " (SAS)"),
    ] {
        let pseudonym = &mappings[original];
        assert!(pseudonym.starts_with(begin) && pseudonym.ends_with(end));
        assert_eq!(result.restore(pseudonym).plain_text, original);
    }
    assert!(mappings.contains_key("Verrière"));
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("SARL Verrière & Associés reste indépendante."));
    assert_eq!(
        serde_json::to_value(active.snapshot()).unwrap()["name_bases"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn explicitly_declared_multiword_organization_short_name_uses_the_same_base() {
    let source = concat!(
        "Verrière Azurée Services (ci-après « Verrière Azurée »). ",
        "La société Verrière Azurée a répondu. L'entreprise Verrière Azurée Conseil a décliné."
    );
    let mut active = session(62);
    let result = process(
        source.as_bytes(),
        &mut Fixture(&[("Verrière Azurée Services", "organization", 0.98)]),
        &mut active,
    )
    .unwrap();
    assert_eq!(
        spans(source, &result.detections)
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>(),
        [
            "Verrière Azurée Services",
            "Verrière Azurée",
            "Verrière Azurée"
        ]
    );
    assert_eq!(
        serde_json::to_value(active.snapshot()).unwrap()["name_bases"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("Verrière Azurée Conseil"));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn revision_seeds_aliases_without_a_full_name_in_the_new_document() {
    let first = "Mme Camille Varenne. SAS Vitrail Argenté (ci-après « VIA »).";
    let next = concat!(
        "Mme Varenne confirme. Cabinet Vitrail a répondu. Société VIA confirme.\r\n",
        "Camille médite. Un vitrail intact. VIA reste en tête du tableau."
    );
    let mut active = session(61);
    process(
        first.as_bytes(),
        &mut Fixture(&[
            ("Camille Varenne", "person", 0.99),
            ("SAS Vitrail Argenté", "organization", 0.99),
        ]),
        &mut active,
    )
    .unwrap();
    let mut reopened = TxtSession::from_snapshot(active.snapshot()).unwrap();
    let report = reopened.detect(next.as_bytes(), &mut Fixture(&[])).unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(
        spans(next, &report),
        [
            (Category::Person, "Varenne".into()),
            (Category::Organization, "Vitrail".into()),
            (Category::Organization, "VIA".into()),
        ]
    );
    assert!(matches!(
        session(62).rewrite(next.as_bytes(), report.clone()),
        Err(TxtError::StaleReport)
    ));
    let result = reopened.rewrite(next.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.ends_with("Camille médite. Un vitrail intact. VIA reste en tête du tableau."));
    assert_eq!(reopened.restore(output).plain_text, next);
    assert!(reopened.preserves(&active));
}

#[test]
fn historical_bare_organization_does_not_override_competing_legal_forms() {
    let a = "Vitrail Argenté ; SAS Vitrail Argenté.";
    let b = "Vitrail Argenté SARL.";
    let c = "La société Vitrail Argenté a répondu.";
    let mut active = session(64);
    let bare = "Vitrail Argenté";
    process(
        a.as_bytes(),
        &mut Fixture(&[
            ("SAS Vitrail Argenté", "organization", 0.99),
            (bare, "organization", 0.99),
        ]),
        &mut active,
    )
    .unwrap();
    process(
        b.as_bytes(),
        &mut Fixture(&[("Vitrail Argenté SARL", "organization", 0.99)]),
        &mut active,
    )
    .unwrap();
    let snapshot = serde_json::to_value(active.snapshot()).unwrap();
    assert_eq!(snapshot["name_bases"].as_array().unwrap().len(), 2);
    let mut report = active
        .detect(c.as_bytes(), &mut Fixture(&[(bare, "organization", 0.99)]))
        .unwrap();
    assert_eq!(report.identifier_reviews().len(), 1);
    report.resolve_identifier_reviews(&[true]).unwrap();
    assert!(matches!(
        active.rewrite(c.as_bytes(), report),
        Err(TxtError::IdentityConflict)
    ));
    assert_eq!(serde_json::to_value(active.snapshot()).unwrap(), snapshot);
}

#[test]
fn wrapped_nir_and_repeated_invalid_iban_are_masked_without_model_help() {
    // All values are synthetic. The check digits are deliberately invalid.
    let nir = "2 90 01 75\r\n  000 100 00";
    let nir_inline = "290017500010000";
    let iban = "FR00 0000 0000 0000 0000 0000 000";
    let iban_grouped = "FR00 00000 00000 00000000000 00";
    let source = format!(
        "○Numéro de sécurité sociale (contrôle d’accès) : {nir}\r\n\
         Rappel : {nir_inline}\r\n\
         ●IBAN : {iban_grouped}\r\n\
         N° Facture\tMontant TTC\tRéférence virement / IBAN utilisé\tContact validateur\r\n\
         FICTIF-01\t420 500 €\tVIR-001 ({iban})\tZoé Valande\r\n\
         FICTIF-02\t300,00 €\tVIR-002 ({iban})\tAlain Dorzame\r\n\
         NIR : 2 90 01 75\t000 100 00\r\n\
         NIR : 2 90 01 75\r\n\r\n000 100 00\r\n\
         IBAN : FR00 0000 0000\t0000 0000 0000 000\r\n"
    );
    let mut model = Fixture(&[("000 100 00", "phone_number", 0.99)]);
    let mut active = session(69);
    let report = detect(source.as_bytes(), &mut model).unwrap();
    assert!(report.identifier_reviews().is_empty());
    let detection: Vec<_> = report
        .entities
        .iter()
        .map(|item| {
            let span = item.span();
            (item.category(), &source[span.start..span.end])
        })
        .collect();
    assert_eq!(
        detection,
        [
            (Category::Nir, nir),
            (Category::Nir, nir_inline),
            (Category::Iban, iban_grouped),
            (Category::Iban, iban),
            (Category::Iban, iban),
        ]
    );
    let result = active.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    for original in [nir, nir_inline, iban, iban_grouped] {
        assert!(!output.contains(original));
    }
    assert!(output.contains("FICTIF-01\t420 500 €\tVIR-001 ("));
    assert!(output.contains(")\tZoé Valande"));
    assert!(output.contains("NIR : 2 90 01 75\t000 100 00"));
    assert!(output.contains("NIR : 2 90 01 75\r\n\r\n000 100 00"));
    assert!(output.contains("IBAN : FR00 0000 0000\t0000 0000 0000 000"));
    assert_eq!(output.matches('\t').count(), source.matches('\t').count());
    assert_eq!(
        output.matches("\r\n").count(),
        source.matches("\r\n").count()
    );
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn protects_tabular_roles_and_register_labels_without_exempting_values() {
    let source = concat!(
        "Le Dépôt principal et l’Agence régionale ouvrent demain.\n",
        "Entreprise de transport\tConducteur\tImmatriculation\tZone d’intervention\n",
        "Aubier Cargo SAS\tZoé Valande\tAB-000-FG\tVallée solaire\n",
        "Zoé Valande — Compte zoe.test — Dernière connexion : hier\n",
        "Compte courant ordinaire et Compte rendu du jour.\n",
    );
    let mut model = Fixture(&[
        ("Dépôt principal", "organization", 0.99),
        ("Agence régionale", "organization", 0.99),
        ("Entreprise de transport", "organization", 0.99),
        ("Zone d’intervention", "location", 0.99),
        ("Aubier Cargo SAS", "organization", 0.99),
        ("Zoé Valande", "person", 0.99),
        ("Compte zoe.test", "username", 0.99),
    ]);
    let result = process(source.as_bytes(), &mut model, &mut session(70)).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    for preserved in [
        "Le Dépôt principal et l’Agence régionale",
        "Entreprise de transport\tConducteur\tImmatriculation\tZone d’intervention",
        " — Compte ",
        " — Dernière connexion",
        "Compte courant ordinaire et Compte rendu",
    ] {
        assert!(output.contains(preserved), "missing {preserved}");
    }
    assert!(!output.contains("Aubier Cargo SAS"));
    assert!(!output.contains("Zoé Valande"));
    assert!(!output.contains("zoe.test"));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn spelled_medical_title_links_only_with_independent_corroboration() {
    let source = "Le docteur Hélène Marchand consulte. Le Dr Marchand confirme. Le docteur Marchand rédige le certificat.";
    let mut active = session(77);
    let result = process(
        source.as_bytes(),
        &mut Fixture(&[("Hélène Marchand", "person", 0.97)]),
        &mut active,
    )
    .unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let surname = mappings["Marchand"].as_str();
    assert_eq!(
        mappings["Hélène Marchand"].split_whitespace().last(),
        Some(surname)
    );
    assert!(output.contains(&format!("Le Dr {surname} confirme")));
    assert!(output.contains(&format!("Le docteur {surname} rédige")));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn unique_untitled_owner_and_same_surname_doctors_still_require_review() {
    let no_anchor = "Hélène Marchand répond. Le docteur Marchand rédige le certificat.";
    let no_anchor_preds = [("Hélène Marchand", "person", 0.97)];
    let homonyms = "Le docteur Hélène Marchand consulte. Le docteur Olivier Marchand signe. Le docteur Marchand confirme.";
    let homonym_preds = [
        ("Hélène Marchand", "person", 0.97),
        ("Olivier Marchand", "person", 0.96),
    ];
    let contradictory = "Mme Hélène Marchand consulte. Monsieur Marchand confirme.";
    let split_cell =
        "Le docteur\tHélène Marchand répond. Le docteur Marchand rédige le certificat.";
    for (source, predictions) in [
        (no_anchor, no_anchor_preds.as_slice()),
        (split_cell, no_anchor_preds.as_slice()),
        (homonyms, homonym_preds.as_slice()),
        (contradictory, no_anchor_preds.as_slice()),
    ] {
        let active = session(77);
        let report = active
            .detect(source.as_bytes(), &mut Fixture(predictions))
            .unwrap();
        assert_eq!(report.identifier_reviews().len(), 1, "{source}");
        let span = report.identifier_reviews()[0].span();
        assert_eq!(&source[span.start..span.end], "Marchand");
        assert!(matches!(
            session(77).rewrite(source.as_bytes(), report),
            Err(TxtError::ReviewRequired)
        ));
    }
}

#[test]
fn explicit_civil_titles_resolve_a_conflict_but_unknown_titles_do_not() {
    let source = "Monsieur Thomas Petit intervient. Madame Claire Petit signe. M. Petit confirme.";
    let predictions = [
        ("Thomas Petit", "person", 0.97),
        ("Claire Petit", "person", 0.96),
    ];
    let mut active = session(79);
    let result = process(source.as_bytes(), &mut Fixture(&predictions), &mut active).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    let mappings: std::collections::BTreeMap<_, _> = active
        .mappings()
        .map(|item| (item.original, item.pseudonym))
        .collect();
    let surname = mappings["Thomas Petit"].split_whitespace().last().unwrap();
    assert!(output.contains(&format!("M. {surname} confirme")));
    assert_eq!(result.restore(output).plain_text, source);
    let unknown = "Monsieur Thomas Petit intervient. Claire Petit signe. M. Petit confirme.";
    let report = session(79)
        .detect(unknown.as_bytes(), &mut Fixture(&predictions))
        .unwrap();
    assert_eq!(report.identifier_reviews().len(), 1);
    let split_cell = source.replace("M. Petit", "M.\tPetit");
    let report = session(79)
        .detect(split_cell.as_bytes(), &mut Fixture(&predictions))
        .unwrap();
    assert_eq!(report.identifier_reviews().len(), 1);
}

#[test]
fn high_specificity_identifiers_mask_typo_keys_but_do_not_swallow_references() {
    // All values are invented. The NIR month is plausible, but the key and
    // both account checksums are deliberately wrong.
    let account = "FR00 0000 0000 0000 0000 0000 001";
    let card = "5555 5555 5555 4445";
    let nir = "2 90 01 75 000 100 00";
    let text = format!(
        "IBAN : {account}\nNuméro de carte bancaire : {card}\nNIR : {nir}\n\
         Référence : VIR-{account}\nMontant TTC : 420 500 €\n\
         Lot : 5555 5555 5555 4447\nCarte bancaire : 5555 5555 5555 4447 99\n"
    );
    let mut model = Fixture(&[]);
    let report = detect(text.as_bytes(), &mut model).unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(
        spans(&text, &report),
        [
            (Category::Iban, account.to_owned()),
            (Category::CreditCard, card.to_owned()),
            (Category::Nir, nir.to_owned()),
        ]
    );
    let mut active = session(81);
    let result = active.rewrite(text.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains(&format!("Référence : VIR-{account}\n")));
    assert!(!output.contains(&format!("IBAN : {account}\n")));
    assert!(output.contains("Montant TTC : 420 500 €"));
    assert!(output.contains("Lot : 5555 5555 5555 4447"));
    assert!(output.contains("Carte bancaire : 5555 5555 5555 4447 99"));
    assert_eq!(result.restore(output).plain_text, text);
}

#[test]
fn short_social_security_labels_mask_complete_payroll_values_and_restore_exactly() {
    let conventional = "2 90 01 75 000 100 00";
    let grouped = "1\u{202f}00\u{202f}02\u{202f}00\u{202f}000\u{202f}654\u{202f}00";
    // Test body uses the synthetic department/commune code 00/000.
    let body = "1000300000789";
    let key = 97 - body.parse::<u64>().unwrap() % 97;
    let valid = format!("{body}{key:02}");
    let wrapped = "1-00-05-00-000-123-00";
    let source = format!(
        "Bulletin de salaire – mars 2026\r\nSS : {conventional}\r\nN° SS {grouped}\r\n\
         Matricule interne : FIC-03\r\nNº S.S.\u{00a0}:\r\n {wrapped}\r\n\
         N° de sécurité sociale : {conventional}\r\nNIR : {conventional}\r\n\
         Salaire brut : 3 024,50 €\r\n\u{000c}Autre document\r\nNo\u{202f}S S：{valid}"
    );
    let report = detect(source.as_bytes(), &mut Fixture(&[])).unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(
        spans(&source, &report),
        [
            (Category::Nir, conventional.to_owned()),
            (Category::Nir, grouped.to_owned()),
            (Category::Nir, wrapped.to_owned()),
            (Category::Nir, conventional.to_owned()),
            (Category::Nir, conventional.to_owned()),
            (Category::Nir, valid.clone()),
        ]
    );
    let rewrite = session(109).rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&rewrite.bytes).unwrap();
    for original in [conventional, grouped, wrapped, valid.as_str()] {
        assert!(!output.contains(original));
    }
    assert!(output.contains("SS : "));
    assert!(output.contains("N° SS "));
    assert!(output.contains("No\u{202f}S S："));
    assert!(output.contains("Salaire brut : 3 024,50 €"));
    assert_eq!(rewrite.restore(output).plain_text, source);
}

#[test]
fn a_key_decides_after_a_short_label_or_a_business_reference() {
    let body = "1000300000789";
    let key = 97 - body.parse::<u64>().unwrap() % 97;
    let valid = format!("{body}{key:02}");
    let invalid = "2 90 01 75 000 100 00";
    let source = format!(
        "Bulletin de paie\nRéférence SS : {valid}\nFacture N° SS : {valid}\n\
         Lot SS : {invalid}\nREF-SS : {valid}\nSS : {valid} €\nSS : {valid},50\n\
         SS : {valid} 9\nSS : {valid}/ABC\nSS : {body}\nSS : 2 90 39 75 000 100 00\n\
         SS : 2 90 01 75\t000 100 00\nMontant TTC : 4 200,50 €\n\
         \u{000c}Registre des factures\nSS : {valid}\nSS : {invalid}"
    );
    let report = detect(source.as_bytes(), &mut Fixture(&[])).unwrap();
    // A right key is enough. The one written as an amount is no number of its
    // own, and is hidden as the same value met elsewhere.
    let hidden = spans(&source, &report);
    assert_eq!(hidden.len(), 8, "{hidden:?}");
    assert!(
        hidden.iter().all(|(_, value)| *value == valid),
        "{hidden:?}"
    );
    // A wrong one of the usual shape is asked.
    let asked: Vec<_> = report
        .identifier_reviews()
        .iter()
        .map(|item| &source[item.span().start..item.span().end])
        .collect();
    assert_eq!(asked, [invalid, invalid]);
}

#[test]
fn account_fragments_and_incompatible_nir_month_stay_for_review() {
    let short = "FR00 0000 0000";
    let card = "5555 5555 5555 4445";
    let unusual = "2 90 39 75 000 100 00";
    let source = format!("IBAN : {short}\nLot : {card}\nNIR : {unusual}");
    let mut model = Fixture(&[(short, "iban", 0.96), (card, "credit_card", 0.96)]);
    let report = detect(source.as_bytes(), &mut model).unwrap();
    assert!(report.entities.is_empty());
    assert_eq!(
        report
            .identifier_reviews()
            .iter()
            .map(|e| {
                let span = e.span();
                (e.category(), &source[span.start..span.end])
            })
            .collect::<Vec<_>>(),
        [
            (Category::Iban, short),
            (Category::CreditCard, card),
            (Category::Nir, unusual),
        ]
    );
}

#[test]
fn international_ibans_need_matching_registry_shapes_not_just_mod97() {
    // All values have valid mod-97 check digits, but the second Germany-like
    // reference has the wrong length and XZ is not a supported country.
    let supported = "DE09000000000000000001";
    let longer = "DE4600000000000000000111";
    let unknown = "XZ57000000000000000001";
    let source = format!("{supported}. {longer}. {unknown}. Référence : VIR-{supported}.");
    let mut model = Fixture(&[
        (supported, "iban", 0.96),
        (longer, "iban", 0.96),
        (unknown, "iban", 0.96),
    ]);
    let mut report = detect(source.as_bytes(), &mut model).unwrap();
    assert_eq!(
        spans(&source, &report),
        [(Category::Iban, supported.to_owned())]
    );
    assert_eq!(
        report
            .identifier_reviews()
            .iter()
            .map(|e| {
                let span = e.span();
                &source[span.start..span.end]
            })
            .collect::<Vec<_>>(),
        [longer, unknown]
    );
    report.resolve_identifier_reviews(&[false, false]).unwrap();
    let mut active = session(82);
    let result = active.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.starts_with(supported));
    assert!(output.contains(&format!("VIR-{supported}")));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn checksum_invalid_supported_foreign_iban_keeps_review_without_guessing() {
    let bad = "DE00 0000 0000 0000 0000 01";
    let text = format!("IBAN : {bad}");
    let report = detect(text.as_bytes(), &mut Fixture(&[])).unwrap();
    assert!(report.entities.is_empty());
    let [pending] = report.identifier_reviews() else {
        panic!("expected review")
    };
    assert_eq!(pending.category(), Category::Iban);
    assert_eq!(&text[pending.span().start..pending.span().end], bad);
}

#[test]
fn explicit_passport_fields_mask_a_bounded_shape_without_touching_references() {
    let source = concat!(
        "Numéro de passeport étranger : ZQ0000007\n",
        "Numéro de passeport présenté : 05ZX00008\n",
        "Référence de facture : ZQ0000009\n",
        "Numéro de passeport ou référence : ZQ0000010\n",
        "Numéro de passeport : ZQ0000011-P\n"
    );
    let report = detect(source.as_bytes(), &mut Fixture(&[])).unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(
        spans(source, &report),
        [
            (Category::Passport, "ZQ0000007".to_owned()),
            (Category::Passport, "05ZX00008".to_owned()),
        ]
    );
    let result = session(83).rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.contains("ZQ0000007"));
    assert!(output.contains("Référence de facture : ZQ0000009"));
    assert!(output.contains("Numéro de passeport ou référence : ZQ0000010"));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn replacement_ranges_track_bom_free_unicode_and_repeated_values() {
    let source = "Réf. 📎 : a@fictif.invalid\r\nÀ : b@fictif.invalid ; a@fictif.invalid\nFin.";
    let original = [b"\xef\xbb\xbf".as_slice(), source.as_bytes()].concat();
    let result = process(&original, &mut Fixture(&[]), &mut session(42)).unwrap();
    let output_with_bom = std::str::from_utf8(&result.bytes).unwrap();
    let output = output_with_bom.strip_prefix('\u{feff}').unwrap();
    let ranges = result.replacement_spans();
    assert_eq!(ranges.len(), result.substitution_count);
    assert_eq!(ranges.len(), 3);

    let mut previous_source = 0;
    let mut previous_output = 0;
    let mut aliases = Vec::new();
    for (range, original_address) in
        ranges
            .iter()
            .zip(["a@fictif.invalid", "b@fictif.invalid", "a@fictif.invalid"])
    {
        assert_eq!(
            source.get(previous_source..range.source.start).unwrap(),
            output.get(previous_output..range.output.start).unwrap(),
        );
        assert_eq!(
            source.get(range.source.start..range.source.end),
            Some(original_address),
        );
        let alias = output.get(range.output.start..range.output.end).unwrap();
        assert_ne!(alias, original_address);
        aliases.push(alias);
        previous_source = range.source.end;
        previous_output = range.output.end;
    }
    assert_eq!(source[previous_source..], output[previous_output..]);
    assert_eq!(aliases[0], aliases[2]);
    assert_ne!(aliases[0], aliases[1]);
    assert!(ranges.iter().any(
        |range| range.source.end - range.source.start != range.output.end - range.output.start
    ));
    assert_eq!(
        result.restore(output_with_bom).plain_text.as_bytes(),
        original
    );
}

#[test]
fn unchanged_text_has_no_replacement_ranges() {
    let source = "Texte neutre. 📎";
    let result = process(source.as_bytes(), &mut Fixture(&[]), &mut session(42)).unwrap();
    assert!(result.replacement_spans().is_empty());
    assert_eq!(result.bytes, source.as_bytes());
}

#[test]
fn explicit_domiciliation_protects_a_named_numbered_site_without_eating_charges() {
    let reference = "Aubeclaire 37";
    let original = format!(
        "La personne est domiciliée au {reference}, [Commune fictive].\n\
         Elle est domiciliée au Cabinet 129,00 € pour le calcul des frais.\n"
    );
    let mut model = Fixture(&[]);
    let report = detect(original.as_bytes(), &mut model).unwrap();
    assert_eq!(
        spans(&original, &report),
        [(Category::Address, reference.to_owned())]
    );
    let mut active = session(24);
    let artifact = active.rewrite(original.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&artifact.bytes).unwrap();
    assert!(!output.contains(reference));
    assert!(output.contains("Cabinet 129,00 €"));
    assert_eq!(artifact.restore(output).plain_text, original);
}

fn ocr_nir_hint(
    source: &str,
    label: &str,
    value: &str,
    end_proven: bool,
) -> anonym_core::txt::OcrNirField {
    let span = |surface: &str| {
        let start = source.find(surface).expect("fixture surface");
        ByteSpan {
            start,
            end: start + surface.len(),
        }
    };
    anonym_core::txt::OcrNirField {
        label: Some(span(label)),
        value: span(value),
        page: ByteSpan {
            start: 0,
            end: source.len(),
        },
        end_proven,
    }
}

#[test]
fn ocr_nir_isolated_value_can_use_spatial_label_and_still_round_trip() {
    let body = "1000300000789";
    let key = 97 - body.parse::<u64>().unwrap() % 97;
    let value = format!("{body}{key:02}");
    let text =
        format!("Bulletin de salaire\nS.S.：\nIdentifiant voisin : 14012\n{value}\n4 200,50 €");
    let mut active = session(109);
    let mut model = Fixture(&[]);
    // A number with a right key is hidden wherever it stands.
    let report = active.detect(text.as_bytes(), &mut model).unwrap();
    assert_eq!(spans(&text, &report), [(Category::Nir, value.clone())]);
    let hint = ocr_nir_hint(&text, "S.S.：", &value, true);
    let report = active
        .detect_ocr_nir(text.as_bytes(), &mut model, &[hint])
        .unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(spans(&text, &report), [(Category::Nir, value.clone())]);
    let result = active.rewrite(text.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.contains(&value));
    assert!(output.contains("Identifiant voisin : 14012"));
    assert!(output.contains("4 200,50 €"));
    assert_eq!(result.restore(output).plain_text, text);
}

#[test]
fn ocr_nir_unproven_end_blocks_export_pending_exact_choice() {
    for (value, proven, neighbor) in [
        ("2 90 01 75 000 100 00", false, " 98765"),
        ("2 90 01 75 000 100 00", true, ""),
    ] {
        let text =
            format!("Bulletin de paie\nSS : décalage\n{value}{neighbor}\nSalaire brut : 24,50 €");
        let mut active = session(109);
        let mut model = Fixture(&[]);
        let hint = ocr_nir_hint(&text, "SS :", value, proven);
        let detection = || {
            active
                .detect_ocr_nir(text.as_bytes(), &mut Fixture(&[]), &[hint])
                .unwrap()
        };
        let report = detection();
        let mut review = detection();
        let [pending] = review.identifier_reviews() else {
            panic!("expected an exact pending span")
        };
        assert_eq!(pending.span(), hint.value);
        assert!(spans(&text, &review).is_empty());
        assert!(matches!(
            active.rewrite(text.as_bytes(), report),
            Err(TxtError::ReviewRequired)
        ));
        review.resolve_identifier_reviews(&[true]).unwrap();
        let result = active.rewrite(text.as_bytes(), review).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert!(!output.contains(value));
        assert!(output.contains(&format!("{neighbor}\n")));
        assert!(output.contains("24,50 €"));
        assert_eq!(result.restore(output).plain_text, text);
        // Without the hint, the wrong key is asked whatever follows.
        assert_eq!(
            active
                .detect(text.as_bytes(), &mut model)
                .unwrap()
                .identifier_reviews()
                .len(),
            1
        );
    }
}

#[test]
fn a_right_key_followed_by_other_digits_is_hidden() {
    let body = "1000300000789";
    let key = 97 - body.parse::<u64>().unwrap() % 97;
    let valid = format!("{body}{key:02}");
    let text = format!("Bulletin de paie\nSS : décalage\n{valid} 98765\n");
    let report = session(109)
        .detect(text.as_bytes(), &mut Fixture(&[]))
        .unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(spans(&text, &report), [(Category::Nir, valid)]);
}

#[test]
fn ocr_nir_rejects_token_substrings_amounts_wrong_page_and_competing_account() {
    let value = "2 90 01 75 000 100 00";
    // The hint refuses all of these; the key alone still asks, except where
    // the digits are part of a longer number, an amount or an account.
    let cases = [
        (format!("Bulletin de paie\nSS : {value}9"), 0),
        (format!("Bulletin de paie\nSS : {value},50"), 0),
        (format!("Bulletin de paie\nSS : {value} €"), 1),
        (format!("Bulletin de paie\nSS : {value}/002"), 1),
        (format!("Bulletin de paie\nDossier SS : {value}\n"), 1),
        (format!("Bulletin de paie\nSS : \nMontant : {value}\n"), 1),
        (format!("Facture\nSS : {value}\n"), 1),
        (
            format!("Bulletin de paie\nIBAN : FR00 0000 {value}\nSS :"),
            1,
        ),
    ];
    for (text, asked) in cases {
        let hint = ocr_nir_hint(&text, "SS :", value, true);
        let report = session(119)
            .detect_ocr_nir(text.as_bytes(), &mut Fixture(&[]), &[hint])
            .unwrap();
        let nir = |x: &&anonym_core::txt::Detection| x.category() == Category::Nir;
        assert_eq!(report.entities.iter().filter(nir).count(), 0, "{text}");
        assert_eq!(
            report.identifier_reviews().iter().filter(nir).count(),
            asked,
            "{text}"
        );
    }

    let text = format!("Bulletin de paie\n\nSS : autre colonne\n{value}");
    let mut hint = ocr_nir_hint(&text, "SS :", value, true);
    hint.page.start = hint.label.unwrap().start;
    let report = session(119)
        .detect_ocr_nir(text.as_bytes(), &mut Fixture(&[]), &[hint])
        .unwrap();
    // Alone on its line, the number is asked whatever the label beside says.
    assert!(report.entities.is_empty() && report.identifier_reviews().len() == 1);
}

#[test]
fn ocr_nir_hint_does_not_downgrade_existing_exact_rule() {
    let value = "2 90 01 75 000 100 00";
    let text = format!("Bulletin de paie\nSS : {value}\n24,50 €");
    let hint = ocr_nir_hint(&text, "SS :", value, false);
    let active = session(119);
    let report = active
        .detect_ocr_nir(text.as_bytes(), &mut Fixture(&[]), &[hint])
        .unwrap();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(spans(&text, &report), [(Category::Nir, value.to_owned())]);
}

#[test]
fn ocr_nir_without_label_requires_independent_payroll_markers_and_never_automasks() {
    let body = "1000300000789";
    let key = 97 - body.parse::<u64>().unwrap() % 97;
    let valid = format!("{body}{key:02}");
    let invalid = format!("{body}00");
    let payroll = "Bulletin de salaire\nCotisations sociales\nNet à payer";
    for (context, prefix, value, suffix, end_proven, _) in [
        (payroll, "", valid.as_str(), " 14452", false, true),
        (payroll, "", valid.as_str(), " 14452", true, false),
        (payroll, "", invalid.as_str(), " 14452", false, false),
        (payroll, "", valid.as_str(), "", false, false),
        (payroll, "", valid.as_str(), ",50", false, false),
        (payroll, "", valid.as_str(), " €", false, false),
        (
            payroll,
            "IBAN : FR00 ",
            valid.as_str(),
            " 14452",
            false,
            false,
        ),
        (
            payroll,
            "Montant : ",
            valid.as_str(),
            " 14452",
            false,
            false,
        ),
        (
            "Bulletin de salaire",
            "",
            valid.as_str(),
            " 14452",
            false,
            false,
        ),
        (
            "Bulletin de salaire\nCotisations",
            "",
            valid.as_str(),
            " 14452",
            false,
            false,
        ),
        (
            "Cotisations\nNet à payer",
            "",
            valid.as_str(),
            " 14452",
            false,
            false,
        ),
    ] {
        let text = format!("{context}\n{prefix}{value}{suffix}\n");
        let start = text.find(value).unwrap();
        let hint = anonym_core::txt::OcrNirField {
            label: None,
            page: ByteSpan {
                start: 0,
                end: text.len(),
            },
            value: ByteSpan {
                start,
                end: start + value.len(),
            },
            end_proven,
        };
        let report = session(119)
            .detect_ocr_nir(text.as_bytes(), &mut Fixture(&[]), &[hint])
            .unwrap();
        // The hint never hides by itself: the key does, unless the digits are
        // those of an amount.
        let own = !suffix.starts_with(',');
        let nir = |e: &&anonym_core::txt::Detection| e.category() == Category::Nir;
        assert_eq!(
            report.entities.iter().filter(nir).count(),
            usize::from(own && value == valid),
            "{context:?} {prefix:?} {suffix:?}",
        );
        assert_eq!(
            report
                .identifier_reviews()
                .iter()
                .filter(nir)
                .map(|e| e.span())
                .collect::<Vec<_>>(),
            if own && value != valid {
                vec![hint.value]
            } else {
                vec![]
            },
            "{context:?} {prefix:?} {suffix:?}",
        );
    }
}

#[test]
fn a_right_key_needs_no_corroboration_farther_down_the_page() {
    let body = "1000300000789";
    let key = 97 - body.parse::<u64>().unwrap() % 97;
    let valid = format!("{body}{key:02}");
    let header = format!("Bulletin de salaire\n{valid} 14452\n");
    let distant = format!("{}\nCotisations sociales\nNet à payer\n", "x".repeat(1500));
    let text = format!("{header}{distant}");
    let start = header.find(&valid).unwrap();
    let value = ByteSpan {
        start,
        end: start + valid.len(),
    };
    // The right key decides by itself, whatever the page of the hint.
    for page_end in [header.len(), text.len()] {
        let hint = anonym_core::txt::OcrNirField {
            label: None,
            page: ByteSpan {
                start: 0,
                end: page_end,
            },
            value,
            end_proven: false,
        };
        let report = session(119)
            .detect_ocr_nir(text.as_bytes(), &mut Fixture(&[]), &[hint])
            .unwrap();
        assert!(report.identifier_reviews().is_empty());
        assert_eq!(spans(&text, &report), [(Category::Nir, valid.clone())]);
    }
}

#[test]
fn manually_suggested_organization_aliases_use_the_pool_and_avoid_used_roots() {
    let source = "Référence de qualification FIC-0427.";
    let start = source.find("FIC-0427").unwrap();
    let span = ByteSpan {
        start,
        end: start + "FIC-0427".len(),
    };
    let active = session(32);
    let report = active.detect(source.as_bytes(), &mut Fixture(&[])).unwrap();
    let first = active
        .suggest_review_alias(
            source.as_bytes(),
            &report,
            span,
            Category::Organization,
            &[],
        )
        .unwrap();
    let second = active
        .suggest_review_alias(
            source.as_bytes(),
            &report,
            span,
            Category::Organization,
            std::slice::from_ref(&first.rendered),
        )
        .unwrap();
    let (first_root, _) = first
        .alias
        .split_once(' ')
        .expect("organization base of two words");
    let (second_root, _) = second
        .alias
        .split_once(' ')
        .expect("organization base of two words");
    assert_ne!(first_root, second_root);
}
