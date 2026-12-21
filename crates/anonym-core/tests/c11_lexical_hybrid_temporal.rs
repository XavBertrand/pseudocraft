#![cfg(all(feature = "lexical-temporal-hybrid", feature = "nemo-replay"))]

use anonym_core::{
    nemo_replay::c11_archive::{replay_c11_hybrid_before_s2, replay_c11_lexical_before_s2},
    txt::{
        ByteSpan, NemoDisposition, ReviewDecision, TxtError, TxtSession,
        lexical_components::{inspect_standard_review, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn at(source: &str, value: &str) -> ByteSpan {
    let start = source.find(value).unwrap();
    ByteSpan {
        start,
        end: start + value.len(),
    }
}

fn capture(source: &str, values: &[&str]) -> Vec<u8> {
    capture_labeled(
        source,
        &values
            .iter()
            .map(|s| (*s, "date_of_birth"))
            .collect::<Vec<_>>(),
    )
}

fn capture_labeled(source: &str, values: &[(&str, &str)]) -> Vec<u8> {
    let rows = values
        .iter()
        .map(|(value, label)| {
            let span = at(source, value);
            json!({
                "label":label,"score":0.97,"utf8":[span.start,span.end],
                "chars":[source[..span.start].chars().count(),source[..span.end].chars().count()],
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(source.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap()
}

#[test]
fn explicit_hybrid_preserves_temporal_bytes_but_not_lookalike_identifier() {
    // Literal roles and required outputs are pinned independently of the
    // classifier: five temporal spans stay clear, the ID stays mandatory.
    const S: &str = concat!(
        "Date de naissance : 12 mars 1990\r\n",
        "Âgée de 17 ans.\r\n",
        "Pendant 4 mois.\r\n",
        "Audience à 14 h 05.\r\n",
        "Applicable du 1er août 2024 au 3 août 2024.\r\n",
        "Matricule : 10 avril 2021\r\n",
    );
    let values = [
        "12 mars 1990",
        "17 ans",
        "4 mois",
        "14 h 05",
        "du 1er août 2024 au 3 août 2024",
        "10 avril 2021",
    ];
    let archive = capture(S, &values);
    let mut session = TxtSession::with_seed([42; 32]);
    let input = S.as_bytes();
    let hybrid = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    let old = replay_c11_lexical_before_s2(input, &archive, &session, &[]).unwrap();
    assert!(
        old.nemo_product_observations()
            .iter()
            .all(|r| r.disposition != NemoDisposition::PreservedHybridTemporal)
    );
    assert_ne!(
        old.nemo_product_observations()
            .iter()
            .find(|r| r.raw.start == at(S, values[0]).start)
            .unwrap()
            .disposition,
        NemoDisposition::PreservedByProfile,
    );
    let preserves = hybrid
        .nemo_product_observations()
        .iter()
        .filter_map(|r| {
            (r.disposition == NemoDisposition::PreservedHybridTemporal).then_some(ByteSpan {
                start: r.raw.start,
                end: r.raw.end,
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(
        preserves,
        values[..5].iter().map(|v| at(S, v)).collect::<Vec<_>>()
    );
    let (review, plan) = inspect_standard_review(&session, input, &hybrid).unwrap();
    assert_eq!(plan.pending.len(), 1);
    assert_eq!(review.identifier_reviews()[0].span(), at(S, values[5]));
    assert!(matches!(
        prepare_export(&session, input, &hybrid, &[], &[]),
        Err(TxtError::ReviewRequired)
    ));
    assert!(matches!(
        prepare_export(&session, input, &hybrid, &[], &[ReviewDecision::Keep]),
        Err(TxtError::UnmaskedCritical)
    ));
    let ready =
        prepare_export(&session, input, &hybrid, &[], &[ReviewDecision::Substitute]).unwrap();
    let out = session.rewrite(input, ready).unwrap();
    let [edit] = out.replacement_spans() else {
        panic!("only the identifier changes");
    };
    assert_eq!(edit.source, at(S, values[5]));
    assert_eq!(&out.bytes[..edit.output.start], &input[..edit.source.start]);
    assert_eq!(&out.bytes[edit.output.end..], &input[edit.source.end..]);
    let disk = serde_json::to_vec(&session.snapshot()).unwrap();
    let reopened = TxtSession::from_snapshot(serde_json::from_slice(&disk).unwrap()).unwrap();
    assert_eq!(
        reopened
            .restore(std::str::from_utf8(&out.bytes).unwrap())
            .plain_text
            .as_bytes(),
        input
    );
}

#[test]
fn hybrid_keeps_v5_documentary_authorizations_without_waiving_independent_iban() {
    // The title and trailing colon satisfy the historical standalone proof,
    // but deliberately do not satisfy the stricter hybrid shape recognizer.
    const S: &str = concat!(
        "Audience publique du 18 mars 2094 :\r\n",
        "Code : 53926177\r\n",
        "IBAN : FR76 3000 6000 0112 3456 7890 189\r\n",
    );
    let values = [
        ("18 mars 2094", "date_of_birth"),
        ("53926177", "date"),
        ("FR76 3000 6000 0112 3456 7890 189", "date"),
    ];
    let input = S.as_bytes();
    let cap = capture_labeled(S, &values);
    let mut session = TxtSession::with_seed([42; 32]);
    let historic = replay_c11_lexical_before_s2(input, &cap, &session, &[]).unwrap();
    let hybrid = replay_c11_hybrid_before_s2(input, &cap, &session, &[]).unwrap();
    for r in [&historic, &hybrid] {
        let condition = |i: usize, d: NemoDisposition| {
            r.nemo_product_observations()
                .iter()
                .any(|o| o.raw.start == at(S, values[i].0).start && o.disposition == d)
        };
        assert!(condition(0, NemoDisposition::PreservedDocumentaryField));
        assert!(condition(1, NemoDisposition::PreservedByProfile));
        let (_, review) = inspect_standard_review(&session, input, r).unwrap();
        assert!(review.pending.is_empty());
    }
    let ready = prepare_export(&session, input, &hybrid, &[], &[]).unwrap();
    let out = session.rewrite(input, ready).unwrap();
    let [edit] = out.replacement_spans() else {
        panic!("IBAN only");
    };
    assert_eq!(edit.source, at(S, values[2].0));
    assert_eq!(&out.bytes[..edit.output.start], &input[..edit.source.start]);
    assert_eq!(&out.bytes[edit.output.end..], &input[edit.source.end..]);
    assert_ne!(
        &out.bytes[edit.output.start..edit.output.end],
        values[2].0.as_bytes()
    );
    let disk = serde_json::to_vec(&session.snapshot()).unwrap();
    let restored = TxtSession::from_snapshot(serde_json::from_slice(&disk).unwrap())
        .unwrap()
        .restore(std::str::from_utf8(&out.bytes).unwrap());
    assert_eq!(restored.plain_text.as_bytes(), input);
}

#[test]
fn full_dates_and_measures_without_markers_are_clear_but_ids_are_not() {
    const S: &str = concat!(
        "12/03/1990\r\n",
        "La référence a été saisie le 15 avril 2021.\r\n",
        "3 mois.\r\n",
        "Référence de dossier : 13 mars 1990\r\n",
    );
    let values = ["12/03/1990", "15 avril 2021", "3 mois", "13 mars 1990"];
    let archive = capture(S, &values);
    let mut session = TxtSession::with_seed([42; 32]);
    let input = S.as_bytes();
    let hybrid = replay_c11_hybrid_before_s2(input, &archive, &session, &[]).unwrap();
    let certificates: Vec<_> = hybrid
        .nemo_product_observations()
        .iter()
        .filter(|o| o.disposition == NemoDisposition::PreservedHybridTemporal)
        .map(|o| o.raw.start)
        .collect();
    assert_eq!(
        certificates,
        values[..3]
            .iter()
            .map(|v| at(S, v).start)
            .collect::<Vec<_>>()
    );
    let (review, review_plan) = inspect_standard_review(&session, input, &hybrid).unwrap();
    assert_eq!(review_plan.pending.len(), 1);
    assert_eq!(review.identifier_reviews()[0].span(), at(S, values[3]));
    assert!(matches!(
        prepare_export(&session, input, &hybrid, &[], &[]),
        Err(TxtError::ReviewRequired)
    ));
    let ready =
        prepare_export(&session, input, &hybrid, &[], &[ReviewDecision::Substitute]).unwrap();
    let output = session.rewrite(input, ready).unwrap();
    let [edit] = output.replacement_spans() else {
        panic!("only the identifier changes");
    };
    assert_eq!(edit.source, at(S, values[3]));
    assert_eq!(
        &output.bytes[..edit.output.start],
        &input[..edit.source.start]
    );
    assert_eq!(&output.bytes[edit.output.end..], &input[edit.source.end..]);
    let snapshot = serde_json::to_vec(&session.snapshot()).unwrap();
    let reopened = TxtSession::from_snapshot(serde_json::from_slice(&snapshot).unwrap()).unwrap();
    assert_eq!(
        reopened
            .restore(std::str::from_utf8(&output.bytes).unwrap())
            .plain_text
            .as_bytes(),
        input
    );
}
