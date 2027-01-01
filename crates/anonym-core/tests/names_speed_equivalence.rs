#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
//! Everything a names review shows and exports, over long sequences of choices
//! with undo and redo, on invented documents. The digests were written by the
//! engine before it learnt to compute once: making it faster moves nothing.
//! `UPDATE_GOLDEN=1` rewrites them, only for a deliberate change of results.
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, DetectionReport, ReviewDecision, TxtSession,
        nominal_dictionary::{
            Decision, KeyId, NameDecision, NamePlan, NamesAnalysis, Recategory, analyze_names,
            prepare_export,
        },
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fmt::Write;

const GOLDEN: &str = "tests/fixtures/names_speed_equivalence.json";

const GIVEN: [&str; 8] = [
    "Claire", "Hugo", "Solenne", "Armand", "Odile", "Hervé", "Élise", "Rose",
];
const SURNAMES: [&str; 8] = [
    "Zarvil",
    "Kerjan",
    "Tessandier",
    "Valmorin",
    "Quorlan",
    "Tervane-Osk",
    "Vœrman",
    "Lacroix",
];
const TOWNS: [&str; 6] = [
    "Brumanges",
    "Quimper",
    "Orvalix-sur-Brême",
    "Valreval",
    "Solcastel",
    "Le Mont-Jan",
];
const FIRMS: [&str; 4] = [
    "Brumelle Conseil",
    "Orvix Habitat",
    "Zarbrel",
    "Belandier & Fils",
];

/// Sentences in every shape the policy reads: births written several ways,
/// streets, post codes, case numbers, homographs, compounds, CRLF, emojis.
fn document(seed: usize, paragraphs: usize) -> String {
    let mut text = String::new();
    for n in 0..paragraphs {
        let at = seed * 31 + n;
        let (given, other) = (GIVEN[at % 8], GIVEN[(at + 3) % 8]);
        let (name, second) = (SURNAMES[(at / 2) % 8], SURNAMES[(at + 5) % 8]);
        let (town, away) = (TOWNS[at % 6], TOWNS[(at + 2) % 6]);
        let firm = FIRMS[at % 4];
        let born = match n % 5 {
            0 => format!("né le {} mars 19{}", 1 + at % 27, 60 + at % 4),
            1 => format!("née le 0{}/04/19{}", 1 + at % 8, 70 + at % 3),
            2 => format!("né en 19{}", 50 + at % 40),
            3 => format!("née à {away} le 1er fevrier 198{}", at % 10),
            _ => "né le 3 mars 1981".to_owned(),
        };
        let _ = write!(
            text,
            "{}. Mme {given} {name}, {born}, demeurant {} rue des Cardeurs, 99{:03} {town}, saisit \
la société {firm} le {} octobre 2023 sous le dossier n° 47/{:05}.\r\n",
            n + 1,
            1 + at % 90,
            100 + at % 50,
            1 + at % 27,
            n % 7,
        );
        let _ = write!(
            text,
            "M. {other} {second} et {given}-Sophie {name} confirment : la rose du hall 🌙 est \
fanée. {name} habite à {away}, près de la rue {second}. Contact {}@exemple.fr, 06 12 34 {:02} \
{:02}. Puis Zorvany signe pour {firm} avec {} le 3/3/81.\r\n\r\n",
            name.to_lowercase(),
            n % 100,
            (n * 7) % 100,
            given.to_uppercase(),
        );
    }
    text
}

fn capture(text: &str) -> Vec<u8> {
    let labeled: Vec<(&str, String)> = GIVEN
        .iter()
        .flat_map(|g| SURNAMES.iter().map(move |s| ("person", format!("{g} {s}"))))
        .chain(TOWNS.iter().map(|t| ("city", (*t).to_owned())))
        .chain(FIRMS.iter().map(|f| ("organization_name", (*f).to_owned())))
        .chain([
            ("date_of_birth", "3 mars 1981".to_owned()),
            ("date", "3/3/81".to_owned()),
            ("employee_id", "47/00003".to_owned()),
            ("first_name", "ROSE".to_owned()),
        ])
        .collect();
    let mut found: Vec<(usize, usize, &str)> = labeled
        .iter()
        .flat_map(|(label, value)| {
            text.match_indices(value.as_str())
                .map(move |(at, _)| (at, at + value.len(), *label))
        })
        .collect();
    found.sort_unstable();
    let mut end = 0;
    found.retain(|row| {
        let free = row.0 >= end;
        if free {
            end = row.1;
        }
        free
    });
    let rows: Vec<_> = found
        .into_iter()
        .map(|(from, to, label)| {
            let chars = [text[..from].chars().count(), text[..to].chars().count()];
            json!({"label":label,"score":0.96,"utf8":[from,to],"chars":chars})
        })
        .collect();
    serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap()
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n.max(1)
    }
}

/// One more choice, drawn from what the plan shows; some are refused.
fn choice(
    text: &str,
    base: &NamePlan,
    plan: &NamePlan,
    random: &mut Random,
) -> Option<NameDecision> {
    let id = |key: &str| base.keys.iter().position(|k| k.key == key).map(KeyId);
    let key = |random: &mut Random| {
        let at = random.below(plan.keys.len());
        plan.keys.get(at).and_then(|k| id(&k.key))
    };
    let value = |random: &mut Random| {
        let at = random.below(plan.values.len());
        plan.values.get(at).map(|v| v.span)
    };
    let candidate = |random: &mut Random| {
        let at = random.below(plan.candidates.len());
        plan.candidates.get(at).map(|c| c.span)
    };
    Some(match random.below(12) {
        0 => NameDecision::IsName { key: key(random)? },
        1 => NameDecision::NotAName { key: key(random)? },
        2 => NameDecision::KeepValue {
            span: value(random)?,
        },
        3 => {
            let at = random.below(plan.kept_clear.len());
            NameDecision::ReplaceKept {
                span: plan.kept_clear.get(at)?.0,
            }
        }
        4 => NameDecision::AddName {
            span: candidate(random)?,
        },
        5 => NameDecision::DeclarePlace {
            span: candidate(random)?,
        },
        6 => NameDecision::DeclareOrganization {
            span: candidate(random)?,
        },
        7 => NameDecision::Attach {
            variant: key(random)?,
            base: key(random)?,
        },
        8 => NameDecision::Detach { key: key(random)? },
        9 => {
            let at = random.below(plan.keys.len());
            let name = plan.keys.get(at)?;
            let to = *name.corrections.get(random.below(name.corrections.len()))?;
            NameDecision::Recategorize {
                span: *name.occurrences.first()?,
                category: to,
            }
        }
        10 => {
            let at = random.below(plan.value_corrections.len());
            let (span, offers) = plan.value_corrections.iter().nth(at)?;
            let category: Recategory = offers[random.below(offers.len())];
            NameDecision::Recategorize {
                span: *span,
                category,
            }
        }
        _ => {
            let words: Vec<(usize, &str)> = text
                .split(' ')
                .map(|word| (word.as_ptr() as usize - text.as_ptr() as usize, word))
                .collect();
            let from = random.below(words.len());
            let last = words[(from + random.below(3)).min(words.len() - 1)];
            NameDecision::HidePassage {
                span: ByteSpan {
                    start: words[from].0,
                    end: last.0 + last.1.len(),
                },
            }
        }
    })
}

/// Everything shown, from the analysis kept for the whole story, and everything
/// exported, computed again from the report.
fn state(
    text: &str,
    session: &TxtSession,
    report: &DetectionReport,
    kept: &NamesAnalysis,
    chosen: &[NameDecision],
) -> Result<(NamePlan, String), &'static str> {
    let code = |error: anonym_core::txt::TxtError| error.code();
    let input = text.as_bytes();
    let decisions: Vec<Decision> = chosen
        .iter()
        .map(|name| Decision {
            revision: kept.base(input).unwrap().revision,
            name: *name,
        })
        .collect();
    let shown = kept.under(input, report, &decisions).map_err(code)?;
    let plan = shown.plan().map_err(code)?;
    let (standard, review) = shown.standard_review(session).map_err(code)?;
    let pseudonyms = shown.pseudonyms(session).map_err(code)?;
    let values = shown.values(session).map_err(code)?;
    let keys: Vec<_> = plan
        .keys
        .iter()
        .map(|k| (serde_json::to_value(k).unwrap(), &k.parts))
        .collect();
    let mut shown = serde_json::to_string(&(
        plan.revision,
        keys,
        &plan.candidates,
        &plan.automatic,
        &plan.pending,
        &plan.values,
        &plan.masked,
        &plan.corrected,
    ))
    .unwrap();
    let _ = write!(
        shown,
        "{:?}{:?}{:?}{}{:?}",
        plan.near_variants
            .iter()
            .map(|p| (p.0.0, p.1.0))
            .collect::<Vec<_>>(),
        plan.kept_clear,
        plan.user_kept,
        plan.value_questions,
        plan.value_corrections,
    );
    shown += &serde_json::to_string(&(&standard, &review.pending, &pseudonyms)).unwrap();
    let _ = write!(shown, "{values:?}");
    let answers = vec![ReviewDecision::Substitute; standard.identifier_reviews().len()];
    let exported = prepare_export(session, input, report, &decisions, &answers)
        .and_then(|ready| TxtSession::with_seed([42; 32]).rewrite(input, ready));
    match exported {
        Ok(result) => shown += &String::from_utf8(result.bytes.clone()).unwrap(),
        Err(error) => shown += error.code(),
    }
    Ok((plan, shown))
}

fn story(seed: usize, paragraphs: usize, steps: usize) -> serde_json::Value {
    let text = document(seed, paragraphs);
    let session = TxtSession::with_seed([42; 32]);
    let report =
        replay_c11_hybrid_before_s2(text.as_bytes(), &capture(&text), &session, &[]).unwrap();
    let kept = analyze_names(text.as_bytes(), &report).unwrap();
    let base = kept.base(text.as_bytes()).unwrap().clone();
    let (_, first) = state(&text, &session, &report, &kept, &[]).unwrap();
    let mut digest = Sha256::new();
    digest.update(&first);
    let mut random = Random(seed as u64 + 7);
    let mut chosen: Vec<NameDecision> = Vec::new();
    let mut undone: Vec<NameDecision> = Vec::new();
    let mut plan = base.clone();
    let (mut accepted, mut refused) = (0, 0);
    for _ in 0..steps {
        let mut next = chosen.clone();
        match random.below(8) {
            // Undo and redo, as the screen sends them.
            0 if !chosen.is_empty() => undone.push(next.pop().unwrap()),
            1 if !undone.is_empty() => next.push(undone.pop().unwrap()),
            _ => match choice(&text, &base, &plan, &mut random) {
                Some(decision) => next.push(decision),
                None => continue,
            },
        }
        match state(&text, &session, &report, &kept, &next) {
            Ok((shown_plan, shown)) => {
                digest.update(&shown);
                (plan, chosen) = (shown_plan, next);
                accepted += 1;
            }
            Err(code) => {
                digest.update(code);
                refused += 1;
            }
        }
    }
    json!({
        "bytes": text.len(), "accepted": accepted, "refused": refused,
        "digest": format!("{:x}", digest.finalize()),
    })
}

#[test]
fn every_state_of_a_review_is_what_it_was() {
    let actual = json!({
        "short": story(1, 2, 90),
        "medium": story(2, 4, 50),
        "longer": story(3, 8, 20),
    });
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(&actual).unwrap() + "\n";
        std::fs::write(GOLDEN, pretty).unwrap();
        return;
    }
    let golden: serde_json::Value =
        serde_json::from_slice(&std::fs::read(GOLDEN).unwrap()).unwrap();
    assert_eq!(actual, golden);
}

/// What an open review keeps is of one sealed report and one input only.
#[test]
fn a_kept_analysis_serves_no_other_report_or_input() {
    let session = TxtSession::with_seed([42; 32]);
    let inspect = |text: &str| {
        replay_c11_hybrid_before_s2(text.as_bytes(), &capture(text), &session, &[]).unwrap()
    };
    let one = "Mme Claire Zarvil signe.\r\n".to_owned();
    let two = "M. Hugo Kerjan signe.\r\n".to_owned();
    let (report, other) = (inspect(&one), inspect(&two));
    let kept = analyze_names(one.as_bytes(), &report).unwrap();
    let refused = |input: &str, report: &DetectionReport| {
        kept.under(input.as_bytes(), report, &[])
            .err()
            .map(|error| error.code())
    };
    assert_eq!(refused(&one, &report), None);
    assert_eq!(refused(&one, &other), Some("stale_report"));
    assert_eq!(refused(&two, &report), Some("stale_report"));
    // A report already prepared for export is no inspection any more.
    let prepared = prepare_export(&session, one.as_bytes(), &report, &[], &[]).unwrap();
    assert_eq!(refused(&one, &prepared), Some("stale_report"));
}
