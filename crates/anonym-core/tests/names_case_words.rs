//! What one document of a case teaches the next ones: names, not the ordinary
//! words their composed writings hold. Every example is invented.
#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, inspect_names, inspect_standard_review, prepare_export,
        },
    },
};
use sha2::{Digest, Sha256};

struct Exported {
    output: String,
    asked: usize,
}

fn export(session: &mut TxtSession, text: &str) -> Exported {
    let input = text.as_bytes();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let report = replay_c11_hybrid_before_s2(input, &archive, session, &[]).unwrap();
    let plan = inspect_names(input, &report, &[]).unwrap();
    // A name question is answered "a name": what is asked leaves hidden.
    let answered: Vec<_> = plan
        .keys
        .iter()
        .enumerate()
        .filter(|(_, key)| key.question)
        .map(|(at, _)| Decision {
            revision: plan.revision,
            name: NameDecision::IsName { key: KeyId(at) },
        })
        .collect();
    let (standard, _) = inspect_standard_review(session, input, &report, &answered).unwrap();
    let answers = vec![ReviewDecision::Automatic; standard.identifier_reviews().len()];
    let ready = prepare_export(session, input, &report, &answered, &answers).unwrap();
    let result = session.rewrite(input, ready).unwrap();
    let output = String::from_utf8(result.bytes).unwrap();
    assert_eq!(session.restore(&output).plain_text, text, "{output}");
    Exported {
        output,
        asked: plan.pending.len() + standard.identifier_reviews().len(),
    }
}

fn case(first: &str) -> TxtSession {
    let mut session = TxtSession::with_seed([7; 32]);
    export(&mut session, first);
    session
}

/// "Saint" taken from a composed name, an address or a town is no name alone.
#[test]
fn a_saint_taken_from_a_composed_writing_is_no_name() {
    let first = "Mme Caroline de Saint-Clair signe. Écrire à c.saint-clair@exemple.invalid.\n";
    for later in [
        "Mme de Saint-Clair répond.\n",
        "Caroline de Saint-Clair écrit à c.saint-clair@exemple.invalid.\n",
        "La fête de la Saint Jean approche, dit Mme de Saint-Clair.\n",
    ] {
        let out = export(&mut case(first), later);
        assert!(!out.output.contains("Clair"), "{}", out.output);
    }
}

#[test]
fn a_saint_written_alone_after_a_title_is_a_name() {
    let mut session = case("Mme Caroline de Saint-Clair signe.\n");
    let out = export(&mut session, "M. Saint confirme sa venue.\n");
    assert!(!out.output.contains("Saint"), "{}", out.output);
}

/// Articles and particles of a composed name never come back as questions.
#[test]
fn the_small_words_of_a_composed_name_ask_nothing_later() {
    let first = "M. Jean-Moulin-des-Ormes signe.\n";
    let later = "NOTE DES TRAVAUX\n\nLe parc ferme. La visite est reportée.\n";
    let out = export(&mut case(first), later);
    assert_eq!((out.asked, out.output.as_str()), (0, later));
}

/// An ordinary word of a composed name or of an organization is only looked
/// for with its whole group, or after a title.
#[test]
fn an_ordinary_word_of_a_group_is_not_looked_for_alone() {
    let first = "M. Jean-Moulin-des-Ormes signe. La société Gestion Cournebrise répond.\n";
    let later = "Le Bureau des Ormes Lisses classe le dossier de Gestion courante.\n";
    let out = export(&mut case(first), later);
    assert_eq!((out.asked, out.output.as_str()), (0, later));

    let out = export(&mut case(first), "M. Ormes viendra.\n");
    assert!(!out.output.contains("Ormes"), "{}", out.output);
    let out = export(&mut case(first), "Jean-Moulin-des-Ormes viendra.\n");
    for word in ["Jean", "Moulin", "Ormes"] {
        assert!(!out.output.contains(word), "{}", out.output);
    }
}

/// A word the case holds both as a town and as a name is read as the name: one
/// decision on those bytes, or the export fails.
#[test]
fn a_word_known_as_a_town_and_as_a_name_gets_one_decision() {
    let mut session = case("Il habite à Tours depuis mai.\n");
    export(&mut session, "M. Paul Tours signe.\n");
    let out = export(&mut session, "M. Tours confirme.\n");
    assert!(!out.output.contains("Tours"), "{}", out.output);
}
