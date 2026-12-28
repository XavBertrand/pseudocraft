#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

//! Temporal policy of the names route: which dates stay clear, and which stay
//! mandatory. The roles and required outputs are fixed here independently of
//! the classifier, on synthetic text only.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, NemoDisposition, ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{inspect, inspect_names, prepare_export},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

const DATE: &str = "12 mars 1990";
const SOURCE: &str = "Pièce fictive n° 12\r\nAudience publique du 12 mars 1990.\r\nDate de naissance : 12 mars 1990\r\n";

fn spans(source: &str) -> Vec<ByteSpan> {
    source
        .match_indices(DATE)
        .map(|(start, s)| ByteSpan {
            start,
            end: start + s.len(),
        })
        .collect()
}

fn dated(source: &str, labels: &[&str]) -> Vec<u8> {
    let offsets = spans(source);
    assert_eq!(offsets.len(), labels.len());
    let rows: Vec<_> = offsets
        .iter()
        .zip(labels)
        .map(|(r, label)| {
            json!({
                "label": label, "score": 0.97, "utf8": [r.start, r.end],
                "chars": [source[..r.start].chars().count(), source[..r.end].chars().count()]
            })
        })
        .collect();
    serde_json::to_vec(&json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(source.as_bytes())),
        "complete": true, "window_count": 1, "decoded_unique_rows": rows.len(), "rows": rows
    }))
    .unwrap()
}

/// The values the review lists as left in clear, in reading order.
fn listed(input: &[u8], report: &anonym_core::txt::DetectionReport) -> Vec<ByteSpan> {
    let mut spans: Vec<_> = inspect_names(input, report, &[])
        .unwrap()
        .kept_clear
        .into_iter()
        .map(|(span, _)| span)
        .collect();
    spans.sort_by_key(|span| span.start);
    spans
}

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
fn only_the_birth_date_changes_and_every_other_date_is_listed() {
    // Only the date with a birth word is replaced. A date after another
    // field word stays clear too, and each one left is listed.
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
    assert_eq!(
        listed(input, &hybrid),
        values[1..].iter().map(|v| at(S, v)).collect::<Vec<_>>()
    );
    let ready = prepare_export(&session, input, &hybrid, &[], &[]).unwrap();
    let out = session.rewrite(input, ready).unwrap();
    let [edit] = out.replacement_spans() else {
        panic!("only the birth date changes");
    };
    assert_eq!(edit.source, at(S, values[0]));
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
    let hybrid = replay_c11_hybrid_before_s2(input, &cap, &session, &[]).unwrap();
    let condition = |i: usize, d: NemoDisposition| {
        hybrid
            .nemo_product_observations()
            .iter()
            .any(|o| o.raw.start == at(S, values[i].0).start && o.disposition == d)
    };
    assert!(condition(0, NemoDisposition::PreservedDocumentaryField));
    assert!(condition(1, NemoDisposition::PreservedByProfile));
    let review = inspect(&session, input, &hybrid).unwrap().standard;
    // Eight digits have not the shape of a date: the label leaves nothing in
    // clear by itself, the user says.
    let [asked] = review.identifier_reviews() else {
        panic!("the code is asked");
    };
    assert_eq!(asked.span(), at(S, values[1].0));
    let kept = [ReviewDecision::Keep];
    let ready = prepare_export(&session, input, &hybrid, &[], &kept).unwrap();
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
fn dates_and_measures_without_a_birth_word_stay_clear_and_listed() {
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
    assert_eq!(listed(input, &hybrid), values.map(|v| at(S, v)).to_vec());
    let ready = prepare_export(&session, input, &hybrid, &[], &[]).unwrap();
    let output = session.rewrite(input, ready).unwrap();
    assert!(output.replacement_spans().is_empty());
    assert_eq!(output.bytes, input);
}

#[test]
fn a_birth_date_is_replaced_wherever_the_same_date_returns() {
    let input = SOURCE.as_bytes();
    let capture = dated(SOURCE, &["date_of_birth", "date_of_birth"]);
    let mut session = TxtSession::with_seed([42; 32]);
    let b = replay_c11_hybrid_before_s2(input, &capture, &session, &[]).unwrap();
    let review = inspect(&session, input, &b).unwrap().standard;
    assert!(
        review.identifier_reviews().is_empty(),
        "both exact contexts should need no action"
    );
    let staged = prepare_export(&session, input, &b, &[], &[]).unwrap();
    let out = session.rewrite(input, staged).unwrap();

    let changed: Vec<_> = out.replacement_spans().iter().map(|e| e.source).collect();
    assert_eq!(changed, spans(SOURCE));
    assert!(!String::from_utf8_lossy(&out.bytes).contains(DATE));
    let snap = serde_json::from_slice(&serde_json::to_vec(&session.snapshot()).unwrap()).unwrap();
    assert_eq!(
        TxtSession::from_snapshot(snap)
            .unwrap()
            .restore(std::str::from_utf8(&out.bytes).unwrap())
            .plain_text
            .as_bytes(),
        input
    );
}

#[test]
fn procedural_certificate_cannot_waive_a_persons_birth_date_in_prose() {
    let source = "La requérante est née le 12 mars 1990.\r\n";
    let input = source.as_bytes();
    let capture = dated(source, &["date_of_birth"]);
    let mut session = TxtSession::with_seed([42; 32]);
    let b = replay_c11_hybrid_before_s2(input, &capture, &session, &[]).unwrap();
    // Policy allows existing automatic protection or a mandatory review, but
    // never an authorized output that leaves the birth date untouched.
    match prepare_export(&session, input, &b, &[], &[]) {
        Err(
            TxtError::ReviewRequired | TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive,
        ) => {}
        Err(e) => panic!("unrelated guard failure: {e:?}"),
        Ok(staged) => {
            let out = session.rewrite(input, staged).unwrap();
            assert!(
                out.replacement_spans()
                    .iter()
                    .any(|r| r.source == spans(source)[0])
            );
            assert_eq!(
                TxtSession::from_snapshot(session.snapshot())
                    .unwrap()
                    .restore(std::str::from_utf8(&out.bytes).unwrap())
                    .plain_text
                    .as_bytes(),
                input
            );
        }
    }
}

#[test]
fn a_date_label_never_shows_what_a_label_above_hides() {
    for (label, value) in [
        ("SIRET", "999 004 179 00027"),
        ("SIREN", "999 004 179"),
        ("RG n°", "24/01234"),
        ("N° RG", "24/01234"),
    ] {
        for proposed in ["date", "date_time", "time", "document_date"] {
            let source = format!("Fiche fictive\n{label}\n{value}\nSuite du texte.\n");
            let cap = capture_labeled(&source, &[(value, proposed)]);
            let session = TxtSession::with_seed([42; 32]);
            let input = source.as_bytes();
            let Ok(report) = replay_c11_hybrid_before_s2(input, &cap, &session, &[]) else {
                // The replay does not carry this label.
                assert_ne!(proposed, "date", "{label}");
                continue;
            };
            let review = inspect(&session, input, &report).unwrap().standard;
            // Hidden or asked, never left in clear.
            let mut rows = review.entities.iter().chain(review.identifier_reviews());
            assert!(
                rows.any(|d| d.span() == at(&source, value)),
                "{label} {proposed}"
            );
            assert!(!listed(input, &report).contains(&at(&source, value)));
        }
    }
}
