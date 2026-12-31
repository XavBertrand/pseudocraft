#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! Hiding a passage the user selected, on invented text.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, DetectionReport, ReviewDecision, TxtSession,
        nominal_dictionary::{
            Decision, NameDecision, NamePlan, inspect_names, inspect_standard_review,
            prepare_export,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

const TEXT: &str = "Mme Zarvil passe par la porte bleue du fond\r\n\
le soir 🌙 avec son chien Pollux. Appeler le 06 12 34 56 78.\r\n\
La porte bleue du\r\nfond reste close. Porte Bleue. Anne-Sophie attend. 🌙 M. Zarvil rit.\r\n\
Il habite à Brumanges. Dossier 4521 ouvert le 4 mai 2020. Sporte bleue.\r\n";

struct Run {
    text: &'static str,
    session: TxtSession,
    report: DetectionReport,
    base: NamePlan,
}

struct Outcome {
    plan: NamePlan,
    questions: Vec<ByteSpan>,
    output: String,
}

impl Run {
    fn new(text: &'static str) -> Self {
        let rows: Vec<_> = [
            ("person", "Mme Zarvil"),
            ("city", "Brumanges"),
            ("employee_id", "4521"),
            ("date", "4 mai 2020"),
        ]
        .iter()
        .filter_map(|&(label, value)| {
            let at = text.find(value)?;
            let end = at + value.len();
            let chars = [text[..at].chars().count(), text[..end].chars().count()];
            Some(json!({"label":label,"score":0.96,"utf8":[at,end],"chars":chars}))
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
        let base = inspect_names(text.as_bytes(), &report, &[]).unwrap();
        Self {
            text,
            session,
            report,
            base,
        }
    }

    fn span(&self, value: &str) -> ByteSpan {
        let start = self.text.find(value).unwrap();
        ByteSpan {
            start,
            end: start + value.len(),
        }
    }

    /// Hides each passage in turn; exports and restores the result.
    fn hide(&self, chosen: &[&str]) -> Result<Outcome, &'static str> {
        let input = self.text.as_bytes();
        let decisions: Vec<_> = chosen
            .iter()
            .map(|value| Decision {
                revision: self.base.revision,
                name: NameDecision::HidePassage {
                    span: self.span(value),
                },
            })
            .collect();
        let code = |error: anonym_core::txt::TxtError| error.code();
        let plan = inspect_names(input, &self.report, &decisions).map_err(code)?;
        let (standard, _) = inspect_standard_review(&self.session, input, &self.report, &decisions)
            .map_err(code)?;
        let questions: Vec<_> = standard
            .identifier_reviews()
            .iter()
            .map(|d| d.span())
            .collect();
        let answers = vec![ReviewDecision::Substitute; questions.len()];
        let ready = prepare_export(&self.session, input, &self.report, &decisions, &answers)
            .map_err(code)?;
        let result = TxtSession::with_seed([42; 32])
            .rewrite(input, ready)
            .map_err(code)?;
        let output = String::from_utf8(result.bytes.clone()).unwrap();
        assert_eq!(result.restore(&output).plain_text, self.text);
        Ok(Outcome {
            plan,
            questions,
            output,
        })
    }

    fn masked<'a>(&'a self, outcome: &Outcome) -> Vec<&'a str> {
        outcome
            .plan
            .masked
            .iter()
            .map(|s| &self.text[s.start..s.end])
            .collect()
    }
}

#[test]
fn a_passage_is_hidden_wherever_it_is_written_the_same() {
    let run = Run::new(TEXT);
    // Over several words, across a line break, never inside another word, and
    // case counted.
    for (chosen, masked) in [
        (
            "porte bleue du fond",
            &["porte bleue du fond", "porte bleue du\r\nfond"][..],
        ),
        // Every writing, however it is capitalized.
        (
            "porte bleue",
            &["porte bleue", "porte bleue", "Porte Bleue"],
        ),
        // A selection cutting words takes them whole.
        ("orte bleu", &["porte bleue", "porte bleue", "Porte Bleue"]),
        ("fond\r\nle soir 🌙 avec", &["fond\r\nle soir 🌙 avec"]),
        ("chien Pollux. Appeler", &["chien Pollux. Appeler"]),
        // A compound is one word.
        ("Anne", &["Anne-Sophie"]),
    ] {
        let outcome = run
            .hide(&[chosen])
            .unwrap_or_else(|e| panic!("{chosen}: {e}"));
        assert_eq!(run.masked(&outcome), masked, "{chosen}");
        // What only holds the words inside another one stays.
        assert!(outcome.output.contains("Sporte bleue"));
        let rest = outcome.output.replace("Sporte bleue", "");
        for passage in masked {
            assert!(!rest.contains(passage), "{}", outcome.output);
        }
    }
}

#[test]
fn a_passage_absorbs_whole_the_replacements_it_touches() {
    let run = Run::new(TEXT);
    // A name, for this writing only: the other one keeps its pseudonym.
    let outcome = run.hide(&["Zarvil passe"]).unwrap();
    assert_eq!(run.masked(&outcome), ["Zarvil passe"]);
    assert_eq!(
        outcome
            .plan
            .keys
            .iter()
            .filter(|k| k.key == "zarvil")
            .count(),
        1
    );
    assert!(!outcome.output.contains("Zarvil"));

    // A rule identifier cut in two is taken whole.
    let outcome = run.hide(&["avec son chien Pollux. Appeler le 06"]).unwrap();
    assert_eq!(
        run.masked(&outcome),
        ["avec son chien Pollux. Appeler le 06 12 34 56 78"]
    );

    // A place, a question and a date left in clear by its certificate.
    let asked = run.hide(&["porte"]).unwrap().questions.len();
    let outcome = run
        .hide(&["habite à Brumanges. Dossier 4521 ouvert le 4 mai 2020"])
        .unwrap();
    assert!(outcome.questions.len() < asked || asked == 0);
    for gone in ["Brumanges", "4521", "4 mai 2020"] {
        assert!(!outcome.output.contains(gone), "{}", outcome.output);
    }
    assert!(outcome.plan.values.is_empty());

    // Every writing of a name: it has no pseudonym left to list.
    let outcome = run.hide(&["Zarvil passe", "M. Zarvil rit"]).unwrap();
    assert!(outcome.plan.keys.iter().all(|k| k.key != "zarvil"));

    // A later passage absorbs an earlier one.
    let outcome = run.hide(&["porte bleue", "bleue du fond"]).unwrap();
    assert_eq!(
        run.masked(&outcome),
        [
            "porte bleue du fond",
            "porte bleue du\r\nfond",
            "Porte Bleue"
        ]
    );
}

#[test]
fn what_hides_nothing_more_is_refused_and_undo_is_exact() {
    let run = Run::new(TEXT);
    for chosen in [
        " ",
        ". ",
        " 🌙 ",
        "🌙",
        // Already replaced, entirely or in part of a word.
        "Zarvil",
        "Zarv",
        "06 12 34 56 78",
        "34 56",
        "Brumanges",
    ] {
        assert_eq!(
            run.hide(&[chosen]).err(),
            Some("invalid_span"),
            "{chosen:?}"
        );
    }
    assert_eq!(
        run.hide(&["porte bleue", "porte bleue"]).err(),
        Some("invalid_span")
    );
    let before = run.hide(&[]).unwrap().output;
    run.hide(&["porte bleue"]).unwrap();
    assert_eq!(run.hide(&[]).unwrap().output, before);
}
