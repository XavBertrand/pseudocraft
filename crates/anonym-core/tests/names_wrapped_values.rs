//! A value cut by a line break is not left readable, even in part. Every
//! example is invented.
#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_names, inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

/// Exports with every question answered "replace" and checks the restoration.
fn export(text: &str) -> String {
    exported(text).1
}

fn exported(text: &str) -> (TxtSession, String) {
    let mut session = TxtSession::with_seed([7; 32]);
    let input = text.as_bytes();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    inspect_names(input, &report, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, input, &report, &[]).unwrap();
    let answers = vec![ReviewDecision::Automatic; standard.identifier_reviews().len()];
    let ready = prepare_export(&session, input, &report, &[], &answers).unwrap();
    let result = session.rewrite(input, ready).unwrap();
    let output = String::from_utf8(result.bytes).unwrap();
    assert_eq!(session.restore(&output).plain_text, text, "{output}");
    (session, output)
}

/// `text` holds "⏎" where the line breaks: LF then CRLF are tried.
fn gone(text: &str, values: &[&str]) {
    for end in ["\n", "\r\n"] {
        let written = text.replace('⏎', end);
        let output = export(&written);
        for value in values {
            assert!(
                !output.contains(value),
                "{value} remains in {output:?} from {written:?}"
            );
        }
    }
}

#[test]
fn a_cut_organization_is_hidden_whole() {
    gone(
        "La société Fermetures⏎Quorvelin propose une visite.\n",
        &["Quorvelin", "Fermetures"],
    );
    gone(
        "Il écrit à la société⏎Quorvelin Zarmide ce jour.\n",
        &["Quorvelin", "Zarmide"],
    );
}

#[test]
fn a_cut_address_is_hidden_whole() {
    gone(
        "Domicile élu au 11⏎passage des Zarmides, 31000 Toulouse.\n",
        &["Zarmides", "31000"],
    );
    gone(
        "Elle habite 4 rue des⏎Quorvelins, 29000 Quimper.\n",
        &["Quorvelins", "29000"],
    );
}

#[test]
fn a_cut_phone_is_hidden_whole() {
    gone("Joignable au 01⏎99 00 00 54 demain.\n", &["99 00 00 54"]);
    gone(
        "Joignable au 01 99 00-⏎00 54 demain.\n",
        &["01 99", "00 54"],
    );
}

#[test]
fn cut_identifiers_are_hidden_whole() {
    gone("SIRET 000 021 048⏎00004 à jour.\n", &["000 021", "00004"]);
    gone(
        "NIR 2 90 01 75⏎000 154 20 communiqué.\n",
        &["90 01", "154 20"],
    );
    gone("Décision n° RG⏎20/01900 notifiée.\n", &["01900"]);
}

/// A blank line ends a value: nothing is joined across it.
#[test]
fn a_blank_line_is_never_crossed() {
    for end in ["\n", "\r\n"] {
        let text = format!("Voir le point 01{end}{end}99 00 00 54 euros au total.{end}");
        assert_eq!(export(&text), text);
    }
}

/// A labelled field opens its own line: the address above does not take it.
#[test]
fn a_labelled_line_is_not_joined_to_the_one_above() {
    let output = export("Site : 11 passage des Zarmides, 31000 Toulouse\nNote : rien à ajouter.\n");
    assert!(output.contains("\nNote : rien à ajouter."), "{output}");
}

/// A break inside a number or an address leaves no piece of it readable.
#[test]
fn a_value_cut_inside_a_word_is_hidden_whole() {
    for (text, values) in [
        ("Joignable au 01 99 00 0⏎0 54 demain.\n", &["01 99", "0 54"]),
        (
            "SIRET 000 021 048 000⏎04 à jour.\n",
            &["000 021", "048 000"],
        ),
        (
            "IBAN FR76 3000 6000 01-⏎12 3456 7890 189 ce jour.\n",
            &["3000 6000", "3456 7890"],
        ),
        (
            "Écrire à quorvelin.zar@⏎exemple.invalid ce jour.\n",
            &["quorvelin", "exemple.invalid"],
        ),
        (
            "Écrire à quorvelin.zar@exemple.⏎invalid ce jour.\n",
            &["quorvelin", "exemple."],
        ),
    ] {
        gone(text, values);
    }
}

/// An address which ends a line does not take the next line's first word.
#[test]
fn a_whole_address_does_not_take_the_next_line() {
    let output = export("Écrire à zar@exemple.invalid\nDocteure présente ce jour.\n");
    assert!(output.contains("\nDocteure présente"), "{output}");
}

/// A town at the head of a longer organization leaves no half readable.
#[test]
fn an_organization_which_opens_with_a_town_is_hidden_whole() {
    for text in [
        "La société Toulouse de la Clairière Sèche conteste.\n",
        "Il écrit à la société Toulouse de la Clairière Sèche.\n",
        "La société Toulouse de la⏎Clairière Sèche conteste.\n",
        "La société Toulouse⏎de la Clairière Sèche, ce jour.\n",
    ] {
        gone(text, &["Toulouse", "Clairière", "Sèche"]);
    }
}

/// Two words on either side of a break are two words, not one address.
#[test]
fn the_word_above_an_address_stays() {
    let output = export(
        "Voir l’adresse⏎zar@exemple.invalid ce jour.\n"
            .replace('⏎', "\n")
            .as_str(),
    );
    assert!(output.starts_with("Voir l’adresse\n"), "{output}");
}

/// A cut value which is one identifier gets a fictitious value of its kind,
/// not a neutral mask, and both restore exactly.
#[test]
fn a_cut_identifier_gets_a_replacement_of_its_kind() {
    for (text, kind) in [
        (
            "Écrire à quorvelin.zar@⏎exemple.invalid ce jour.\n",
            "@courrier.invalid",
        ),
        ("SIRET 000 021 048⏎00004 à jour.\n", "SIRET "),
        ("NIR 2 90 01 75⏎000 154 20 communiqué.\n", "FICTIF-"),
        (
            "IBAN FR76 3000 6000 01⏎12 3456 7890 189 ce jour.\n",
            "IBAN FR00",
        ),
    ] {
        for end in ["\n", "\r\n"] {
            let written = text.replace('⏎', end);
            let output = export(&written);
            assert!(!output.contains("DONNEE-PROTEGEE"), "{output:?}");
            assert!(output.contains(kind), "{output:?}");
        }
    }
}

/// The copy as an answer may write it back: each line break of `copy` removed,
/// or turned into a space.
fn reflowed(copy: &str) -> [String; 2] {
    let lines: Vec<&str> = copy
        .trim_end()
        .split(['\r', '\n'])
        .filter(|l| !l.is_empty())
        .collect();
    [lines.concat(), lines.join(" ")]
}

/// A replacement which keeps the break of its value is still restored when an
/// answer writes it on one line, alone or in a sentence.
#[test]
fn a_cut_replacement_written_on_one_line_is_restored() {
    for (text, joined) in [
        (
            "Écrire à quorvelin.zar@⏎exemple.invalid ce jour.\n",
            "quorvelin.zar@exemple.invalid",
        ),
        (
            "Écrire à quorvelin.zar@exemple.⏎invalid ce jour.\n",
            "quorvelin.zar@exemple.invalid",
        ),
        ("SIRET 000 021 048⏎00004 à jour.\n", "000 021 048 00004"),
        (
            "NIR 2 90 01 75⏎000 154 20 communiqué.\n",
            "2 90 01 75 000 154 20",
        ),
        (
            "IBAN FR76 3000 6000 01⏎12 3456 7890 189 ce jour.\n",
            "FR76 3000 6000 01 12 3456 7890 189",
        ),
        ("Joignable au 01⏎99 00 00 54 demain.\n", "01 99 00 00 54"),
        (
            "Elle réside au 14 rue des Aulnes,⏎69002 Lyon depuis peu.\n",
            "14 rue des Aulnes, 69002 Lyon",
        ),
    ] {
        for end in ["\n", "\r\n"] {
            let written = text.replace('⏎', end);
            let (session, copy) = exported(&written);
            // Untouched, the copy restores the original with its breaks.
            assert_eq!(session.restore_pasted(&copy).plain_text, written);
            let found = [reflowed(&copy)[0].clone(), reflowed(&copy)[1].clone()]
                .iter()
                .any(|answer| session.restore_pasted(answer).plain_text.contains(joined));
            assert!(found, "{joined} not restored from {copy:?}");
        }
    }
}

#[test]
fn a_cut_value_quoted_alone_is_restored() {
    let (session, copy) = exported("Écrire à quorvelin.zar@\nexemple.invalid ce jour.\n");
    let at = copy.find("contact.").unwrap();
    let address = copy[at..].split_whitespace().next().unwrap();
    let answer = format!("Vous pouvez écrire à {address}, comme convenu.");
    assert_eq!(
        session.restore_pasted(&answer).plain_text,
        "Vous pouvez écrire à quorvelin.zar@exemple.invalid, comme convenu."
    );
    // The exact restoration, which checks the exports, is not widened.
    assert_eq!(session.restore(&answer).plain_text, answer);
}

#[test]
fn a_cut_name_written_whole_is_restored() {
    let (session, copy) = exported("M. Armand Quorvelin signe.\nM. Armand Quorve-\nlin part.\n");
    let replaced = copy
        .split_once("M. ")
        .unwrap()
        .1
        .split_once(" signe")
        .unwrap()
        .0;
    let name = replaced.replace("-\n", "");
    let restored = session
        .restore_pasted(&format!("Selon M. {name}, rien."))
        .plain_text;
    assert_eq!(restored, "Selon M. Armand Quorvelin, rien.", "{copy:?}");
}

/// A case whose replacements hold no break restores pasted text as before.
#[test]
fn a_case_without_cut_values_restores_pasted_text_as_before() {
    let (session, copy) = exported("Écrire à quorvelin.zar@exemple.invalid au 01 99 00 00 54.\n");
    for answer in [copy.clone(), copy.replace(' ', ""), copy.replace(' ', "\n")] {
        assert_eq!(session.restore_pasted(&answer), session.restore(&answer));
    }
}

/// An answer which kept the breaks of the copy but changed their ending, as a
/// text area does, gives the value back with its break.
#[test]
fn a_break_whose_ending_changed_is_restored_with_its_value() {
    for text in [
        "Écrire à quorvelin.zar@⏎exemple.invalid ce jour.⏎",
        "SIRET 000 021 048⏎00004 à jour.⏎",
    ] {
        for [written, pasted] in [["\r\n", "\n"], ["\n", "\r\n"]] {
            let original = text.replace('⏎', written);
            let (session, copy) = exported(&original);
            let answer = copy.replace(written, pasted);
            assert_eq!(
                session.restore_pasted(&answer).plain_text,
                text.replace('⏎', pasted),
                "{copy:?}"
            );
        }
    }
}
