//! A person's name cut at the end of a line is one name: one replacement, cut
//! like the original so that it restores alone. Invented names only.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_names, inspect_standard_review, prepare_export},
    },
};
use sha2::{Digest, Sha256};

/// Exports one document of the case without any model observation and without
/// any question, and checks the exact restoration.
fn export(session: &mut TxtSession, text: &str) -> String {
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, session, &[]).unwrap();
    let plan = inspect_names(input, &report, &[]).unwrap();
    assert!(plan.keys.iter().all(|k| !k.question), "{text:?}");
    let (standard, _) = inspect_standard_review(session, input, &report, &[]).unwrap();
    assert!(standard.identifier_reviews().is_empty(), "{text:?}");
    let ready = prepare_export(session, input, &report, &[], &[] as &[ReviewDecision])
        .unwrap_or_else(|e| panic!("{e:?}: {text:?}"));
    let output = String::from_utf8(
        session
            .rewrite(input, ready)
            .unwrap_or_else(|e| panic!("{e:?}: {text:?}"))
            .bytes,
    )
    .unwrap();
    assert_eq!(session.restore(&output).plain_text, text, "{output:?}");
    output
}

/// The name written after `before`, its line break removed.
fn name_after(output: &str, before: &str) -> String {
    let rest = &output[output.find(before).expect(before) + before.len()..];
    let mut name = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphabetic() {
            name.push(c);
        } else if c == '-' && chars.peek().is_some_and(|c| c.is_whitespace()) {
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            if chars.peek().is_some_and(|c| c.is_uppercase()) {
                name.push('-');
            }
        } else if c == '-' {
            name.push('-');
        } else {
            break;
        }
    }
    name
}

fn absent(output: &str, words: &[&str]) {
    for word in words {
        assert!(!output.contains(word), "{word} in {output:?}");
    }
}

#[test]
fn a_cut_name_is_replaced_once_and_never_asked_by_half() {
    for seed in 0..48 {
        for end in ["\n", "\r\n", " \n  "] {
            let text = format!("Vu M. Brice Tormel-{end}vaux au mois de mars.");
            let output = export(&mut TxtSession::with_seed([seed; 32]), &text);
            absent(&output, &["Tormel", "vaux", "DONNEE"]);
            assert!(output.ends_with(" au mois de mars."), "{output:?}");
            assert_eq!(output.matches('-').count(), 1, "{output:?}");
        }
    }
}

#[test]
fn every_writing_of_a_cut_name_is_the_same_name() {
    let text = "M. Tormelvaux signe. Puis M. Tormel-\nvaux et M. Tor-\r\nmelvaux ; \
                enfin M. Tormelvaux part.";
    for seed in 0..48 {
        let mut session = TxtSession::with_seed([seed; 32]);
        let output = export(&mut session, text);
        absent(&output, &["Tormel", "vaux", "melvaux"]);
        let whole = name_after(&output, "M. ");
        for before in ["Puis M. ", "et M. ", "enfin M. "] {
            assert_eq!(name_after(&output, before), whole, "{output:?}");
        }
        assert!(!output.contains(&format!("{whole}-2")), "{output:?}");
        // What an answer would write, without the break.
        assert_eq!(session.restore(&whole).plain_text, "Tormelvaux");
    }
}

#[test]
fn an_answer_restores_a_name_which_was_only_written_cut() {
    for seed in 0..24 {
        let mut session = TxtSession::with_seed([seed; 32]);
        let output = export(&mut session, "Vu M. Brice Tormel-\nvaux au greffe.");
        let given = name_after(&output, "M. ");
        let family = name_after(&output, &format!("{given} "));
        assert_eq!(
            session.restore(&family).plain_text,
            "Tormelvaux",
            "{output:?}"
        );
    }
}

#[test]
fn a_cut_name_is_the_same_in_the_next_document_of_the_case() {
    let mut session = TxtSession::with_seed([6; 32]);
    let first = export(&mut session, "M. Brice Tormel-\nvaux signe.");
    let second = export(
        &mut session,
        "Puis M. Tormelvaux revient, et M. Tor-\nmelvaux aussi.",
    );
    let family = name_after(&first, &format!("{} ", name_after(&first, "M. ")));
    assert_eq!(name_after(&second, "Puis M. "), family, "{second:?}");
    assert_eq!(name_after(&second, "et M. "), family, "{second:?}");
}

#[test]
fn a_capital_after_the_break_keeps_the_hyphen_in_the_name() {
    for seed in 0..24 {
        let output = export(
            &mut TxtSession::with_seed([seed; 32]),
            "Reçu de M. Brice Tormel-\nZarvil au mois de mars.",
        );
        absent(&output, &["Tormel", "Zarvil"]);
        assert_eq!(output.matches('-').count(), 1, "{output:?}");
        assert!(output.ends_with(" au mois de mars."), "{output:?}");
    }
}

#[test]
fn a_linking_word_after_the_hyphen_is_no_part_of_the_name() {
    let text = "M. Tormel vient. Que dit M. Tormel-\nil ? Voyez M. Tormel-\nlà.";
    let input = text.as_bytes();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let session = TxtSession::with_seed([2; 32]);
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    let plan = inspect_names(input, &report, &[]).unwrap();
    let keys: Vec<_> = plan.keys.iter().map(|k| k.original.as_str()).collect();
    assert_eq!(keys, ["Tormel"]);
}

#[test]
fn every_possible_cut_of_one_name_can_be_written() {
    let text = "M. Tormelvaux signe. M. To-\nrmelvaux, M. Tor-\nmelvaux, M. Torm-\nelvaux, \
                M. Torme-\nlvaux, M. Tormel-\nvaux, M. Tormelv-\naux et M. Tormelva-\nux.";
    for seed in 0..64 {
        let output = export(&mut TxtSession::with_seed([seed; 32]), text);
        absent(&output, &["Tor", "vaux"]);
    }
}
