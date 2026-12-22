//! Fictitious documents for the name dictionary bench. Every name below is
//! invented. The captures imitate a detector with deliberate omissions.
#![cfg(all(
    any(feature = "lexical-temporal-hybrid", feature = "nominal-dictionary"),
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

#[path = "../examples/names_bench/arm.rs"]
mod arm;
#[path = "../examples/names_bench/metric.rs"]
mod metric;

use anonym_core::txt::ByteSpan;
use metric::{Edit, Exported, Gold};
use sha2::{Digest, Sha256};

/// `(label, surface, n)`: the detector reports the n-th occurrence only.
type Seen = (&'static str, &'static str, usize);

struct Fixture {
    name: &'static str,
    text: &'static str,
    gold: &'static str,
    seen: &'static [Seen],
}

const FIXTURES: &[Fixture] = &[
    Fixture {
        name: "mislabelled_email",
        text: "M. Varnel signe.\nJoindre Varnel bureau pour suite.\n",
        gold: "Varnel\n",
        seen: &[("person", "Varnel", 0), ("email", "Varnel bureau", 0)],
    },
    Fixture {
        name: "shared_surname_and_given_name",
        text: "Mme Pauline Varnel assigne M. Bertrand Varnel.\r\n\
               Pauline Oddrel témoigne. Varnel conteste et Pauline confirme.\r\n",
        gold: "Pauline Varnel\nBertrand Varnel\nPauline Oddrel\n",
        seen: &[
            ("person", "Pauline Varnel", 0),
            ("person", "Bertrand Varnel", 0),
            ("first_name", "Pauline", 1),
            ("last_name", "Oddrel", 0),
        ],
    },
    Fixture {
        name: "upper_case_and_titles",
        text: "Monsieur VARNEL est appelant. Monsieur Varnel conteste.\n\
               Maître Julien TESSAND plaide pour M. Varnel. Me Tessand conclut.\n",
        gold: "Varnel\nJulien Tessand\n",
        seen: &[
            ("last_name", "VARNEL", 0),
            ("person", "Julien TESSAND", 0),
            ("last_name", "Tessand", 0),
        ],
    },
    Fixture {
        name: "particles",
        text: "Mme Anne de Kervalen et M. Paul Le Brisec signent.\n\
               Mme de Kervalen conteste. Le Brisec répond. Le juge du siège statue.\n",
        gold: "Anne de Kervalen\nPaul Le Brisec\n",
        seen: &[
            ("person", "Anne de Kervalen", 0),
            ("person", "Paul Le Brisec", 0),
        ],
    },
    Fixture {
        name: "compound_and_elision",
        text: "M. Jean-Marc Daubrel et Hervé Tessand comparaissent.\n\
               L'avocat d'Hervé répond à Jean-Marc. L'épouse d'Hervé Tessand signe.\n",
        gold: "Jean-Marc Daubrel\nHervé Tessand\n",
        seen: &[
            ("person", "Jean-Marc Daubrel", 0),
            ("person", "Hervé Tessand", 0),
        ],
    },
    Fixture {
        name: "common_word_homograph",
        text: "Mme Rose Delvaine porte une robe rose.\n\
               Rose confirme. La couleur rose figure au dossier.\n",
        gold: "Rose Delvaine\n",
        seen: &[("person", "Rose Delvaine", 0)],
    },
    Fixture {
        name: "adjacent_unknown_word",
        text: "Pauline Xyzor a signé. Ensuite Pauline confirme.\n",
        gold: "Pauline Xyzor\n",
        seen: &[("first_name", "Pauline", 0)],
    },
    Fixture {
        name: "independent_protections",
        text: "M. Paul Varnel réclame paiement.\n\
               IBAN : FR76 3000 6000 0112 3456 7890 189\n\
               Courriel : paul.varnel@example.test\n\
               Paul Varnel signe.\n",
        gold: "Paul Varnel\n",
        seen: &[("person", "Paul Varnel", 0)],
    },
    Fixture {
        name: "accents_and_false_positives",
        text: "Mme Hélène Oddrel saisit la Cour. Helene Oddrel précise.\n\
               Le Conseil vise la Pièce n° 3. Son père et Monsieur sont absents.\n",
        gold: "Hélène Oddrel\nHelene Oddrel\n",
        seen: &[
            ("person", "Hélène Oddrel", 0),
            ("person", "Helene Oddrel", 0),
            ("person", "père", 0),
            ("last_name", "Cour", 0),
        ],
    },
];

fn capture(fixture: &Fixture) -> Vec<u8> {
    let source = fixture.text;
    let rows: Vec<_> = fixture
        .seen
        .iter()
        .map(|&(label, surface, n)| {
            let (start, _) = source
                .match_indices(surface)
                .nth(n)
                .expect("fixture surface");
            let end = start + surface.len();
            serde_json::json!({
                "label": label, "score": 0.96, "utf8": [start, end],
                "chars": [source[..start].chars().count(), source[..end].chars().count()],
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(source.as_bytes())),
        "complete": true, "window_count": 1,
        "decoded_unique_rows": rows.len(), "rows": rows,
    }))
    .unwrap()
}

#[cfg(feature = "lexical-components-v1")]
#[test]
fn current_cp4_arm_is_measurable_on_every_fixture() {
    let mut all = Vec::new();
    for fixture in FIXTURES {
        let gold = Gold::parse(fixture.gold);
        let (report, _) =
            arm::cp4(fixture.text.as_bytes(), &capture(fixture), &gold).expect(fixture.name);
        assert!(report.metrics.gold_capitalized_occurrences > 0, "{}", fixture.name);
        assert_ne!(report.restore_exact, Some(false), "{}", fixture.name);
        all.push(serde_json::json!({ "fixture": fixture.name, "report": report }));
    }
    println!("{}", serde_json::to_string(&all).unwrap());
}

/// Acceptance criteria of the plan, on every fixture.
#[cfg(feature = "nominal-dictionary")]
#[test]
fn names_arm_meets_the_criteria_on_every_fixture() {
    let mut all = Vec::new();
    for fixture in FIXTURES {
        let gold = Gold::parse(fixture.gold);
        let (report, _) =
            arm::names(fixture.text.as_bytes(), &capture(fixture), &gold, None).expect(fixture.name);
        all.push(serde_json::json!({ "fixture": fixture.name, "report": report }));
    }
    println!("{}", serde_json::to_string(&all).unwrap());
    for row in &all {
        let (name, report) = (&row["fixture"], &row["report"]);
        for (criterion, expected) in [
            ("export_ok", true.into()),
            ("restore_exact", true.into()),
            ("recall", serde_json::json!(1.0)),
            ("residual_in_output", 0.into()),
            ("inconsistent_components", 0.into()),
            ("shared_surname_violations", 0.into()),
            ("civil_titles_replaced", 0.into()),
            ("gold_silently_clear_after_export", 0.into()),
            ("protections_changed", 0.into()),
            ("admitted_keys_that_are_civil_titles", 0.into()),
            ("gold_variants_unattached", 0.into()),
        ] as [(&str, serde_json::Value); 11]
        {
            assert_eq!(report[criterion], expected, "{name} {criterion}");
        }
        assert!(report["fp_keys"].as_u64().unwrap() <= 3, "{name}");
        assert!(report["questions_nominal"].as_u64().unwrap() <= 10, "{name}");
    }
}

#[cfg(feature = "nominal-dictionary")]
#[test]
fn replaced_words_outside_the_reference_are_numbered_with_their_motive() {
    let fixture = &Fixture {
        name: "off_list",
        text: "M. Qorvex signe. Mme Zentil paie, puis Qorvex.",
        gold: "",
        seen: &[],
    };
    let gold = Gold::parse(fixture.gold);
    let (_, detail) =
        arm::names(fixture.text.as_bytes(), &capture(fixture), &gold, None).expect("synthetic export");
    let rows: Vec<_> = detail
        .off_list
        .iter()
        .map(|r| (r.number, r.key.as_str(), r.occurrences, r.contexts.len()))
        .collect();
    assert_eq!(rows, [(1, "qorvex", 2, 2), (2, "zentil", 1, 1)]);
    assert_eq!(detail.off_list[0].admission, ["civil_title"]);
}

#[cfg(feature = "nominal-dictionary")]
#[test]
fn a_lost_or_new_protection_is_counted() {
    use anonym_core::{
        nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
        txt::{Category, TxtSession},
    };
    let fixture = FIXTURES
        .iter()
        .find(|f| f.name == "independent_protections")
        .unwrap();
    let session = TxtSession::with_seed([1; 32]);
    let report =
        replay_c11_hybrid_before_s2(fixture.text.as_bytes(), &capture(fixture), &session, &[])
            .unwrap();
    let mut weaker = report.clone();
    let at = weaker
        .entities
        .iter()
        .position(|d| d.category() == Category::Email)
        .expect("a rule detection");
    let lost = weaker.entities.remove(at).span();
    assert_eq!(arm::compare_protections(&report, &report, &[]), (0, 0));
    assert_eq!(arm::compare_protections(&report, &weaker, &[]), (1, 0));
    assert_eq!(arm::compare_protections(&weaker, &report, &[]), (1, 0));
    // Only a declared split explains a missing range.
    assert_eq!(arm::compare_protections(&report, &weaker, &[lost]), (0, 1));
}

fn edit(source: &str, from: &str, output: &str, to: &str, n: usize) -> Edit {
    let at = |text: &str, value: &str| {
        let (start, _) = text.match_indices(value).nth(n).expect("edit surface");
        ByteSpan {
            start,
            end: start + value.len(),
        }
    };
    Edit {
        source: at(source, from),
        output: at(output, to),
    }
}

/// Counters are pinned by hand, independently from any engine.
#[test]
fn metric_counts_misses_splits_titles_and_false_positives() {
    let gold = Gold::parse("Anne de Kervalen\nPaul Kervalen\n");
    let source = "Me Anne de Kervalen, KERVALEN, Paul à la Cour. de Anne";
    let output = "Qa Lise de Morin, DURAND, Paul à la Zed. de Anne";
    let edits = [
        edit(source, "Me Anne", output, "Qa Lise", 0),
        edit(source, "Kervalen", output, "Morin", 0),
        edit(source, "KERVALEN", output, "DURAND", 0),
        edit(source, "Cour", output, "Zed", 0),
    ];
    let person: Vec<_> = edits.iter().map(|e| e.source).collect();
    let (m, _) = metric::measure(
        source,
        &gold,
        Some(Exported {
            output,
            edits: &edits,
        }),
        &person,
        &[],
    );
    // "de" is never a component; the last "Anne" and "Paul" stay in clear.
    assert_eq!(m.gold_components, 3);
    assert_eq!(m.gold_capitalized_occurrences, 5);
    assert_eq!(m.replaced, Some(3));
    assert_eq!(m.residual_in_output, Some(2));
    assert_eq!(m.inconsistent_components, Some(1));
    assert_eq!(m.shared_surname_violations, Some(1));
    assert_eq!(m.civil_titles_replaced, Some(1));
    assert_eq!(m.fp_keys, Some(1));
    // A missed occurrence which was asked about is not silent.
    let asked = [ByteSpan {
        start: source.len() - 4,
        end: source.len(),
    }];
    let silent = |pending| metric::silently_clear_after_export(source, &gold, &edits, pending);
    assert_eq!((silent(&[]), silent(&asked)), (2, 1));
}

#[test]
fn metric_claims_nothing_without_an_export() {
    let gold = Gold::parse("Paul Varnel\n");
    let (m, _) = metric::measure("Paul Varnel", &gold, None, &[], &[]);
    assert_eq!(m.gold_capitalized_occurrences, 2);
    assert_eq!((m.replaced, m.recall, m.residual_in_output), (None, None, None));
}

#[test]
fn spellings_of_a_reference_word_are_recognized() {
    for (a, b) in [
        ("varnel", "varnell"),
        ("varnel", "varnl"),
        ("varnel", "varnex"),
        ("schœnberg", "schoenberg"),
        ("hervé", "herve"),
    ] {
        assert!(metric::spelling_variant(a, b), "{a} {b}");
        assert!(metric::spelling_variant(b, a), "{b} {a}");
    }
    for (a, b) in [("varnel", "varnelle"), ("varnel", "vranel"), ("varnel", "arnelx")] {
        assert!(!metric::spelling_variant(a, b), "{a} {b}");
    }
}
