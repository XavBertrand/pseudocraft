#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! A town the official list does not have is hidden where the words around it
//! announce a place. Invented names only.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ReviewDecision, TxtSession,
        nominal_dictionary::{inspect_standard_review, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

/// Every occurrence of the town is what the model saw, inside words too. Each
/// question takes `answer`.
fn copy_of(text: &str, town: &str, label: &str) -> (usize, String) {
    let answer = ReviewDecision::Substitute;
    let rows: Vec<_> = text
        .match_indices(town)
        .filter(|_| !label.is_empty())
        .map(|(at, value)| {
            let end = at + value.len();
            let chars = [text[..at].chars().count(), text[..end].chars().count()];
            json!({"label":label,"score":0.96,"utf8":[at,end],"chars":chars})
        })
        .collect();
    let capture = serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap();
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(text.as_bytes(), &capture, &session, &[]).unwrap();
    let (standard, _) = inspect_standard_review(&session, text.as_bytes(), &report, &[]).unwrap();
    let asked = standard.identifier_reviews().len();
    let answers = vec![answer; standard.identifier_reviews().len()];
    let ready = prepare_export(&session, text.as_bytes(), &report, &[], &answers)
        .unwrap_or_else(|error| panic!("{text}: {}", error.code()));
    let mut session = TxtSession::with_seed([42; 32]);
    let result = session
        .rewrite(text.as_bytes(), ready)
        .unwrap_or_else(|error| panic!("{text}: {}", error.code()));
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert_eq!(result.restore(&output).plain_text, text);
    (asked, output)
}

/// The copy of a short file which holds `line`, and the questions it took.
fn copy(line: &str) -> (usize, String) {
    let text = format!(
        "Les noms et lieux figurant au dossier sont :\r\nM. Demba Ducrocq est présent.\r\n{line}\r\n"
    );
    copy_of(&text, "", "")
}

const TOWNS: [&str; 5] = [
    "Zorvaque",
    "Zorvaque-en-Bréhaigne",
    "ZORVAQUE-EN-BRÉHAIGNE",
    "Zorvaque-en-Brehaigne",
    "Zorvaque-en-\nBréhaigne",
];

#[test]
fn a_town_a_context_announces_is_hidden_without_a_question() {
    let contexts = [
        "Demba Ducrocq, à {} ;",
        "Ville : {}",
        "Commune\n{}",
        "Lieu de naissance : {}",
        "Domicile :\t{}",
        "Fait à {}, le 3 mars 2026.",
        "{}, le 3 mars 2026",
        "Il est né à {}.",
        "Elle est domiciliée à {}, depuis mars.",
        "Une société située à {} a répondu.",
        "La commune de {} a répondu.",
        "La mairie de {} a répondu.",
        "Le lieu-dit {} est concerné.",
        "Nom\nVille\nDemba Ducrocq\n{}",
        "Nom\tVille\nDemba Ducrocq\t{}",
    ];
    let mut shown = Vec::new();
    for context in contexts {
        for town in TOWNS {
            let (asked, output) = copy(&context.replace("{}", town));
            let upper = output.to_uppercase();
            if asked != 0
                || upper.contains("ZORVAQUE")
                || upper.contains("BREHAIGNE")
                || upper.contains("BRÉHAIGNE")
            {
                shown.push((context, town, asked, output));
            }
        }
    }
    assert!(shown.is_empty(), "{} {shown:#?}", shown.len());
}

#[test]
fn a_composed_town_alone_is_asked_and_hidden_everywhere() {
    for town in [
        "Zorvaque-en-Bréhaigne",
        "Zorvaque-sur-Orbe",
        "Zorvaque-lès-Orbe",
        "Zorvaque-sous-Orbe",
        "Zorvaque-la-Forêt",
        "Zorvaque-aux-Chênes",
    ] {
        let (asked, output) = copy(&format!("Elle vient de {town}.\nPuis {town} a répondu."));
        assert!(asked > 0 && !output.contains("Zorvaque"), "{town} {output}");
    }
}

#[test]
fn what_is_no_town_takes_no_question() {
    for line in [
        "Il écrit à Madame.",
        "Il écrit à Monsieur Ducrocq.",
        "Demba Ducrocq, à Noël, sera absent.",
        "Demba Ducrocq, à Pâques.",
        "Fait à la demande de la société.",
        "Il est né à l'Assemblée.",
        "Lieu : à définir",
        "Lieu : Bureau du Maire",
        "Ville : néant",
        "Ville : Néant",
        "Ville :",
        "Résidence : non",
        "Marie-de-Lourdes a signé.",
        "Vendredi, le 3 mars 2026",
        "Convocation, le 03/03/2026",
        "Licencié, le 03/03/2026",
        "Lieu : Visioconférence",
        "Lieu : Télétravail",
        "Il est domicilié au Cabinet.",
        "Ville : Idem",
        "Lieu de naissance : Espagne",
        "Ville : Tribunal Judiciaire",
    ] {
        let (asked, output) = copy(line);
        let kept = output.lines().last().unwrap().trim();
        let named = line.contains("Ducrocq") || line.contains("Marie");
        assert!(
            asked == 0 && (named || kept == line),
            "{line:?} {asked} {output}"
        );
    }
}

#[test]
fn a_company_form_and_a_numeric_date_still_announce_the_town() {
    for line in [
        "Société Vernex SARL, à Rocbruyant.",
        "La société Vernex, à Rocbruyant.",
        "Rocbruyant, le 03/03/2026",
        "Rocbruyant, le 3.3.26",
        "Elle vient de Martin-en-Bréhaigne.",
    ] {
        let (_, output) = copy(line);
        assert!(
            !output.contains("Rocbruyant") && !output.contains("Bréhaigne"),
            "{line} {output}"
        );
    }
}

#[test]
fn a_doubtful_value_under_a_town_label_is_asked_never_left() {
    for line in [
        "Ville : Grand Moulin",
        "Commune : Le Pré Neuf",
        "Lieu de naissance : Grand Moulin",
        "Domicile : Grand Moulin",
        "Résidence : Le Pré Neuf",
        "Le lieu-dit Grand Moulin est concerné.",
        "Nom\tVille\nDemba Ducrocq\tGrand Moulin",
    ] {
        let (asked, output) = copy(line);
        assert!(
            asked > 0 && !output.contains("Moulin") && !output.contains("Pré Neuf"),
            "{line:?} {asked} {output}"
        );
    }
}
