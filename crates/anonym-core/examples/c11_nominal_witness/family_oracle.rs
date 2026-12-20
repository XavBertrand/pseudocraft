//! Complementary, synthetic only; the historical witness and its output are unchanged.
use super::witness::{Case, Inject};
use anonym_core::{
    inference::{NemoOutput, NemoProfile},
    txt::{ByteSpan, Category, ReviewDecision, TxtSession},
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Expect {
    MustLink(usize),
    MustAbstain,
    MustProtect,
    MustPreserve,
}
use Expect::*;

#[derive(Default)]
struct Fixture {
    case: Case,
    oracle: Vec<(ByteSpan, Expect)>,
    anchors: BTreeMap<usize, ByteSpan>,
}

impl Fixture {
    fn observation(&mut self, line: &str, surface: &str, label: &str, expect: Expect) -> ByteSpan {
        self.case.line(line, &[(surface, label, None)]);
        let span = self.case.keep.pop().unwrap();
        self.oracle.push((span, expect));
        span
    }

    fn full(&mut self, context: &str, title: &str, name: &str, owner: usize) {
        let start = self.case.text.len() + context.len();
        self.oracle.push((
            ByteSpan {
                start,
                end: start + title.len(),
            },
            MustPreserve,
        ));
        let span = self.observation(
            &format!("{context}{title} {name} signe le document."),
            name,
            "person_name",
            MustLink(owner),
        );
        self.anchors.entry(owner).or_insert(span);
    }

    fn short(&mut self, context: &str, title: &str, expect: Expect) {
        let start = self.case.text.len() + context.len();
        self.oracle.push((
            ByteSpan {
                start,
                end: start + title.len(),
            },
            MustPreserve,
        ));
        self.observation(
            &format!("{context}{title} Valmont confirme le dépôt."),
            "Valmont",
            "last_name",
            expect,
        );
    }

    fn measure(mut self, id: &str, baseline: bool) -> bool {
        self.observation(
            "Matricule : FICT-4728.",
            "FICT-4728",
            "employee_id",
            MustProtect,
        );
        self.observation(
            "Le Juge aux affaires familiales statue.",
            "familiales",
            "person_name",
            MustPreserve,
        );
        self.case.rows.sort_by_key(|r| (r.start, r.end));
        let input = self.case.text.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input,
                &mut Inject(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: self.case.rows,
                })),
            )
            .unwrap();
        let plan = session.prepare_review(input, &mut report).unwrap();
        assert_eq!(report.entities.len(), plan.proposed.len());
        let overlap = |a: ByteSpan, b: ByteSpan| a.start < b.end && b.start < a.end;
        let automatic: BTreeMap<_, _> = report
            .entities
            .iter()
            .zip(&plan.proposed)
            .filter(|(row, proposal)| {
                row.category() == Category::Person && proposal.pseudonym.is_some()
            })
            .map(|(row, proposal)| (row.span(), proposal))
            .collect();
        let pending: BTreeSet<_> = report
            .identifier_reviews()
            .iter()
            .map(|r| r.span())
            .collect();
        let anchors: BTreeMap<_, _> = self
            .anchors
            .iter()
            .filter_map(|(owner, anchor)| automatic.get(anchor).map(|p| (*owner, *p)))
            .collect();
        let mut correct = 0;
        let mut wrong = 0;
        let mut forbidden = 0;
        let mut missing = 0;
        let mut forbidden_not_pending = 0;
        let mut linked = Vec::new();
        let mut expected_rendered = BTreeMap::new();
        let mut abstain_total = 0;
        for &(span, expected) in &self.oracle {
            match expected {
                MustLink(owner) => match automatic.get(&span) {
                    None => missing += 1,
                    Some(p) => {
                        linked.push((owner, p.group));
                        if anchors.get(&owner).is_some_and(|a| a.group == p.group)
                            && anchors
                                .iter()
                                .all(|(other, a)| *other == owner || a.group != p.group)
                        {
                            correct += 1;
                            let anchor_alias = anchors[&owner].pseudonym.as_deref().unwrap();
                            // All short names in these fixtures are a single,
                            // title-external surname with standard casing.
                            let alias = if &self.case.text[span.start..span.end] == "Valmont" {
                                anchor_alias
                                    .rsplit_once(' ')
                                    .expect("anchor has two parts")
                                    .1
                            } else {
                                anchor_alias
                            };
                            expected_rendered.insert(span, alias);
                        } else {
                            wrong += 1;
                        }
                    }
                },
                MustAbstain => {
                    abstain_total += 1;
                    forbidden += usize::from(automatic.keys().any(|&s| overlap(s, span)));
                    forbidden_not_pending += usize::from(!pending.contains(&span));
                }
                MustProtect | MustPreserve => {}
            }
        }
        let mut incorrect_fusions = 0;
        let mut incorrect_fragmentations = 0;
        for (i, &(owner, group)) in linked.iter().enumerate() {
            for &(other, second) in &linked[i + 1..] {
                incorrect_fusions += usize::from(owner != other && group == second);
                incorrect_fragmentations += usize::from(owner == other && group != second);
            }
        }
        let known = report.clone();
        let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
        let export = report
            .resolve_export_review(input, &plan, &decisions, &known)
            .and_then(|_| session.rewrite(input, report));
        let mut protected = 0;
        let mut sensitive = 0;
        let mut invariants_touched = 0;
        let mut pseudonym_mismatches = 0;
        let mut exact_restoration = false;
        if let Ok(result) = &export {
            let rendered = std::str::from_utf8(&result.bytes).unwrap();
            let replacements = result.replacement_spans();
            for (&span, &expected) in &expected_rendered {
                let actual = replacements
                    .iter()
                    .find(|r| r.source == span)
                    .and_then(|r| rendered.get(r.output.start..r.output.end));
                pseudonym_mismatches += usize::from(actual != Some(expected));
            }
            exact_restoration = result.restore(rendered).plain_text.as_bytes() == input;
        }
        for &(span, expected) in &self.oracle {
            let replacements = export
                .as_ref()
                .map(|r| r.replacement_spans())
                .unwrap_or_default();
            if matches!(expected, MustPreserve) {
                invariants_touched +=
                    usize::from(replacements.iter().any(|r| overlap(r.source, span)));
            } else {
                sensitive += 1;
                protected += usize::from(
                    replacements
                        .iter()
                        .any(|r| r.source.start <= span.start && r.source.end >= span.end),
                );
            }
        }
        let passed = wrong == 0
            && forbidden == 0
            && forbidden_not_pending == 0
            && missing == 0
            && incorrect_fusions == 0
            && incorrect_fragmentations == 0
            && protected == sensitive
            && invariants_touched == 0
            && pseudonym_mismatches == 0
            && exact_restoration;
        println!(
            "{}",
            json!({
                "family_oracle": id, "correct_automatic_assignments":correct,
                "incorrect_automatic_assignments":wrong, "automatic_assignments_on_must_abstain":forbidden,
                "must_abstain_total":abstain_total, "must_abstain_missing_review":forbidden_not_pending,
                "unjustified_abstentions":missing, "incorrect_fusion_pairs":incorrect_fusions,
                "incorrect_fragmentation_pairs":incorrect_fragmentations,
                "initial_review_rows":plan.pending.len(), "sensitive_covered_after_export":protected,
                "sensitive_total":sensitive, "invariants_touched_after_export":invariants_touched,
                "pseudonym_mismatches":pseudonym_mismatches, "exact_restoration":exact_restoration,
                "export_error":export.err().map(|e| format!("{e:?}")), "pass":passed, "baseline_only":baseline,
            })
        );
        passed
    }
}

fn father(f: &mut Fixture) {
    f.full("Père : ", "Monsieur", "Abel Valmont", 1);
}
fn daughter(f: &mut Fixture) {
    f.full("Fille : ", "Madame", "Léonie Valmont", 2);
}
fn mother(f: &mut Fixture) {
    f.full("Mère : ", "Madame", "Adèle Valmont", 3);
}
fn son(f: &mut Fixture) {
    f.full("Fils : ", "Monsieur", "Hugo Valmont", 4);
}

fn cases() -> Vec<(&'static str, Fixture)> {
    let mut suites = Vec::new();
    let mut add = |name, build: fn(&mut Fixture)| {
        let mut f = Fixture::default();
        build(&mut f);
        suites.push((name, f));
    };
    add("unknown_son", |f| {
        father(f);
        daughter(f);
        f.short("Fils : ", "M.", MustAbstain);
    });
    add("unknown_mother", |f| {
        father(f);
        daughter(f);
        f.short("Mère : ", "Mme", MustAbstain);
    });
    add("legacy_owner_unknown_son", |f| {
        father(f);
        f.short("Fils : ", "M.", MustAbstain);
    });
    add("father_son_same_title", |f| {
        father(f);
        son(f);
        f.short("Père : ", "M.", MustAbstain);
    });
    add("mother_daughter_same_title", |f| {
        mother(f);
        daughter(f);
        f.short("Fille : ", "Mme", MustAbstain);
    });
    add("same_owner_in_two_family_relationships", |f| {
        f.case.line("Relation : foyer de l’enfant", &[]);
        father(f);
        f.short("Père : ", "M.", MustLink(1));
        f.case.line("Relation : filiation de l’adulte", &[]);
        f.full("Fils : ", "Monsieur", "Abel Valmont", 1);
        f.short("Fils : ", "M.", MustLink(1));
        f.case.line("Relation : relation non documentée", &[]);
        f.short("Fils : ", "M.", MustAbstain);
    });
    add("same_role_distinct_explicit_foyers", |f| {
        f.case.line("Foyer : premier", &[]);
        father(f);
        f.case.line("Foyer : second", &[]);
        f.short("Père : ", "M.", MustAbstain);
    });
    add("matching_explicit_role", |f| {
        father(f);
        daughter(f);
        f.short("Père : ", "M.", MustLink(1));
    });
    add("matching_explicit_daughter", |f| {
        father(f);
        daughter(f);
        f.short("Fille : ", "Mme", MustLink(2));
    });
    add("possessive_role_without_resolved_referent", |f| {
        father(f);
        f.short("Son fils, ", "M.", MustAbstain);
    });
    add("no_anchored_role", |f| {
        f.full("", "Monsieur", "Abel Valmont", 1);
        f.short("Père : ", "M.", MustAbstain);
    });
    add("hundred_valid_reuses_one_local_conflict", |f| {
        father(f);
        daughter(f);
        for i in 0..100 {
            if i == 51 {
                f.short("Fils : ", "M.", MustAbstain);
            }
            f.short(
                "Père : ",
                if i % 2 == 0 { "M." } else { "Monsieur" },
                MustLink(1),
            );
        }
    });
    suites
}

pub(super) fn run(baseline: bool) {
    let mut passed = true;
    for (name, fixture) in cases() {
        passed &= fixture.measure(name, baseline);
    }
    assert!(
        baseline || passed,
        "the complementary family oracle was not satisfied"
    );
}

#[test]
fn complementary_family_oracle() {
    run(false);
}
