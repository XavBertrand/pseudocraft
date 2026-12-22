//! End to end on invented documents: what the names route replaces, keeps and
//! asks besides names, and that the export restores exactly.
use super::{ValueKind, inspect_names, prepare_export};
use crate::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{DetectionReport, ReviewDecision, TxtSession},
};
use sha2::{Digest, Sha256};

/// `rows` are invented model observations: a written value and its label.
fn inspected(session: &TxtSession, text: &str, rows: &[(&str, &str)]) -> DetectionReport {
    let chars = |at: usize| text[..at].chars().count();
    let mut observed: Vec<_> = rows
        .iter()
        .map(|&(value, label)| {
            let start = text.find(value).expect("observed value");
            let end = start + value.len();
            serde_json::json!({"label": label, "utf8": [start, end],
                "chars": [chars(start), chars(end)], "score": 0.9})
        })
        .collect();
    observed.sort_by_key(|r| r["utf8"][0].as_u64());
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": observed.len(),
        "rows": observed,
    }))
    .unwrap();
    replay_c11_hybrid_before_s2(text.as_bytes(), &archive, session, &[]).unwrap()
}

struct Exported {
    output: String,
    questions: usize,
}

/// Exports with every question masked, then checks the exact restoration.
fn export(session: &mut TxtSession, text: &str, rows: &[(&str, &str)]) -> Exported {
    let report = inspected(session, text, rows);
    let input = text.as_bytes();
    let plan = inspect_names(input, &report, &[]).unwrap();
    assert!(plan.pending.is_empty(), "a name question in {text}");
    let (standard, _) = super::inspect_standard_review(session, input, &report, &[]).unwrap();
    let answers = vec![ReviewDecision::Automatic; standard.identifier_reviews().len()];
    let ready = prepare_export(session, input, &report, &[], &answers).unwrap();
    let result = session.rewrite(input, ready).unwrap();
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert_eq!(session.restore(&output).plain_text, text, "{output}");
    Exported {
        output,
        questions: standard.identifier_reviews().len(),
    }
}

fn session() -> TxtSession {
    TxtSession::with_seed([7; 32])
}

fn gone(output: &str, values: &[&str]) {
    for value in values {
        assert!(!output.contains(value), "{value} remains in {output}");
    }
}

fn kept(output: &str, values: &[&str]) {
    for value in values {
        assert!(output.contains(value), "{value} is missing from {output}");
    }
}

#[test]
fn a_birth_date_is_replaced_in_every_writing_and_keeps_its_year() {
    let text = "Né le 12/04/2012 à Nantes (44). Le 12 avril 2012 reste cité. \
                Audience du 14/05/2012. Puis le 12/04/12.\n";
    let out = export(
        &mut session(),
        text,
        &[("12/04/2012", "date_of_birth"), ("14/05/2012", "date")],
    );
    gone(&out.output, &["12/04/2012", "12 avril 2012", "12/04/12", "Nantes", "(44)"]);
    kept(&out.output, &["Audience du 14/05/2012", "Né le ", "/2012"]);
    assert_eq!(out.questions, 0, "{}", out.output);
}

#[test]
fn a_birth_marker_stops_at_the_end_of_its_sentence() {
    let text = "Né à Brest. Il signe le 12 mai 2023.\n";
    kept(&export(&mut session(), text, &[]).output, &["Il signe le 12 mai 2023."]);
}

#[test]
fn a_leap_day_stays_in_its_year_and_an_incomplete_birth_date_is_asked() {
    let out = export(&mut session(), "Née le 29 février 2012.\n", &[]);
    gone(&out.output, &["29 février"]);
    kept(&out.output, &[" 2012."]);
    for text in ["Il est né en 2012.\n", "Date de naissance : 12/04/12.\n"] {
        let session = session();
        let report = inspected(&session, text, &[]);
        let (standard, _) =
            super::inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
        assert_eq!(standard.identifier_reviews().len(), 1, "{text}");
    }
}

#[test]
fn an_address_is_replaced_part_by_part_and_its_town_everywhere() {
    for text in [
        "Demeurant 12 rue des Lilas 29200 BREST et non ailleurs. Brest le confirme.\n",
        "Demeurant 12 rue des Lilas, 29200 Brest. Brest le confirme.\n",
        "Demeurant 3 bis Quai Ledru\n29200 Brest\nBrest le confirme.\n",
    ] {
        let out = export(&mut session(), text, &[]);
        gone(&out.output, &["Lilas", "Ledru", "29200", "Brest", "BREST"]);
        kept(&out.output, &["Demeurant ", " le confirme."]);
        assert_eq!(out.questions, 0, "{}", out.output);
    }
}

#[test]
fn a_town_keeps_one_pseudonym_across_its_writings_and_the_seats() {
    let text = "Domicilié à Saint-Brieuc. Tribunal judiciaire de Saint-Brieuc, barreau de \
                St Brieuc. Fait à SAINT-BRIEUC.\n";
    let mut session = session();
    let out = export(&mut session, text, &[]);
    gone(&out.output, &["Brieuc", "BRIEUC"]);
    kept(&out.output, &["Tribunal judiciaire de ", "barreau de ", "St "]);
    let report = inspected(&session, text, &[]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    assert!(plan.values.iter().all(|v| v.kind == ValueKind::Place && v.key == "saint brieuc"));
    assert_eq!(plan.values.len(), 4);
    // A second document of the case keeps the same replacements.
    assert_eq!(export(&mut session, text, &[]).output, out.output);
    let restored = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(restored.restore(&out.output).plain_text, text);
}

#[test]
fn a_word_which_is_also_a_town_stays_itself_without_proof() {
    let text = "Deux tours de table. Ce qui a du sens. Il voit dans ce lens.\n";
    assert_eq!(export(&mut session(), text, &[]).output, text);
}

#[test]
fn a_person_named_like_a_town_keeps_the_name_pseudonym() {
    let text = "Mme Alice Brest signe. Demeurant à Nantes.\n";
    let session = session();
    let report = inspected(&session, text, &[("Alice Brest", "full_name")]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    let values: Vec<_> = plan.values.iter().map(|v| v.key.as_str()).collect();
    assert_eq!(values, ["nantes"]);
    assert!(plan.keys.iter().any(|k| k.key == "brest"));
}

#[test]
fn a_case_number_reads_the_same_whatever_its_separator() {
    let text = "Dossier RG 23/04567 ouvert. Voir 23.04567 et 3/4 du total, le 12/05.\n";
    let out = export(&mut session(), text, &[]);
    gone(&out.output, &["23/04567", "23.04567"]);
    kept(&out.output, &["3/4 du total", "le 12/05."]);
    let number = out.output.split("RG ").nth(1).unwrap().split(' ').next().unwrap();
    kept(&out.output, &[&number.replace('/', ".")]);
}

#[test]
fn a_known_case_number_is_read_even_after_another_heading() {
    let text = "Dossier RG 23/04567 ouvert. Référence dossier. : 23/04567.\n";
    let session = session();
    let report = inspected(&session, text, &[]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    assert_eq!(plan.values.len(), 2, "{:?}", plan.values);
}

#[test]
fn a_suffixed_case_number_keeps_the_pseudonym_of_its_number() {
    let text = "Dossier RG 23/04567 ouvert. Vu : 23/04567/ZQX.\n";
    let out = export(&mut session(), text, &[]).output;
    let number = out.split("RG ").nth(1).unwrap().split(' ').next().unwrap();
    kept(&out, &[&format!("Vu : {number}/")]);
    gone(&out, &["04567", "ZQX"]);
}

#[test]
fn ordinary_model_rows_stay_in_clear_and_an_identifier_stays_protected() {
    let text = "Le père envoie un sms et un mail du 4 août avant noël. Appeler le 119. \
                Écrire à pere.zorvil@exemple.invalid.\n";
    let out = export(
        &mut session(),
        text,
        &[
            ("père", "username"),
            ("sms", "secret"),
            ("mail du 4 août", "date"),
            ("noël", "sensitive_date"),
            ("119", "phone_number"),
            ("pere.zorvil@exemple.invalid", "email"),
        ],
    );
    kept(&out.output, &["Le père envoie un sms et un mail du 4 août avant noël.", "le 119."]);
    gone(&out.output, &["pere.zorvil@exemple.invalid"]);
    assert_eq!(out.questions, 0, "{}", out.output);
}

#[test]
fn an_organization_keeps_its_type_word_and_one_pseudonym() {
    let text = "Inscrit au lycée Zarvil. La SELARL BQ-ZT plaide, son assurance VORTAL aussi. \
                L'association Lueur Xamir aide. Zarvil, BQ-ZT, VORTAL et Lueur Xamir répondent. \
                La CAF et la CPAM aussi. Un lycée militaire et la société en difficulté.\n";
    let mut session = session();
    let out = export(&mut session, text, &[]);
    gone(&out.output, &["Zarvil", "BQ-ZT", "VORTAL", "Lueur", "Xamir"]);
    kept(
        &out.output,
        &[
            "Inscrit au lycée ",
            "La SELARL ",
            "son assurance ",
            "L'association ",
            "La CAF et la CPAM aussi. Un lycée militaire et la société en difficulté.",
        ],
    );
    assert_eq!(export(&mut session, text, &[]).output, out.output);
}

#[test]
fn a_person_and_a_town_inside_an_organization_keep_their_own_pseudonym() {
    let text = "M. Xyzor Qorvex signe. Le cabinet Qorvex répond, la clinique Ostrel Brest aussi. \
                Il habite à Brest.\n";
    let session = session();
    let report = inspected(&session, text, &[("Xyzor Qorvex", "full_name")]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    let values: Vec<_> = plan
        .values
        .iter()
        .map(|v| (v.kind, v.key.as_str()))
        .collect();
    assert!(values.contains(&(ValueKind::Organization, "ostrel")), "{values:?}");
    assert_eq!(values.iter().filter(|v| v.0 == ValueKind::Place).count(), 2);
    assert!(!values.iter().any(|v| v.1.contains("qorvex")), "{values:?}");
}

#[test]
fn a_replaced_value_written_again_blocks_the_export() {
    let mut session = session();
    let text = "Demeurant à Brest. Brest confirme.\n";
    let report = inspected(&session, text, &[]);
    let mut ready = prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap();
    // Drop one replaced occurrence after sealing: nothing may be exported.
    ready.entities.pop();
    assert!(session.rewrite(text.as_bytes(), ready).is_err());
}

#[test]
fn an_unknown_proper_name_is_listed_as_a_possible_miss() {
    let text = "Zorvex propose une médiation familiale.\n";
    let session = session();
    let report = inspected(&session, text, &[]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    let listed: Vec<_> = plan
        .candidates
        .iter()
        .map(|c| &text[c.span.start..c.span.end])
        .collect();
    assert_eq!(listed, ["Zorvex"]);
}
