//! A fictitious name keeps the elision of the text around it, and never takes a
//! real name of the case. Invented names only.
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

/// The capitalized words which replaced each real one, by their position.
fn replaced(source: &str, output: &str) -> Vec<(String, String)> {
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphabetic())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (before, after) = (words(source), words(output));
    assert_eq!(before.len(), after.len(), "{output}");
    before
        .into_iter()
        .zip(after)
        .filter(|(a, b)| a != b)
        .collect()
}

fn vowel(word: &str) -> bool {
    word.starts_with(|c: char| "AEIOUYÉÈÀÂÎÔŒÆ".contains(c))
}

#[test]
fn a_replacement_starts_like_the_real_word_and_never_with_h() {
    // Every word keeps its neighbours, so "d'" and "de" stay correct.
    let text = "La note de Rémi Vautrin cite l'avis d'Anne Ozanne. Mme Élise Perrin, M. \
                Olivier Caron et M. Hugo Lemaire signent à Albi, puis à Nantes.\n";
    for seed in 0..64 {
        let output = export(&mut TxtSession::with_seed([seed; 32]), text);
        for (real, fictitious) in replaced(text, &output) {
            assert!(!fictitious.starts_with('H'), "{real} -> {fictitious}");
            let expected = vowel(&real) || real.starts_with('H');
            assert_eq!(
                vowel(&fictitious),
                expected,
                "{real} -> {fictitious} in {output}"
            );
        }
    }
}

#[test]
fn a_replacement_never_takes_a_real_name_of_the_case() {
    let first = "Mme Odile Martin, M. Paul Bernard et Mme Anne Petit signent.\n";
    let second = "M. Victor Delaunay, Mme Camille Roche, M. Denis Caron et Mme Lucie Perrin.\n";
    let real = ["Odile", "Martin", "Paul", "Bernard", "Anne", "Petit"];
    for seed in 0..200 {
        let mut session = TxtSession::with_seed([seed; 32]);
        export(&mut session, first);
        let output = export(&mut session, second);
        for word in output.split(|c: char| !c.is_alphabetic()) {
            assert!(!real.contains(&word), "{word} in {output}");
        }
    }
}

/// A real "H" sounds as the document writes it: "de Hugo" keeps a consonant,
/// "d'Hervé" a vowel.
#[test]
fn a_real_h_follows_the_elision_the_text_writes() {
    let text = "La demande de Hugo Lemaire et l'avis d'Hervé Caron sont joints.\n";
    for seed in 0..64 {
        let output = export(&mut TxtSession::with_seed([seed; 32]), text);
        let after = |lead: &str| {
            let rest = &output[output.find(lead).expect(lead) + lead.len()..];
            rest.chars().next().unwrap().to_string()
        };
        assert!(!vowel(&after("demande de ")), "{output}");
        assert!(vowel(&after("avis d'")), "{output}");
    }
}

/// A town the user was asked about keeps the elisions like any other.
#[test]
fn an_asked_town_keeps_its_family_of_first_letter() {
    let text = "La réunion de Bordeaux et la visite à Bordeaux sont reportées.\n";
    for seed in 0..64 {
        let output = export(&mut TxtSession::with_seed([seed; 32]), text);
        let rest = &output[output.find("réunion de ").expect("kept") + "réunion de ".len()..];
        assert!(!rest.starts_with("Bordeaux"), "{output}");
        let first = rest.chars().next().unwrap().to_string();
        assert!(!vowel(&first) && first != "H", "{output}");
    }
}
