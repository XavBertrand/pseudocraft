#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! Leaving a sensitive value in clear once it is confirmed, on invented text.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, DetectionReport, ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, NamePlan, Recategory, inspect_names,
            inspect_standard_review, prepare_export,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

const TEXT: &str = "M. Hugo Zarvil appelle le 06 12 34 56 78 puis le 06 98 76 54 32.\n\
Écrire à contact@example.test. IBAN FR76 3000 6000 0112 3456 7890 189.\n\
Badge : Zarvil 7348. Rappel au 06 12 34 56 78, 8 rue des Aulnes, 99410 Valmorin.\n";

const SEEN: &[(&str, &str)] = &[
    ("person", "Hugo Zarvil"),
    ("phone_number", "06 12 34 56 78"),
    ("phone_number", "06 98 76 54 32"),
    ("email", "contact@example.test"),
    ("employee_id", "Zarvil 7348"),
    ("city", "Valmorin"),
];

struct Run {
    text: &'static str,
    session: TxtSession,
    report: DetectionReport,
    base: NamePlan,
}

impl Run {
    fn new(text: &'static str, seen: &[(&str, &str)]) -> Self {
        let mut rows: Vec<_> = seen
            .iter()
            .flat_map(|&(label, value)| {
                text.match_indices(value).map(move |(at, _)| {
                    let end = at + value.len();
                    let chars = [text[..at].chars().count(), text[..end].chars().count()];
                    (
                        at,
                        json!({"label":label,"score":0.96,"utf8":[at,end],"chars":chars}),
                    )
                })
            })
            .collect();
        rows.sort_by_key(|row| row.0);
        let rows: Vec<_> = rows.into_iter().map(|row| row.1).collect();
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

    fn leave(&self, value: &str) -> NameDecision {
        NameDecision::LeaveSensitive {
            span: self.span(value),
        }
    }

    /// The export under `chosen`, every question answered protectively. It
    /// restores exactly.
    fn apply(&self, chosen: &[NameDecision]) -> Result<(NamePlan, String), TxtError> {
        let input = self.text.as_bytes();
        let affirmed = self
            .base
            .keys
            .iter()
            .enumerate()
            .filter(|(_, k)| k.question)
            .map(|(i, _)| NameDecision::IsName { key: KeyId(i) });
        let decisions: Vec<Decision> = chosen
            .iter()
            .copied()
            .chain(affirmed)
            .map(|name| Decision {
                revision: self.base.revision,
                name,
            })
            .collect();
        let plan = inspect_names(input, &self.report, &decisions)?;
        let (standard, _) =
            inspect_standard_review(&self.session, input, &self.report, &decisions)?;
        let answers = vec![ReviewDecision::Substitute; standard.identifier_reviews().len()];
        let ready = prepare_export(&self.session, input, &self.report, &decisions, &answers)?;
        let mut session = TxtSession::with_seed([42; 32]);
        let result = session.rewrite(input, ready)?;
        let output = String::from_utf8(result.bytes.clone()).unwrap();
        assert_eq!(result.restore(&output).plain_text, self.text);
        Ok((plan, output))
    }
}

fn dossier() -> Run {
    Run::new(TEXT, SEEN)
}

const SENSITIVE: &[&str] = &[
    "06 12 34 56 78",
    "06 98 76 54 32",
    "contact@example.test",
    "FR76 3000 6000 0112 3456 7890 189",
];

#[test]
fn nothing_sensitive_is_visible_without_a_confirmation() {
    let (plan, output) = dossier().apply(&[]).unwrap();
    assert!(plan.confirmed.is_empty());
    for value in SENSITIVE.iter().chain(&["Zarvil", "7348"]) {
        assert!(!output.contains(value), "{value}: {output}");
    }
}

#[test]
fn a_confirmation_shows_every_writing_of_its_value_and_no_other() {
    let run = dossier();
    for value in SENSITIVE {
        let (plan, output) = run
            .apply(&[run.leave(value)])
            .unwrap_or_else(|error| panic!("{value}: {}", error.code()));
        assert_eq!(
            output.matches(value).count(),
            TEXT.matches(value).count(),
            "{value}: {output}"
        );
        assert_eq!(plan.confirmed.len(), TEXT.matches(value).count());
        for other in SENSITIVE.iter().filter(|&other| other != value) {
            assert!(!output.contains(other), "{value} shows {other}: {output}");
        }
        assert!(!output.contains("Zarvil"), "{output}");
    }
}

#[test]
fn every_value_replaced_without_a_question_can_be_left_too() {
    let run = dossier();
    for value in ["8 rue des Aulnes", "99410", "Valmorin"] {
        let (_, output) = run
            .apply(&[run.leave(value)])
            .unwrap_or_else(|error| panic!("{value}: {}", error.code()));
        assert!(output.contains(value), "{value}: {output}");
    }
}

#[test]
fn a_name_inside_what_is_left_keeps_its_own_decision() {
    let run = dossier();
    let (_, output) = run.apply(&[run.leave("7348")]).unwrap();
    assert!(output.contains("7348"), "{output}");
    assert!(!output.contains("Zarvil"), "{output}");
    // Rejecting the name is what shows it.
    let key = run
        .base
        .keys
        .iter()
        .position(|k| k.key == "zarvil")
        .unwrap();
    let rejected = NameDecision::NotAName { key: KeyId(key) };
    let (_, output) = run.apply(&[run.leave("7348"), rejected]).unwrap();
    assert!(output.contains("Zarvil 7348"), "{output}");
}

#[test]
fn a_name_or_words_in_clear_are_nothing_to_leave() {
    let run = dossier();
    for value in ["Hugo", "appelle", "."] {
        let refused = run.apply(&[run.leave(value)]).map(|r| r.1);
        assert_eq!(
            refused.err().map(|error| error.code()),
            Some("invalid_span"),
            "{value}"
        );
    }
}

#[test]
fn a_later_choice_about_the_same_passage_hides_it_again() {
    let run = dossier();
    let span = run.span("06 12 34 56 78");
    let other = NameDecision::Recategorize {
        span,
        category: Recategory::Other,
    };
    let left = run.leave("06 12 34 56 78");
    let (plan, output) = run.apply(&[left, other]).unwrap();
    assert!(plan.confirmed.is_empty());
    assert!(!output.contains("06 12 34 56 78"), "{output}");
    let (_, output) = run.apply(&[other, left]).unwrap();
    assert!(output.contains("06 12 34 56 78"), "{output}");
}

const LETTER: &str = "Mme Claire Zarvil, née le 4 mars 1981, demeurant 12 rue des Cardeurs, 99100 Brumanges, \
saisit la société Brumelle Conseil sous le dossier n° 47/00003.\r\n\
NIR 1 84 12 76 451 089 46. Carte 4539 1488 0343 6467. IBAN FR76 3000 6000 0112 3456 7890 189.\r\n\
Contact zarvil@exemple.fr, 06 12 34 56 78. Matricule : RH-48213. Passeport 19AB48213.\r\n\
Mot de passe : Azerty2026!. Elle habite à Brumanges depuis le 04/03/2019.\r\n";

fn letter() -> Run {
    Run::new(
        LETTER,
        &[
            ("person", "Claire Zarvil"),
            ("city", "Brumanges"),
            ("organization_name", "Brumelle Conseil"),
            ("employee_id", "RH-48213"),
            ("passport_number", "19AB48213"),
        ],
    )
}

/// A name inside what is left keeps its own decision: the rest is shown.
fn without_name(written: &str) -> &str {
    let rest = written.trim_start_matches("Zarvil ");
    rest.strip_prefix("zarvil").unwrap_or(rest)
}

/// Every replaced value and every question of these documents can be left in
/// clear once confirmed, and the export still restores exactly.
#[test]
fn every_information_which_is_no_name_can_be_left() {
    let mut refused = Vec::new();
    for run in [dossier(), letter()] {
        let (standard, _) =
            inspect_standard_review(&run.session, run.text.as_bytes(), &run.report, &[]).unwrap();
        let spans: std::collections::BTreeSet<(usize, usize)> = run
            .base
            .values
            .iter()
            .map(|v| v.span)
            .chain(standard.entities.iter().map(|d| d.span()))
            .chain(standard.identifier_reviews().iter().map(|d| d.span()))
            .map(|s| (s.start, s.end))
            .collect();
        assert!(spans.len() > 6, "{spans:?}");
        for (start, end) in spans {
            let written = &run.text[start..end];
            let span = ByteSpan { start, end };
            match run.apply(&[NameDecision::LeaveSensitive { span }]) {
                Ok((plan, output)) => {
                    if !plan.confirmed.contains(&span) {
                        refused.push(format!("{written:?}: not confirmed"));
                    } else if !output.contains(without_name(written)) {
                        refused.push(format!("{written:?}: {output}"));
                    }
                }
                Err(error) => refused.push(format!("{written:?}: {}", error.code())),
            }
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
}

/// The two IBAN controls, at the review and at the rewrite, give way to the
/// confirmation of that very passage.
#[test]
fn a_confirmed_account_passes_both_iban_controls() {
    for (text, written) in [
        (
            "Virement IBAN FR76 3000 6000 0112 3456 7890 189 1 250,00 € à payer.\n",
            "FR76 3000 6000 0112 3456 7890 189",
        ),
        (
            "IBAN : FR76 1234 5678 9012 3456 7890 1234\nBIC/SWIFT : ABCDEFGHIJK\n",
            "FR76 1234 5678 9012 3456 7890 1234",
        ),
    ] {
        let run = Run::new(text, &[]);
        let (_, hidden) = run.apply(&[]).unwrap();
        assert!(!hidden.contains(written), "{hidden}");
        let (plan, output) = run
            .apply(&[run.leave(written)])
            .unwrap_or_else(|error| panic!("{written}: {}", error.code()));
        assert_eq!(plan.confirmed, [run.span(written)]);
        assert_eq!(output, text);
    }
}

#[test]
fn each_value_left_says_which_confirmation_shows_it() {
    let run = Run::new(TEXT, SEEN);
    let numbers = ["06 12 34 56 78", "06 98 76 54 32"];
    let (plan, _) = run.apply(&numbers.map(|number| run.leave(number))).unwrap();
    assert_eq!(plan.confirmed.len(), 3);
    for (span, by) in plan.confirmed.iter().zip(&plan.confirmed_by) {
        let first = run.span(&TEXT[span.start..span.end]).start;
        assert_eq!(by, &[first]);
    }
}
