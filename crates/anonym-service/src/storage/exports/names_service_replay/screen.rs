//! What the engine answers to the names screen, for the screen's own test:
//! `apps/desktop/src/review/copy.test.ts` compares every word it shows with
//! the copy prepared here. Invented documents only.
use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src/review")
}

fn read<T: serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&fs::read(folder().join(name)).unwrap()).unwrap()
}

#[derive(serde::Deserialize)]
struct Case {
    text: String,
    seen: Vec<(String, String)>,
}

fn documents(store: &mut Store, temp: &Path) -> Vec<TxtDraft> {
    let case = store.create_case("synthetique").unwrap().id;
    read::<Vec<Case>>("copy.cases.json")
        .iter()
        .enumerate()
        .map(|(at, case_)| {
            let path = temp.join(format!("{at}.txt"));
            fs::write(&path, &case_.text).unwrap();
            let seen: Vec<_> = case_
                .seen
                .iter()
                .map(|(label, surface)| (label.as_str(), surface.as_str()))
                .collect();
            import(store, &case, &path, &capture(&case_.text, &seen))
        })
        .collect()
}

/// The review as the desktop hands it to the screen. Pseudonyms are drawn for
/// each case and say nothing about the state of a word: they are replaced.
fn screen(draft: &TxtDraft, review: NamesReview) -> Value {
    let mut names = serde_json::to_value(&review.map).unwrap();
    names["revision"] = "r".into();
    for (list, field) in [("names", "pseudonym"), ("replaced", "replacement")] {
        for row in names[list].as_array_mut().unwrap() {
            if row[field] != "" {
                row[field] = "X".into();
            }
        }
    }
    let entities: Vec<_> = review
        .standard
        .entities
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let span = item.span();
            json!({"index": index, "start": span.start, "end": span.end,
                "category": item.category(), "pseudonym": "X"})
        })
        .collect();
    let questions: Vec<_> = review
        .standard
        .identifier_reviews()
        .iter()
        .zip(&review.plan.pending)
        .map(|(item, pending)| {
            let mut row = serde_json::to_value(pending).unwrap();
            for candidate in row["candidates"].as_array_mut().unwrap() {
                candidate["pseudonym"] = "X".into();
            }
            let span = item.span();
            row["start"] = span.start.into();
            row["end"] = span.end.into();
            row["category"] = serde_json::to_value(item.category()).unwrap();
            row
        })
        .collect();
    json!({"token": "t", "filename": "note.txt", "text": draft.text(),
        "entities": entities, "identifierReviews": questions, "names": names})
}

/// `[document, actions]` asks for a review, `[document, actions, decisions]`
/// for the ranges its prepared copy replaces.
fn answer(store: &Store, drafts: &[TxtDraft], request: &str) -> Value {
    let request: Vec<Value> = serde_json::from_str(request).unwrap();
    let draft = &drafts[request[0].as_u64().unwrap() as usize];
    let actions: Vec<NameAction> = serde_json::from_value(request[1].clone()).unwrap();
    let refused = |error: ExportError| json!({"refused": format!("{error:?}")});
    let Some(decisions) = request.get(2) else {
        return match store.names_review(draft, &actions) {
            Ok(review) => screen(draft, review),
            Err(error) => refused(error),
        };
    };
    let decisions: Vec<ReviewDecision> = serde_json::from_value(decisions.clone()).unwrap();
    match store.prepare_names_actions(draft, &actions, &decisions) {
        Ok(report) => report
            .entities
            .iter()
            .map(|item| json!({"start": item.span().start, "end": item.span().end}))
            .collect(),
        Err(error) => refused(error),
    }
}

#[test]
fn the_screen_replies_are_the_engines() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = open(&temp.path().join("cases.db"));
    let drafts = documents(&mut store, temp.path());

    // One word, listed twice by the engine: a question and a possible miss.
    let first = store.names_review(&drafts[0], &[]).unwrap();
    let asked: Vec<_> = first
        .standard
        .identifier_reviews()
        .iter()
        .map(|item| item.span())
        .collect();
    let missed: Vec<_> = first
        .map
        .candidates
        .iter()
        .flat_map(|candidate| candidate.occurrences.clone())
        .collect();
    let start = drafts[0].text().find("Brignoud").unwrap();
    let word = [ByteSpan {
        start,
        end: start + "Brignoud".len(),
    }];
    assert_eq!((asked, missed), (word.to_vec(), word.to_vec()));

    let requests: Vec<String> = read("copy.requests.json");
    let replies: BTreeMap<_, _> = requests
        .iter()
        .map(|request| (request.clone(), answer(&store, &drafts, request)))
        .collect();
    if std::env::var_os("UPDATE_SCREEN_REPLIES").is_some() {
        let lines: Vec<_> = replies
            .iter()
            .map(|(key, value)| format!("{}:{value}", json!(key)))
            .collect();
        fs::write(
            folder().join("copy.replies.json"),
            format!("{{\n{}\n}}\n", lines.join(",\n")),
        )
        .unwrap();
        return;
    }
    let written: BTreeMap<String, Value> = read("copy.replies.json");
    let stale: Vec<_> = replies
        .iter()
        .filter(|(key, value)| written.get(*key) != Some(value))
        .map(|(key, _)| key)
        .collect();
    assert!(
        stale.is_empty() && written.len() == replies.len(),
        "renew the replies of the screen test: {stale:?}"
    );
}
