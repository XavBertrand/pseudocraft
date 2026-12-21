#![cfg(all(feature = "lexical-review-cp4-v4", feature = "nemo-replay"))]
//! SynthDoc-FR. Expected slices and decisions are authored independently
//! from the plan; no coverage credit is derived from detected extents.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_lexical_before_s2,
    txt::{
        ByteSpan, Category, ReviewDecision, TxtError, TxtSession,
        lexical_components::{
            ComponentClass, LexicalKind, inspect_revision, inspect_standard_review, nature_audit,
            prepare_export_with_protections,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

const ACCOUNT: &str = "FR76 8419 2978 9175 8031 3145 8120";
const SOURCE: &str = concat!(
    "Mme Lucie Virel signe.\r\n",
    "M. Armand Salvan répond.\r\n",
    "Mme Virel menaçait Monsieur Salvan.\r\n",
    "Mme Virel Orabel Monsieur Salvan.\r\n",
    "Virel figure au compte rendu.\r\n",
    "En annexe, Virel apparaît à nouveau.\r\n",
    "Nom déclaré : Virel\r\n",
    "IBAN : FR76 8419 2978 9175 8031 3145 8120\r\n",
    "Montant : 92,50 €\r\n",
);

fn at(text: &str, value: &str, n: usize) -> ByteSpan {
    let start = text.match_indices(value).nth(n).unwrap().0;
    ByteSpan {
        start,
        end: start + value.len(),
    }
}

fn capture(text: &str, evidence: &[(&str, usize, &str)]) -> Vec<u8> {
    let rows = evidence
        .iter()
        .map(|(value, n, label)| {
            let span = at(text, value, *n);
            json!({"label":label,"score":0.97,"utf8":[span.start,span.end],
            "chars":[text[..span.start].chars().count(),text[..span.end].chars().count()]})
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&json!({"schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows}))
    .unwrap()
}

#[test]
fn weak_known_repetitions_export_after_three_explicit_decisions() {
    let input = SOURCE.as_bytes();
    let sealed = capture(
        SOURCE,
        &[
            ("Lucie Virel", 0, "full_name"),
            ("Armand Salvan", 0, "full_name"),
            ("Mme Virel menaçait Monsieur Salvan", 0, "person"),
            ("Mme Virel Orabel Monsieur Salvan", 0, "person"),
            ("Virel", 3, "person"),
            ("Virel", 4, "person"),
            ("Virel", 5, "person"),
            (ACCOUNT, 0, "iban"),
        ],
    );
    let mut session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_lexical_before_s2(input, &sealed, &session, &[]).unwrap();
    let (plan, ticket) = inspect_revision(input, &report).unwrap();
    let weak = vec![
        at(SOURCE, "Virel", 3),
        at(SOURCE, "Virel", 4),
        at(SOURCE, "Virel", 5),
    ];
    let orphan = at(SOURCE, "Orabel", 0);
    let account = at(SOURCE, ACCOUNT, 0);
    let (audit, _) = nature_audit(input, &report).unwrap();
    assert_eq!(audit.composite_repairs, 2);
    assert_eq!(audit.composite_repairs_with_boundary_residual, 1);
    assert_eq!(audit.boundary_residuals_from_composites, 1);
    assert_eq!(audit.other_boundary_residuals, 0);
    assert_eq!(audit.established_key_rows_in_collective_confirmation, 3);
    assert_eq!(plan.review_scopes, vec![vec![orphan], weak]);
    assert!(
        plan.residual
            .iter()
            .any(|r| r.span == orphan && r.kind == LexicalKind::ReviewBoundary)
    );
    let (ordinary, _) = inspect_standard_review(&session, input, &report).unwrap();
    assert_eq!(
        ordinary
            .identifier_reviews()
            .iter()
            .map(|r| (r.span(), r.category()))
            .collect::<Vec<_>>(),
        vec![(account, Category::SensitiveData)]
    );
    let confirm = [ticket.confirm(1, ComponentClass::Surname)];
    let protect = [ticket.protect(0)];
    let subst = [ReviewDecision::Substitute];
    assert!(matches!(
        prepare_export_with_protections(&session, input, &report, &confirm, &[], &subst),
        Err(TxtError::ReviewRequired)
    ));
    assert!(matches!(
        prepare_export_with_protections(&session, input, &report, &[], &protect, &subst),
        Err(TxtError::ReviewRequired)
    ));
    assert!(matches!(
        prepare_export_with_protections(
            &session,
            input,
            &report,
            &confirm,
            &protect,
            &[ReviewDecision::Keep]
        ),
        Err(TxtError::UnmaskedCritical)
    ));
    let ready =
        prepare_export_with_protections(&session, input, &report, &confirm, &protect, &subst)
            .unwrap();
    let output = session.rewrite(input, ready).unwrap();
    let mut expected = vec![
        at(SOURCE, "Lucie", 0),
        at(SOURCE, "Armand", 0),
        orphan,
        account,
    ];
    expected.extend((0..6).map(|i| at(SOURCE, "Virel", i)));
    expected.extend((0..3).map(|i| at(SOURCE, "Salvan", i)));
    expected.sort();
    let edits = output.replacement_spans();
    assert_eq!(edits.iter().map(|e| e.source).collect::<Vec<_>>(), expected);
    let mut end = (0, 0);
    let mut surnames = std::collections::BTreeSet::new();
    for edit in edits {
        assert_eq!(
            &input[end.0..edit.source.start],
            &output.bytes[end.1..edit.output.start]
        );
        let original = &input[edit.source.start..edit.source.end];
        let replacement = &output.bytes[edit.output.start..edit.output.end];
        assert_ne!(original, replacement);
        if original == b"Virel" {
            surnames.insert(replacement);
        }
        end = (edit.source.end, edit.output.end);
    }
    assert_eq!(surnames.len(), 1);
    assert_eq!(&input[end.0..], &output.bytes[end.1..]);
    let snapshot =
        serde_json::from_slice(&serde_json::to_vec(&session.snapshot()).unwrap()).unwrap();
    let restored = TxtSession::from_snapshot(snapshot)
        .unwrap()
        .restore(std::str::from_utf8(&output.bytes).unwrap());
    assert_eq!(restored.plain_text.as_bytes(), input);
}

#[test]
fn novel_identical_nominal_uses_no_longer_split_by_compatible_frames() {
    let source = format!(
        "{}Dalmar indique une réserve.\nDalmar\n",
        "Selon Dalmar, la question est ouverte.\n".repeat(30)
    );
    let observed: Vec<_> = (0..32).map(|i| ("Dalmar", i, "person")).collect();
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_lexical_before_s2(
        source.as_bytes(),
        &capture(&source, &observed),
        &session,
        &[],
    )
    .unwrap();
    let (plan, ticket) = inspect_revision(source.as_bytes(), &report).unwrap();
    let expected = vec![
        (0..32)
            .map(|n| at(&source, "Dalmar", n))
            .collect::<Vec<_>>(),
    ];
    assert_eq!(plan.review_scopes, expected);
    assert!(plan.occurrences.is_empty());
    let approved = anonym_core::txt::lexical_components::with_approvals(
        source.as_bytes(),
        &report,
        &[ticket.confirm(0, ComponentClass::Surname)],
    )
    .unwrap();
    assert_eq!(approved.occurrences.len(), 32);
    assert!(approved.review_scopes.is_empty());
    let undone =
        anonym_core::txt::lexical_components::with_approvals(source.as_bytes(), &report, &[])
            .unwrap();
    assert_eq!(undone.review_scopes, expected);
}

#[cfg(feature = "lexical-review-cp4-v5")]
#[test]
fn explicit_coordination_between_qualified_components_is_not_a_name() {
    const TEXT: &str = concat!(
        "Mme Lucie Virel signe.\r\n",
        "M. Armand Salvan répond.\r\n",
        "Mme Virel en présence de Monsieur Salvan.\r\n",
    );
    let sealed = capture(
        TEXT,
        &[
            ("Lucie Virel", 0, "full_name"),
            ("Armand Salvan", 0, "full_name"),
            ("Mme Virel en présence de Monsieur Salvan", 0, "person"),
        ],
    );
    let mut session = TxtSession::with_seed([42; 32]);
    let input = TEXT.as_bytes();
    let report = replay_c11_lexical_before_s2(input, &sealed, &session, &[]).unwrap();
    let (plan, _) = inspect_revision(input, &report).unwrap();
    assert_eq!(plan.composite_repairs.len(), 1);
    assert!(plan.residual.is_empty());
    let ready = prepare_export_with_protections(&session, input, &report, &[], &[], &[]).unwrap();
    let out = session.rewrite(input, ready).unwrap();
    let expected = [
        at(TEXT, "Lucie", 0),
        at(TEXT, "Virel", 0),
        at(TEXT, "Armand", 0),
        at(TEXT, "Salvan", 0),
        at(TEXT, "Virel", 1),
        at(TEXT, "Salvan", 1),
    ];
    assert_eq!(
        out.replacement_spans()
            .iter()
            .map(|e| e.source)
            .collect::<Vec<_>>(),
        expected
    );
    let rendered = std::str::from_utf8(&out.bytes).unwrap();
    assert!(rendered.contains(" en présence de Monsieur "));
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(rendered)
            .plain_text
            .as_bytes(),
        input
    );
}
