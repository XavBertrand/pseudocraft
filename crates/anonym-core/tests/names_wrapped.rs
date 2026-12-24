#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! Names and towns cut by one line break, on invented text. No half is left
//! readable without a question.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, inspect_names, inspect_standard_review, prepare_export,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

struct Outcome {
    /// Words asked as names, then passages asked as they are.
    names: Vec<String>,
    passages: Vec<String>,
    output: String,
}

/// Inspects with no model observation, answers every question by hiding
/// (`leave` false) or by leaving, exports and restores.
fn run(text: &str, leave: bool) -> Outcome {
    observed(text, leave, &[])
}

/// `run` with what the model would have seen, written as in `text`.
fn observed(text: &str, leave: bool, seen: &[(&str, &str)]) -> Outcome {
    let input = text.as_bytes();
    let rows: Vec<_> = seen
        .iter()
        .map(|&(label, value)| {
            let at = text.find(value).expect("observed surface");
            let end = at + value.len();
            let chars = [text[..at].chars().count(), text[..end].chars().count()];
            json!({"label":label,"score":0.96,"utf8":[at,end],"chars":chars})
        })
        .collect();
    let capture = serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(input)),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap();
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(input, &capture, &session, &[]).unwrap();
    let base = inspect_names(input, &report, &[]).unwrap();
    let mut names = Vec::new();
    let decisions: Vec<_> = base
        .keys
        .iter()
        .enumerate()
        .filter(|(_, k)| k.question)
        .map(|(at, k)| {
            names.push(k.original.clone());
            let key = KeyId(at);
            Decision {
                revision: base.revision,
                name: if leave {
                    NameDecision::NotAName { key }
                } else {
                    NameDecision::IsName { key }
                },
            }
        })
        .collect();
    let (standard, _) = inspect_standard_review(&session, input, &report, &decisions).unwrap();
    let passages: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|d| text[d.span().start..d.span().end].to_owned())
        .collect();
    if !names.is_empty() {
        assert!(
            prepare_export(
                &session,
                input,
                &report,
                &[],
                &vec![ReviewDecision::Substitute; passages.len()]
            )
            .is_err(),
            "a question must block: {text:?}"
        );
    }
    let answer = if leave {
        ReviewDecision::Keep
    } else {
        ReviewDecision::Substitute
    };
    let ready = prepare_export(
        &session,
        input,
        &report,
        &decisions,
        &vec![answer; passages.len()],
    )
    .unwrap();
    let result = TxtSession::with_seed([42; 32])
        .rewrite(input, ready)
        .unwrap();
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert_eq!(result.restore(&output).plain_text, text);
    Outcome {
        names,
        passages,
        output,
    }
}

/// The same text with LF, CRLF and spaces around the break.
fn breaks(text: &str) -> [String; 3] {
    [
        text.to_owned(),
        text.replace('\n', "\r\n"),
        text.replace('\n', " \n\t "),
    ]
}

fn absent(output: &str, words: &[&str], text: &str) {
    for word in words {
        assert!(
            !output.contains(word),
            "{word} readable: {text:?} -> {output:?}"
        );
    }
}

#[test]
fn a_surname_after_a_line_break_is_asked_when_something_announces_it() {
    for case in [
        "Nous recevons Mme\nd'Solvaret ce jour.",
        "Nous recevons Mme\nSolvaret ce jour.",
        "Nous recevons M.\nSolvaret ce jour.",
        "Nous recevons Mme Camille\nSolvaret ce jour.",
        "Nous recevons Mme Camille de\nSolvaret ce jour.",
        "M. Zarvil\nSolvaret signe.",
    ] {
        for text in breaks(case) {
            let kept = run(&text, false);
            assert_eq!(kept.names, ["Solvaret"], "{text:?}");
            absent(&kept.output, &["Solvaret"], &text);
            assert!(run(&text, true).output.contains("Solvaret"), "{text:?}");
        }
    }
}

#[test]
fn a_given_name_cut_from_its_surname_goes_with_it() {
    for case in [
        "Nous recevons Camille\nSolvaret ce jour.",
        "Nous recevons Camille de\nSolvaret ce jour.",
    ] {
        for text in breaks(case) {
            let kept = run(&text, false);
            assert_eq!(kept.names, ["Camille", "Solvaret"], "{text:?}");
            absent(&kept.output, &["Camille", "Solvaret"], &text);
            let left = run(&text, true).output;
            assert!(left.contains("Camille") && left.contains("Solvaret"));
        }
    }
    // The surname is known: both halves are replaced without a question.
    for text in breaks("M. Solvaret signe. Puis Camille\nSolvaret paie.") {
        let outcome = run(&text, false);
        assert!(outcome.names.is_empty(), "{:?}", outcome.names);
        absent(&outcome.output, &["Camille", "Solvaret"], &text);
    }
}

#[test]
fn a_known_word_cut_by_a_hyphen_is_hidden_whole() {
    for case in [
        "M. Solvaret signe. Puis Sol-\nvaret paie.",
        "Mme Solvaret écrit. Le dossier de Sol-\nvaret est clos.",
    ] {
        for text in breaks(case) {
            let outcome = run(&text, false);
            assert!(
                outcome.names.is_empty() && outcome.passages.is_empty(),
                "{text:?}"
            );
            absent(&outcome.output, &["Solvaret", "Sol-", "varet"], &text);
        }
    }
}

#[test]
fn the_rest_of_a_cut_name_goes_with_its_first_half() {
    for case in ["Mme Zar-\nvelin paie.", "Camille Zar-\nvelin paie."] {
        for text in breaks(case) {
            let outcome = run(&text, false);
            assert!(
                outcome.passages.is_empty() && !outcome.names.iter().any(|n| n == "velin"),
                "{text:?}"
            );
            absent(&outcome.output, &["Zar", "velin", "DONNEE"], &text);
        }
    }
}

#[test]
fn a_doubtful_cut_name_is_asked_once_as_a_whole() {
    for text in breaks("Nous recevons M. Por-\nte ce jour.") {
        let hidden = run(&text, false);
        assert_eq!(hidden.names, ["Porte"], "{text:?}");
        assert!(hidden.passages.is_empty(), "{text:?}");
        absent(&hidden.output, &["Por", "te ce"], &text);
        let kept = run(&text, true).output;
        assert_eq!(kept, text);
    }
}

#[test]
fn a_town_cut_by_a_line_break_is_hidden() {
    for case in [
        "M. Zarvil, demeurant à Saint-\nNazaire depuis mai.",
        "M. Zarvil, demeurant à Saint\nNazaire depuis mai.",
        "Né à Saint-Nazaire. La mairie de Saint-\nNazaire répond.",
        "Né à Quimper. Le port de Quim-\nper est calme.",
    ] {
        for text in breaks(case) {
            let outcome = run(&text, false);
            absent(&outcome.output, &["Nazaire", "Quim", "per est"], &text);
        }
    }
}

#[test]
fn nothing_is_joined_without_an_announce_or_across_a_blank_line() {
    for case in [
        "Nous recevons Camille\n\nSolvaret ce jour.",
        "Nous recevons Mme\n\nSolvaret ce jour.",
        "M. Zarvil\nObjet : la vente.",
        "Bénéficiaire : Camille Zarvil\nPrénom du père : inconnu.",
        "Signé : Mme Camille\nNom porté sur l'acte.",
        "M. Zarvil\nAttendu que la vente a eu lieu.",
        "Mme Camille\nAttendu que la vente a eu lieu.",
        "Mme Camille\nLe tribunal statue.",
        "Signé : Paul Zarvil\nAvocat au barreau.",
        "Signé : Paul Zarvil\nQuimper, le 3 mai.",
        "| Camille |\n| Solvaret |",
        "- Camille\n- Solvaret",
        "PROCÈS-\nVERBAL de la réunion.",
        "La vente est an-\nnulée par le juge.",
    ] {
        for text in breaks(case) {
            let outcome = run(&text, false);
            // A town without context is asked for itself, never joined.
            let asked = outcome
                .names
                .iter()
                .chain(&outcome.passages)
                .filter(|asked| *asked != "Quimper");
            assert_eq!(asked.collect::<Vec<_>>(), Vec::<&String>::new(), "{text:?}");
        }
    }
}

/// The cases of the Windows trial with the real model, with and without what
/// the model observes: the halves of a cut word are one word.
#[test]
fn no_half_of_a_cut_word_stays_readable_beside_a_replaced_one() {
    type Seen = [(&'static str, &'static str)];
    let cases: [(&str, &Seen, &[&str]); 7] = [
        (
            "Mme Camille\nSolvaret part.",
            &[("person", "Camille\nSolvaret")],
            &["Camille", "Solvaret"],
        ),
        (
            "Mme\nQuendril part.",
            &[("person", "Quendril")],
            &["Quendril"],
        ),
        (
            "M. Brice Tormel-\nvaux part.",
            &[("person", "Brice Tormel-\nvaux")],
            &["Brice", "Tormel", "vaux"],
        ),
        (
            "M. Brice Tormel-\nvaux part.",
            &[("person", "Brice Tormel")],
            &["Brice", "Tormel", "vaux"],
        ),
        (
            "M. Zarvil, demeurant à Saint-\nOrvanne, part.",
            &[("city", "Saint-\nOrvanne")],
            &["Orvanne"],
        ),
        (
            "M. Zarvil, demeurant à Saint-\nOrvanne, part.",
            &[("city", "Saint")],
            &["Orvanne"],
        ),
        (
            "M. Zarvil, demeurant à Orvan-\nnelles, part.",
            &[("city", "Orvan")],
            &["Orvan", "nelles"],
        ),
    ];
    for (case, seen, hidden) in cases {
        for eol in ["\n", "\r\n"] {
            let text = case.replace('\n', eol);
            let written: Vec<(&str, String)> = seen
                .iter()
                .map(|&(label, value)| (label, value.replace('\n', eol)))
                .collect();
            let written: Vec<(&str, &str)> =
                written.iter().map(|(l, v)| (*l, v.as_str())).collect();
            for seen in [&written[..], &[]] {
                let outcome = observed(&text, false, seen);
                absent(&outcome.output, hidden, &text);
                // A town replaced whole leaves no piece of its cut writing.
                assert!(!outcome.output.contains(&format!("-{eol}Orvanne")));
            }
        }
    }
}
