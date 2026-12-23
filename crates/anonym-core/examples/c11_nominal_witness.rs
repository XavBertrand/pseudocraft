//! Synthetic comparison of the Rust routing of identical injected observations.
//! The minimum action count is an oracle over valid whole proposals, not a UI measure.
#[cfg(feature = "identity-diagnostics")]
#[path = "c11_nominal_witness/family_oracle.rs"]
mod family_oracle;
#[cfg(feature = "identity-diagnostics")]
mod witness {
    use super::family_oracle;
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

    pub(super) struct Inject(pub(super) Option<NemoOutput>);
    impl InferenceEngine for Inject {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("this witness must not infer");
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    #[derive(Default)]
    pub(super) struct Case {
        pub(super) text: String,
        pub(super) rows: Vec<NemoEntity>,
        owners: Vec<(ByteSpan, usize)>,
        other_sensitive: Vec<ByteSpan>,
        pub(super) keep: Vec<ByteSpan>,
    }

    impl Case {
        pub(super) fn line(&mut self, line: &str, observations: &[(&str, &str, Option<usize>)]) {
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

        fn sensitive(&mut self, line: &str, observations: &[(&str, &str)]) {
            let start = self.keep.len();
            let observed: Vec<_> = observations.iter().map(|&(v, l)| (v, l, None)).collect();
            self.line(line, &observed);
            self.other_sensitive.extend(self.keep.drain(start..));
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
                let coverage = self.owners.iter().map(|(s,_)| s).chain(&self.other_sensitive)
                    .filter(|s| rows.iter().any(|row| row.span().start <= s.start && s.end <= row.span().end)).count();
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
                    "fixture":id,"expected_mentions":self.owners.len()+self.other_sensitive.len(),"initial_review_rows":initial_rows,
                    "automatic_nominal_assignments":automatic,
                    "confirmable_groups":available_groups,"credited_pure_groups":pure,
                    "candidate_groups_with_multiple_owners":contested,"incorrect_automatic_fusions":incorrect,
                    "automatic_fragmentations":fragmentations,"oracle_actions_if_pure_groups_confirmed":initial_rows.saturating_sub(credit),
                    "prepare_ms_single_after_warmup":prepared_ms,"automatic_neutral_export":outcomes
                })
            );
        }
    }

    // Entirely fictional, one set of semantic blocks run in several orders.
    // Predictions are also supplied backwards on one pass, then sorted by
    // canonical source coordinates to satisfy the final-entity contract.
    fn family_submission(rotation: usize, reversed_observations: bool) -> Case {
        fn parties(c: &mut Case) {
            c.line("DEMANDE ET ÉTAT CIVIL.", &[]);
            c.line(
                "Père : Monsieur Rémi Varnel ; mère : Madame Adèle Quenot.",
                &[
                    ("Rémi Varnel", "person_name", Some(1)),
                    ("Adèle Quenot", "person_name", Some(2)),
                ],
            );
            c.line(
                "Enfants : Mademoiselle Inès Varnel et Mademoiselle Noémie Varnel.",
                &[
                    ("Inès Varnel", "person_name", Some(3)),
                    ("Noémie Varnel", "person_name", Some(4)),
                ],
            );
            c.line(
                "Foyer témoin : Monsieur Luc Delmas et Monsieur Émile Delmas.",
                &[
                    ("Luc Delmas", "person_name", Some(5)),
                    ("Émile Delmas", "person_name", Some(6)),
                ],
            );
            c.line(
                "Une tierce personne est désignée : Maël Delmas.",
                &[("Maël Delmas", "person_name", Some(7))],
            );
        }
        fn chronology(c: &mut Case) {
            c.line(
                "Le 18 octobre, M. Varnel remet l’attestation de résidence.",
                &[("Varnel", "last_name", Some(1))],
            );
            c.line(
                "Monsieur Varnel indique à Madame Quenot qu’il ne conteste pas la date.",
                &[
                    ("Varnel", "last_name", Some(1)),
                    ("Quenot", "last_name", Some(2)),
                ],
            );
            c.line(
                "Mme\u{202f}Quenot a déclaré : « Je n’écrirai pas au greffe. »",
                &[("Quenot", "last_name", Some(2))],
            );
            c.line(
                "Le message a été transmis à Monsieur Varnel par Madame Quenot.",
                &[
                    ("Varnel", "last_name", Some(1)),
                    ("Quenot", "last_name", Some(2)),
                ],
            );
            c.line(
                "Madame Quenot joint une citation ; Mlle Inès en accuse réception.",
                &[
                    ("Quenot", "last_name", Some(2)),
                    ("Inès", "first_name", Some(3)),
                ],
            );
            c.line(
                "Noémie n’obtiendra pas la réponse attendue.",
                &[("Noémie", "first_name", Some(4))],
            );
            c.line(
                "Elle note que Inès a déjà communiqué sa disponibilité.",
                &[("Inès", "first_name", Some(3))],
            );
            c.line(
                "Le commentaire de Noémie a été joint au dossier.",
                &[("Noémie", "first_name", Some(4))],
            );
            c.line(
                "M. Varnel a indiqué qu’une autre copie serait déposée.",
                &[("Varnel", "last_name", Some(1))],
            );
        }
        fn construction(c: &mut Case) {
            c.line(
                "Le Juge aux affaires\r\nfamiliales, aux termes de laquelle le dossier est repris.",
                &[
                    ("Juge", "person_name", None),
                    ("familiales", "person_name", None),
                ],
            );
            c.line(
                "Le Juge\r\naux Affaires Familiales près le Tribunal judiciaire examine le suivi.",
                &[
                    ("Affaires", "person_name", None),
                    ("Tribunal", "person_name", None),
                ],
            );
            c.line(
                "Comparution devant la Cour d’appel et assistée du Greffier du tribunal.",
                &[
                    ("Cour", "person_name", None),
                    ("Greffier", "person_name", None),
                ],
            );
            c.line(
                "Article 3-2 : modalités de dépôt et production de l’attestation.",
                &[("Article", "person_name", None)],
            );
            c.line(
                "Monsieur Armand Le Juge dépose l’accusé de réception.",
                &[("Armand Le Juge", "person_name", Some(8))],
            );
            c.line(
                "Madame Solène Cour confirme la date du dépôt.",
                &[("Solène Cour", "person_name", Some(9))],
            );
        }
        fn identifiers(c: &mut Case) {
            c.sensitive(
                "La personne de référence est née le 14 juin 1988, mention vérifiée.",
                &[("14 juin 1988", "date_of_birth")],
            );
            c.sensitive(
                "Envoi au 12 rue des Ormes, 75000 Montfaucon, selon la déclaration.",
                &[("12 rue des Ormes, 75000 Montfaucon", "address")],
            );
            c.sensitive(
                "Courriel : essai.famille@example.invalid ; tél. : 06 40 70 80 20.",
                &[
                    ("essai.famille@example.invalid", "email"),
                    ("06 40 70 80 20", "phone_number"),
                ],
            );
            c.sensitive(
                "Pièce n° 14 : l’attestation cite le matricule FICT-4728.",
                &[("FICT-4728", "employee_id")],
            );
        }
        fn disputed(c: &mut Case) {
            c.sensitive(
                "Le courrier a été remis à Monsieur Delmas, le titulaire est discuté.",
                &[("Delmas", "last_name")],
            );
            c.sensitive(
                "Varnel est cité sans que le dossier en précise l’auteur.",
                &[("Varnel", "last_name")],
            );
            c.sensitive(
                "Le reçu de Monsieur Delmas ne précise pas le foyer.",
                &[("Delmas", "last_name")],
            );
            c.line(
                "Entre deux paragraphes, la portée du témoignage est contestée.",
                &[],
            );
            c.line(
                "Mme\nQuenot a confirmé la date par écrit.",
                &[("Quenot", "last_name", Some(2))],
            );
        }
        let blocks: [fn(&mut Case); 5] = [parties, chronology, construction, identifiers, disputed];
        let mut c = Case::default();
        for i in 0..blocks.len() {
            blocks[(i + rotation) % blocks.len()](&mut c);
        }
        if reversed_observations {
            c.rows.reverse();
        }
        c
    }

    pub fn run() {
        let args: Vec<_> = std::env::args().skip(1).collect();
        if args == ["--family-oracle"] || args == ["--family-oracle", "--report-baseline"] {
            family_oracle::run(args.len() == 2);
            return;
        }
        assert!(args.is_empty(), "unknown witness option");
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
        family_submission(0, false).measure("family_submission_original");
        family_submission(0, true).measure("family_submission_reverse_inputs");
        family_submission(2, false).measure("family_submission_rotation");
        family_submission(4, true).measure("family_submission_disputes_first");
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
