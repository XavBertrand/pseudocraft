//! What a document of the case replaced is looked for in the next ones,
//! whatever their order. Invented names only.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_names, inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

/// Exports one document of the case without any model observation, every
/// question masked, and checks the exact restoration.
fn export(session: &mut TxtSession, text: &str) -> String {
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, session, &[]).unwrap();
    assert!(
        inspect_names(input, &report, &[])
            .unwrap()
            .pending
            .is_empty(),
        "{text}"
    );
    let (standard, _) = inspect_standard_review(session, input, &report, &[]).unwrap();
    let answers = vec![ReviewDecision::Automatic; standard.identifier_reviews().len()];
    let ready = prepare_export(session, input, &report, &[], &answers)
        .unwrap_or_else(|e| panic!("{e:?}: {text}"));
    let output = String::from_utf8(
        session
            .rewrite(input, ready)
            .unwrap_or_else(|e| panic!("{e:?}: {text}"))
            .bytes,
    )
    .unwrap();
    assert_eq!(session.restore(&output).plain_text, text, "{output}");
    output
}

/// The word written right after `before` in the output.
fn after<'a>(output: &'a str, before: &str) -> &'a str {
    let rest = &output[output.find(before).expect(before) + before.len()..];
    rest.split([' ', ',', '.', '\n', ';']).next().unwrap()
}

fn words(output: &str) -> Vec<&str> {
    output
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn absent(output: &str, real: &[&str]) {
    for word in words(output) {
        assert!(!real.contains(&word), "{word} in {output}");
    }
}

const PROVEN: &str =
    "M. Paul Solvaret habite à Toulouse. Le cabinet Zorvany. Dossier n° 24/00871.\n";
const BARE: &str = "Solvaret confirme. Toulouse reste saisie. Zorvany répond. Voir 24/00871.\n";

#[test]
fn what_one_document_replaced_is_replaced_in_the_next_one() {
    let mut session = TxtSession::with_seed([9; 32]);
    let alone = export(&mut TxtSession::with_seed([9; 32]), BARE);
    assert!(
        alone.contains("Solvaret"),
        "the case is what hides it: {alone}"
    );
    let first = export(&mut session, PROVEN);
    let second = export(&mut session, BARE);
    absent(&second, &["Solvaret", "Toulouse", "Zorvany", "00871"]);
    let family = after(&first, "M. ").to_owned();
    let family = after(&first, &format!("M. {family} "));
    assert!(second.starts_with(family), "{first} / {second}");
}

#[test]
fn a_remembered_word_is_never_a_substring_and_the_ambiguous_one_is_asked() {
    let mut session = TxtSession::with_seed([4; 32]);
    export(&mut session, "M. Paul Solvaret habite à Tours.\n");
    let next = "Les Solvaretti de Toursac. Deux tours de table. Tours attend.\n";
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(next)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let report = replay_c11_hybrid_before_s2(next.as_bytes(), &archive, &session, &[]).unwrap();
    let plan = inspect_names(next.as_bytes(), &report, &[]).unwrap();
    assert!(plan.values.is_empty() && plan.automatic.is_empty());
    let (standard, _) = inspect_standard_review(&session, next.as_bytes(), &report, &[]).unwrap();
    let asked: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|d| &next[d.span().start..d.span().end])
        .collect();
    assert_eq!(asked, ["Tours"]);
}

const CASE: [&str; 3] = [
    "Mme Claire Solvaret, M. Paul Ozanne et M. Rémi Kerjan. Mme Solvaret habite à Nantes. \
     Le cabinet Zorvany suit le dossier n° 24/00871. C. Solvaret a relu.\n",
    "M. Ozanne écrit à Mme Solvaret. Le cabinet Zorvany répond. Nantes reste compétente. \
     Une réunion à Albi est prévue avec M. Kerjan et P. Ozanne.\n",
    "Albi confirme. Mme Claire Solvaret et M. Rémi Kerjan signent. \
     Le trajet entre Albi et Nantes est remboursé. R. Kerjan note.\n",
];
/// Every word of the three documents which must not stay readable.
const REAL: [&str; 9] = [
    "Claire", "Solvaret", "Paul", "Ozanne", "Kerjan", "Nantes", "Albi", "Zorvany", "00871",
];

#[test]
fn the_same_words_are_hidden_whatever_the_order_and_across_restarts() {
    for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2]] {
        for seed in 0..6 {
            let mut session = TxtSession::with_seed([seed; 32]);
            let mut published = Vec::new();
            for at in order {
                // The application is closed and opened again in between.
                session = TxtSession::from_snapshot(session.snapshot()).unwrap();
                let output = export(&mut session, CASE[at]);
                absent(&output, &REAL);
                published.push((at, output));
            }
            let restored = TxtSession::from_snapshot(session.snapshot()).unwrap();
            for (at, output) in published {
                assert_eq!(restored.restore(&output).plain_text, CASE[at], "{output}");
            }
        }
    }
}

#[test]
fn a_case_number_never_takes_the_initial_which_follows_it() {
    let text = "Mme Claire Solvaret, dossier n° 24/00871. C. Solvaret a relu.\n";
    let output = export(&mut TxtSession::with_seed([2; 32]), text);
    assert!(
        output.contains(". ") && !output.contains("24/00871"),
        "{output}"
    );
    let tail = &output[output.find(" a relu").unwrap() - 20..];
    assert!(tail.contains(". "), "{output}");
}

/// The limit of the memory: nothing is known before a document proves it, and a
/// published copy does not change afterwards.
#[test]
fn what_a_later_document_proves_stays_readable_in_the_earlier_copy() {
    let mut session = TxtSession::with_seed([8; 32]);
    let early = export(&mut session, "Voir 24/00871 et Zorvany.\n");
    let late = export(&mut session, "Le cabinet Zorvany, dossier n° 24/00871.\n");
    absent(&late, &["Zorvany", "00871"]);
    assert_eq!(
        session.restore(&early).plain_text,
        "Voir 24/00871 et Zorvany.\n"
    );
    assert!(
        early.contains("Zorvany") && early.contains("24/00871"),
        "{early}"
    );
}
