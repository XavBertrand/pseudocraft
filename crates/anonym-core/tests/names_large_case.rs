//! A case keeps exporting however many names it holds. Invented names only.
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

/// Surnames no list holds, a third of them starting with a vowel.
fn surnames() -> Vec<String> {
    let starts = [
        "Brak", "Dorv", "Cheln", "Frimm", "Grolt", "Morb", "Plaxt", "Orv", "Ulm", "Ezn",
    ];
    let middles = ["a", "e", "i", "o", "u", "ai", "au", "ei", "oi", "ou"];
    let ends = [
        "lek", "rvan", "stic", "mbor", "ndax", "lbec", "rgol", "xim", "tzel", "vrot",
    ];
    let mut names = Vec::new();
    for end in ends {
        for start in starts {
            for middle in middles {
                names.push(format!("{start}{middle}{end}"));
            }
        }
    }
    names
}

const GIVEN: &[&str] = &[
    "Julie",
    "Claire",
    "Sophie",
    "Nathalie",
    "Isabelle",
    "Sandrine",
    "Caroline",
    "Delphine",
    "Mélanie",
    "Laetitia",
    "Virginie",
    "Aurélie",
    "Céline",
    "Charlotte",
    "Pauline",
    "Margaux",
    "Juliette",
    "Mathilde",
    "Camille",
    "Manon",
    "Léa",
    "Chloé",
    "Sarah",
    "Laura",
    "Émilie",
    "Audrey",
    "Élodie",
    "Marine",
    "Justine",
    "Morgane",
    "Clémence",
    "Agathe",
    "Lucie",
    "Inès",
    "Océane",
    "Anaïs",
    "Estelle",
    "Héloïse",
    "Victoire",
    "Capucine",
    "Julien",
    "Nicolas",
    "Sébastien",
    "Guillaume",
    "Mathieu",
    "Antoine",
    "Romain",
    "Maxime",
    "Alexandre",
    "Thomas",
    "Vincent",
    "Florian",
    "Adrien",
    "Quentin",
    "Bastien",
    "Damien",
    "Fabien",
    "Cyril",
    "Loïc",
    "Yannick",
    "Gaëtan",
    "Baptiste",
    "Clément",
    "Corentin",
    "Valentin",
    "Arnaud",
    "Thibault",
    "Aurélien",
    "Benjamin",
    "Raphaël",
    "Gabriel",
    "Arthur",
    "Louis",
    "Hugo",
    "Paul",
    "Jules",
    "Victor",
    "Simon",
    "Tristan",
    "Mickaël",
];

#[test]
fn a_case_of_a_thousand_names_exports_and_restores_every_document() {
    let mut session = TxtSession::with_seed([3; 32]);
    let names = surnames();
    assert_eq!(names.len(), 1000);
    let mut emitted = std::collections::BTreeSet::new();
    let mut documents = Vec::new();
    for (document, chunk) in names.chunks(100).enumerate() {
        let text: String = chunk
            .iter()
            .enumerate()
            .map(|(line, name)| {
                let given = GIVEN[(document * 7 + line) % GIVEN.len()];
                if line % 5 == 0 {
                    format!("Attestation de M. {given} {name}.\n")
                } else {
                    format!("Attestation de M. {name}.\n")
                }
            })
            .collect();
        // `export` checks the byte-exact restoration.
        let output = export(&mut session, &text);
        for (line, name) in chunk.iter().enumerate() {
            assert!(!output.contains(name.as_str()), "{name} in {output}");
            let written = output.lines().nth(line).unwrap().to_owned();
            assert!(
                emitted.insert(written.clone()) || line % 5 == 0,
                "{written}"
            );
        }
        documents.push((text, output));
    }
    // The full dictionary restores the first documents as well as the last.
    for (text, output) in documents {
        assert_eq!(session.restore(&output).plain_text, text);
    }
}
