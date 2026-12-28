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
        "Lieu : Cour d'appel",
        "Lieu : Conseil de prud'hommes",
        "Il est né à Dimanche.",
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

/// What may follow these words is where somebody was born or lives.
const LIVING: [&str; 4] = [
    "Il est né à {}.",
    "Demba Ducrocq habite à {}.",
    "Demba Ducrocq, demeurant à {}.",
    "Il est domicilié à {}.",
];

/// The communes of the official list whose name holds one of the words which
/// elsewhere are no town.
fn communes_with_such_a_word() -> Vec<String> {
    const WORDS: &str = "neant non aucun aucune sans inconnu inconnue idem voir noel paques \
        toussaint pentecote domicile lui elle partir lundi mardi mercredi jeudi vendredi samedi \
        dimanche visioconference visio teletravail distance chez cabinet etude greffe siege \
        bureau tribunal cour conseil prefecture";
    let words: Vec<&str> = WORDS.split_whitespace().collect();
    include_str!("../data/places/communes.txt")
        .lines()
        .filter(|name| {
            name.split(|c: char| !c.is_alphabetic()).any(|part| {
                let folded = part.replace(['é', 'è', 'ë'], "e");
                words.contains(&folded.as_str())
            })
        })
        .map(official)
        .collect()
}

/// The list is in small letters: a name as a document writes it.
fn official(name: &str) -> String {
    let mut written = String::new();
    let mut start = 0;
    for (at, c) in name.char_indices().chain([(name.len(), ' ')]) {
        if !matches!(c, ' ' | '-' | '\'') {
            continue;
        }
        let part = &name[start..at];
        let particle = start > 0
            && [
                "sur", "sous", "les", "la", "le", "de", "des", "du", "en", "aux", "d", "l", "et",
            ]
            .contains(&part);
        let mut letters = part.chars();
        match letters.next() {
            Some(first) if !particle => written.extend(first.to_uppercase()),
            Some(first) => written.push(first),
            None => {}
        }
        written.push_str(letters.as_str());
        if at < name.len() {
            written.push(c);
        }
        start = at + c.len_utf8();
    }
    written
}

/// Nothing which was hidden after these words becomes readable. Only "Cabinet",
/// "Dimanche" and "Elle" alone, and a court or an office named in full, stay.
#[test]
fn what_follows_born_or_living_stays_hidden() {
    let mut towns: Vec<String> = [
        "Chez-Nadaud",
        "Chez Nadaud",
        "Saint-Noël",
        "La Cour",
        "Cour-Cheverny",
        "Cour-et-Buis",
        "Le Bureau",
        "Zorvaque-le-Dimanche",
    ]
    .map(String::from)
    .to_vec();
    let listed = communes_with_such_a_word();
    assert!(listed.len() > 20, "{listed:?}");
    towns.extend(listed);
    let mut shown = Vec::new();
    for town in &towns {
        for context in LIVING {
            let (asked, output) = copy(&context.replace("{}", town));
            if asked != 0 || output.contains(town.as_str()) {
                shown.push((context, town.clone(), asked, output));
            }
        }
        let (asked, output) = copy(&format!("Ville : {town}"));
        if output.contains(town.as_str()) {
            shown.push(("Ville : {}", town.clone(), asked, output));
        }
    }
    assert!(shown.is_empty(), "{} {shown:#?}", shown.len());
    for line in [
        "Il est domicilié au Cabinet.",
        "Il est né à Dimanche.",
        "Il habite à Elle.",
    ] {
        let (asked, output) = copy(line);
        assert!(
            asked == 0 && output.contains(line),
            "{line} {asked} {output}"
        );
    }
}

#[test]
fn chez_somebody_is_a_hamlet_after_a_cue_and_a_question_under_a_label() {
    for line in [
        "Le lieu-dit Chez Nadaud est concerné.",
        "Lieu-dit Chez Nadaud",
        "Demba Ducrocq habite à Chez Nadaud.",
    ] {
        let (asked, output) = copy(line);
        assert!(
            asked == 0 && !output.contains("Nadaud"),
            "{line} {asked} {output}"
        );
    }
    for line in [
        "Domicile : Chez Nadaud",
        "Ville : Chez-Nadaud",
        "Commune : Chez Nadaud",
    ] {
        let (asked, output) = copy(line);
        assert!(
            asked > 0 && !output.contains("Nadaud"),
            "{line} {asked} {output}"
        );
    }
    for line in [
        "Il loge chez M. Ducrocq.",
        "Il loge chez sa mère.",
        "Domicile : chez sa mère",
    ] {
        let (asked, output) = copy(line);
        assert!(
            asked == 0 && output.contains("chez "),
            "{line} {asked} {output}"
        );
    }
}

/// Every commune of the official list which opens on "L'", one document for each
/// way of announcing it.
#[test]
fn a_commune_opening_on_an_elided_article_is_hidden_article_and_all() {
    let towns: Vec<String> = include_str!("../data/places/communes.txt")
        .lines()
        .filter(|name| name.starts_with("l'"))
        .map(official)
        .collect();
    assert!(towns.len() > 70, "{}", towns.len());
    let contexts: Vec<&str> = LIVING
        .into_iter()
        .chain([
            "Ville : {}",
            "Fait à {}, le 3 mars 2026.",
            "La mairie de {} a répondu.",
        ])
        .collect();
    let mut shown = Vec::new();
    for context in contexts {
        for (curly, capitals) in [(false, false), (true, false), (false, true)] {
            let written: Vec<String> = towns
                .iter()
                .map(|town| {
                    let town = if curly {
                        town.replace('\'', "’")
                    } else {
                        town.clone()
                    };
                    if capitals { town.to_uppercase() } else { town }
                })
                .collect();
            let lines: Vec<String> = written
                .iter()
                .map(|town| context.replace("{}", town))
                .collect();
            let (asked, output) = copy(&lines.join("\r\n"));
            // Article and name go together: no "L'" is left before a pseudonym.
            let left: Vec<_> = written
                .iter()
                .filter(|town| output.contains(town.as_str()))
                .collect();
            if asked != 0 || !left.is_empty() || output.contains(" L'") || output.contains(" L’")
            {
                shown.push((context, curly, capitals, asked, left.len(), output));
            }
        }
    }
    assert!(shown.is_empty(), "{} {shown:#?}", shown.len());
}

#[test]
fn an_unlisted_town_on_an_elided_article_follows_the_other_towns() {
    for line in [
        "Demba Ducrocq, à L'Orbière ;",
        "Ville : L’Orbière",
        "Il est né à L'Orbière.",
        "Fait à L'ORBIERE, le 3 mars 2026.",
        "La mairie de L'Orbiere a répondu.",
    ] {
        let (asked, output) = copy(line);
        let upper = output.to_uppercase();
        assert!(
            asked == 0 && !upper.contains("ORBI"),
            "{line} {asked} {output}"
        );
    }
}

#[test]
fn a_small_article_before_an_ordinary_word_is_left_as_it_was() {
    // The town after the hospital is hidden, the word before it stays.
    let (asked, output) = copy("Il habite à l'Hôpital Saint-Vaury.");
    assert!(
        asked == 0 && output.contains("à l'Hôpital ") && !output.contains("Vaury"),
        "{asked} {output}"
    );
    for line in [
        "Il écrit à l'Assemblée.",
        "Il est né à l'hôpital.",
        "Il est né à l'Hôpital.",
        "Le matériel est situé à l'étage.",
        "Fait à l'amiable.",
        "Il est entendu à l'audience.",
        "La mairie de l'arrondissement a répondu.",
    ] {
        let (asked, output) = copy(line);
        assert!(
            asked == 0 && output.contains(line),
            "{line} {asked} {output}"
        );
    }
}
