//! Opt-in regression using the private passage.txt fixture, never committed.
//! Run locally from the repo root (no model needed):
//! PSEUDOCRAFT_PRIVATE_HENRI_PASSAGE=/absolute/path/to/passage.txt cargo test --locked --offline -p anonym-core --features nemo-c11,nemo-replay,identity-diagnostics --test c11_henri_ducobu_passage_prive -- --ignored

#![cfg(all(
    feature = "nemo-c11",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

use anonym_core::{
    nemo_replay::{ProductPhase, c11_archive::replay_c11_before_s2},
    txt::{ByteSpan, Category, TxtError, TxtSession},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Holder {
    Bertrand,
    Anne,
    Pauline,
    MrDucobu,
    Clementine,
}

#[derive(Clone, Copy)]
struct Mention {
    raw: &'static str,
    title: &'static str,
    label: &'static str,
    expected: Holder,
    must_reuse_surname: bool,
}

const fn mention(
    raw: &'static str,
    title: &'static str,
    label: &'static str,
    expected: Holder,
    must_reuse_surname: bool,
) -> Mention {
    Mention {
        raw,
        title,
        label,
        expected,
        must_reuse_surname,
    }
}

// Two name-only headings transcribed from the front of the same TXT.
// The excerpt is appended unchanged. Do not copy the rest of the front page.
const CONTEXT: &str = "Monsieur Bertrand Henri\nMadame Anne Ducobu\n\n";
use Holder::*;

const CASE: &[Mention] = &[
    mention("Bertrand Henri", "", "full_name", Bertrand, false),
    mention("Anne Ducobu", "", "full_name", Anne, false),
    mention("Mr Henri", "Mr ", "person", Bertrand, true),
    mention("Mme Ducobu", "Mme ", "person", Anne, true),
    mention("Pauline", "", "first_name", Pauline, false),
    mention("Mme Ducobu", "Mme ", "person", Anne, true),
    mention("M. Henri", "M. ", "person", Bertrand, true),
    mention("Pauline", "", "first_name", Pauline, false),
    mention("Anne\nDucobu Saladi", "", "full_name", Anne, false),
    mention("Pauline Henri", "", "full_name", Pauline, false),
    mention("Mr Henri", "Mr ", "person", Bertrand, true),
    mention("Pauline", "", "first_name", Pauline, false),
    mention("Mme Saladi-Ducobu", "Mme ", "person", Anne, true),
    mention("Mr Ducobu", "Mr ", "person", MrDucobu, false),
    mention("Clémentine", "", "first_name", Clementine, false),
];

#[test]
#[ignore = "requires a private local fixture not distributed with the repository"]
fn henri_ducobu_passage_reuses_the_right_alias_without_merging_holders() {
    let path = std::env::var_os("PSEUDOCRAFT_PRIVATE_HENRI_PASSAGE")
        .expect("indiquer le passage privé avec PSEUDOCRAFT_PRIVATE_HENRI_PASSAGE");
    let excerpt = std::fs::read_to_string(path).expect("extrait TXT UTF-8");
    assert_eq!(
        format!("{:x}", Sha256::digest(excerpt.as_bytes())),
        "d9887f682617e2f37a336a84ca047e04d48752432b9780b1fb2aa92a7af0abb5",
        "le fichier n’est pas l’extrait figé"
    );
    let source = format!("{CONTEXT}{excerpt}");
    let mut cursor = 0;
    let mut mentions = Vec::new();
    let rows: Vec<_> = CASE
        .iter()
        .copied()
        .map(|m| {
            let start = cursor
                + source[cursor..]
                    .find(m.raw)
                    .expect("mention absente de l’extrait");
            let end = start + m.raw.len();
            cursor = end;
            mentions.push((
                m,
                ByteSpan {
                    start: start + m.title.len(),
                    end,
                },
            ));
            // Only observable geometry and the injected native label enter Rust.
            // Expected holders and the acceptance gate stay outside the capture.
            json!({
                "label": m.label, "utf8": [start,end],
                "chars": [source[..start].chars().count(), source[..end].chars().count()],
                "score": 0.96
            })
        })
        .collect();
    let capture = serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(source.as_bytes())),
        "window_count":1,"complete":true,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap();
    let mut session = TxtSession::with_seed([42; 32]);
    let ProductPhase::Ready { report, review } =
        replay_c11_before_s2(source.as_bytes(), &capture, &session, &[]).unwrap()
    else {
        panic!("plan bloqué avant la revue");
    };

    let mut holder_to_group = BTreeMap::new();
    let mut group_to_holder = BTreeMap::new();
    let mut anchor_surnames = BTreeMap::<Holder, &str>::new();
    let mut pending = 0;
    let mut auto = 0;
    let mut missing_targets = Vec::new();
    for (i, (m, span)) in mentions.iter().enumerate() {
        let proposal = report
            .entities
            .iter()
            .zip(&review.proposed)
            .find_map(|(entity, row)| {
                (entity.span() == *span && entity.category() == Category::Person)
                    .then(|| row.pseudonym.as_deref().map(|alias| (row.group, alias)))
                    .flatten()
            });
        let is_pending = report
            .identifier_reviews()
            .iter()
            .any(|row| row.span() == *span);
        if let Some((group, alias)) = proposal {
            assert!(
                !is_pending,
                "mention simultanément active et en revue: {}",
                m.raw
            );
            assert_ne!(
                alias,
                &source[span.start..span.end],
                "nom laissé en clair: {}",
                m.raw
            );
            if let Some(prior) = holder_to_group.insert(m.expected, group) {
                assert_eq!(prior, group, "identité fragmentée: {}", m.raw);
            }
            if let Some(prior) = group_to_holder.insert(group, m.expected) {
                assert_eq!(
                    prior, m.expected,
                    "fusion de titulaires distincts: {}",
                    m.raw
                );
            }
            if i < 2 {
                let (_, surname) = alias.split_once(' ').expect("alias complet de l’ancre");
                anchor_surnames.insert(m.expected, surname);
            } else {
                auto += 1;
            }
            if m.must_reuse_surname {
                assert_eq!(
                    Some(&alias),
                    anchor_surnames.get(&m.expected),
                    "la reprise ne rend pas le patronyme de l’ancre: {}",
                    m.raw
                );
            }
        } else {
            assert!(
                is_pending,
                "mention sans protection exacte ni revue: {}",
                m.raw
            );
            assert!(
                i >= 2,
                "le nom complet servant d’ancre n’est plus établi: {}",
                m.raw
            );
            pending += 1;
            if m.must_reuse_surname {
                missing_targets.push((i - 1, m.raw));
            }
        }
    }

    eprintln!(
        "Passage : {auto} substitutions nominales automatiques, {pending} mentions nominales en revue (ancres exclues)."
    );
    match session.rewrite(source.as_bytes(), *report) {
        Ok(result) => {
            assert!(
                review.pending.is_empty(),
                "export permis alors que des décisions sont en attente"
            );
            for (_, span) in &mentions {
                assert!(
                    result
                        .replacement_spans()
                        .iter()
                        .any(|row| row.source == *span),
                    "une mention n’est pas protégée dans le texte exporté"
                );
            }
            let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
            let text = std::str::from_utf8(&result.bytes).unwrap();
            assert_eq!(
                reopened.restore(text).plain_text.as_bytes(),
                source.as_bytes()
            );
        }
        Err(TxtError::ReviewRequired) => assert!(
            !review.pending.is_empty(),
            "export bloqué sans revue visible"
        ),
        Err(other) => panic!("échec technique distinct de la revue: {other:?}"),
    }

    assert!(
        missing_targets.is_empty(),
        "objectif non atteint : reprises attendues automatiques (occurrence, forme) : {missing_targets:?}"
    );
}
