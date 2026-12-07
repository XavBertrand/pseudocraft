use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, TxtSession},
};

struct NoModel;

impl InferenceEngine for NoModel {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(Vec::new())
    }
}

#[test]
fn explicit_school_fields_replace_complete_spans_and_restore_without_model() {
    let source = include_str!("fixtures/school_fields.txt");
    let mut session = TxtSession::with_seed([42; 32]);
    let report = session.detect(source.as_bytes(), &mut NoModel).unwrap();
    let observed: Vec<_> = report
        .entities
        .iter()
        .map(|entity| {
            let span = entity.span();
            (&source[span.start..span.end], entity.category())
        })
        .collect();
    use Category::*;
    assert_eq!(
        observed,
        [
            ("Collège fictif des Ormes Azurés", Organization),
            ("Maëlle Valdombre", Person),
            ("38 rue des Fougères Bleues 99000 val-des-nuages", Address),
            ("SCOL-0000472-X", StudentId),
            ("2014-09-10", Date),
            ("Céliane Auberoche", Person),
            ("maëlle", Person),
            ("Auberoche", Person),
            ("VALDOMBRE Maëlle", Person),
        ]
    );
    assert!(report.identifier_reviews().is_empty());
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    let value = |row: usize| {
        output
            .lines()
            .nth(row)
            .unwrap()
            .split_once(" : ")
            .unwrap()
            .1
    };
    assert!(value(3).starts_with("ID-ELEVE-FICTIF-"));
    assert_eq!(
        value(4).split('-').map(str::len).collect::<Vec<_>>(),
        [4, 2, 2]
    );
    assert_eq!(
        value(8).to_lowercase(),
        value(1).split_whitespace().next().unwrap().to_lowercase()
    );
    assert_eq!(value(9), value(5).split_whitespace().next_back().unwrap());
    assert_eq!(value(6), "6C");
    assert_eq!(value(10), "SCOL-0000473-X");
    let ref_name: Vec<_> = value(1).split_whitespace().collect();
    assert_eq!(
        value(12).to_lowercase(),
        format!("{} {}", ref_name[1], ref_name[0]).to_lowercase()
    );
    assert_eq!(result.restore(&output).plain_text, source);
}

#[test]
fn ambiguous_same_role_and_nonfields_do_not_create_silent_aliases() {
    let source = concat!(
        "Élève : Maëlle Valdombre\n",
        "Élève : Maëlle Bordefleur\n",
        "Élève : Maëlle\n",
        "Établissement : Non renseigné\n",
        "Professeur principal : Non Renseigné\n",
        "Identifiant : NON-CIBLE-345\n",
        "Date de naissance : 2014-02-29\n",
        "Prix : 900 €\n",
    );
    let session = TxtSession::with_seed([43; 32]);
    let report = session.detect(source.as_bytes(), &mut NoModel).unwrap();
    assert_eq!(report.entities.len(), 2);
    assert_eq!(report.identifier_reviews().len(), 1);
    let span = report.identifier_reviews()[0].span();
    assert_eq!(&source[span.start..span.end], "Maëlle");
}

#[test]
fn explicit_ine_table_does_not_consume_adjacent_cells() {
    let source = concat!(
        "Nom complet\tINE\tStatut\r\n",
        "Éva Auberoche\t000000000ZZ\tActif\r\n",
        "Cadre général\t12345\r\n",
        "Hors tableau\tAX12\tLibellé à préserver\r\n",
    );
    let mut session = TxtSession::with_seed([44; 32]);
    let report = session.detect(source.as_bytes(), &mut NoModel).unwrap();
    assert_eq!(report.entities.len(), 2);
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert!(!output.contains("000000000ZZ"));
    assert!(output.starts_with("Nom complet\tINE\tStatut\r\n"));
    assert!(output.ends_with(
        "\tActif\r\nCadre général\t12345\r\nHors tableau\tAX12\tLibellé à préserver\r\n"
    ));
    assert_eq!(result.restore(&output).plain_text, source);
}

#[test]
fn ocr_school_report_redacts_unlabelled_id_and_noisy_address_with_exact_restoration() {
    let source = concat!(
        "Collège fictif\n",
        "47 avenue des Vents Bleus\n",
        " erré99000 VALDORÉ Cedex\n",
        "Bulletin scolaire\n",
        "Cycle 3\n",
        "BORDENEUVE Soline (6C)\n",
        "000000137ZZ\n",
        "née le 21/08/2014\n",
        "Commande : 000000501ZZ\n",
    );
    let mut session = TxtSession::with_seed([45; 32]);
    let report = session.detect(source.as_bytes(), &mut NoModel).unwrap();
    let classified = |kind, value| {
        report.entities.iter().any(|e| {
            let span = e.span();
            e.category() == kind && &source[span.start..span.end] == value
        })
    };
    assert!(classified(Category::StudentId, "000000137ZZ"));
    assert!(classified(
        Category::Address,
        "47 avenue des Vents Bleus\n erré99000 VALDORÉ Cedex"
    ));
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert!(!output.contains("000000137ZZ"));
    assert!(!output.contains("avenue des Vents Bleus"));
    assert!(output.contains("Commande : 000000501ZZ"));
    assert_eq!(result.restore(&output).plain_text, source);
}

#[test]
fn serial_number_and_corrupted_text_without_school_context_are_not_classified() {
    let source = concat!(
        "47 avenue des Vents Bleus\n",
        " erré99000 VALDORÉ Cedex\n",
        "BORDENEUVE Soline (6C)\n",
        "000000137ZZ\n",
        "née le 21/08/2014\n",
    );
    let session = TxtSession::with_seed([46; 32]);
    let report = session.detect(source.as_bytes(), &mut NoModel).unwrap();
    assert!(
        !report
            .entities
            .iter()
            .any(|e| { matches!(e.category(), Category::StudentId | Category::Address) })
    );
}

const STUDENT_REPORT: &str = concat!(
    "Livret scolaire\n",
    "Année scolaire 2022 / 2023\n",
    "BORDENEUVE Soline (6C)\n",
    "000000137ZZ\n",
    "née le 21/08/2014\n",
    "Suivi des acquis scolaires de l’élève\n",
    "Travail de qualité. Soline participe en classe.\n",
    "Soline obtient de bons résultats.\n",
    "Toujours attentive en cours, Soline\nfournit un travail sérieux.\n",
    "Vie scolaire\n",
);

#[test]
fn student_first_name_model_hit_does_not_create_a_second_person() {
    let source = STUDENT_REPORT;
    let mut session = TxtSession::with_seed([48; 32]);
    // Simulate the model returning just the ambiguous first name in
    // commentary, not the longer evidence phrase used to locate it.
    struct Short;
    impl InferenceEngine for Short {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let start = input.text.find("Soline participe").unwrap();
            Ok(vec![EntitySpan {
                start,
                end: start + "Soline".len(),
                score: 0.97,
                label: "person".into(),
            }])
        }
    }
    let mut report = session.detect(source.as_bytes(), &mut Short).unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 0);
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    let names = result
        .replacement_spans()
        .iter()
        .filter_map(|s| {
            let v = &source[s.source.start..s.source.end];
            matches!(v, "BORDENEUVE Soline" | "Soline")
                .then(|| &output[s.output.start..s.output.end])
        })
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 4);
    let first = names[0].split_whitespace().next().unwrap();
    assert_eq!(&names[1..], &[first, first, first]);
    assert!(!output.contains("Soline"));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn an_independent_same_given_name_preserves_the_review() {
    let source = format!("{STUDENT_REPORT}Correspondance : Soline Hautefeuille confirme.\n");
    struct Two;
    impl InferenceEngine for Two {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let start = input.text.find("Soline participe").unwrap();
            let other = input.text.find("Soline Hautefeuille").unwrap();
            Ok([(start, "Soline"), (other, "Soline Hautefeuille")]
                .into_iter()
                .map(|(start, name)| EntitySpan {
                    start,
                    end: start + name.len(),
                    score: 0.98,
                    label: "person".into(),
                })
                .collect())
        }
    }
    let session = TxtSession::with_seed([49; 32]);
    let report = session.detect(source.as_bytes(), &mut Two).unwrap();
    assert!(report.identifier_reviews().iter().any(|e| {
        let span = e.span();
        &source[span.start..span.end] == "Soline"
    }));
}

#[test]
fn school_address_with_noisy_prefatory_lines_stays_masked() {
    let source = format!(
        "32 avenue des Buis\n faux99000 VALDORÉ Cedex\n{}{}",
        "Débris OCR\n".repeat(12),
        STUDENT_REPORT
    );
    let mut session = TxtSession::with_seed([50; 32]);
    let report = session.detect(source.as_bytes(), &mut NoModel).unwrap();
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.contains("avenue des Buis"));
    assert!(!output.contains("99000 VALDORÉ"));
    assert_eq!(result.restore(output).plain_text, source);
}
