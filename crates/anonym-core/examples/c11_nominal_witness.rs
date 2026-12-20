//! Synthetic comparison of the Rust routing of identical injected observations.
//! The minimum action count is an oracle over valid whole proposals, not a UI measure.
#[cfg(feature = "identity-diagnostics")]
mod witness {
    use anonym_core::{
        inference::{
            EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
            NemoProfile,
        },
        txt::{
            ByteSpan, Category, ReviewDecision, TxtSession,
            nemo_exact_group_research::exact_person_groups_in_prepared_review,
        },
    };
    use serde_json::json;
    use std::{
        collections::{BTreeMap, BTreeSet},
        time::Instant,
    };

    struct Inject(Option<NemoOutput>);
    impl InferenceEngine for Inject {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("this witness must not infer");
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    #[derive(Default)]
    struct Case {
        text: String,
        rows: Vec<NemoEntity>,
        owners: Vec<(ByteSpan, usize)>,
        keep: Vec<ByteSpan>,
    }

    impl Case {
        fn line(&mut self, line: &str, observations: &[(&str, &str, Option<usize>)]) {
            let origin = self.text.len();
            self.text.push_str(line);
            self.text.push_str("\r\n");
            for &(surface, label, owner) in observations {
                let start = origin + line.find(surface).expect("fixture surface");
                let end = start + surface.len();
                self.rows.push(NemoEntity {
                    start,
                    end,
                    label: label.to_owned(),
                    source: "fallback".to_owned(),
                    score: Some(0.90),
                });
                let range = ByteSpan { start, end };
                if let Some(owner) = owner {
                    self.owners.push((range, owner));
                } else {
                    self.keep.push(range);
                }
            }
        }

        fn titled(&mut self, title: &str, surname: &str, owner: usize) {
            self.line(
                &format!("{title} {surname} a transmis la pièce."),
                &[
                    (title, "person_name", None),
                    (surname, "last_name", Some(owner)),
                ],
            );
        }

        fn measure(mut self, id: &str) {
            self.rows.sort_by_key(|r| (r.start, r.end));
            let started = Instant::now();
            let input = self.text.as_bytes();
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    input,
                    &mut Inject(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: self.rows,
                    })),
                )
                .expect("synthetic replay");
            let plan = session
                .prepare_review(input, &mut report)
                .expect("synthetic plan");
            let pending = report.identifier_reviews();
            let groups = exact_person_groups_in_prepared_review(&self.text, &report, &plan)
                .expect("synthetic proposals");
            let known_owners: BTreeMap<_, _> = self.owners.iter().copied().collect();
            let mut used = BTreeSet::new();
            let mut credit = 0;
            let mut pure = 0;
            let mut contested = 0;
            for group in &groups {
                if !group.vetoes.is_empty() {
                    continue;
                }
                let members: Vec<_> = group
                    .members
                    .iter()
                    .filter(|m| m.vetoes.is_empty())
                    .map(|m| m.span)
                    .collect();
                let mut owners = members.iter().map(|m| known_owners.get(m).copied());
                let Some(Some(owner)) = owners.next() else {
                    continue;
                };
                if !owners.all(|o| o == Some(owner)) {
                    contested += 1;
                    continue;
                }
                if members.len() >= 2 && !members.iter().any(|m| used.contains(m)) {
                    pure += 1;
                    credit += members.len() - 1;
                    used.extend(members);
                }
            }
            let mut owner_by_group = BTreeMap::<_, BTreeSet<_>>::new();
            let mut groups_by_owner = BTreeMap::<_, BTreeSet<_>>::new();
            let mut automatic = 0;
            for (row, predicted) in report.entities.iter().zip(&plan.proposed) {
                if row.category() != Category::Person {
                    continue;
                }
                let Some(owner) = known_owners.get(&row.span()) else {
                    continue;
                };
                if predicted.pseudonym.is_none() {
                    continue;
                }
                automatic += 1;
                owner_by_group
                    .entry(predicted.group)
                    .or_default()
                    .insert(*owner);
                groups_by_owner
                    .entry(*owner)
                    .or_default()
                    .insert(predicted.group);
            }
            let incorrect = owner_by_group.values().filter(|o| o.len() > 1).count();
            let fragmentations = groups_by_owner
                .values()
                .map(|g| g.len().saturating_sub(1))
                .sum::<usize>();
            let prepared_ms = started.elapsed().as_secs_f64() * 1000.0;
            let initial_rows = pending.len();
            let available_groups = groups.iter().filter(|g| g.vetoes.is_empty()).count();
            let known = report.clone();
            let original_ranges: BTreeSet<_> = known
                .entities
                .iter()
                .chain(known.identifier_reviews())
                .map(|x| x.span())
                .collect();
            let export = report
                .resolve_export_review(
                    input,
                    &plan,
                    &vec![ReviewDecision::Automatic; initial_rows],
                    &known,
                )
                .and_then(|_| session.rewrite(input, report));
            let outcomes = export.ok().map(|result| {
                let rendered = std::str::from_utf8(&result.bytes).expect("UTF-8");
                let rows = &result.detections.entities;
                let coverage = self.owners.iter().filter(|(s,_)| rows.iter().any(|row| row.span().start <= s.start && s.end <= row.span().end)).count();
                let false_positives = self.keep.iter().filter(|s| rows.iter().any(|row| row.span().start < s.end && s.start < row.span().end)).count();
                let unplanned_final_spans = rows.iter().filter(|r| !original_ranges.contains(&r.span())).count();
                json!({"protected_expected_mentions":coverage, "touched_expected_clear_spans":false_positives,
                    "unplanned_final_spans":unplanned_final_spans,
                    "exact_restoration":result.restore(rendered).plain_text.as_bytes()==input})
            });
            if id.is_empty() {
                return;
            }
            println!(
                "{}",
                json!({
                    "fixture":id,"expected_mentions":self.owners.len(),"initial_review_rows":initial_rows,
                    "automatic_nominal_assignments":automatic,
                    "confirmable_groups":available_groups,"credited_pure_groups":pure,
                    "candidate_groups_with_multiple_owners":contested,"incorrect_automatic_fusions":incorrect,
                    "automatic_fragmentations":fragmentations,"oracle_actions_if_pure_groups_confirmed":initial_rows.saturating_sub(credit),
                    "prepare_ms_single_after_warmup":prepared_ms,"automatic_neutral_export":outcomes
                })
            );
        }
    }

    pub fn run() {
        let mut warm = Case::default();
        warm.titled("Mme", "Valmont", 1);
        warm.measure("");

        let mut a = Case::default();
        for _ in 0..50 {
            a.titled("Mme", "Martin", 1);
        }
        a.measure("50_civilities");
        let mut b = Case::default();
        for _ in 0..40 {
            b.titled("Monsieur", "Durand", 1);
        }
        b.measure("40_civilities");
        let mut c = Case::default();
        for i in 0..24 {
            c.titled(if i % 2 == 0 { "Mme" } else { "Madame" }, "Le Gall", 1);
        }
        c.measure("variants_compound");
        let mut d = Case::default();
        for i in 0..100 {
            d.titled(if i % 2 == 0 { "Mme" } else { "Madame" }, "Martin", 1);
        }
        d.titled("Monsieur", "Martin", 2);
        d.measure("100_plus_incompatible_title");
        let mut e = Case::default();
        for (name, owner) in [
            ("Alix Martin", 1),
            ("Lise Martin", 2),
            ("Camille Martin", 3),
        ] {
            e.line(
                &format!("Madame {name} a confirmé."),
                &[(name, "person_name", Some(owner))],
            );
        }
        for i in 0..6 {
            e.titled("Mme", "Martin", 1 + i % 3);
        }
        e.measure("family_same_surname");
        let mut f = Case::default();
        for i in 0..100 {
            if i == 52 {
                f.line(
                    "Éloane Terval présente un mémoire.",
                    &[("Éloane Terval", "first_name", Some(1))],
                );
            }
            let title = if i % 2 == 0 { "Mme\u{00a0}" } else { "Madame " };
            f.line(
                &format!("{title}Éloane Terval répond."),
                &[("Éloane Terval", "person_name", Some(1))],
            );
        }
        f.measure("100_anchored_plus_mistyped_member");
        let mut g = Case::default();
        for (line, value) in [
            ("Le Juge aux Affaires Familiales statue.", "Familiales"),
            ("Éloane siège en qualité de mère de Léo.", "mère"),
            ("Elle précise que vous êtes venu.", "vous"),
            ("Elle vient de signer.", "de"),
            ("Article 3-2 : modalités de dépôt.", "Article"),
        ] {
            g.line(line, &[(value, "person_name", None)]);
        }
        g.line(
            "Madame Léonie Familiales indique le dépôt.",
            &[("Léonie Familiales", "person_name", Some(1))],
        );
        g.measure("contextual_false_positives");
    }
}
#[cfg(feature = "identity-diagnostics")]
fn main() {
    witness::run();
}
#[cfg(not(feature = "identity-diagnostics"))]
fn main() {
    eprintln!("Use --features identity-diagnostics.");
}
