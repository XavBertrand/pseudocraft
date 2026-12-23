//! What one choice of the user costs on a long invented document. Run with
//! `cargo test --release -p anonym-service --features
//! nominal-dictionary,neural-replay names_speed -- --ignored --nocapture`.
use super::{names::NameAction, *};
use crate::{
    document::{self, Loaded},
    storage::tests::open,
};
use anonym_core::nemo_replay::c11_archive::c11_replay_engine;
use sha2::{Digest, Sha256};
use std::{fmt::Write, fs, time::Instant};

const GIVEN: [&str; 10] = [
    "Claire", "Hugo", "Bilal", "Solenne", "Armand", "Odile", "Pauline", "Hervé", "Élise", "Jeanne",
];
const HEADS: [&str; 10] = [
    "Mont", "Ker", "Tess", "Val", "Bel", "Orv", "Zar", "Qor", "Dau", "Sol",
];
const TAILS: [&str; 8] = [
    "reval", "jan", "andier", "morin", "castel", "ane", "vil", "brel",
];

fn surname(at: usize) -> String {
    format!("{}{}", HEADS[at % 10], TAILS[(at / 10 + at) % 8])
}
fn town(at: usize) -> String {
    format!("{}ville-{}", HEADS[at % 10], TAILS[at % 8])
}
fn firm(at: usize) -> String {
    format!("{}ix{}", HEADS[at % 10], TAILS[(at + 3) % 8])
}

/// A dossier of at least `tokens` words and signs, and what the model saw.
fn dossier(tokens: usize) -> (String, Vec<(&'static str, String)>) {
    let mut text = String::new();
    let mut seen = std::collections::BTreeSet::new();
    let count = |text: &str| {
        text.split_whitespace().count() + text.chars().filter(|c| c.is_ascii_punctuation()).count()
    };
    let mut at = 0;
    let mut counted = 0;
    while counted < tokens {
        let person = format!("{} {}", GIVEN[at % 10], surname(at % 45));
        let other = format!("{} {}", GIVEN[(at + 3) % 10], surname((at + 7) % 45));
        let (place, company) = (town(at % 14), firm(at % 9));
        let paragraph = format!(
            "{}. Madame {person}, née le {} mars 19{} à {place}, demeurant {} rue des Cardeurs, \
99410 {place}, expose que la société {company} n'a pas exécuté les travaux convenus. Le devis a \
été transmis à Monsieur {other} le {} octobre 2023 sous le dossier n° 47/{:05}, et Rose confirme \
que la réserve a été inondée, et {} atteste que la canalisation se trouve dans les parties \
communes. La facture reste due malgré les relances adressées au siège, à {}. Elle demande le \
remboursement des réparations ainsi qu'une baisse du loyer pour les mois de fermeture, sous \
réserve de tous autres droits et actions. Contact : {}@exemple.fr, 06 12 34 {:02} {:02}.\r\n\r\n",
            at + 1,
            1 + at % 27,
            60 + at % 30,
            1 + at % 90,
            1 + at % 27,
            8000 + at % 60,
            GIVEN[(at + 5) % 10],
            town((at + 4) % 14),
            surname(at % 45).to_lowercase(),
            at % 100,
            (at * 7) % 100,
        );
        counted += count(&paragraph);
        text.push_str(&paragraph);
        seen.insert(("person", person));
        seen.insert(("person", other));
        seen.insert(("person", "Rose".to_owned()));
        seen.insert(("city", place));
        seen.insert(("organization_name", company));
        at += 1;
    }
    (text, seen.into_iter().collect())
}

/// One decoded row per writing of each value, without overlaps.
fn capture(text: &str, seen: &[(&str, String)]) -> Vec<u8> {
    let mut chars = vec![0; text.len() + 1];
    for (count, (at, c)) in text.char_indices().enumerate() {
        chars[at] = count;
        chars[at + c.len_utf8()] = count + 1;
    }
    let mut rows: Vec<(usize, usize, &str)> = seen
        .iter()
        .flat_map(|(label, value)| {
            text.match_indices(value.as_str())
                .map(move |(at, _)| (at, at + value.len(), *label))
        })
        .collect();
    rows.sort_unstable();
    let mut end = 0;
    rows.retain(|row| {
        let free = row.0 >= end;
        if free {
            end = row.1;
        }
        free
    });
    let rows: Vec<_> = rows
        .into_iter()
        .map(|(from, to, label)| {
            serde_json::json!({"label": label, "score": 0.96, "utf8": [from, to],
                "chars": [chars[from], chars[to]]})
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text)),
        "complete": true, "window_count": 1,
        "decoded_unique_rows": rows.len(), "rows": rows,
    }))
    .unwrap()
}

fn timed<T>(label: &str, run: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let value = run();
    let mut line = String::new();
    let _ = write!(
        line,
        "{label:<44}{:>9.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    println!("{line}");
    value
}

#[test]
#[ignore = "a measure, meaningful in release only"]
fn names_speed() {
    for (name, tokens) in [("120 windows", 11_520), ("200 pages", 115_000)] {
        let (text, seen) = dossier(tokens);
        println!("\n== {name}: {} bytes", text.len());
        let temp = tempfile::tempdir().unwrap();
        let mut store = open(&temp.path().join("cases.db"));
        let case = store.create_case("synthetique").unwrap().id;
        let source = temp.path().join("long.txt");
        fs::write(&source, &text).unwrap();
        let revision = store.case(&case).unwrap().active_revision;
        let loaded = document::load(&source).unwrap();
        #[cfg(not(feature = "ocr-preview"))]
        let Loaded::Review(input) = loaded;
        #[cfg(feature = "ocr-preview")]
        let Loaded::Review(input) = loaded else {
            panic!("text")
        };
        let archive = capture(&text, &seen);
        let mut engine = c11_replay_engine(text.as_bytes(), &archive).unwrap();
        let mut draft = timed("inspection, without inference", || {
            store
                .txt_inspection(&case, &revision)
                .unwrap()
                .inspect_loaded_names(input, &mut engine)
                .unwrap()
        });

        let base = timed("names_plan", || draft.names_plan().unwrap());
        println!(
            "   {} names, {} candidates, {} values",
            base.keys.len(),
            base.candidates.len(),
            base.values.len()
        );
        timed("names_review (one of the two of a choice)", || {
            store.names_review(&draft, &[]).unwrap()
        });
        let actions = [NameAction::IsName { key: "rose".into() }];
        let review = timed("decide_names: two names_review", || {
            store.names_review(&draft, &[]).unwrap();
            store.names_review(&draft, &actions).unwrap()
        });
        let answers = vec![ReviewDecision::Substitute; review.standard.identifier_reviews().len()];
        println!("   {} standard questions", answers.len());
        let prepared = timed("preparation: prepare_names_actions", || {
            store
                .prepare_names_actions(&draft, &actions, &answers)
                .unwrap()
        });
        *draft.report_mut() = prepared;
        timed("preparation: preview_txt", || {
            store.preview_txt(&case, &revision, &mut draft).unwrap()
        });
    }
}
