#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! Saying that an already replaced word is something else, on invented text.
//! The first test records what the earlier actions give when combined: it is
//! the reason `Recategorize` exists.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, Category, DetectionReport, ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, NamePlan, Recategory, inspect_names,
            inspect_standard_review, prepare_export,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

use Recategory::{Organization, Person, Place};

#[derive(Clone, Copy, Debug)]
enum Choice {
    Reject(&'static str),
    Keep(&'static str),
    Place(&'static str),
    Organization(&'static str),
    Add(&'static str),
    Say(&'static str, Recategory),
}

struct Run {
    text: &'static str,
    session: TxtSession,
    report: DetectionReport,
    base: NamePlan,
}

struct Outcome {
    plan: NamePlan,
    standard: DetectionReport,
    output: std::result::Result<String, &'static str>,
}

impl Run {
    /// Every occurrence of each `(label, value)` is what the model saw.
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

    fn name(&self, choice: Choice) -> NameDecision {
        match choice {
            Choice::Reject(key) => NameDecision::NotAName {
                key: KeyId(self.base.keys.iter().position(|k| k.key == key).unwrap()),
            },
            Choice::Keep(value) => NameDecision::KeepValue {
                span: self.span(value),
            },
            Choice::Place(value) => NameDecision::DeclarePlace {
                span: self.span(value),
            },
            Choice::Organization(value) => NameDecision::DeclareOrganization {
                span: self.span(value),
            },
            Choice::Add(value) => NameDecision::AddName {
                span: self.span(value),
            },
            Choice::Say(value, category) => NameDecision::Recategorize {
                span: self.span(value),
                category,
            },
        }
    }

    /// The export with every open question answered protectively.
    fn apply(&self, chosen: &[NameDecision]) -> std::result::Result<Outcome, TxtError> {
        let input = self.text.as_bytes();
        let rejected = |key: usize| {
            chosen
                .iter()
                .any(|c| matches!(c, NameDecision::NotAName { key: k } if k.0 == key))
        };
        let affirmed = self
            .base
            .keys
            .iter()
            .enumerate()
            .filter(|(i, k)| k.question && !rejected(*i))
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
        let answers: Vec<_> = standard
            .identifier_reviews()
            .iter()
            .map(|item| match item.category() {
                Category::Person | Category::Organization => ReviewDecision::Mask,
                _ => ReviewDecision::Substitute,
            })
            .collect();
        let mut session = TxtSession::with_seed([42; 32]);
        let output = prepare_export(&self.session, input, &self.report, &decisions, &answers)
            .and_then(|ready| session.rewrite(input, ready))
            .map(|result| {
                let output = String::from_utf8(result.bytes.clone()).unwrap();
                assert_eq!(result.restore(&output).plain_text, self.text);
                output
            })
            .map_err(|error| error.code());
        Ok(Outcome {
            plan,
            standard,
            output,
        })
    }

    fn with(&self, choices: &[Choice]) -> std::result::Result<Outcome, TxtError> {
        self.apply(&choices.iter().map(|&c| self.name(c)).collect::<Vec<_>>())
    }

    /// The nature of each writing of `word`, whatever its case: `.` clear,
    /// `n` name, `p` place, `o` organization, `s` street, `q` asked, `l` other.
    fn marks(&self, result: &Outcome, word: &str) -> String {
        let word = word.to_lowercase();
        self.text
            .char_indices()
            .filter_map(|(at, _)| {
                let found = self.text.get(at..at + word.len())?;
                (found.to_lowercase() == word).then_some(ByteSpan {
                    start: at,
                    end: at + word.len(),
                })
            })
            .map(|s| {
                let hit = |o: &ByteSpan| o.start < s.end && s.start < o.end;
                if let Some(value) = result.plan.values.iter().find(|v| hit(&v.span)) {
                    match format!("{:?}", value.kind).as_str() {
                        "Organization" => 'o',
                        "Street" => 's',
                        _ => 'p',
                    }
                } else if result.plan.keys.iter().flat_map(|k| &k.parts).any(hit) {
                    'n'
                } else if result
                    .standard
                    .identifier_reviews()
                    .iter()
                    .any(|d| hit(&d.span()))
                {
                    'q'
                } else if result.standard.entities.iter().any(|d| hit(&d.span())) {
                    'l'
                } else {
                    '.'
                }
            })
            .collect()
    }

    /// Every byte the export replaces or asks about.
    fn covered(result: &Outcome) -> Vec<ByteSpan> {
        let plan = &result.plan;
        plan.keys
            .iter()
            .flat_map(|k| k.parts.iter().copied())
            .chain(plan.values.iter().map(|v| v.span))
            .chain(plan.masked.iter().copied())
            .chain(result.standard.entities.iter().map(|d| d.span()))
            .chain(
                result
                    .standard
                    .identifier_reviews()
                    .iter()
                    .map(|d| d.span()),
            )
            .collect()
    }

    /// Nothing replaced without the correction is readable with it.
    fn hides_as_much(&self, before: &Outcome, after: &Outcome) {
        let after = Self::covered(after);
        for span in Self::covered(before) {
            for (at, c) in self.text[span.start..span.end].char_indices() {
                let at = span.start + at;
                assert!(
                    !c.is_alphanumeric() || after.iter().any(|s| s.start <= at && at < s.end),
                    "byte {at} of {span:?} became readable"
                );
            }
        }
    }
}

const PERSON: &str = "Mme Zarvil signe. Zarvil confirme, puis zarvil.";
const CITY: &str = "Mme Vautel, demeurant à Brumanges, écrit. Brumanges répond. Le maire de BRUMANGES signe, brumanges aussi.";
const FIRM: &str = "La société Orvalix plaide. Orvalix conclut, ORVALIX signe, orvalix aussi.";

fn person() -> Run {
    Run::new(PERSON, &[("person", "Zarvil")])
}
fn city() -> Run {
    Run::new(CITY, &[("person", "Vautel"), ("city", "Brumanges")])
}
fn firm() -> Run {
    Run::new(FIRM, &[("organization_name", "Orvalix")])
}

#[test]
fn what_the_earlier_actions_give_when_combined() {
    use Choice::{Add, Keep, Organization, Place, Reject};
    // (run, word, choices, marks, export): `None` is a refused decision.
    type Row = (
        Run,
        &'static str,
        &'static [Choice],
        Option<(&'static str, bool)>,
    );
    let rows: [Row; 13] = [
        (person(), "zarvil", &[], Some(("nnn", true))),
        // A name keeps its word: a place cannot be declared over it.
        (person(), "zarvil", &[Place("Zarvil")], None),
        // The lowercase writing is left in clear, and exported so.
        (
            person(),
            "zarvil",
            &[Reject("zarvil"), Place("Zarvil")],
            Some(("pp.", true)),
        ),
        (
            person(),
            "zarvil",
            &[Reject("zarvil"), Organization("Zarvil")],
            Some(("ooo", true)),
        ),
        (city(), "brumanges", &[], Some(("ppp.", true))),
        // The place wins: only what it left in clear changes.
        (
            city(),
            "brumanges",
            &[Organization("Brumanges")],
            Some(("pppo", true)),
        ),
        (
            city(),
            "brumanges",
            &[Keep("Brumanges"), Organization("Brumanges")],
            Some(("...o", false)),
        ),
        (
            city(),
            "brumanges",
            &[Add("Brumanges")],
            Some(("nnnn", true)),
        ),
        (
            city(),
            "brumanges",
            &[Keep("Brumanges"), Add("Brumanges")],
            None,
        ),
        (firm(), "orvalix", &[Place("Orvalix")], Some(("ppp.", true))),
        // Keeping first leaves every writing in clear, and exports it.
        (
            firm(),
            "orvalix",
            &[Keep("Orvalix"), Place("Orvalix")],
            Some(("....", true)),
        ),
        (firm(), "orvalix", &[Add("Orvalix")], Some(("nnnn", true))),
        (firm(), "orvalix", &[Keep("Orvalix"), Add("Orvalix")], None),
    ];
    for (run, word, choices, expected) in rows {
        let got = run
            .with(choices)
            .ok()
            .map(|result| (run.marks(&result, word), result.output.is_ok()));
        let expected = expected.map(|(marks, exports)| (marks.to_owned(), exports));
        assert_eq!(got, expected, "{choices:?}");
    }
}

#[test]
fn a_recognized_word_changes_nature_in_the_six_directions() {
    let rows: [(Run, &str, &str, Recategory, &str); 6] = [
        (person(), "Zarvil", "zarvil", Place, "ppp"),
        (person(), "Zarvil", "zarvil", Organization, "ooo"),
        // The lowercase writing was clear: a place or an organization leaves
        // it so, a name replaces it too.
        (city(), "Brumanges", "brumanges", Organization, "ooo."),
        (city(), "Brumanges", "brumanges", Person, "nnnn"),
        (firm(), "Orvalix", "orvalix", Place, "ppp."),
        (firm(), "Orvalix", "orvalix", Person, "nnnn"),
    ];
    for (run, written, word, category, marks) in rows {
        let before = run.with(&[]).unwrap();
        let after = run.with(&[Choice::Say(written, category)]).unwrap();
        assert_eq!(run.marks(&after, word), marks, "{written} {category:?}");
        run.hides_as_much(&before, &after);
        let output = after.output.unwrap();
        assert!(!output.contains(written), "{output}");
    }
}

/// Accents, a hyphen elsewhere, a street, a firm name around the word, a
/// variant sharing its pseudonym, a question and a common word.
const DOSSIER: &str = "Mme Tervane signe. TERVANE confirme, puis tervane. Mme Lœtitia Vœrman et Lœtitia Voerman viennent.\r\n\
Au 8 rue Tervane, 99410 Valmorin. La société Tervane Conseil écrit.\r\n\
Mme Rose signe. La rose fane. Rose revient à Brumanges le 4 mai 2020.\r\n\
Mme Anne-Sophie Vautel relit. Anne confirme. Les Toits Orvalix, société à Saint-Brumanges-sur-Orve.";

fn dossier() -> Run {
    Run::new(
        DOSSIER,
        &[
            ("person", "Mme Tervane"),
            ("person", "Lœtitia Vœrman"),
            ("person", "Lœtitia Voerman"),
            ("person", "Mme Rose"),
            ("person", "Anne-Sophie Vautel"),
            ("person", "Anne"),
            ("organization_name", "Les Toits Orvalix"),
            ("city", "Brumanges"),
            ("city", "Saint-Brumanges-sur-Orve"),
        ],
    )
}

#[test]
fn every_correction_offered_is_accepted_exports_and_hides_as_much() {
    let run = dossier();
    let before = run.with(&[]).unwrap();
    assert!(before.output.is_ok());
    let offered: Vec<(ByteSpan, Recategory)> = before
        .plan
        .keys
        .iter()
        .flat_map(|k| k.corrections.iter().map(|&to| (k.parts[0], to)))
        .chain(
            before
                .plan
                .value_corrections
                .iter()
                .flat_map(|(&span, offers)| offers.iter().map(move |&to| (span, to))),
        )
        .collect();
    assert!(offered.len() > 10, "{offered:?}");
    for (span, category) in offered {
        let written = &DOSSIER[span.start..span.end];
        let after = run
            .apply(&[NameDecision::Recategorize { span, category }])
            .unwrap_or_else(|error| panic!("{written} {category:?}: {}", error.code()));
        run.hides_as_much(&before, &after);
        assert!(
            after.output.is_ok(),
            "{written} {category:?}: {:?}",
            after.output
        );
    }
}

#[test]
fn a_family_of_spellings_moves_together_and_leaves_its_neighbours() {
    let run = dossier();
    let after = run.with(&[Choice::Say("Vœrman", Place)]).unwrap();
    assert_eq!(run.marks(&after, "Vœrman"), "p");
    assert_eq!(run.marks(&after, "Voerman"), "p");
    assert!(run.marks(&after, "Lœtitia").chars().all(|c| c == 'n'));

    // The street holding the word stays a street; the firm name around it
    // keeps its own words.
    let after = run.with(&[Choice::Say("Tervane", Organization)]).unwrap();
    assert_eq!(run.marks(&after, "Tervane"), "oooso");
    assert!(after.plan.keys.iter().all(|k| k.key != "tervane"));
}

/// Each passage of the review, whatever it is: a name, a value, a question, a
/// rule row, a possible miss or plain words.
const PASSAGES: &[&str] = &[
    "Tervane",
    "Lœtitia",
    "Vœrman",
    "Anne",
    "Anne-Sophie",
    "Rose",
    "Vautel",
    "8 rue Tervane",
    "99410",
    "Valmorin",
    "Tervane Conseil",
    "Les Toits Orvalix",
    "Orvalix",
    "Brumanges",
    "Saint-Brumanges-sur-Orve",
    "4 mai 2020",
    "signe",
    "relit",
];

const THREE: [Recategory; 3] = [Person, Place, Organization];

/// Split like the words below: each part takes one passage in eight.
fn any_passage_takes_any_category(part: usize) {
    let run = dossier();
    let before = run.with(&[]).unwrap();
    for written in PASSAGES.iter().skip(part).step_by(PARTS) {
        let span = run.span(written);
        let say = |category| NameDecision::Recategorize { span, category };
        let single = THREE.map(|category| {
            run.apply(&[say(category)])
                .unwrap_or_else(|error| panic!("{written} {category:?}: {}", error.code()))
        });
        for (first, alone) in THREE.into_iter().zip(&single) {
            run.hides_as_much(&before, alone);
            let output = alone.output.as_ref().expect(written);
            assert!(
                !output.contains(&format!(" {written} ")),
                "{written}: {output}"
            );
            for (second, only) in THREE.into_iter().zip(&single) {
                let both = run
                    .apply(&[say(first), say(second)])
                    .unwrap_or_else(|error| {
                        panic!("{written} {first:?} {second:?}: {}", error.code())
                    });
                assert_eq!(both.output, only.output, "{written} {first:?} {second:?}");
            }
        }
    }
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_0() {
    any_passage_takes_any_category(0);
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_1() {
    any_passage_takes_any_category(1);
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_2() {
    any_passage_takes_any_category(2);
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_3() {
    any_passage_takes_any_category(3);
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_4() {
    any_passage_takes_any_category(4);
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_5() {
    any_passage_takes_any_category(5);
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_6() {
    any_passage_takes_any_category(6);
}

#[test]
fn any_passage_takes_any_category_and_a_later_choice_replaces_the_earlier_7() {
    any_passage_takes_any_category(7);
}

#[test]
fn a_correction_of_nothing_is_refused_and_a_kept_name_is_hidden() {
    let run = dossier();
    let refused = |choices: &[Choice]| run.with(choices).err().map(|error| error.code());
    assert_eq!(refused(&[Choice::Say(". ", Place)]), Some("invalid_span"));
    let person = person();
    for category in THREE {
        let kept = person
            .with(&[Choice::Reject("zarvil"), Choice::Say("Zarvil", category)])
            .unwrap();
        let output = kept.output.unwrap();
        assert!(!output.contains("Zarvil"), "{category:?}: {output}");
    }
}

/// The chosen category covers every writing, and the names beside it stay.
#[test]
fn a_compound_holding_another_name_is_hidden_whole_under_the_choice() {
    let run = dossier();
    let after = run.with(&[Choice::Say("Anne", Organization)]).unwrap();
    assert_eq!(run.marks(&after, "Anne-Sophie"), "o");
    assert!(run.marks(&after, "Vautel").chars().all(|c| c == 'n'));
    assert!(!after.output.unwrap().contains("Anne"));
}

#[test]
fn a_question_answered_by_a_correction_no_longer_blocks_and_undo_is_exact() {
    let run = Run::new("Rose signe le bail. Rose revient.", &[("person", "Rose")]);
    assert!(run.base.keys[0].question);
    let span = run.span("Rose");
    let decisions = [Decision {
        revision: run.base.revision,
        name: NameDecision::Recategorize {
            span,
            category: Organization,
        },
    }];
    let input = run.text.as_bytes();
    prepare_export(&run.session, input, &run.report, &decisions, &[]).unwrap();

    // Without the correction, the plan is the one inspected first.
    let run = dossier();
    let first = run.with(&[]).unwrap();
    run.with(&[Choice::Say("Tervane", Place)]).unwrap();
    let again = run.with(&[]).unwrap();
    assert_eq!(first.output, again.output);
}

/// Every output which could be made before any passage could be corrected,
/// frozen on the code of then: no choice, and each correction offered.
const FROZEN: &str = "351f27248263f165c8395fd5a1973828c7f85d963a0d4ec07abc4b5b10ec0b4a";

#[test]
fn what_could_be_made_before_is_made_byte_for_byte() {
    let mut digest = Sha256::new();
    for run in [dossier(), person(), city(), firm()] {
        let before = run.with(&[]).unwrap();
        digest.update(before.output.as_ref().unwrap());
        let plan = &before.plan;
        let offered = plan
            .keys
            .iter()
            .flat_map(|k| k.corrections.iter().map(|&to| (k.parts[0], to)))
            .chain(
                plan.value_corrections
                    .iter()
                    .flat_map(|(&span, offers)| offers.iter().map(move |&to| (span, to))),
            );
        for (span, category) in offered {
            let after = run
                .apply(&[NameDecision::Recategorize { span, category }])
                .unwrap();
            digest.update(after.output.unwrap());
        }
    }
    assert_eq!(format!("{:x}", digest.finalize()), FROZEN);
}

/// Every shape a value can take beside the words of the dossier.
const SHAPES: &str = "Mme Tervane appelle le 06 12 34 56 78 ou écrit à tervane@example.test.\n\
Dossier 24/1234 du 4 mai 2020, rappelé le 04/05/2020. IBAN FR76 3000 6000 0112 3456 7890 189.\n\
La société Orvalix, 8 rue des Aulnes, 99410 Valmorin, attend. Code ZX-7741.";

const VALUES: &[&str] = &[
    "Tervane",
    "06 12 34 56 78",
    "tervane@example.test",
    "24/1234",
    "4 mai 2020",
    "04/05/2020",
    "FR76 3000 6000 0112 3456 7890 189",
    "Orvalix",
    "8 rue des Aulnes",
    "99410",
    "Valmorin",
    "ZX-7741",
    "attend",
];

fn shapes() -> Run {
    Run::new(
        SHAPES,
        &[
            ("person", "Mme Tervane"),
            ("phone_number", "06 12 34 56 78"),
            ("organization_name", "Orvalix"),
            ("city", "Valmorin"),
        ],
    )
}

/// The export restores exactly: `apply` checks it for each one.
#[test]
fn every_shape_takes_every_category_and_restores_exactly() {
    let run = shapes();
    let before = run.with(&[]).unwrap();
    for written in VALUES {
        let span = run.span(written);
        for category in Recategory::ALL {
            let after = run
                .apply(&[NameDecision::Recategorize { span, category }])
                .unwrap_or_else(|error| panic!("{written} {category:?}: {}", error.code()));
            run.hides_as_much(&before, &after);
            let output = after
                .output
                .as_ref()
                .unwrap_or_else(|error| panic!("{written} {category:?}: {error}"));
            assert!(
                !output.contains(written),
                "{written} {category:?}: {output}"
            );
        }
    }
}

#[test]
fn a_category_the_writing_cannot_be_gets_a_neutral_label_and_keeps_the_category() {
    let run = shapes();
    let said = |written: &str, category| {
        let span = run.span(written);
        let after = run
            .apply(&[NameDecision::Recategorize { span, category }])
            .unwrap();
        (after.plan.chosen.clone(), after.output.unwrap())
    };
    let (chosen, output) = said("attend", Recategory::Phone);
    assert_eq!(chosen, [(run.span("attend"), Recategory::Phone)]);
    assert!(output.contains("DONNEE-PROTEGEE-"), "{output}");
    assert!(!output.contains("attend"), "{output}");
    // Each shape which suits its category is written as one.
    for (written, category, sign) in [
        (
            "tervane@example.test",
            Recategory::Email,
            "@courrier.invalid",
        ),
        ("attend", Recategory::Email, "DONNEE-PROTEGEE-"),
        ("ZX-7741", Recategory::Reference, "ZX-"),
        ("ZX-7741", Recategory::Other, "DONNEE-PROTEGEE-"),
    ] {
        let (_, output) = said(written, category);
        assert!(output.contains(sign), "{written} {category:?}: {output}");
    }
}

#[test]
fn a_later_category_replaces_the_earlier_among_the_ten() {
    let run = shapes();
    for written in ["4 mai 2020", "06 12 34 56 78", "Valmorin"] {
        let span = run.span(written);
        let say = |category| NameDecision::Recategorize { span, category };
        let single = Recategory::ALL.map(|category| run.apply(&[say(category)]).unwrap().output);
        for first in Recategory::ALL {
            for (second, only) in Recategory::ALL.into_iter().zip(&single) {
                let both = run
                    .apply(&[say(first), say(second)])
                    .unwrap_or_else(|error| {
                        panic!("{written} {first:?} {second:?}: {}", error.code())
                    });
                assert_eq!(&both.output, only, "{written} {first:?} {second:?}");
            }
        }
    }
}

/// Words which are pieces of the neutral label, and a sigle of one letter.
fn pieces() -> Run {
    Run::new(
        "M. Hugo Zarvil, né le 4 mai 2020, et Mme Odile Quorlan, née Tessandier, signent.\n\
Donn Kerjan tège le mur, près du proté secret de la rue Valmorin.\n\
M Armand Valreval atteste en gée pour M. Zarvil.\n",
        &[
            ("person", "Hugo Zarvil"),
            ("person", "Odile Quorlan"),
            ("person", "Donn Kerjan"),
            ("date_of_birth", "4 mai 2020"),
        ],
    )
}

/// The words as they are cut at spaces, then without their punctuation.
fn every_word(text: &str) -> std::collections::BTreeSet<(usize, usize)> {
    let at = |word: &str| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        (start, start + word.len())
    };
    text.split_whitespace()
        .flat_map(|word| [word, word.trim_matches(|c: char| !c.is_alphanumeric())])
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .map(at)
        .collect()
}

const PARTS: usize = 8;

/// A choice on any word of a document exports and restores: no label and no
/// fictitious sigle runs out.
/// Split so that the parts run side by side: each takes one word in eight.
fn every_word_takes_every_category(part: usize) {
    let mut refused = Vec::new();
    for (at, run) in [shapes(), pieces()].into_iter().enumerate() {
        let before = run.with(&[]).unwrap();
        for (start, end) in every_word(run.text).into_iter().skip(part).step_by(PARTS) {
            let span = ByteSpan { start, end };
            let word = &run.text[start..end];
            for category in Recategory::ALL {
                let name = NameDecision::Recategorize { span, category };
                match run.apply(&[name]).map(|after| after.output) {
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => refused.push(format!("{at} {word:?} {category:?}: {error}")),
                    Err(error) => {
                        refused.push(format!("{at} {word:?} {category:?}: {}", error.code()))
                    }
                }
            }
            // Only a word which is still read can be hidden.
            let met = |other: ByteSpan| other.start < end && start < other.end;
            let read = !before.plan.values.iter().any(|v| met(v.span))
                && !before
                    .plan
                    .keys
                    .iter()
                    .flat_map(|k| &k.parts)
                    .any(|&p| met(p))
                && !before.standard.entities.iter().any(|d| met(d.span()));
            match run
                .apply(&[NameDecision::HidePassage { span }])
                .map(|after| after.output)
            {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => refused.push(format!("{at} {word:?} hidden: {error}")),
                Err(TxtError::InvalidSpan) if !read => {}
                Err(error) => refused.push(format!("{at} {word:?} hidden: {}", error.code())),
            }
        }
    }
    assert!(
        refused.is_empty(),
        "{}: {:#?}",
        refused.len(),
        &refused[..refused.len().min(40)]
    );
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_0() {
    every_word_takes_every_category(0);
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_1() {
    every_word_takes_every_category(1);
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_2() {
    every_word_takes_every_category(2);
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_3() {
    every_word_takes_every_category(3);
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_4() {
    every_word_takes_every_category(4);
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_5() {
    every_word_takes_every_category(5);
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_6() {
    every_word_takes_every_category(6);
}

#[test]
fn every_word_takes_every_category_and_can_be_hidden_7() {
    every_word_takes_every_category(7);
}

/// The other label is one more replacement: a reopened session reads it, plain
/// or escaped by a Markdown answer.
#[test]
fn a_word_of_the_label_takes_another_which_is_read_back() {
    let run = pieces();
    let decisions = [Decision {
        revision: run.base.revision,
        name: NameDecision::Recategorize {
            span: run.span("né"),
            category: Recategory::Other,
        },
    }];
    let input = run.text.as_bytes();
    let (standard, _) =
        inspect_standard_review(&run.session, input, &run.report, &decisions).unwrap();
    let answers = vec![ReviewDecision::Substitute; standard.identifier_reviews().len()];
    let mut session = TxtSession::with_seed([42; 32]);
    let result = prepare_export(&run.session, input, &run.report, &decisions, &answers)
        .and_then(|ready| session.rewrite(input, ready))
        .unwrap();
    let output = String::from_utf8(result.bytes.clone()).unwrap();
    assert!(output.contains("SECRET-"), "{output}");
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(&output).plain_text, run.text);
    assert_eq!(
        reopened
            .restore_markdown(&output.replace('-', r"\-"))
            .plain_text,
        run.text
    );
}
