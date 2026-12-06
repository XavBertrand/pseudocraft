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
