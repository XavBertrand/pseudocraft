//! `Store` → names inspection → decisions → export → restoration, from a C11
//! capture and without inference. A unit test because durable export is only
//! built for tests on Linux.
use super::{
    names::{NameAction, NamesReview, WordKind, carry_decisions},
    *,
};
use crate::{
    Store,
    document::{self, Loaded, ReviewInput},
    storage::tests::open,
};
use anonym_core::{
    inference::{
        EntitySpan, InferenceError, InferenceInput, NemoEntity, NemoOutput, NemoProfile,
        nominal_evidence::NominalEvidence,
    },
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

#[cfg(feature = "audio")]
mod audio;
mod categories;
mod generated;
mod hide_as;
mod menu;
mod pdf;
mod same_word;
mod screen;
mod word;

/// A capture whose decoded rows name each `(label, text)` at every occurrence.
fn capture(input: &str, seen: &[(&str, &str)]) -> Vec<u8> {
    let body = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut rows: Vec<_> = seen
        .iter()
        .flat_map(|&(label, text)| {
            body.match_indices(text).map(move |(at, _)| {
                let end = at + text.len();
                let chars = [body[..at].chars().count(), body[..end].chars().count()];
                (
                    at,
                    serde_json::json!({
                        "label": label, "score": 0.96, "utf8": [at, end], "chars": chars,
                    }),
                )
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

fn text_input(source: &Path) -> ReviewInput {
    let loaded = document::load(source).unwrap();
    // Without OCR the loader has no other outcome.
    #[cfg(not(feature = "ocr-preview"))]
    let Loaded::Review(input) = loaded;
    #[cfg(feature = "ocr-preview")]
    let Loaded::Review(input) = loaded else {
        panic!("a text file is reviewed directly")
    };
    input
}

fn import(store: &Store, case: &str, source: &Path, archive: &[u8]) -> TxtDraft {
    let expected = store.case(case).unwrap().active_revision;
    let input = text_input(source);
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

/// Every question declares whether "leave in clear" is accepted, and the
/// export agrees: a declared answer is prepared, an undeclared one is refused
/// by the guard, which the flag never replaces.
#[test]
fn a_question_declares_keep_in_clear_exactly_when_the_export_accepts_it() {
    let text = "M. Xyzor Qorvex passe vers Zorvany. Dossier 4521 ouvert. Service 7348. \
                Carte 4111 1111 1111 1111 active.\n";
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = temp.path().join("un.txt");
    fs::write(&path, text).unwrap();
    let seen = [
        ("person", "Xyzor Qorvex"),
        ("city", "Zorvany"),
        ("employee_id", "4521"),
        ("employee_id", "7348"),
        ("employee_id", "4111 1111 1111 1111"),
    ];
    let draft = import(&store, &case, &path, &capture(text, &seen));
    let review = store.names_review(&draft, &[]).unwrap();
    let declared: Vec<bool> = review
        .plan
        .pending
        .iter()
        .map(|p| serde_json::to_value(p).unwrap()["canKeepInClear"] == true)
        .collect();
    assert!(
        declared.contains(&true) && declared.contains(&false),
        "both kinds needed: {declared:?}"
    );
    for (i, &flag) in declared.iter().enumerate() {
        let answers: Vec<_> = (0..declared.len())
            .map(|j| {
                if j == i {
                    ReviewDecision::Keep
                } else {
                    ReviewDecision::Substitute
                }
            })
            .collect();
        let result = store.prepare_names_actions(&draft, &[], &answers);
        assert_eq!(result.is_ok(), flag, "question {i}");
    }
    assert!(grouped_actions(&store, &case, &path, &capture(text, &seen)) >= 2);
}

/// The candidate list declares what each word accepts, and everything declared
/// succeeds: adding it, attaching it, then preparing the export.
#[test]
fn every_action_declared_on_a_candidate_succeeds() {
    let text = "M. Xyzor Qorvex signe. Il est preneur du bail. Le locataire Zorvakel paie. \
        Boulanger reste. Puis Zorvakel part. Le Charpentier signe.\n";
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let path = temp.path().join("un.txt");
    fs::write(&path, text).unwrap();
    let seen = [
        ("person", "Xyzor Qorvex"),
        ("person", "preneur"),
        ("person", "Boulanger"),
    ];
    let draft = import(&store, &case, &path, &capture(text, &seen));
    let review = store.names_review(&draft, &[]).unwrap();
    let (mut added, mut refused) = (0, 0);
    for candidate in &review.map.candidates {
        let flags = serde_json::to_value(candidate).unwrap();
        let mut offered = Vec::new();
        if flags["attach"] == true {
            offered.push(NameAction::IsName {
                key: candidate.key.clone(),
            });
        }
        match flags["add"]["start"].as_u64() {
            Some(start) => offered.push(NameAction::AddName {
                start: start as usize,
                end: flags["add"]["end"].as_u64().unwrap() as usize,
            }),
            None if flags["attach"] != true => refused += 1,
            None => {}
        }
        for action in offered {
            // The questions the document already asks are answered alongside.
            let mut actions: Vec<_> = review
                .map
                .names
                .iter()
                .filter(|n| n.status == "ask")
                .map(|n| NameAction::IsName { key: n.key.clone() })
                .collect();
            actions.push(action);
            let next = store
                .names_review(&draft, &actions)
                .unwrap_or_else(|e| panic!("{actions:?}: {e:?}"));
            assert!(
                next.map.names.iter().all(|n| n.status == "auto"),
                "{actions:?} leaves a question"
            );
            let answers =
                vec![ReviewDecision::Substitute; next.standard.identifier_reviews().len()];
            store
                .prepare_names_actions(&draft, &actions, &answers)
                .unwrap();
            added += 1;
        }
    }
    assert!(
        added >= 1 && refused >= 1,
        "added {added}, refused {refused}"
    );

    // Adding a common word answers the question it would otherwise raise.
    let start = text.find("Charpentier").unwrap();
    let action = [NameAction::AddName {
        start,
        end: start + "Charpentier".len(),
    }];
    let next = store.names_review(&draft, &action).unwrap();
    let new = next
        .map
        .names
        .iter()
        .find(|n| n.key == "charpentier")
        .unwrap();
    assert_eq!((new.status, new.added), ("auto", true));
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
        assert!(draft.is_names());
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

/// The grouped actions of the screen: on each category of two questions or more,
/// "apply the proposal to all", and "leave all in clear" where a question
/// declares it; then every offered "leave in clear" at once. The other questions
/// get the proposal, one by one. Every preparation must succeed and give each
/// automatic row its replacement. Returns how many sequences were run.
fn grouped_actions(store: &Store, case: &str, path: &Path, archive: &[u8]) -> usize {
    let review = store
        .names_review(&import(store, case, path, archive), &[])
        .unwrap();
    let rows: Vec<(Category, bool, ReviewDecision)> = review
        .standard
        .identifier_reviews()
        .iter()
        .zip(&review.plan.pending)
        .map(|(row, pending)| {
            let flags = serde_json::to_value(pending).unwrap();
            let proposal = if flags["reason"] == "identifier" {
                ReviewDecision::Substitute
            } else if flags["canMaskAmbiguousPerson"] == true {
                ReviewDecision::MaskAmbiguousPerson
            } else {
                ReviewDecision::Separate
            };
            (row.category(), flags["canKeepInClear"] == true, proposal)
        })
        .collect();
    let mut categories: Vec<Category> = rows.iter().map(|r| r.0).collect();
    categories.sort_by_key(|c| format!("{c:?}"));
    categories.dedup();
    categories.retain(|&c| rows.iter().filter(|r| r.0 == c).count() >= 2);
    // `None` as a category stands for every category.
    let mut sequences = vec![(None, true)];
    for &category in &categories {
        sequences.push((Some(category), false));
        if rows.iter().any(|r| r.0 == category && r.1) {
            sequences.push((Some(category), true));
        }
    }
    for &(category, keep) in &sequences {
        let answers: Vec<_> = rows
            .iter()
            .map(
                |(own, keepable, proposal)| match category.is_none_or(|c| c == *own) {
                    true if keep && *keepable => ReviewDecision::Keep,
                    _ => *proposal,
                },
            )
            .collect();
        let mut draft = import(store, case, path, archive);
        let revision = draft.revision_id.clone();
        let prepared = store.prepare_names_actions(&draft, &[], &answers);
        *draft.report_mut() = prepared
            .unwrap_or_else(|e| panic!("{category:?} keep={keep}: preparation refused: {e:?}"));
        let preview = store.preview_txt(case, &revision, &mut draft).unwrap();
        let missing = review.standard.entities.iter();
        let missing = missing.filter(|d| preview.rendered_replacement(d.span()).is_none());
        assert_eq!(
            missing.count(),
            0,
            "{category:?} keep={keep}: rows without replacement"
        );
    }
    sequences.len()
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
    let gaps = gap_report(
        &store.names_review(&draft, &[]).unwrap().map.candidates,
        &gold,
        input
            .split(|b| b.is_ascii_whitespace())
            .filter(|w| !w.is_empty())
            .count(),
    );
    let independent: Vec<ByteSpan> = draft
        .report()
        .entities
        .iter()
        .chain(draft.report().identifier_reviews())
        .filter(|d| d.source() == anonym_core::txt::DetectionSource::Rule)
        .filter(|d| d.category() != Category::Person)
        .map(|d| d.span())
        .collect();
    let grouped = grouped_actions(&store, &case, &path, &archive);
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
            "grouped_action_sequences": grouped,
            "gold_variants_attached": attached,
            "gold_variants_unattached": unattached,
            "possible_gaps": gaps.0,
        })
    );
    if let Some(path) = std::env::var_os("PSEUDOCRAFT_PRIVATE_NAMES_GAPS") {
        write_outside_repository(path.as_ref(), &gaps.1);
    }
    assert_eq!(metrics.residual_in_output, Some(0));
    assert_eq!(metrics.recall, Some(1.0));
    assert_eq!(metrics.inconsistent_components, Some(0));
    assert_eq!(metrics.civil_titles_replaced, Some(0));
    assert_eq!(metrics.fp_keys, Some(0));
}

/// The screen folds capitalized unknown words, and a word the model saw as a
/// person when it is a common word and not a listed given name. Nothing is
/// filtered: the folded entries stay one click away.
fn folded_by_default(c: &names::NameCandidate) -> bool {
    c.reason == "capitalized_unknown" || (c.reason == "model_person_not_admitted" && c.common_word)
}

/// What the review screen lists under "Manques possibles", in aggregate: its
/// size, its split by sorting category, how many entries are reference
/// components (a missed name) or spell one, and how it is spread by frequency.
/// The second value lists the entries and goes only to an explicit file.
fn gap_report(
    candidates: &[names::NameCandidate],
    gold: &metric::Gold,
    words: usize,
) -> (serde_json::Value, serde_json::Value) {
    let count = |keep: &dyn Fn(&names::NameCandidate) -> bool| {
        candidates.iter().filter(|c| keep(c)).count()
    };
    let parts_hold = |c: &names::NameCandidate| c.key.split('-').any(|part| gold.holds(part));
    let occurrences: usize = candidates.iter().map(|c| c.occurrences.len()).sum();
    let aggregate = serde_json::json!({
        "entries": candidates.len(),
        "occurrences": occurrences,
        "by_category": {
            "model_person_not_admitted": count(&|c| c.reason == "model_person_not_admitted"),
            "near_variant": count(&|c| c.reason == "near_variant"),
            "capitalized_unknown": count(&|c| c.reason == "capitalized_unknown"),
        },
        "reference_components": count(&parts_hold),
        "reference_spelling_variants": count(&|c| !parts_hold(c) && gold.varies(&c.key)),
        "by_frequency": {
            "once": count(&|c| c.occurrences.len() == 1),
            "twice_to_four": count(&|c| (2..=4).contains(&c.occurrences.len())),
            "five_or_more": count(&|c| c.occurrences.len() >= 5),
        },
        "initial_view": {
            "entries": count(&|c| !folded_by_default(c)),
            "model_person_not_admitted": count(&|c| c.reason == "model_person_not_admitted" && !folded_by_default(c)),
            "near_variant": count(&|c| c.reason == "near_variant"),
        },
        "folded": {
            "entries": count(&|c| folded_by_default(c)),
            "model_seen_common_word": count(&|c| c.reason == "model_person_not_admitted" && c.common_word),
            "reference_components_folded": count(&|c| folded_by_default(c) && parts_hold(c)),
        },
        "document_words": words,
    });
    let detail = serde_json::Value::Array(
        candidates
            .iter()
            .map(|c| {
                serde_json::json!({
                    "surface": c.surface, "reason": c.reason, "near": c.near,
                    "occurrences": c.occurrences.len(), "reference_component": parts_hold(c),
                })
            })
            .collect(),
    );
    (aggregate, detail)
}

/// A new, owner-only file outside the working tree, or no file at all.
fn write_outside_repository(path: &std::path::Path, value: &serde_json::Value) {
    use std::io::Write;
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    assert!(
        !parent.canonicalize().unwrap().starts_with(repository),
        "the detail file must be outside the repository"
    );
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .unwrap()
        .write_all(&serde_json::to_vec_pretty(value).unwrap())
        .unwrap();
}

/// Stands in for the native C11 engine: every `(surface, label, role)` is one
/// final row, a role marking the person evidence. The desktop Windows test uses
/// the same fixture.
struct Injected(
    &'static [(&'static str, &'static str, &'static str)],
    Option<NominalEvidence>,
);

impl InferenceEngine for Injected {
    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        panic!("a names inspection uses the injected NeMo output")
    }

    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        let (mut entities, mut rows) = (Vec::new(), Vec::new());
        for &(surface, label, role) in self.0 {
            let start = text.find(surface).unwrap();
            let end = start + surface.len();
            entities.push(NemoEntity {
                start,
                end,
                label: label.into(),
                score: Some(0.91),
                source: "fallback".into(),
            });
            if !role.is_empty() {
                rows.push(serde_json::json!(
                    {"start": start, "end": end, "role": role, "score": 0.91}
                ));
            }
        }
        entities.sort_by_key(|e| e.start);
        let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
        self.1 = Some(
            serde_json::from_value(serde_json::json!({"source_sha256": digest, "rows": rows}))
                .unwrap(),
        );
        Ok(Some(NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            evidence: Default::default(),
            entities,
        }))
    }

    fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
        self.1.take().unwrap()
    }
}

const DOSSIER: &str = "M. Armand Solvaret signe.\r\nContact : premier@bureau.invalid.\r\n\
    Le zarbu Solvaret conseille.\r\nLa société Brumelle Conseil facture vers Zorvany.\r\n";

#[test]
fn a_name_decision_recomputes_the_standard_review_and_carries_its_answers() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("un.txt");
    fs::write(&source, DOSSIER).unwrap();
    let revision = store.case(&case).unwrap().active_revision;
    let input = text_input(&source);
    let mut engine = Injected(
        &[
            ("Armand Solvaret", "person_name", "full_name"),
            ("zarbu Solvaret", "city", ""),
            ("Brumelle Conseil", "organization_name", ""),
            ("Zorvany", "city", ""),
        ],
        None,
    );
    let mut draft = store
        .txt_inspection(&case, &revision)
        .unwrap()
        .inspect_loaded_names(input, &mut engine)
        .unwrap();
    let asked = |review: &NamesReview| -> Vec<&str> {
        review
            .standard
            .identifier_reviews()
            .iter()
            .map(|d| &DOSSIER[d.span().start..d.span().end])
            .collect()
    };

    let first = store.names_review(&draft, &[]).unwrap();
    // The screen counts these: each occurrence is one `{start, end}` range.
    let wire = serde_json::to_value(&first.map).unwrap();
    let armand = wire["names"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["key"] == "armand")
        .unwrap();
    assert!(armand["occurrences"][0]["start"].is_u64() && armand["occurrences"][0]["end"].is_u64());
    assert_eq!(armand["status"], "auto");
    assert_eq!(asked(&first), ["zarbu", "Zorvany"]);
    assert!(first.map.names.iter().all(|n| n.status == "auto"));
    let surname = first
        .map
        .names
        .iter()
        .find(|n| n.key == "solvaret")
        .unwrap();
    assert_eq!(
        (surname.original.as_str(), surname.role),
        ("Solvaret", "surname")
    );

    let actions = [NameAction::NotAName {
        key: "solvaret".into(),
    }];
    let next = store.names_review(&draft, &actions).unwrap();
    assert_eq!(asked(&next), ["zarbu Solvaret", "Zorvany"]);
    assert_ne!(first.map.revision, next.map.revision);
    assert!(next.map.names.iter().all(|n| n.key != "solvaret"));

    // Both answered: the fragment's answer is dropped, never moved elsewhere.
    let (carried, dropped) = carry_decisions(
        (&first.standard, &first.plan),
        &[ReviewDecision::Mask, ReviewDecision::Mask],
        (&next.standard, &next.plan),
    )
    .unwrap();
    assert!(matches!(
        carried[..],
        [ReviewDecision::Automatic, ReviewDecision::Mask]
    ));
    assert_eq!(dropped, 1);
    assert!(
        carry_decisions(
            (&first.standard, &first.plan),
            &[ReviewDecision::Mask],
            (&next.standard, &next.plan),
        )
        .is_err()
    );

    // An unanswered question blocks the export.
    assert_eq!(
        store
            .prepare_names_actions(&draft, &actions, &carried)
            .err(),
        Some(TxtError::ReviewRequired.into())
    );
    let prepared = store
        .prepare_names_actions(&draft, &actions, &[ReviewDecision::Substitute; 2])
        .unwrap();
    *draft.report_mut() = prepared;
    let output = store
        .preview_txt(&case, &revision, &mut draft)
        .unwrap()
        .text;
    let given = next.map.names.iter().find(|n| n.key == "armand").unwrap();
    assert!(
        output.contains(&given.pseudonym),
        "the preview name is emitted"
    );
    assert!(output.contains("Solvaret signe"));
    assert!(!output.contains("Armand") && !output.contains("Brumelle"));
}

#[test]
fn an_open_name_question_blocks_the_export() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("un.txt");
    fs::write(&source, "Rose signe le bail.\r\n").unwrap();
    let revision = store.case(&case).unwrap().active_revision;
    let input = text_input(&source);
    let draft = store
        .txt_inspection(&case, &revision)
        .unwrap()
        .inspect_loaded_names(
            input,
            &mut Injected(&[("Rose", "person_name", "full_name")], None),
        )
        .unwrap();
    let review = store.names_review(&draft, &[]).unwrap();
    assert_eq!(review.map.names[0].status, "ask");
    assert_eq!(
        store.prepare_names_actions(&draft, &[], &[]).err(),
        Some(TxtError::ReviewRequired.into())
    );
    let yes = [NameAction::IsName { key: "rose".into() }];
    store.prepare_names_actions(&draft, &yes, &[]).unwrap();
}

#[test]
fn informations_are_listed_kept_replaced_exported_and_restored() {
    const TEXT: &str = "M. Armand Solvaret, né le 3 mars 1981, demeurant à Quimper.\r\n\
        Il revient à Quimper le 4 mai 2020. Puis Zorvany signe.\r\n";
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("un.txt");
    fs::write(&source, TEXT).unwrap();
    let revision = store.case(&case).unwrap().active_revision;
    let input = text_input(&source);
    let draft = store
        .txt_inspection(&case, &revision)
        .unwrap()
        .inspect_loaded_names(
            input,
            &mut Injected(
                &[
                    ("Armand Solvaret", "person_name", "full_name"),
                    ("4 mai 2020", "date_of_birth", ""),
                ],
                None,
            ),
        )
        .unwrap();
    let span = |written: &str| {
        let start = TEXT.find(written).unwrap();
        (start, start + written.len())
    };

    let first = store.names_review(&draft, &[]).unwrap();
    let wire = serde_json::to_value(&first.map).unwrap();
    let kinds: Vec<_> = wire["replaced"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["kind"].as_str().unwrap(),
                v["original"].as_str().unwrap(),
                v["canKeep"] == true,
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("birth_date", "3 mars 1981", true),
            ("place", "Quimper", true)
        ]
    );
    assert_eq!(
        wire["replaced"][1]["occurrences"].as_array().unwrap().len(),
        2
    );
    assert_ne!(wire["replaced"][1]["replacement"], "Quimper");
    assert_eq!(wire["kept"][0]["original"], "4 mai 2020");
    assert_eq!(wire["kept"][0]["reason"], "model_birth_label");
    assert!(first.map.candidates.iter().any(|c| c.surface == "Zorvany"));

    let (start, end) = span("Quimper");
    let keep = NameAction::KeepValue { start, end };
    let (start, end) = span("4 mai 2020");
    let replace = NameAction::ReplaceKept { start, end };
    let (start, end) = span("Zorvany");
    let declare = NameAction::DeclareOrganization { start, end };
    let actions = [keep, replace, declare];
    let next = store.names_review(&draft, &actions).unwrap();
    assert_ne!(next.map.revision, first.map.revision);
    assert!(next.map.replaced.iter().any(|v| v.original == "Zorvany"));
    assert!(next.map.replaced.iter().all(|v| v.original != "Quimper"));
    assert!(
        next.map
            .kept
            .iter()
            .any(|v| v.original == "Quimper" && !v.can_replace)
    );

    // A kept value stays listed once, with the writing its undo was taken on,
    // and what only a mask can replace is listed too.
    assert_eq!(
        next.map
            .kept
            .iter()
            .filter(|v| v.reason == "user_kept")
            .count(),
        1
    );
    let (start, end) = span("3 mars 1981");
    let kept_date = store
        .names_review(&draft, &[NameAction::KeepValue { start, end }])
        .unwrap();
    assert!(
        kept_date
            .map
            .kept
            .iter()
            .any(|v| v.original == "3 mars 1981" && v.reason == "user_kept")
    );

    let answers = vec![ReviewDecision::Substitute; next.standard.identifier_reviews().len()];
    let prepared = store
        .prepare_names_actions(&draft, &actions, &answers)
        .unwrap();
    let mut draft = draft;
    *draft.report_mut() = prepared;
    store.preview_txt(&case, &revision, &mut draft).unwrap();
    store
        .export_txt(&case, &revision, draft, &temp.path().join("safe.txt"))
        .unwrap();
    let output = fs::read_to_string(temp.path().join("safe.txt")).unwrap();
    assert!(output.contains("demeurant à Quimper"), "{output}");
    for gone in ["3 mars 1981", "4 mai 2020", "Zorvany", "Armand"] {
        assert!(!output.contains(gone), "{gone} in {output}");
    }
    let restored = store
        .open_case(&case)
        .unwrap()
        .revision
        .dictionary
        .restore(&output);
    assert_eq!(restored.plain_text, TEXT);
}

/// Every word of a compound name has its own places, a kept value keeps its
/// kind and a rejected name stays reachable, on the writings which shift byte
/// offsets or cut words: accents, hyphens, apostrophes, "œ", non-breaking
/// spaces, Windows line ends, repeated names and initials.
#[test]
fn the_review_places_each_word_and_remembers_kept_and_rejected_values() {
    const TEXT: &str = "M.\u{a0}Armand\u{a0}Solvaret, né le 3 mars 1981, demeurant à Quimper (29).\r\n\
        Mme Élise Martel-Durand signe. É. Martel confirme.\r\n\
        La note d'Hervé Vœrman cite l’avis d’Hervé et Armand Solvaret.\r\n";
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("un.txt");
    fs::write(&source, TEXT).unwrap();
    let seen = [
        ("person", "Armand\u{a0}Solvaret"),
        ("person", "Armand Solvaret"),
        ("person", "Élise Martel-Durand"),
        ("person", "Hervé Vœrman"),
        ("date_of_birth", "3 mars 1981"),
        ("city", "Quimper"),
    ];
    let draft = import(&store, &case, &source, &capture(TEXT, &seen));
    let written =
        |spans: &[ByteSpan]| -> Vec<&str> { spans.iter().map(|s| &TEXT[s.start..s.end]).collect() };
    let first = store.names_review(&draft, &[]).unwrap();
    let name = |key: &str| first.map.names.iter().find(|n| n.key == key).unwrap();
    for (key, words) in [
        ("armand", &["Armand", "Armand"][..]),
        ("solvaret", &["Solvaret", "Solvaret"]),
        ("élise", &["Élise"]),
        ("martel", &["Martel", "Martel"]),
        ("durand", &["Durand"]),
        ("hervé", &["Hervé", "Hervé"]),
        ("vœrman", &["Vœrman"]),
    ] {
        assert_eq!(written(&name(key).parts), words, "{key}");
    }
    // The former field still gives the whole writing.
    assert_eq!(written(&name("durand").occurrences), ["Martel-Durand"]);
    assert!(first.map.rejected.is_empty());
    assert!(first.map.kept.iter().all(|v| v.kind.is_none()));

    let span = |value: &str| {
        let start = TEXT.find(value).unwrap();
        (start, start + value.len())
    };
    let keep = |value: &str| {
        let (start, end) = span(value);
        NameAction::KeepValue { start, end }
    };
    let reject = |key: &str| NameAction::NotAName { key: key.into() };
    let actions = [
        keep("Quimper"),
        keep("3 mars 1981"),
        reject("élise"),
        reject("hervé"),
    ];
    let next = store.names_review(&draft, &actions).unwrap();
    let kinds: Vec<_> = next
        .map
        .kept
        .iter()
        .filter(|v| v.reason == "user_kept")
        .map(|v| (v.original.as_str(), v.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("3 mars 1981", Some("birth_date")),
            ("Quimper", Some("place")),
            ("29", Some("department_code"))
        ]
    );
    let rejected: Vec<_> = next
        .map
        .rejected
        .iter()
        .map(|r| (r.original.as_str(), written(&r.occurrences)))
        .collect();
    assert_eq!(
        rejected,
        [("Élise", vec!["Élise"]), ("Hervé", vec!["Hervé", "Hervé"])]
    );

    // A position another row of the review covers belongs to that row.
    let next = store.names_review(&draft, &[reject("solvaret")]).unwrap();
    let covered: Vec<_> = next
        .standard
        .entities
        .iter()
        .map(|d| d.span())
        .chain(next.standard.identifier_reviews().iter().map(|d| d.span()))
        .collect();
    let [solvaret] = &next.map.rejected[..] else {
        panic!("one rejected name")
    };
    assert_eq!(solvaret.original, "Solvaret");
    for (start, _) in TEXT.match_indices("Solvaret") {
        let own = solvaret.occurrences.iter().any(|s| s.start == start);
        let row = covered.iter().any(|s| s.start <= start && start < s.end);
        assert!(own != row, "each writing is in exactly one place");
    }
}

#[test]
fn a_value_only_a_mask_can_replace_stays_listed() {
    const TEXT: &str = "Appel au 115. Rappel au 115.\n";
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let source = temp.path().join("un.txt");
    fs::write(&source, TEXT).unwrap();
    let revision = store.case(&case).unwrap().active_revision;
    let input = text_input(&source);
    let draft = store
        .txt_inspection(&case, &revision)
        .unwrap()
        .inspect_loaded_names(input, &mut Injected(&[("115", "phone_number", "")], None))
        .unwrap();
    let first = store.names_review(&draft, &[]).unwrap();
    assert_eq!(first.map.kept[0].reason, "public_number");
    let start = TEXT.find("115").unwrap();
    let replace = NameAction::ReplaceKept {
        start,
        end: start + 3,
    };
    let next = store.names_review(&draft, &[replace]).unwrap();
    let wire = serde_json::to_value(&next.map).unwrap();
    assert_eq!(wire["replaced"][0]["kind"], "masked");
    assert_eq!(wire["replaced"][0]["original"], "115");
    assert_eq!(wire["replaced"][0]["canKeep"], false);
    assert_eq!(
        wire["replaced"][0]["occurrences"].as_array().unwrap().len(),
        2
    );
    assert!(next.map.kept.is_empty());
}

/// Inspects `text` as one more document of the case, ready for a names review.
fn names_draft(
    store: &mut Store,
    case: &str,
    folder: &std::path::Path,
    name: &str,
    text: &str,
    seen: &'static [(&'static str, &'static str, &'static str)],
) -> TxtDraft {
    let source = folder.join(name);
    fs::write(&source, text).unwrap();
    let revision = store.case(case).unwrap().active_revision;
    let input = text_input(&source);
    store
        .txt_inspection(case, &revision)
        .unwrap()
        .inspect_loaded_names(input, &mut Injected(seen, None))
        .unwrap()
}

fn names_export(
    store: &mut Store,
    case: &str,
    folder: &std::path::Path,
    mut draft: TxtDraft,
    actions: &[NameAction],
) -> String {
    let review = store.names_review(&draft, actions).unwrap();
    let answers = vec![ReviewDecision::Substitute; review.standard.identifier_reviews().len()];
    *draft.report_mut() = store
        .prepare_names_actions(&draft, actions, &answers)
        .unwrap();
    let revision = store.case(case).unwrap().active_revision;
    store.preview_txt(case, &revision, &mut draft).unwrap();
    let target = folder.join(format!("{}.sortie.txt", revision));
    store.export_txt(case, &revision, draft, &target).unwrap();
    fs::read_to_string(target).unwrap()
}

fn restored(store: &mut Store, case: &str, output: &str) -> String {
    store
        .open_case(case)
        .unwrap()
        .revision
        .dictionary
        .restore(output)
        .plain_text
}

/// The folder's dictionary only grows, so every earlier pseudonym stays known.
#[test]
fn the_current_dictionary_restores_earlier_exports_of_several_documents() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    let mut store = open(&folder.join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    const PERSON: &[(&str, &str, &str)] = &[("Armand Solvaret", "person_name", "full_name")];
    const BOTH: &[(&str, &str, &str)] = &[
        ("Armand Solvaret", "person_name", "full_name"),
        ("Odile Varnel", "person_name", "full_name"),
    ];
    const UPPER: &[(&str, &str, &str)] = &[("ARMAND SOLVARET", "person_name", "full_name")];
    const ONE: &str = "M. Armand Solvaret, né le 3 mars 1981, demeurant à Quimper.\n";
    const TWO: &str = "M. ARMAND SOLVARET, demeurant à Quimper le 4 mai 2020.\n";
    const THREE: &str = "Armand Solvaret signe avec Mme Odile Varnel à Quimper.\n";
    let draft = names_draft(&mut store, &case, folder, "un.txt", ONE, PERSON);
    let one = names_export(&mut store, &case, folder, draft, &[]);
    // Another decision than in the first document: the town stays in clear.
    let draft = names_draft(&mut store, &case, folder, "deux.txt", TWO, UPPER);
    let start = TWO.find("Quimper").unwrap();
    let keep = NameAction::KeepValue {
        start,
        end: start + "Quimper".len(),
    };
    let two = names_export(&mut store, &case, folder, draft, &[keep]);
    let draft = names_draft(&mut store, &case, folder, "trois.txt", THREE, BOTH);
    let three = names_export(&mut store, &case, folder, draft, &[]);
    for (output, source) in [(one, ONE), (two, TWO), (three, THREE)] {
        assert_eq!(restored(&mut store, &case, &output), source);
    }
}

/// What it cannot promise: a replacement chosen later may already be written,
/// in clear, in an earlier export.
#[test]
fn a_later_replacement_may_rewrite_text_an_earlier_export_left_in_clear() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    let mut store = open(&folder.join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    const BORN: &str = "M. Armand Solvaret, né le 3 mars 1981.\n";
    const PERSON: &[(&str, &str, &str)] = &[("Armand Solvaret", "person_name", "full_name")];
    let draft = names_draft(&mut store, &case, folder, "apres.txt", BORN, PERSON);
    let coming = store.names_review(&draft, &[]).unwrap().map.replaced[0]
        .replacement
        .clone();
    // The first document needs a replacement of its own to be exported.
    const OTHER: &[(&str, &str, &str)] = &[("Odile Varnel", "person_name", "full_name")];
    let earlier = format!("Mme Odile Varnel. Réunion du {coming}.\n");
    let draft = names_draft(&mut store, &case, folder, "avant.txt", &earlier, OTHER);
    let first = names_export(&mut store, &case, folder, draft, &[]);
    assert!(first.contains(&format!("du {coming}.")), "{first}");
    assert_eq!(restored(&mut store, &case, &first), earlier);
    let produced_by = store.case(&case).unwrap().active_revision;
    let draft = names_draft(&mut store, &case, folder, "apres.txt", BORN, PERSON);
    names_export(&mut store, &case, folder, draft, &[]);
    assert_eq!(
        restored(&mut store, &case, &first),
        "Mme Odile Varnel. Réunion du 3 mars 1981.\n"
    );
    // The revision which produced it stays, and still restores it exactly.
    let producing = store.revision(&case, &produced_by).unwrap();
    assert_eq!(producing.dictionary.restore(&first).plain_text, earlier);
    // The copy pasted as saved is recognized and restored by it, not the latest.
    let pasted = store.restore_pasted(&case, &first).unwrap();
    assert_eq!(pasted.plain_text, earlier);
}

/// What is left of a line cut around a name is asked, and may stay: words, or a
/// number which the model alone proposed.
#[test]
fn an_ordinary_line_remainder_may_be_kept_up_to_the_export() {
    const WORDS: &[(&str, &str, &str)] = &[
        ("Odile Vernet", "person_name", "full_name"),
        ("cf Petit Vernet", "organization_name", ""),
    ];
    const NUMBER: &[(&str, &str, &str)] = &[
        ("Odile Vernet", "person_name", "full_name"),
        ("cf 7348 Vernet", "organization_name", ""),
    ];
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    let mut store = open(&folder.join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    for (name, written, seen) in [
        ("chiffre.txt", "cf 7348", NUMBER),
        ("mots.txt", "cf Petit", WORDS),
    ] {
        let text = format!("Mme Odile Vernet signe. Vu {written} Vernet ce jour.\n");
        let mut draft = names_draft(&mut store, &case, folder, name, &text, seen);
        let review = store.names_review(&draft, &[]).unwrap();
        let flags: Vec<_> = review
            .plan
            .pending
            .iter()
            .map(|p| serde_json::to_value(p).unwrap()["canKeepInClear"] == true)
            .collect();
        assert_eq!(flags, [true], "{written}");
        let prepared = store.prepare_names_actions(&draft, &[], &[ReviewDecision::Keep]);
        *draft.report_mut() = prepared.unwrap();
        let revision = store.case(&case).unwrap().active_revision;
        store.preview_txt(&case, &revision, &mut draft).unwrap();
        let target = folder.join(format!("sortie-{name}"));
        store.export_txt(&case, &revision, draft, &target).unwrap();
        let output = fs::read_to_string(target).unwrap();
        assert!(
            output.contains(written) && !output.contains("Vernet"),
            "{output}"
        );
        assert_eq!(restored(&mut store, &case, &output), text);
    }
}

/// The two last words of the user, through the store: offered, sent as the
/// screen sends them, exported, restored, and read back from their wire form.
#[test]
fn a_correction_and_a_hidden_passage_are_offered_exported_and_restored() {
    const TEXT: &str = "Mme Zarvil signe. Zarvil habite à Brumanges, près de la porte bleue.\r\n\
        La porte bleue reste close. Dossier 4521 ouvert. Puis zarvil part.\r\n";
    const SEEN: &[(&str, &str, &str)] = &[
        ("Zarvil", "person_name", "full_name"),
        ("Brumanges", "city", ""),
        ("4521", "employee_id", ""),
    ];
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    let mut store = open(&folder.join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let draft = names_draft(&mut store, &case, folder, "un.txt", TEXT, SEEN);

    let first = store.names_review(&draft, &[]).unwrap();
    let wire = serde_json::to_value(&first.map).unwrap();
    assert_eq!(
        wire["names"][0]["corrections"],
        serde_json::json!(["place", "organization"])
    );
    assert_eq!(
        wire["replaced"][0]["corrections"],
        serde_json::json!(["person", "organization"])
    );

    let at = |written: &str| {
        let start = TEXT.find(written).unwrap();
        (start, start + written.len())
    };
    let (name, place, passage) = (at("Zarvil"), at("Brumanges"), at("porte bleue"));
    let wire = serde_json::json!([
        {"action": "recategorize", "start": name.0, "end": name.1, "category": "organization"},
        {"action": "recategorize", "start": place.0, "end": place.1, "category": "person"},
        {"action": "hide_passage", "start": passage.0, "end": passage.1},
    ]);
    // A saved review holds its actions in this form.
    let actions: Vec<NameAction> = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(&actions).unwrap(), wire);
    let next = store.names_review(&draft, &actions).unwrap();
    let again = store.names_review(&draft, &actions).unwrap();
    assert_eq!(next.map.revision, again.map.revision);
    assert!(next.map.names.iter().all(|n| n.key != "zarvil"));
    assert!(
        next.map
            .names
            .iter()
            .any(|n| n.key == "brumanges" && n.added)
    );
    let shown = serde_json::to_value(&next.map).unwrap();
    let replaced: Vec<_> = shown["replaced"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["kind"].as_str().unwrap(),
                v["original"].as_str().unwrap(),
                v["canKeep"] == true,
            )
        })
        .collect();
    // A corrected value is shown again by undoing, never by "leave in clear".
    assert_eq!(
        replaced,
        [
            ("organization", "Zarvil", false),
            ("masked", "porte bleue", false),
        ]
    );

    // A refused correction changes nothing, and the answers given are kept.
    let refused = [NameAction::Recategorize {
        start: at(".").0,
        end: at(".").1,
        category: WordKind::Place,
    }];
    assert_eq!(
        store.names_review(&draft, &refused).err(),
        Some(TxtError::InvalidSpan.into())
    );
    let answers = vec![ReviewDecision::Substitute; first.standard.identifier_reviews().len()];
    let (carried, dropped) = carry_decisions(
        (&first.standard, &first.plan),
        &answers,
        (&next.standard, &next.plan),
    )
    .unwrap();
    assert_eq!((carried.len(), dropped), (answers.len(), 0));

    // What a selection would hide is announced first: it grows to whole words,
    // takes the identical writings and changes nothing.
    let shown = |found: Vec<anonym_core::txt::ByteSpan>| -> Vec<String> {
        found
            .iter()
            .map(|s| TEXT[s.start..s.end].to_owned())
            .collect()
    };
    let part = at("orte bleu");
    let announced = store
        .names_hidden_passage(&draft, &[], part.0, part.1)
        .unwrap();
    assert_eq!(shown(announced), ["porte bleue", "porte bleue"]);
    // What is already hidden adds nothing and is refused.
    assert_eq!(
        store
            .names_hidden_passage(&draft, &actions, part.0, part.1)
            .err(),
        Some(TxtError::InvalidSpan.into())
    );
    assert_eq!(
        store.names_review(&draft, &actions).unwrap().map.revision,
        next.map.revision
    );

    let output = names_export(&mut store, &case, folder, draft, &actions);
    for gone in ["Zarvil", "zarvil", "Brumanges", "porte bleue"] {
        assert!(!output.contains(gone), "{output}");
    }
    assert_eq!(restored(&mut store, &case, &output), TEXT);
    // And from a store opened again, as after a restart.
    drop(store);
    let mut store = open(&folder.join("cases.db"));
    assert_eq!(restored(&mut store, &case, &output), TEXT);
}

/// What the open review keeps gives what a review made again would give, goes
/// with the report it was made from, and no export reads it.
#[test]
fn the_analysis_kept_for_a_review_changes_nothing() {
    const TEXT: &str = "Mme Zarvil signe. Zarvil habite à Brumanges. Dossier 4521 ouvert.\r\n";
    const SEEN: &[(&str, &str, &str)] = &[
        ("Zarvil", "person_name", "full_name"),
        ("Brumanges", "city", ""),
        ("4521", "employee_id", ""),
    ];
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    let mut store = open(&folder.join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let mut draft = names_draft(&mut store, &case, folder, "un.txt", TEXT, SEEN);
    let cold = draft.clone();
    let actions = [NameAction::NotAName {
        key: "zarvil".into(),
    }];
    let shown = |review: NamesReview| serde_json::to_value(&review.map).unwrap();

    let first = shown(store.names_review(&draft, &[]).unwrap());
    let changed = shown(store.names_review(&draft, &actions).unwrap());
    // Undone, then redone, on the kept analysis.
    assert_eq!(shown(store.names_review(&draft, &[]).unwrap()), first);
    assert_eq!(
        shown(store.names_review(&draft, &actions).unwrap()),
        changed
    );
    assert_eq!(shown(store.names_review(&cold, &actions).unwrap()), changed);

    let answers = vec![
        ReviewDecision::Substitute;
        store
            .names_review(&draft, &actions)
            .unwrap()
            .standard
            .identifier_reviews()
            .len()
    ];
    let prepared = store
        .prepare_names_actions(&draft, &actions, &answers)
        .unwrap();
    *draft.report_mut() = prepared;
    assert_eq!(
        store.names_review(&draft, &actions).err(),
        Some(TxtError::StaleReport.into())
    );

    // The source changed under the open review: refused, kept or not.
    fs::write(cold.path(), "Autre texte.\r\n").unwrap();
    assert_eq!(
        store.names_review(&cold, &actions).err(),
        Some(ExportError::SourceChanged)
    );
}

/// What the user sees of a names review.
fn shown(review: &NamesReview) -> serde_json::Value {
    let rows: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .map(|d| (d.span(), format!("{:?}", d.category())))
        .collect();
    let mut map = serde_json::to_value(&review.map).unwrap();
    // The revision only tells one set of choices from the next on screen.
    map.as_object_mut().unwrap().remove("revision");
    serde_json::json!({
        "map": map,
        "rows": rows,
        "pending": serde_json::to_value(&review.plan.pending).unwrap(),
    })
}

struct Saved {
    id: String,
    path: std::path::PathBuf,
    actions: Vec<NameAction>,
    answers: Vec<ReviewDecision>,
    shown: serde_json::Value,
    bytes: Vec<u8>,
}

fn save(store: &mut Store, mut draft: TxtDraft, actions: Vec<NameAction>, to: &Path) -> Saved {
    let (case, revision) = (draft.case_id.clone(), draft.revision_id.clone());
    let review = store.names_review(&draft, &actions).unwrap();
    let answers: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect();
    let prepared = store
        .prepare_names_actions(&draft, &actions, &answers)
        .unwrap();
    let basis = anonym_core::txt::ReviewBasis::capture_names(draft.report()).unwrap();
    draft
        .record_review(basis, zeroize::Zeroizing::new("edits".into()))
        .unwrap();
    *draft.report_mut() = prepared;
    store.preview_txt(&case, &revision, &mut draft).unwrap();
    let source = draft.path().to_owned();
    let record = store.export_txt(&case, &revision, draft, to).unwrap();
    assert!(store.has_review_snapshot(&record.id).unwrap());
    assert_eq!(record.document.statistics.get("names_review"), Some(&1));
    Saved {
        id: record.id,
        path: source,
        actions,
        answers,
        shown: shown(&review),
        bytes: fs::read(to).unwrap(),
    }
}

/// A saved names copy reopens with the same review and writes the same bytes,
/// even after another document of the case has grown the dictionary.
#[test]
fn a_saved_names_copy_reopens_to_the_same_review_and_the_same_copy() {
    let text = "Mme Zyrelle Vorzan habite à Quorlune avec son chien Pollux.\n\
                M. Armand Kestrol écrit le dossier 4521. La porte bleue reste close.\n\
                Zyrelle repart.\n";
    let seen = [
        ("person", "Zyrelle Vorzan"),
        ("person", "Armand Kestrol"),
        ("city", "Quorlune"),
        ("employee_id", "4521"),
    ];
    let temp = tempfile::tempdir().unwrap();
    let database = temp.path().join("cases.db");
    let mut store = open(&database);
    let case = store.create_case("synthetique").unwrap().id;
    let first_path = temp.path().join("un.txt");
    fs::write(&first_path, text).unwrap();
    let draft = import(&store, &case, &first_path, &capture(text, &seen));
    let hidden = text.find("porte bleue").unwrap();
    let pet = text.find("Pollux").unwrap();
    let actions = vec![
        NameAction::HidePassage {
            start: hidden,
            end: hidden + "porte bleue".len(),
        },
        NameAction::AddName {
            start: pet,
            end: pet + "Pollux".len(),
        },
        NameAction::NotAName {
            key: "kestrol".into(),
        },
    ];
    let first = save(
        &mut store,
        draft,
        actions,
        &temp.path().join("un-copie.txt"),
    );

    let other = "M. Ulric Brevanne et Mme Sidonie Vorzan signent à Quorlune, dossier 7788.\n";
    let other_path = temp.path().join("deux.txt");
    fs::write(&other_path, other).unwrap();
    let draft = import(
        &store,
        &case,
        &other_path,
        &capture(other, &[("person", "Ulric Brevanne"), ("city", "Quorlune")]),
    );
    export(&mut store, draft, &temp.path().join("deux-copie.txt"));

    // As after a restart.
    drop(store);
    let mut store = open(&database);
    let active = store.case(&case).unwrap().active_revision;
    let (draft, _, edits) = store.reopen_review(&case, &active, &first.id).unwrap();
    assert!(draft.is_names());
    assert_eq!(edits.as_str(), "edits");
    let review = store.names_review(&draft, &first.actions).unwrap();
    assert_eq!(shown(&review), first.shown);
    let again = save(
        &mut store,
        draft,
        first.actions.clone(),
        &temp.path().join("un-bis.txt"),
    );
    assert_eq!(
        serde_json::to_value(&again.answers).unwrap(),
        serde_json::to_value(&first.answers).unwrap()
    );
    assert!(
        again.bytes == first.bytes,
        "the same choices write the same copy"
    );

    // A correction makes a new revision; the old copy restores exactly.
    let active = store.case(&case).unwrap().active_revision;
    let (draft, _, _) = store.reopen_review(&case, &active, &again.id).unwrap();
    let mut actions = first.actions.clone();
    actions.pop();
    let corrected = save(&mut store, draft, actions, &temp.path().join("un-ter.txt"));
    assert!(corrected.bytes != first.bytes);
    assert_ne!(store.case(&case).unwrap().active_revision, active);
    let dictionary = store.open_case(&case).unwrap().revision.dictionary;
    for bytes in [&first.bytes, &corrected.bytes] {
        let restored = dictionary.restore(std::str::from_utf8(bytes).unwrap());
        assert_eq!(restored.plain_text, text);
    }

    // A changed or missing original: nothing can be reviewed nor exported.
    let active = store.case(&case).unwrap().active_revision;
    for change in [Some("Autre texte.\n"), None] {
        match change {
            Some(text) => fs::write(&first.path, text).unwrap(),
            None => fs::remove_file(&first.path).unwrap(),
        }
        let (draft, _, _) = store.reopen_review(&case, &active, &corrected.id).unwrap();
        match store.names_review(&draft, &first.actions[..2]) {
            Err(ExportError::SourceChanged) => assert!(change.is_some()),
            Err(ExportError::File(_)) => assert!(change.is_none()),
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("reviewed without the original"),
        }
        assert!(
            store
                .prepare_names_actions(&draft, &first.actions[..2], &corrected.answers)
                .is_err()
        );
    }

    // An unreadable saved review is refused.
    store
        .connection
        .execute(
            "UPDATE review_snapshots SET protected = x'00' WHERE export_id = ?1",
            [&corrected.id],
        )
        .unwrap();
    assert!(store.reopen_review(&case, &active, &corrected.id).is_err());
}

/// What the case had replaced is part of a review: the next document is
/// searched for it, and reopening a copy searches for that list only, not for
/// what later documents added.
#[test]
fn a_reopened_copy_keeps_the_case_list_it_was_opened_with() {
    let proven = "M. Armand Kestrol habite à Quorlune.\n";
    let next = "Kestrol repart. Quorlune attend. Zorvany répond.\n";
    let later = "Le cabinet Zorvany écrit à M. Ulric Brevanne.\n";
    let temp = tempfile::tempdir().unwrap();
    let database = temp.path().join("cases.db");
    let mut store = open(&database);
    let case = store.create_case("synthetique").unwrap().id;
    let publish = |store: &mut Store, name: &str, text: &str, rows: &[(&str, &str)]| {
        let path = temp.path().join(name);
        fs::write(&path, text).unwrap();
        let draft = import(store, &case, &path, &capture(text, rows));
        save(
            store,
            draft,
            Vec::new(),
            &temp.path().join(format!("copie-{name}")),
        )
    };
    publish(
        &mut store,
        "un.txt",
        proven,
        &[("person", "Armand Kestrol"), ("city", "Quorlune")],
    );
    let second = publish(&mut store, "deux.txt", next, &[]);
    let copy = String::from_utf8(second.bytes.clone()).unwrap();
    assert!(
        !copy.contains("Kestrol") && !copy.contains("Quorlune"),
        "{copy}"
    );
    assert!(copy.contains("Zorvany"), "{copy}");
    publish(&mut store, "trois.txt", later, &[]);

    // As after a restart.
    drop(store);
    let mut store = open(&database);
    let active = store.case(&case).unwrap().active_revision;
    let (draft, _, _) = store.reopen_review(&case, &active, &second.id).unwrap();
    let review = store.names_review(&draft, &[]).unwrap();
    assert_eq!(shown(&review), second.shown);
    let again = save(&mut store, draft, Vec::new(), &temp.path().join("bis.txt"));
    assert!(
        again.bytes == second.bytes,
        "the same review writes the same copy"
    );
    // Correcting the correction still searches for the first list only.
    let active = store.case(&case).unwrap().active_revision;
    let (draft, _, _) = store.reopen_review(&case, &active, &again.id).unwrap();
    let review = store.names_review(&draft, &[]).unwrap();
    assert_eq!(shown(&review), second.shown);
}

/// A copy does not change when the case learns a word afterwards: the folder
/// says which words it still shows.
#[test]
fn a_copy_reports_the_words_hidden_after_it_which_it_still_shows() {
    let early = "Zorvany répond à M. Armand Kestrol.\n";
    let later = "Le cabinet Zorvany écrit à M. Armand Kestrol.\n";
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let case = store.create_case("synthetique").unwrap().id;
    let publish = |store: &mut Store, name: &str, text: &str, rows: &[(&str, &str)]| {
        let path = temp.path().join(name);
        fs::write(&path, text).unwrap();
        let draft = import(store, &case, &path, &capture(text, rows));
        save(
            store,
            draft,
            Vec::new(),
            &temp.path().join(format!("copie-{name}")),
        )
    };
    let first = publish(&mut store, "un.txt", early, &[("person", "Armand Kestrol")]);
    assert!(store.readable_since(&case, &first.id).unwrap().is_empty());
    let second = publish(
        &mut store,
        "deux.txt",
        later,
        &[("person", "Armand Kestrol")],
    );
    assert_eq!(store.readable_since(&case, &first.id).unwrap(), ["Zorvany"]);
    assert!(store.readable_since(&case, &second.id).unwrap().is_empty());
}

/// A name cut at a line end is kept with its break: the folder restores it
/// after a restart, and correcting the copy writes the same one.
#[test]
fn a_cut_name_survives_a_restart_and_a_correction() {
    let text = "Vu M. Armand Kes-\r\ntrel au greffe. M. Kestrel signe.\r\n";
    let temp = tempfile::tempdir().unwrap();
    let database = temp.path().join("cases.db");
    let mut store = open(&database);
    let case = store.create_case("synthetique").unwrap().id;
    let path = temp.path().join("un.txt");
    fs::write(&path, text).unwrap();
    let draft = import(&store, &case, &path, &capture(text, &[]));
    let first = save(
        &mut store,
        draft,
        Vec::new(),
        &temp.path().join("copie.txt"),
    );
    let written = String::from_utf8(first.bytes.clone()).unwrap();
    assert!(
        !written.contains("Kes") && !written.contains("trel"),
        "{written:?}"
    );

    drop(store);
    let mut store = open(&database);
    assert_eq!(restored(&mut store, &case, &written), text);
    // An answer which drops the breaks of the copy is restored all the same.
    let answer = written.trim_start_matches('\u{feff}').replace("\r\n", "");
    let read = store.restore_pasted(&case, &answer).unwrap().plain_text;
    assert!(
        read.contains("Kestrel au greffe"),
        "{read:?} from {written:?}"
    );
    let active = store.case(&case).unwrap().active_revision;
    let (draft, _, _) = store.reopen_review(&case, &active, &first.id).unwrap();
    assert_eq!(
        shown(&store.names_review(&draft, &[]).unwrap()),
        first.shown
    );
    let again = save(&mut store, draft, Vec::new(), &temp.path().join("bis.txt"));
    assert!(again.bytes == first.bytes);
}
