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
    gone(
        &out.output,
        &["12/04/2012", "12 avril 2012", "12/04/12", "Nantes", "(44)"],
    );
    kept(&out.output, &["Audience du 14/05/2012", "Né le ", "/2012"]);
    assert_eq!(out.questions, 0, "{}", out.output);
}

#[test]
fn a_birth_marker_stops_at_the_end_of_its_sentence() {
    let text = "Né à Brest. Il signe le 12 mai 2023.\n";
    kept(
        &export(&mut session(), text, &[]).output,
        &["Il signe le 12 mai 2023."],
    );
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
    kept(
        &out.output,
        &["Tribunal judiciaire de ", "barreau de ", "St "],
    );
    let report = inspected(&session, text, &[]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    assert!(
        plan.values
            .iter()
            .all(|v| v.kind == ValueKind::Place && v.key == "saint brieuc")
    );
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
    let number = out
        .output
        .split("RG ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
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

/// A date near a birth is asked. Answering "replace" must succeed whatever its
/// writing: another date when it can be read, a neutral mask otherwise.
#[test]
fn an_asked_date_without_a_day_can_still_be_replaced() {
    for date in [
        "septembre 2020",
        "4 août",
        "3 sept. 2020",
        "12 fevrier 2020",
    ] {
        let text = format!(
            "Je soussignée Mme Zorvil, née le 7 février 1991 à Pau, déclare avoir travaillé au service depuis {date}.\n"
        );
        let out = export(&mut session(), &text, &[]);
        assert!(out.questions > 0, "{date}: {}", out.output);
        gone(&out.output, &[date]);
    }
}

/// A name glued to a number, as a reference writes it, is hidden and its
/// digits stay: the export succeeds and restores exactly.
#[test]
fn a_name_glued_to_a_number_is_replaced_and_the_export_succeeds() {
    let text = "M. Patrick Zorvil signe la pièce ZORVIL-0042, puis 12-Zorvil et Zorvil-B7.\n";
    let mut session = session();
    let out = export(&mut session, text, &[]);
    gone(&out.output, &["ZORVIL", "Zorvil"]);
    kept(&out.output, &["-0042", "12-", "-B7"]);
    let reloaded = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reloaded.restore(&out.output).plain_text, text);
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
    kept(
        &out.output,
        &[
            "Le père envoie un sms et un mail du 4 août avant noël.",
            "le 119.",
        ],
    );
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
    gone(
        &out.output,
        &["Zarvil", "BQ-ZT", "VORTAL", "Lueur", "Xamir"],
    );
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
    assert!(
        values.contains(&(ValueKind::Organization, "ostrel")),
        "{values:?}"
    );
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

// Review of 8d-1: every sentence below is invented.

#[test]
fn a_birth_date_as_documents_write_it_is_replaced() {
    for (text, date) in [
        ("Il est né le 4 aout 2007.\n", "4 aout"),
        ("Il est né le 4 fevrier 2007.\n", "4 fevrier"),
        ("Elle est née le mardi 4 mai 2007.\n", "4 mai"),
    ] {
        let out = export(&mut session(), text, &[]);
        gone(&out.output, &[date]);
        kept(&out.output, &[" 2007."]);
        assert_eq!(out.questions, 0, "{}", out.output);
    }
    let text = "Né le 4 aout 2007. Le 4 août 2007 reste noté.\n";
    gone(
        &export(&mut session(), text, &[]).output,
        &["4 aout", "4 août"],
    );
}

#[test]
fn a_birth_marker_before_something_unreadable_asks() {
    for text in [
        "Né le 4 brumaire 2007.\n",
        "Date de naissance : 4.2007\n",
        "Née le premier mai 2007.\n",
    ] {
        let session = session();
        let report = inspected(&session, text, &[]);
        let (standard, _) =
            super::inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
        assert_eq!(standard.identifier_reviews().len(), 1, "{text}");
    }
}

#[test]
fn a_date_which_is_no_birth_date_stays_as_written() {
    for text in [
        "Alice Daubrel, née Quermel, mariée le 12/06/2005.\n",
        "Le premier-né fêté le 9 avril 2018.\n",
        "Un litige né le 12 mars 2019 oppose les parties.\n",
        "La dette est née le 12 mars 2019.\n",
    ] {
        let session = session();
        let report = inspected(&session, text, &[]);
        let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
        assert!(plan.values.is_empty(), "{text}: {:?}", plan.values);
        let (standard, _) =
            super::inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
        assert!(
            !standard
                .identifier_reviews()
                .iter()
                .any(|d| { text[d.span().start..d.span().end].contains("20") }),
            "{text}"
        );
    }
    for text in [
        "Mme Alice Daubrel, née Vernet le 3 mars 1980.\n",
        "Né à Brest (29) le 3 mars 1980.\n",
        "Née au Havre, le 3 mars 1980.\n",
    ] {
        gone(&export(&mut session(), text, &[]).output, &["le 3 mars"]);
    }
    let kept_name = export(&mut session(), "Elle est née Vernet le 3 mars 1980.\n", &[]).output;
    kept(&kept_name, &["née ", " le "]);
}

#[test]
fn a_seat_or_a_preposition_admits_a_listed_place() {
    for (text, place) in [
        ("Suivi au CHU de Quimper.\n", "Quimper"),
        ("Vu à l'hôpital de Quimper.\n", "Quimper"),
        ("La clinique de Quimper répond.\n", "Quimper"),
        ("Scolarisé au lycée de Quimper.\n", "Quimper"),
        ("Inscrite à l'université de Quimper.\n", "Quimper"),
        ("Saisi, le rectorat de Bretagne répond.\n", "Bretagne"),
        ("Selon l'académie du Finistère, tout va.\n", "Finistère"),
        ("Il vit en Bretagne depuis peu.\n", "Bretagne"),
        ("Il vit en région Bretagne.\n", "Bretagne"),
        ("Il vit dans le Finistère.\n", "Finistère"),
        ("Il vit en Aquitaine désormais.\n", "Aquitaine"),
    ] {
        gone(&export(&mut session(), text, &[]).output, &[place]);
    }
}

#[test]
fn an_ampersand_department_reads_like_its_written_out_name() {
    for text in [
        "Il vit dans le Lot & Garonne.\n",
        "Il vit dans le Lot &\nGaronne.\n",
    ] {
        let session = session();
        let report = inspected(&session, text, &[]);
        let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
        let keys: Vec<_> = plan.values.iter().map(|v| v.key.as_str()).collect();
        assert_eq!(keys, ["lot et garonne"], "{text}");
        let (standard, _) =
            super::inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
        assert!(standard.identifier_reviews().is_empty(), "{text}");
    }
}

#[test]
fn a_street_cut_by_one_line_break_is_one_street() {
    let text = "Demeurant 8 Impasse\nOrvane 68000 COLMAR\n";
    let out = export(&mut session(), text, &[]);
    gone(&out.output, &["Orvane", "COLMAR"]);
    assert_eq!(out.questions, 0, "{}", out.output);
}

#[test]
fn a_capital_name_is_found_a_few_words_after_its_type() {
    for (text, name) in [
        ("Suivi au cabinet dentaire ORVANE depuis.\n", "ORVANE"),
        ("L'association multi sports ZEVRIA PLOMAK agit.\n", "ZEVRIA"),
    ] {
        gone(&export(&mut session(), text, &[]).output, &[name]);
    }
}

fn listed(text: &str) -> Vec<String> {
    let session = session();
    let report = inspected(&session, text, &[]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    plan.candidates
        .iter()
        .map(|c| text[c.span.start..c.span.end].to_owned())
        .collect()
}

#[test]
fn a_capital_word_inside_a_sentence_is_listed_even_when_common() {
    assert_eq!(listed("Il a rejoint PONT depuis peu.\n"), ["PONT"]);
    assert!(listed("JUGEMENT DU PONT\n").is_empty());
    assert!(listed("PONT\n").is_empty());
}

#[test]
fn an_admitted_organization_written_without_capital_is_not_lost() {
    let out = export(
        &mut session(),
        "Le programme Orvane aide. Le programme orvane continue.\n",
        &[],
    );
    gone(&out.output, &["Orvane", "orvane"]);
    assert!(
        listed("La société Orvane répond. Chez orvane aussi.\n").contains(&"orvane".to_owned())
    );
}

#[test]
fn an_ordinary_remainder_beside_a_name_stays_in_clear() {
    let text = "M. Varnel signe.\nMails Varnel attendus.\n";
    let out = export(&mut session(), text, &[("Mails Varnel", "username")]);
    kept(&out.output, &["Mails ", " attendus."]);
    let text = "M. Varnel signe.\nCompte 45127 Varnel ouvert.\n";
    let out = export(&mut session(), text, &[("45127 Varnel", "username")]);
    gone(&out.output, &["45127", "Varnel"]);
}

#[test]
fn an_ordinary_word_written_like_a_replaced_place_does_not_block_the_export() {
    let text = "Il vit dans la Somme. La somme de dix euros reste due.\n";
    let out = export(&mut session(), text, &[]).output;
    gone(&out, &["Somme"]);
    kept(&out, &["La somme de dix euros"]);
}

#[test]
fn common_forms_of_a_birth_marker_are_read() {
    for text in [
        "Né(e) le 3 mars 1981.\n",
        "né(e) le : 3 mars 1981.\n",
        "Naissance : le 3 mars 1981.\n",
        "Date et lieu de naissance : Quimper, le 3 mars 1981.\n",
        "DDN : 3 mars 1981.\n",
        "Née dans le Finistère le 3 mars 1981.\n",
        "Né à l'hôpital de Quimper le 3 mars 1981.\n",
    ] {
        gone(
            &export(&mut session(), text, &[]).output,
            &["le 3 mars", ": 3 mars"],
        );
    }
    let session = session();
    let report = inspected(&session, "Née le trois mars 1981.\n", &[]);
    let (standard, _) = super::inspect_standard_review(
        &session,
        "Née le trois mars 1981.\n".as_bytes(),
        &report,
        &[],
    )
    .unwrap();
    assert_eq!(standard.identifier_reviews().len(), 1);
}

#[test]
fn an_address_survives_line_breaks_and_abbreviated_titles() {
    for (text, hidden) in [
        ("Demeurant 12 rue des\nOrvane 68000 COLMAR.\n", "Orvane"),
        ("Demeurant 12 rue des Orvanes\n68000\nColmar.\n", "Colmar"),
        (
            "Domiciliée chez M. Varnel, 12 bis rue Haute à Quimper.\n",
            "Quimper",
        ),
    ] {
        gone(&export(&mut session(), text, &[]).output, &[hidden]);
    }
}

/// Questions, and replaced birth dates as written.
fn born(text: &str) -> (usize, Vec<String>) {
    let session = session();
    let report = inspected(&session, text, &[]);
    let (standard, _) =
        super::inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    let replaced = plan
        .values
        .iter()
        .filter(|v| v.kind == crate::txt::nominal_dictionary::ValueKind::BirthDate)
        .map(|v| text[v.span.start..v.span.end].to_owned())
        .collect();
    (standard.identifier_reviews().len(), replaced)
}

#[test]
fn a_date_after_a_birth_word_is_never_left_in_silence() {
    for text in [
        "Enfant né prématurément le 3 mars 1981.\n",
        "Il est né de cette union le 3 mars 1981.\n",
        "Elle est née de parents divorcés le 3 mars 1981.\n",
        "Elle est née sous X le 3 mars 1981.\n",
        "Il est né courant mars 1981.\n",
        "Il est né dans la nuit du 3 mars 1981.\n",
        "Il est venu au monde le 3 mars 1981.\n",
        "Il a vu le jour le 3 mars 1981.\n",
        "La naissance de Lou, le 3 mars 1981.\n",
        "Natif de Quimper, le 3 mars 1981.\n",
        "Son anniversaire tombe le 3 mars 1981.\n",
    ] {
        assert_eq!(born(text), (1, vec![]), "{text}");
    }
    let twice = "Née sous X le 3 mars 1981. Née sous X le 3 mars 1981.\n";
    let session = session();
    let report = inspected(&session, twice, &[]);
    let plan = inspect_names(twice.as_bytes(), &report, &[]).unwrap();
    assert_eq!(plan.value_questions, 1);
    let out = export(
        &mut self::session(),
        "Il a vu le jour le 3 mars 1981.\n",
        &[],
    );
    gone(&out.output, &["le 3 mars 1981"]);
}

#[test]
fn a_questioned_date_with_a_model_label_can_still_be_exported() {
    let out = export(
        &mut session(),
        "Il a vu le jour le 3 mars 1981.\n",
        &[("3 mars 1981", "date_of_birth")],
    );
    assert_eq!(out.questions, 1);
    gone(&out.output, &["le 3 mars 1981"]);
}

#[test]
fn another_verb_or_a_non_human_subject_sets_a_date_aside_unchanged() {
    for text in [
        "Alice Daubrel, née Quermel, mariée le 12/06/2005.\n",
        "Le premier-né fêté le 9 avril 2018.\n",
        "Un litige né le 12 mars 2019 oppose les parties.\n",
        "La dette est née le 12 mars 2019.\n",
        "Née à Quimper, elle travaille depuis 2019.\n",
        "Il est né à Quimper et a déménagé en 2019.\n",
    ] {
        assert_eq!(born(text), (0, vec![]), "{text}");
        let out = export(&mut session(), text, &[]).output;
        let date = text.trim_end().trim_end_matches('.');
        let date = &date[date.rfind("20").unwrap() - 6..];
        kept(&out, &[date]);
    }
}

#[test]
fn a_date_born_of_an_unknown_subject_is_asked_not_changed() {
    for text in [
        "Une association née à Quimper le 3 mars 2019.\n",
        "Le projet, une structure née le 3 mars 2019.\n",
        "Une relation née le 3 mars 2019.\n",
    ] {
        assert_eq!(born(text), (1, vec![]), "{text}");
    }
    for text in [
        "Lou Daubrel né le 3 mars 1981.\n",
        "Mme Rose, née le 3 mars 1981.\n",
        "Elle est née le 3 mars 1981.\n",
        "Son fils né le 3 mars 1981.\n",
        "L'enfant qui est né le 3 mars 1981.\n",
        "Le mineur (né le 3 mars 1981).\n",
        "- né le 3 mars 1981\n",
    ] {
        assert_eq!(born(text), (0, vec!["3 mars 1981".to_owned()]), "{text}");
    }
}

#[test]
fn abbreviated_short_and_spaced_birth_dates_are_replaced_when_unambiguous() {
    for (text, date) in [
        ("Né le 3 sept. 1981.\n", "3 sept. 1981"),
        ("Né le 3 janv 1981.\n", "3 janv 1981"),
        ("Né le 03 03 1981.\n", "03 03 1981"),
        ("Né le 3/3/81.\n", "3/3/81"),
    ] {
        assert_eq!(born(text), (0, vec![date.to_owned()]), "{text}");
        gone(&export(&mut session(), text, &[]).output, &[date]);
    }
    assert_eq!(born("Né le 3/3/12.\n"), (1, vec![]));
    assert_eq!(born("Né en mars 1981.\n"), (1, vec![]));
}

#[test]
fn abbreviated_ways_spaced_postcodes_and_residences_are_addresses() {
    for (text, hidden) in [
        (
            "Demeurant 12 r. des Peupliers 29000 Quimper.\n",
            "Peupliers",
        ),
        ("Demeurant 12 av. Varnel 29000 Quimper.\n", "Varnel"),
        (
            "Demeurant 12 ch. des Peupliers 29000 Quimper.\n",
            "Peupliers",
        ),
        (
            "Adresse : 12 ZA des Peupliers 29000 Quimper.\n",
            "Peupliers",
        ),
        ("Demeurant lieu-dit Kerzello 29000 Quimper.\n", "Kerzello"),
        ("Demeurant hameau de Kerzello, 29000 Quimper.\n", "Kerzello"),
        (
            "Résidence Les Peupliers, bât. B, 29000 Quimper.\n",
            "Peupliers",
        ),
        ("Demeurant 12 rue des Peupliers 29 000 Quimper.\n", "29 000"),
        ("Elle habite Quimper.\n", "Quimper"),
        ("Ils vivent à Quimper.\n", "Quimper"),
        ("Il réside à Quimper.\n", "Quimper"),
        ("Un appartement situé à Quimper.\n", "Quimper"),
    ] {
        gone(&export(&mut session(), text, &[]).output, &[hidden]);
    }
    for text in [
        "Selon l'article R. 142 du code, la demande suit.\n",
        "La résidence habituelle est fixée chez la mère.\n",
    ] {
        kept(
            &export(&mut session(), text, &[]).output,
            &[text.trim_end()],
        );
    }
}

#[test]
fn a_fictitious_name_never_repeats_the_real_one() {
    for name in [
        "Aulnes",
        "Brumes",
        "Cèdres",
        "Dunes",
        "Érables",
        "Fougères",
        "Genêts",
        "Hêtres",
        "Iris",
        "Jardins",
        "Lierres",
        "Mésanges",
        "Noyers",
        "Ormes",
        "Peupliers",
        "Saules",
        "Tilleuls",
    ] {
        let text = format!("Demeurant 12 rue des {name} 29000 Quimper.\n");
        gone(&export(&mut session(), &text, &[]).output, &[name]);
    }
    for name in ["Alvéane", "Morvane", "Tervigne", "Pervenche", "Sylvarène"] {
        let text = format!("La société {name} répond.\n");
        gone(&export(&mut session(), &text, &[]).output, &[name]);
    }
}

mod choices {
    use super::*;
    use crate::txt::nominal_dictionary::{ClearReason, Decision, NameDecision};
    use crate::txt::{ByteSpan, TxtError};

    type Choice = fn(ByteSpan) -> NameDecision;

    /// Export under value choices, each named by the text of an occurrence.
    pub(super) fn chosen(
        text: &str,
        seen: &[(&str, &str)],
        choices: &[(&str, Choice)],
    ) -> Result<String, TxtError> {
        let mut session = session();
        let report = inspected(&session, text, seen);
        let revision = inspect_names(text.as_bytes(), &report, &[])?.revision;
        let decisions: Vec<_> = choices
            .iter()
            .map(|(written, name)| {
                let start = text.find(written).unwrap();
                Decision {
                    revision,
                    name: name(ByteSpan {
                        start,
                        end: start + written.len(),
                    }),
                }
            })
            .collect();
        let (standard, _) =
            super::super::inspect_standard_review(&session, text.as_bytes(), &report, &decisions)?;
        let answers = vec![ReviewDecision::Substitute; standard.identifier_reviews().len()];
        let ready = prepare_export(&session, text.as_bytes(), &report, &decisions, &answers)?;
        let output = session.rewrite(text.as_bytes(), ready)?.bytes;
        let output = String::from_utf8(output).unwrap();
        assert_eq!(session.restore(&output).plain_text, text);
        let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
        assert_eq!(reopened.restore(&output).plain_text, text);
        Ok(output)
    }

    fn keep(span: ByteSpan) -> NameDecision {
        NameDecision::KeepValue { span }
    }
    fn replace(span: ByteSpan) -> NameDecision {
        NameDecision::ReplaceKept { span }
    }
    fn place(span: ByteSpan) -> NameDecision {
        NameDecision::DeclarePlace { span }
    }
    fn organization(span: ByteSpan) -> NameDecision {
        NameDecision::DeclareOrganization { span }
    }

    #[test]
    fn a_cedex_number_is_hidden_without_a_question_and_may_be_left() {
        let text = "Siege soc. : 16 Route des Tilleuls\n74060 Montclair cedex 09\nTotal 12,00\n\
                    Autre : 74060 MONTCLAIR CEDEX 09\nFin\n";
        let line = "74060 Montclair cedex 09";
        for seen in [
            &[][..],
            &[("Montclair cedex 09", "city")][..],
            &[(line, "address")][..],
            &[(line, "postal_code")][..],
        ] {
            let session = session();
            let report = inspected(&session, text, seen);
            let (standard, _) =
                super::super::inspect_standard_review(&session, text.as_bytes(), &report, &[])
                    .unwrap();
            assert!(standard.identifier_reviews().is_empty(), "{seen:?}");
            let hidden = chosen(text, seen, &[]).unwrap();
            gone(
                &hidden,
                &["cedex", "CEDEX", "Montclair", "MONTCLAIR", "74060"],
            );
            // Neutral masks, never a street.
            assert_eq!(hidden.matches("DONNEE-PROTEGEE-").count(), 2, "{hidden}");
            let left = chosen(text, seen, &[("cedex 09", keep)]).unwrap();
            kept(&left, &["cedex 09\n", "CEDEX 09\n"]);
            gone(&left, &["Montclair", "MONTCLAIR", "74060"]);
        }
    }

    #[test]
    fn a_line_of_an_address_may_be_left_but_not_its_street_or_postcode() {
        let text = "Adresse : 17 rue des Tilleuls\nPAVILLON\n74200 VORNELLES\nFin\n";
        let hidden = chosen(text, &[], &[]).unwrap();
        gone(&hidden, &["PAVILLON", "Tilleuls", "74200", "VORNELLES"]);
        let left = chosen(text, &[], &[("PAVILLON", keep)]).unwrap();
        kept(&left, &["\nPAVILLON\n"]);
        gone(&left, &["Tilleuls", "74200", "VORNELLES"]);
        for written in ["rue des Tilleuls", "74200"] {
            assert!(
                chosen(text, &[], &[(written, keep)]).is_err_and(|e| e == TxtError::InvalidSpan)
                    || !chosen(text, &[], &[(written, keep)])
                        .unwrap()
                        .contains(written)
            );
        }
    }

    #[test]
    fn a_replaced_value_is_left_in_clear_everywhere() {
        let text = "Né à Brest (29) le 3 mars 1981. Il revient à Brest le 3 mars 1981. \
                    Dossier RG 23/04567 puis 23.04567. La société Orvane répond. Puis Orvane.\n";
        for (written, kept_text) in [
            ("Brest", &["à Brest (29)", "revient à Brest"][..]),
            (
                "3 mars 1981",
                &["le 3 mars 1981. Il", "le 3 mars 1981. Dossier"][..],
            ),
            ("23/04567", &["RG 23/04567", "puis 23.04567"][..]),
            ("Orvane", &["société Orvane répond. Puis Orvane"][..]),
        ] {
            let out = chosen(text, &[], &[(written, keep)])
                .unwrap_or_else(|e| panic!("{written}: {e:?}"));
            kept(&out, kept_text);
        }
        let out = chosen(
            text,
            &[("3 mars 1981", "date_of_birth")],
            &[("3 mars 1981", keep)],
        )
        .unwrap();
        kept(&out, &["le 3 mars 1981. Il"]);
    }

    #[test]
    fn a_value_left_in_clear_can_be_replaced_everywhere() {
        let text = "Il est arrivé le 4 mai 2020. Revu le 4 mai 2020. Appel au 115.\n";
        let seen = [("4 mai 2020", "date"), ("115", "phone_number")];
        let out = chosen(text, &seen, &[]).unwrap();
        kept(&out, &["le 4 mai 2020. Revu le 4 mai 2020"]);
        let out = chosen(text, &seen, &[("4 mai 2020", replace)]).unwrap();
        gone(&out, &["4 mai 2020"]);
        kept(&out, &["au 115"]);
    }

    #[test]
    fn a_replaced_date_becomes_another_date_of_the_same_year_and_form() {
        let text = "Revu le 4 mai 2020. Puis le 04/05/2020 et le 4/5/20. Appel au 115.\n";
        let seen = [("4 mai 2020", "date"), ("115", "phone_number")];
        let out = chosen(text, &seen, &[("4 mai 2020", replace)]).unwrap();
        gone(
            &out,
            &["4 mai 2020", "04/05/2020", "4/5/20.", "DONNEE-PROTEGEE"],
        );
        kept(&out, &[" 2020. Puis le ", "au 115"]);
        let day = out
            .split("Revu le ")
            .nth(1)
            .unwrap()
            .split(" 2020")
            .next()
            .unwrap();
        assert!(day.split(' ').count() == 2, "{out}");
        let out = chosen(text, &seen, &[("115", replace)]).unwrap();
        gone(&out, &["au 115"]);
        kept(&out, &["DONNEE-PROTEGEE", "4 mai 2020"]);
    }

    #[test]
    fn an_unknown_name_is_declared_a_place_or_an_organization() {
        let text = "Il a rejoint Zorvany hier. Zorvany confirme, zorvany aussi. Puis Pont.\n";
        for declare in [place as fn(ByteSpan) -> NameDecision, organization] {
            let out = chosen(
                &text.replace(", zorvany aussi", ""),
                &[],
                &[("Zorvany", declare)],
            )
            .unwrap();
            gone(&out, &["Zorvany"]);
        }
        let out = chosen(text, &[], &[("Pont", organization)]).unwrap();
        gone(&out, &["Pont"]);
    }

    #[test]
    fn a_choice_which_names_nothing_is_refused() {
        let text = "Le bureau ouvre à huit heures.\n";
        for choice in [keep as fn(ByteSpan) -> NameDecision, replace] {
            assert_eq!(
                chosen(text, &[], &[("bureau", choice)]),
                Err(TxtError::InvalidSpan)
            );
        }
        let text = "Demeurant 12 rue des Lilas 68000 Colmar.\n";
        // A street is not offered to be left in clear.
        assert_eq!(
            chosen(text, &[], &[("12 rue des Lilas", keep)]),
            Err(TxtError::InvalidSpan)
        );
    }

    #[test]
    fn a_reason_is_given_for_what_stays() {
        let text = "Revu le 4 mai 2020. Il est né un jour.\n";
        let session = session();
        let report = inspected(&session, text, &[("4 mai 2020", "date_of_birth")]);
        let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
        assert!(
            plan.kept_clear
                .iter()
                .any(|k| matches!(k.1, ClearReason::ModelBirthLabel | ClearReason::Temporal))
        );
    }
}

/// Findings of the Windows trial: line remainders, broken organizations and
/// partial dates. Every value is invented.
mod trial {
    use super::choices::chosen;
    use super::*;
    use crate::txt::{ByteSpan, nominal_dictionary::ClearReason};

    fn around_a_name(written: &str) -> (Vec<String>, Vec<String>) {
        let text = format!("Mme Odile Vernet signe. Vu {written} Vernet ce jour.\n");
        let row = format!("{written} Vernet");
        let session = session();
        let report = inspected(
            &session,
            &text,
            &[("Odile Vernet", "full_name"), (&row, "organization_name")],
        );
        let (standard, _) =
            super::super::inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
        let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
        let shown = |span: ByteSpan| text[span.start..span.end].to_owned();
        (
            standard
                .identifier_reviews()
                .iter()
                .map(|d| shown(d.span))
                .collect(),
            plan.kept_clear.iter().map(|k| shown(k.0)).collect(),
        )
    }

    #[test]
    fn words_of_correspondence_beside_a_name_stay_in_clear_without_a_question() {
        for written in [
            "cf Mails",
            "cf Courriel",
            "cf SMS",
            "cf Appels",
            "voir Lettres",
            "cf Courriels",
        ] {
            let (asked, _) = around_a_name(written);
            assert!(asked.is_empty(), "{written}: {asked:?}");
        }
        // Another ordinary word may still be a name: it is asked.
        assert_eq!(around_a_name("cf Petit").0, ["cf Petit"]);
    }

    #[test]
    fn a_type_and_its_name_may_be_on_two_lines() {
        let text = "Le programme Zorvane ouvre.\nAu programme\nzorvane. Au lycée\r\nZarvil.\n";
        let out = chosen(text, &[], &[]).unwrap();
        gone(&out, &["Zorvane", "zorvane", "Zarvil"]);
        kept(&out, &["Au programme\n", "Au lycée\r\n"]);
    }

    #[test]
    fn a_blank_line_or_a_heading_word_does_not_make_an_organization() {
        let text = "Visite du lycée\n\nZarvil parle. Il quitte l'école\nRéunion demain.\n";
        let spans = |text: &str| {
            let words = super::super::tokens::words(text);
            super::super::organizations::find(text, &words, &[], &[]).found
        };
        assert!(spans(text).is_empty(), "{:?}", spans(text));
    }

    #[test]
    fn a_partial_date_left_in_clear_is_listed_with_its_reason() {
        for (written, label, reason) in [
            ("3 juin", "date", ClearReason::Temporal),
            ("mars 2019", "date", ClearReason::Temporal),
            ("2019", "document_date", ClearReason::Temporal),
            ("3 juin", "date_of_birth", ClearReason::ModelBirthLabel),
        ] {
            let text = format!("Revu {written} au cabinet.\n");
            let session = session();
            let report = inspected(&session, &text, &[(written, label)]);
            let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
            let listed: Vec<_> = plan
                .kept_clear
                .iter()
                .map(|k| (&text[k.0.start..k.0.end], k.1))
                .collect();
            assert_eq!(listed, [(written, reason)], "{label}");
        }
    }
}

/// The values replaced and the values asked, without any model observation.
fn towns(text: &str) -> (Vec<String>, Vec<String>) {
    let session = session();
    let report = inspected(&session, text, &[]);
    let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
    let (standard, _) =
        super::inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
    let mut replaced: Vec<String> = plan
        .values
        .iter()
        .map(|v| v.span.slice(text).unwrap().to_owned())
        .collect();
    replaced.dedup();
    let mut asked: Vec<String> = standard
        .identifier_reviews()
        .iter()
        .map(|d| d.span().slice(text).unwrap().to_owned())
        .collect();
    asked.dedup();
    (replaced, asked)
}

#[test]
fn a_town_shown_as_a_place_by_its_words_is_hidden_without_the_model() {
    for (text, expected) in [
        ("La réunion à Toulouse est maintenue.\n", &["Toulouse"][..]),
        ("Le compte rendu de Montauban suit.\n", &["Montauban"]),
        ("Des déplacements vers Albi sont prévus.\n", &["Albi"]),
        (
            "Le trajet entre Toulouse et Montauban coûte.\n",
            &["Toulouse", "Montauban"],
        ),
        ("Il travaille depuis Lille le lundi.\n", &["Lille"]),
        ("Sur le site de Lyon, rien ne change.\n", &["Lyon"]),
        (
            "Les agences de Pau, Albi et Nantes ferment.\n",
            &["Pau", "Albi", "Nantes"],
        ),
        // One context is enough for every writing of the document.
        (
            "Nantes est saisie. Le dossier part à Nantes.\n",
            &["Nantes"],
        ),
    ] {
        let (replaced, asked) = towns(text);
        assert_eq!(replaced.join(" "), expected.join(" "), "{text}");
        assert!(asked.is_empty(), "{asked:?} in {text}");
        gone(&export(&mut session(), text, &[]).output, expected);
    }
}

#[test]
fn a_town_without_context_is_asked_never_left_to_the_possible_misses() {
    for text in [
        "Toulouse reste le point de départ.\n",
        "Le dossier Toulouse avance.\n",
    ] {
        let session = session();
        let report = inspected(&session, text, &[]);
        let plan = inspect_names(text.as_bytes(), &report, &[]).unwrap();
        assert!(plan.candidates.is_empty(), "{text}");
        assert_eq!(towns(text), (vec![], vec!["Toulouse".to_owned()]), "{text}");
    }
}

#[test]
fn a_town_which_is_also_a_common_word_needs_more_than_a_capital() {
    for text in [
        "La réunion à Tours est maintenue.\n",
        "Des déplacements vers Bordeaux sont prévus.\n",
    ] {
        let (replaced, asked) = towns(text);
        assert!(
            replaced.len() == 1 && asked.is_empty(),
            "{replaced:?} {asked:?}"
        );
    }
    // "de" announces anything: the question stays.
    let (replaced, asked) = towns("Le dossier de Tours est clos.\n");
    assert!(replaced.is_empty() && asked.len() == 1, "{asked:?}");
    for text in [
        "Tours de table et Plan de charge.\n",
        "Orange est la couleur retenue.\n",
        "Nous partons. Pour le reste, rien.\n",
        "Le voyage en France et en Belgique.\n",
    ] {
        assert_eq!(towns(text), (vec![], vec![]), "{text}");
    }
}

#[test]
fn a_known_person_wins_over_the_town_of_the_same_name() {
    let text = "Mme Alice Albi signe. La lettre de Albi arrive.\n";
    let (replaced, asked) = towns(text);
    assert!(
        replaced.is_empty() && asked.is_empty(),
        "{replaced:?} {asked:?}"
    );
}
