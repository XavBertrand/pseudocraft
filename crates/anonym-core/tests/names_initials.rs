//! An initial before or after a name never stays the real one by itself, and
//! the abbreviated writing restores exactly. Invented names only.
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
    let ready = prepare_export(session, input, &report, &[], &answers).unwrap();
    let output = String::from_utf8(session.rewrite(input, ready).unwrap().bytes).unwrap();
    assert_eq!(session.restore(&output).plain_text, text, "{output}");
    output
}

/// The word written right after `before` in the output.
fn after<'a>(output: &'a str, before: &str) -> &'a str {
    let rest = &output[output.find(before).expect(before) + before.len()..];
    rest.split([' ', ',', '.', '\n', ';']).next().unwrap()
}

fn first(word: &str) -> char {
    word.chars().next().unwrap()
}

#[test]
fn an_initial_follows_the_replacement_given_name_in_every_writing() {
    for seed in 0..24 {
        let mut session = TxtSession::with_seed([seed; 32]);
        let text = "Mme Claire Vautrin signe. Reçu de C. Vautrin ; puis C.Vautrin, et \
                    Vautrin C. a relu.\n";
        let output = export(&mut session, text);
        assert!(!output.contains("Vautrin"), "{output}");
        let given = after(&output, "Mme ");
        let initial = first(given);
        let family = after(&output, &format!("{given} "));
        for writing in [
            format!("{initial}. {family} ;"),
            format!("{initial}.{family},"),
            format!("{family} {initial}. a relu"),
        ] {
            assert!(output.contains(&writing), "{writing} in {output}");
        }
    }
}

#[test]
fn a_civil_title_is_never_an_initial() {
    let text = "M. Marc Delmas vient. M. Delmas signe, Me Delmas plaide, Dr Delmas note.\n";
    let output = export(&mut TxtSession::with_seed([3; 32]), text);
    let family = after(&output, "Me ");
    for writing in [
        format!("M. {family} signe"),
        format!("Me {family} plaide"),
        format!("Dr {family} note"),
    ] {
        assert!(output.contains(&writing), "{writing} in {output}");
    }
}

#[test]
fn compound_and_accented_initials_follow_their_given_name() {
    for text in [
        "Mme Élodie Martin vient. É. Martin signe et E. Martin relit.\n",
        "M. Jean-Pierre Caron vient. J.-P. Caron signe et J-P Caron relit.\n",
    ] {
        for seed in 0..8 {
            let output = export(&mut TxtSession::with_seed([seed; 32]), text);
            for real in ["É. ", "E. ", "J.-P.", "J-P"] {
                // The real letters only remain when the replacement has them.
                let title = if text.starts_with("Mme") {
                    "Mme "
                } else {
                    "M. "
                };
                let initials: Vec<char> = after(&output, title).split('-').map(first).collect();
                if output.contains(real) {
                    assert!(
                        real.chars()
                            .filter(|c| c.is_alphabetic())
                            .eq(initials.iter().copied()),
                        "{real} in {output}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_initial_of_an_unknown_given_name_is_never_the_real_one() {
    for text in [
        "M. Vautrin vient. Reçu de C. Vautrin ; lu par C. Vautrin.\n",
        "Mme Claire Vautrin et Mme Cécile Vautrin. Reçu de C. Vautrin ; lu par C. Vautrin.\n",
    ] {
        for seed in 0..48 {
            let output = export(&mut TxtSession::with_seed([seed; 32]), text);
            let initial = after(&output, "Reçu de ");
            assert!(
                !initial.starts_with('C') || text.contains("Cécile"),
                "{output}"
            );
            assert_eq!(initial, after(&output, "lu par "), "{output}");
            assert!(initial != "M", "{output}");
        }
    }
}

#[test]
fn an_abbreviated_writing_keeps_its_replacement_in_the_next_document() {
    let mut session = TxtSession::with_seed([5; 32]);
    let first_output = export(
        &mut session,
        "Mme Claire Vautrin et M. Vautrin. C. Vautrin signe.\n",
    );
    let second = export(&mut session, "M. Vautrin vient. C. Vautrin signe.\n");
    // What stands before "signe" at the end of each document.
    let abbreviated = |output: &str| {
        let head = &output[..output.rfind(" signe").unwrap()];
        let family = head.rsplit(' ').next().unwrap();
        let initial = head[..head.len() - family.len()]
            .trim_end()
            .rsplit(' ')
            .next()
            .unwrap();
        format!("{initial} {family}")
    };
    assert_eq!(
        abbreviated(&first_output),
        abbreviated(&second),
        "{first_output} / {second}"
    );
    let restored = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        restored.restore(&second).plain_text,
        "M. Vautrin vient. C. Vautrin signe.\n"
    );
}

#[test]
fn an_initial_finds_its_given_name_beside_a_compound_surname() {
    for seed in 0..12 {
        let text = "Mme Élise Martel-Durand signe. Reçu de É. Martel ; fin.\n";
        let output = export(&mut TxtSession::with_seed([seed; 32]), text);
        let given = after(&output, "Mme ");
        let initial = after(&output, "Reçu de ");
        assert_eq!(first(initial), first(given), "{output}");
    }
}

/// "H. Perrin" drawn as "M. …" would be written like "M. Perrin": two originals
/// under one replacement, which the export guard refuses.
#[test]
fn an_initial_is_never_drawn_as_the_title_monsieur() {
    let text = "Suite à la demande de Hugo Perrin, H. Perrin confirme. M. Perrin reconnaît.\n";
    let output = export(&mut TxtSession::with_seed([3; 32]), text);
    let given = after(&output, "demande de ");
    let family = after(&output, &format!("{given} "));
    assert!(
        output.contains(&format!(", {}. {family} confirme", first(given))),
        "{output}"
    );
    assert!(
        output.contains(&format!("M. {family} reconnaît")),
        "{output}"
    );
    for seed in 0..=255 {
        export(&mut TxtSession::with_seed([seed; 32]), text);
    }
}

/// An initial the copy replaces is not offered as a possible miss.
#[test]
fn a_replaced_initial_is_not_a_possible_miss() {
    for text in [
        "Une copie a été remise à G. Silvane-Prélot, qui a demandé un délai.\n",
        "Une copie a été remise à Silvane-Prélot G. qui a demandé un délai.\n",
        "Une copie a été remise à J.-P. Silvane-Prélot, qui a demandé un délai.\n",
    ] {
        let session = TxtSession::with_seed([7; 32]);
        let name = text
            .split("à ")
            .nth(1)
            .unwrap()
            .split([',', 'q'])
            .next()
            .unwrap()
            .trim();
        let start = text.find(name).unwrap();
        let archive = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
            "source_sha256": format!("{:x}", Sha256::digest(text)),
            "complete": true, "window_count": 1, "decoded_unique_rows": 1,
            "rows": [{"label": "person", "score": 0.96, "utf8": [start, start + name.len()],
                "chars": [text[..start].chars().count(),
                    text[..start + name.len()].chars().count()]}],
        }))
        .unwrap();
        let input = text.as_bytes();
        let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
        let plan = inspect_names(input, &report, &[]).unwrap();
        let listed: Vec<&str> = plan
            .candidates
            .iter()
            .map(|c| &text[c.span.start..c.span.end])
            .collect();
        let (standard, _) = inspect_standard_review(&session, input, &report, &[]).unwrap();
        let answers = vec![ReviewDecision::Automatic; standard.identifier_reviews().len()];
        let ready = prepare_export(&session, input, &report, &[], &answers).unwrap();
        let mut session = session;
        let output = String::from_utf8(session.rewrite(input, ready).unwrap().bytes).unwrap();
        assert!(
            !output.contains("G. ") && !output.contains("J.-P."),
            "{output}"
        );
        assert!(
            listed.iter().all(|word| word.chars().count() > 1),
            "{listed:?} {output}"
        );
    }
}
