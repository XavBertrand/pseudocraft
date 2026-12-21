//! `Store` → names inspection → decisions → export → restoration, from a C11
//! capture and without inference. A unit test because durable export is only
//! built for tests on Linux.
use super::*;
use crate::{
    Store,
    document::{self, Loaded},
    storage::tests::open,
};
use anonym_core::{
    nemo_replay::c11_archive::c11_replay_engine,
    txt::{
        Category,
        nominal_dictionary::{Decision, KeyId, NameDecision, NamePlan},
    },
};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[path = "../../../../anonym-core/examples/names_bench/metric.rs"]
#[allow(dead_code)]
mod metric;

/// A capture whose decoded rows name each `(label, text)` at every occurrence.
fn capture(input: &str, seen: &[(&str, &str)]) -> Vec<u8> {
    let body = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut rows: Vec<_> = seen
        .iter()
        .flat_map(|&(label, text)| {
            body.match_indices(text).map(move |(at, _)| {
                let end = at + text.len();
                let chars = [body[..at].chars().count(), body[..end].chars().count()];
                (at, serde_json::json!({
                    "label": label, "score": 0.96, "utf8": [at, end], "chars": chars,
                }))
            })
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    let rows: Vec<_> = rows.into_iter().map(|row| row.1).collect();
    serde_json::to_vec(&serde_json::json!({
        "schema": 1,
        "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(input)),
        "complete": true,
        "window_count": 1,
        "decoded_unique_rows": rows.len(),
        "rows": rows,
    }))
    .unwrap()
}

fn import(store: &Store, case: &str, source: &Path, archive: &[u8]) -> TxtDraft {
    let expected = store.case(case).unwrap().active_revision;
    let input = match document::load(source).unwrap() {
        Loaded::Review(input) => input,
        #[cfg(feature = "ocr-preview")]
        Loaded::Ocr(_) => panic!("a text file is reviewed directly"),
    };
    let bytes = fs::read(source).unwrap();
    store
        .txt_inspection(case, &expected)
        .unwrap()
        .inspect_loaded_names(input, &mut c11_replay_engine(&bytes, archive).unwrap())
        .unwrap()
}

/// "Yes, it is a name" to every question.
fn affirm(plan: &NamePlan) -> Vec<Decision> {
    plan.keys
        .iter()
        .enumerate()
        .filter(|(_, key)| key.question)
        .map(|(i, _)| Decision {
            revision: plan.revision,
            name: NameDecision::IsName { key: KeyId(i) },
        })
        .collect()
}

struct Exported {
    /// Output without its byte order mark.
    text: String,
    edits: Vec<metric::Edit>,
    person: Vec<ByteSpan>,
    other_questions: usize,
}

/// Prepare with the most protective standard answers, preview, export and
/// check that the written file is the preview and restores the source.
fn export(store: &mut Store, mut draft: TxtDraft, destination: &Path) -> Exported {
    let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
    let names = affirm(&draft.names_plan().unwrap());
    let (standard, _) = store.inspect_names_standard_review(&draft, &names).unwrap();
    let answers: Vec<_> = standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    let prepared = store
        .prepare_names_export(&draft, &names, &answers)
        .unwrap();
    let person = prepared
        .entities
        .iter()
        .filter(|d| d.category() == Category::Person)
        .map(|d| d.span())
        .collect();
    *draft.report_mut() = prepared;
    let preview = store.preview_txt(&case, &revision, &mut draft).unwrap();
    let edits = preview
        .replacement_spans
        .iter()
        .map(|r| metric::Edit {
            source: r.source,
            output: r.output,
        })
        .collect();
    let source = fs::read(draft.path()).unwrap();
    store
        .export_txt(&case, &revision, draft, destination)
        .unwrap();
    let written = fs::read_to_string(destination).unwrap();
    assert!(written == preview.text, "export differs from its preview");
    let restored = store
        .open_case(&case)
        .unwrap()
        .revision
        .dictionary
        .restore(&written)
        .plain_text;
    assert!(restored.as_bytes() == source, "restoration is not exact");
    Exported {
        text: written.trim_start_matches('\u{feff}').to_owned(),
        edits,
        person,
        other_questions: answers.len(),
    }
}

fn between<'a>(text: &'a str, before: &str, after: &str) -> &'a str {
    let from = text.find(before).unwrap() + before.len();
    &text[from..from + text[from..].find(after).unwrap()]
}

const FIRST: &str = "\u{feff}M. Xyzor Qorvex signe le bail.\r\nQorvex paie le loyer.";
const SECOND: &str = "Mme Alice Daubrel répond à M. Xyzor Qorvex.";

#[test]
fn import_decide_export_restore_then_reuse_the_pseudonyms_of_the_case() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let run = |store: &mut Store, name: &str, text: &str, seen: &[(&str, &str)]| {
        let source = temp.path().join(name);
        fs::write(&source, text).unwrap();
        let draft = import(store, &case, &source, &capture(text, seen));
        assert!(draft.is_names() && !draft.is_hybrid());
        export(store, draft, &temp.path().join(format!("out-{name}")))
    };
    let first = run(&mut store, "un.txt", FIRST, &[("person", "Xyzor Qorvex")]);
    let given = between(&first.text, "M. ", " ");
    let surname = between(&first.text, &format!("M. {given} "), " signe");
    assert!(!first.text.contains("Xyzor") && !first.text.contains("Qorvex"));
    assert!(first.text.contains(&format!("{surname} paie")));

    // A second document of the same case, after the store is reopened.
    drop(store);
    let mut store = open(&temp.path().join("cases.db"));
    let second = run(
        &mut store,
        "deux.txt",
        SECOND,
        &[("person", "Alice Daubrel"), ("person", "Xyzor Qorvex")],
    );
    assert!(second.text.ends_with(&format!("M. {given} {surname}.")));
    assert!(!second.text.contains("Daubrel"));
}

#[test]
fn only_an_explicit_current_decision_on_an_unchanged_source_is_exported() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("un.txt");
    let text = "M. Xyzor Qorvex signe.";
    fs::write(&source, text).unwrap();
    let archive = capture(text, &[("person", "Xyzor Qorvex")]);
    let mut draft = import(&store, &case, &source, &archive);
    let revision = draft.revision_id.clone();

    // Nothing is exportable before the decisions are sealed.
    assert!(store.preview_txt(&case, &revision, &mut draft).is_err());
    // The hybrid route refuses a names draft.
    assert!(store.inspect_hybrid_standard_review(&draft).is_err());
    let stale = Decision {
        revision: [0; 32],
        name: NameDecision::NotAName { key: KeyId(0) },
    };
    assert_eq!(
        store
            .prepare_names_export(&draft, std::slice::from_ref(&stale), &[])
            .err(),
        Some(TxtError::StaleReport.into())
    );
    assert_eq!(
        store
            .prepare_names_export(&draft, &[], &[ReviewDecision::Automatic])
            .err(),
        Some(TxtError::ReviewRequired.into())
    );
    fs::write(&source, "M. Xyzor Qorvex signe!").unwrap();
    assert_eq!(
        store.prepare_names_export(&draft, &[], &[]).err(),
        Some(ExportError::SourceChanged)
    );
    fs::write(&source, text).unwrap();
    // Another revision of the dictionary makes the inspection stale.
    let other = temp.path().join("deux.txt");
    fs::write(&other, text).unwrap();
    let next = import(&store, &case, &other, &archive);
    export(&mut store, next, &temp.path().join("out.txt"));
    assert_eq!(
        store.prepare_names_export(&draft, &[], &[]).err(),
        Some(StoreError::Conflict.into())
    );
}

/// Counters only. The case database and the output hold private text under a
/// test protector, in a temporary directory removed with the test.
#[test]
#[ignore = "needs PSEUDOCRAFT_PRIVATE_NAMES_TXT, _CAPTURE and _GOLD"]
fn private_reference_through_the_store() {
    let var = |name: &str| std::env::var_os(format!("PSEUDOCRAFT_PRIVATE_NAMES_{name}")).unwrap();
    let input = fs::read(var("TXT")).unwrap();
    let archive = fs::read(var("CAPTURE")).unwrap();
    let gold = metric::Gold::parse(&fs::read_to_string(var("GOLD")).unwrap());
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("reference").unwrap().id;
    let path = temp.path().join("reference.txt");
    fs::write(&path, &input).unwrap();
    let draft = import(&store, &case, &path, &archive);
    let plan = draft.names_plan().unwrap();
    let independent: Vec<ByteSpan> = draft
        .report()
        .entities
        .iter()
        .chain(draft.report().identifier_reviews())
        .filter(|d| d.source() == anonym_core::txt::DetectionSource::Rule)
        .filter(|d| d.category() != Category::Person)
        .map(|d| d.span())
        .collect();
    let exported = export(&mut store, draft, &temp.path().join("out.txt"));
    let source = std::str::from_utf8(&input)
        .unwrap()
        .trim_start_matches('\u{feff}');
    let (mut metrics, mut detail) = metric::measure(
        source,
        &gold,
        Some(metric::Exported {
            output: &exported.text,
            edits: &exported.edits,
        }),
        &exported.person,
        &independent,
    );
    let (attached, unattached) =
        metric::variants(&gold, &plan.keys, &mut detail.false_positive_keys);
    metrics.fp_keys = Some(detail.false_positive_keys.len());
    println!(
        "{}",
        serde_json::json!({
            "metrics": metrics,
            "questions_nominal": affirm(&plan).len(),
            "questions_other": exported.other_questions,
            "gold_variants_attached": attached,
            "gold_variants_unattached": unattached,
        })
    );
    assert_eq!(metrics.residual_in_output, Some(0));
    assert_eq!(metrics.recall, Some(1.0));
    assert_eq!(metrics.inconsistent_components, Some(0));
    assert_eq!(metrics.civil_titles_replaced, Some(0));
    assert_eq!(metrics.fp_keys, Some(0));
}
