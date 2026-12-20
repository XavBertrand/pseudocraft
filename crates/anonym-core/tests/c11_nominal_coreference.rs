//! SynthDoc-FR. Exercise the real decoded C11 -> S2 -> Rust rewrite pipeline
//! without a model, embeddings, real case documents or manual review choices.
#![cfg(all(
    feature = "nemo-c11",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

use anonym_core::{
    nemo_replay::{ProductPhase, c11_archive::replay_c11_before_s2},
    txt::{ByteSpan, TxtError, TxtSession},
};
use serde_json::json;
use sha2::{Digest, Sha256};

const HENRI: &str = include_str!("fixtures/c11-coreference/henri-synth.txt");
const DUCOBU: &str = include_str!("fixtures/c11-coreference/ducobu-synth.txt");
const PERSON_SCORE: f64 = 0.96;

fn prepare(source: &str, observed: &[(&str, &str)], session: &TxtSession) -> ProductPhase {
    let mut cursor = 0;
    let rows: Vec<_> = observed
        .iter()
        .map(|&(surface, label)| {
            let start = cursor + source[cursor..].find(surface).expect(surface);
            let end = start + surface.len();
            cursor = end;
            json!({
                "label": label,
                "utf8": [start, end],
                "chars": [source[..start].chars().count(), source[..end].chars().count()],
                "score": PERSON_SCORE
            })
        })
        .collect();
    let capture = serde_json::to_vec(&json!({
        "schema": 1,
        "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(source.as_bytes())),
        "window_count": 1,
        "complete": true,
        "decoded_unique_rows": rows.len(),
        "rows": rows
    }))
    .unwrap();
    replay_c11_before_s2(source.as_bytes(), &capture, session, &[]).unwrap()
}

fn require_single_owner_and_exact_rewrite(
    source: &str,
    given: &str,
    surname: &str,
    expected_count: usize,
    observed: &[(&str, &str)],
) {
    let mut session = TxtSession::with_seed([42; 32]);
    let ProductPhase::Ready { mut report, review } = prepare(source, observed, &session) else {
        panic!("expected a prepared review");
    };
    let pending: Vec<_> = report
        .identifier_reviews()
        .iter()
        .map(|row| {
            let span = row.span();
            &source[span.start..span.end]
        })
        .collect();
    assert_eq!(review.pending.len(), pending.len());
    assert!(
        pending.is_empty(),
        "unexpected manual decisions: {pending:?}"
    );
    assert_eq!(review.proposed.len(), expected_count);
    assert!(
        review
            .proposed
            .iter()
            .all(|row| row.pseudonym.is_some() && row.group == review.proposed[0].group)
    );

    let prepared = (*report).clone();
    report
        .resolve_export_review(source.as_bytes(), &review, &[], &prepared)
        .unwrap();
    let output = session.rewrite(source.as_bytes(), *report).unwrap();
    let anonymized = std::str::from_utf8(&output.bytes).unwrap();
    let original_full = format!("{given} {surname}");
    let replacements: Vec<_> = output
        .replacement_spans()
        .iter()
        .map(|row| {
            (
                &source[row.source.start..row.source.end],
                &anonymized[row.output.start..row.output.end],
            )
        })
        .collect();
    assert_eq!(replacements.len(), expected_count);
    let full_alias = replacements
        .iter()
        .find(|row| row.0 == original_full)
        .unwrap()
        .1;
    let (given_alias, surname_alias) = full_alias.split_once(' ').expect("two name components");
    assert_ne!(given_alias, given);
    assert_ne!(surname_alias, surname);
    assert!(replacements.iter().all(|(original, rendered)| *rendered
        == match *original {
            v if v == original_full => full_alias,
            v if v == given => given_alias,
            v if v == surname => surname_alias,
            _ => panic!("a title or neighbouring text was swallowed: {original:?}"),
        }));
    // Compare the entire export, not just the list of proposed aliases.
    // Replace the exact nominal material; titles, whitespace and punctuation
    // are not part of any test fixture's sensitive name.
    let expected = source
        .replace(given, given_alias)
        .replace(surname, surname_alias);
    assert_eq!(anonymized, expected);
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reopened.restore(anonymized).plain_text.as_bytes(),
        source.as_bytes()
    );
    eprintln!(
        "{} : {expected_count} substitutions, 1 titulaire, 0 revue\n{anonymized}",
        original_full
    );
}

#[test]
fn henri_full_titled_and_bare_forms_share_one_alias_on_open() {
    require_single_owner_and_exact_rewrite(
        HENRI,
        "Bertrand",
        "Henri",
        8,
        &[
            ("Henri", "last_name"),
            ("Bertrand Henri", "full_name"),
            ("M. Henri", "person"),
            ("Mr Henri", "person"),
            ("Bertrand Henri", "person"),
            ("Monsieur Henri", "person"),
            ("Bertrand", "first_name"),
            ("Henri", "last_name"),
        ],
    );
}

#[test]
fn henri_disjoint_c11_components_rebuild_the_single_full_name_anchor() {
    let source = HENRI.replace(
        "Monsieur Bertrand Henri",
        "Nom complet : Monsieur Bertrand Henri",
    );
    require_single_owner_and_exact_rewrite(
        &source,
        "Bertrand",
        "Henri",
        8,
        &[
            ("Henri", "last_name"),
            ("Bertrand", "first_name"),
            ("Henri", "last_name"),
            ("M. Henri", "person"),
            ("Mr Henri", "person"),
            ("Bertrand Henri", "person"),
            ("Monsieur Henri", "person"),
            ("Bertrand", "first_name"),
            ("Henri", "last_name"),
        ],
    );
}

#[test]
fn ducobu_full_titled_and_bare_forms_share_one_alias_on_open() {
    require_single_owner_and_exact_rewrite(
        DUCOBU,
        "Pauline",
        "Ducobu",
        7,
        &[
            ("Ducobu", "last_name"),
            ("Pauline Ducobu", "full_name"),
            ("Mme Ducobu", "person"),
            ("Madame Ducobu", "person"),
            ("Pauline Ducobu", "person"),
            ("Pauline", "first_name"),
            ("Ducobu", "last_name"),
        ],
    );
}

#[test]
fn two_henri_holders_do_not_assign_the_ambiguous_short_form() {
    let source =
        "Monsieur Bertrand Henri expose sa demande.\nM. Alain Henri répond.\nMr Henri signe.\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let ProductPhase::Ready { report, review } = prepare(
        source,
        &[
            ("Bertrand Henri", "full_name"),
            ("Alain Henri", "full_name"),
            ("Mr Henri", "person"),
        ],
        &session,
    ) else {
        panic!("expected the guarded review");
    };
    let short_start = source.rfind("Henri").unwrap();
    let short = ByteSpan {
        start: short_start,
        end: short_start + "Henri".len(),
    };
    assert_eq!(review.proposed.len(), 2);
    assert_ne!(review.proposed[0].group, review.proposed[1].group);
    assert!(
        report
            .identifier_reviews()
            .iter()
            .any(|row| row.span() == short)
    );
    assert!(matches!(
        session.rewrite(source.as_bytes(), *report),
        Err(TxtError::ReviewRequired)
    ));
}

#[test]
fn same_surname_with_only_short_mentions_is_not_an_identity_proof() {
    let source = "Monsieur Henri produit une note.\nM. Henri signe.\nMr Henri conteste.\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let ProductPhase::Ready { report, review } = prepare(
        source,
        &[
            ("Monsieur Henri", "person"),
            ("M. Henri", "person"),
            ("Mr Henri", "person"),
        ],
        &session,
    ) else {
        panic!("expected the guarded review");
    };
    assert!(review.proposed.is_empty());
    assert_eq!(review.pending.len(), 3);
    assert!(report.identifier_reviews().iter().all(|row| {
        let span = row.span();
        &source[span.start..span.end] == "Henri"
    }));
    assert!(matches!(
        session.rewrite(source.as_bytes(), *report),
        Err(TxtError::ReviewRequired)
    ));
}
