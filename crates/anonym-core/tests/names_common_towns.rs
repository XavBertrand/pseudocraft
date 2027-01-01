//! A town whose name is also an ordinary word, shown by the words around it.
#![cfg(all(feature = "nominal-dictionary", feature = "nemo-replay"))]
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        TxtSession,
        nominal_dictionary::{inspect_names, inspect_standard_review},
    },
};
use sha2::{Digest, Sha256};

/// What a document without any model observation hides and asks, as written,
/// each occurrence in order.
fn review(text: &str) -> (Vec<&str>, Vec<&str>) {
    let session = TxtSession::with_seed([5; 32]);
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
    }))
    .unwrap();
    let input = text.as_bytes();
    let report = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    let plan = inspect_names(input, &report, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, input, &report, &[]).unwrap();
    let mut hidden: Vec<_> = plan.values.iter().map(|v| v.span).collect();
    hidden.sort_unstable();
    let mut asked: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|d| d.span())
        .collect();
    asked.sort_unstable();
    let written = |spans: Vec<anonym_core::txt::ByteSpan>| {
        spans.into_iter().map(|s| &text[s.start..s.end]).collect()
    };
    (written(hidden), written(asked))
}

#[test]
fn a_clear_preposition_hides_a_town_which_is_also_a_word() {
    for text in [
        "La réunion se tient à Bordeaux ce lundi.",
        "Ils roulent vers Bordeaux puis reviennent.",
        "La liaison entre Bordeaux et Toulouse est suspendue.",
        "Il attend depuis Bordeaux sa réponse.",
        "Le convoi va jusqu'à Bordeaux sans arrêt.",
        "Elle loge près de Bordeaux depuis mars.",
    ] {
        let (hidden, asked) = review(text);
        assert!(hidden.contains(&"Bordeaux"), "{text}: {hidden:?}");
        assert!(asked.is_empty(), "{text}: {asked:?}");
    }
}

#[test]
fn a_list_with_a_sure_place_hides_it_too() {
    let (hidden, asked) = review("Les audiences à Toulouse, Tours et Pau sont closes.");
    assert_eq!(hidden, ["Toulouse", "Tours", "Pau"]);
    assert!(asked.is_empty(), "{asked:?}");
}

#[test]
fn once_shown_it_is_hidden_wherever_it_is_written_inside_a_sentence() {
    let text = "Il attend à Tours. Le greffe de Tours confirme.\n\
                Tours de table : aucun. Deux tours de garde.";
    let (hidden, asked) = review(text);
    assert_eq!(hidden, ["Tours", "Tours"]);
    // The one which opens a sentence may be the word: it is asked.
    assert_eq!(asked, ["Tours"]);
}

#[test]
fn of_and_on_alone_prove_nothing() {
    for text in ["Le dossier de Tours est clos.", "Un avis sur Tours suit."] {
        let (hidden, asked) = review(text);
        assert!(hidden.is_empty(), "{text}: {hidden:?}");
        assert_eq!(asked, ["Tours"], "{text}");
    }
}

#[test]
fn a_recognized_person_wins_over_the_town() {
    let (hidden, _) = review("Le pli est remis à M. Paul Tours ce jour.");
    assert!(hidden.is_empty(), "{hidden:?}");
}

#[test]
fn capitals_of_a_whole_line_prove_nothing_for_an_ordinary_word() {
    for text in [
        "NOTE DE FRAIS\nLe montant reste dû.",
        "ÉTAT SUR FRAIS ET DÉPENS\nLe montant reste dû.",
    ] {
        let (hidden, asked) = review(text);
        assert!(hidden.is_empty() && asked.is_empty(), "{text}: {asked:?}");
    }
    // With another clue it is still asked, never silently hidden.
    let (hidden, asked) = review("DÉPLACEMENT À TOURS\nLe montant reste dû.");
    assert!(hidden.is_empty(), "{hidden:?}");
    assert_eq!(asked, ["TOURS"]);
}

#[test]
fn a_word_which_heads_a_longer_name_is_not_taken_for_the_town() {
    // "Forges" is a town and a word: here it opens the name of a company.
    let (hidden, _) = review("Demander à Forges de la Clairière Sèche un canal unique.");
    assert!(!hidden.contains(&"Forges"), "{hidden:?}");
    let text = "La société Forges de la Clairière Sèche écrit. Demander à Forges de la \
                Clairière Sèche un canal.";
    let (hidden, _) = review(text);
    assert_eq!(hidden, ["Forges de la Clairière Sèche"; 2]);
    // Shown as a town elsewhere, the longer name still stays whole.
    let text = "Il roule vers Forges ce soir. La société Forges de la Clairière Sèche écrit.";
    let (hidden, _) = review(text);
    assert_eq!(hidden, ["Forges", "Forges de la Clairière Sèche"]);
}
