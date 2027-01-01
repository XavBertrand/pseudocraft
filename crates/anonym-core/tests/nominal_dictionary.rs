//! End-to-end behaviour of the nominal dictionary on invented documents.
#![cfg(all(
    feature = "nominal-dictionary",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]

use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, Category, DetectionReport, DetectionSource, ReviewDecision, TxtError, TxtSession,
        nominal_dictionary::{
            CandidateReason, Decision, KeyId, NameDecision, NominalPlan, inspect, prepare_export,
        },
    },
};
use sha2::{Digest, Sha256};

/// `(label, surface)`: the detector reports the first occurrence only.
type Seen<'a> = &'a [(&'a str, &'a str)];

struct Run {
    session: TxtSession,
    input: Vec<u8>,
    report: DetectionReport,
}

impl Run {
    fn new(text: &str, seen: Seen) -> Self {
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        let rows: Vec<_> = seen
            .iter()
            .map(|&(label, surface)| {
                let start = body.find(surface).expect("synthetic surface");
                let end = start + surface.len();
                serde_json::json!({
                    "label": label, "score": 0.96, "utf8": [start, end],
                    "chars": [body[..start].chars().count(), body[..end].chars().count()],
                })
            })
            .collect();
        let archive = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
            "source_sha256": format!("{:x}", Sha256::digest(text.as_bytes())),
            "complete": true, "window_count": 1,
            "decoded_unique_rows": rows.len(), "rows": rows,
        }))
        .unwrap();
        let session = TxtSession::with_seed([42; 32]);
        let input = text.as_bytes().to_vec();
        let report = replay_c11_hybrid_before_s2(&input, &archive, &session, &[]).unwrap();
        Self {
            session,
            input,
            report,
        }
    }

    fn plan(&self) -> NominalPlan {
        inspect(&self.session, &self.input, &self.report).unwrap()
    }

    fn key(&self, plan: &NominalPlan, name: &str) -> KeyId {
        let at = plan.keys.iter().position(|k| k.key == name.to_lowercase());
        KeyId(at.unwrap_or_else(|| panic!("key {name}")))
    }

    fn export(&mut self, names: &[NameDecision]) -> Result<String, TxtError> {
        let plan = self.plan();
        let decisions: Vec<_> = names
            .iter()
            .map(|&name| Decision {
                revision: plan.revision,
                name,
            })
            .collect();
        let other: Vec<_> = plan
            .standard
            .identifier_reviews()
            .iter()
            .map(|d| match d.category() {
                Category::Person | Category::Organization => ReviewDecision::Mask,
                _ => ReviewDecision::Substitute,
            })
            .collect();
        let report = prepare_export(&self.session, &self.input, &self.report, &decisions, &other)?;
        let result = self.session.rewrite(&self.input, report)?;
        let bom = self.input.starts_with("\u{feff}".as_bytes());
        let output = String::from_utf8(result.bytes).unwrap();
        let body = output.strip_prefix('\u{feff}').unwrap_or(&output);
        assert_eq!(bom, output.len() != body.len());
        // Restoration is byte exact.
        let restored = self.session.restore(body).plain_text;
        let source = std::str::from_utf8(&self.input).unwrap();
        assert_eq!(restored, source.strip_prefix('\u{feff}').unwrap_or(source));
        Ok(body.to_owned())
    }
}

/// The words of `output` standing where `before` and `after` surround them.
fn between<'a>(output: &'a str, before: &str, after: &str) -> &'a str {
    let from = output.find(before).expect("context before") + before.len();
    let to = from + output[from..].find(after).expect("context after");
    &output[from..to]
}

#[test]
fn shared_names_keep_one_base_per_component_and_reproduce_case() {
    let mut run = Run::new(
        "Mme Pauline Varnel assigne M. Bertrand VARNEL.\r\nVarnel conteste.\r\n",
        &[("person", "Pauline Varnel"), ("person", "Bertrand VARNEL")],
    );
    let output = run.export(&[]).unwrap();
    let surname = between(&output, "\r\n", " conteste");
    assert_ne!(surname, "Varnel");
    assert!(output.contains(&format!(" {}.\r\n", surname.to_uppercase())));
    assert!(output.starts_with("Mme ") && output.contains(" assigne M. "));
}

#[test]
fn elisions_stay_clear_and_compounds_render_their_parts() {
    let mut run = Run::new(
        "M. Jean-Marc Daubrel et M. Jean Oddrel.\nL'avocat d'Hervé Daubrel voit Jean.",
        &[("person", "Jean-Marc Daubrel"), ("person", "Hervé Daubrel")],
    );
    let output = run.export(&[]).unwrap();
    let compound = between(&output, "M. ", " ");
    let jean = between(&output, "voit ", ".");
    assert!(compound.starts_with(&format!("{jean}-")), "{compound}");
    assert!(output.contains("L'avocat d'"));
    assert!(!output.contains("Hervé") && !output.contains("Daubrel"));
}

#[test]
fn the_neighbour_of_a_known_name_is_pseudonymized() {
    let mut run = Run::new("Vu par Pauline Xyzor.", &[("first_name", "Pauline")]);
    let output = run.export(&[]).unwrap();
    assert!(!output.contains("Pauline") && !output.contains("Xyzor"));
}

#[test]
fn accent_variants_share_a_base_and_restore_exactly() {
    let mut run = Run::new(
        "M. Hervé a signé. M. Herve a payé.",
        &[("person", "Hervé"), ("person", "Herve")],
    );
    let output = run.export(&[]).unwrap();
    let accented = between(&output, "M. ", " a signé");
    let bare = between(&output, "signé. M. ", " a payé");
    assert_ne!(accented, bare);
    let strip = |s: &str| {
        s.replace(['é', 'è', 'ë'], "e")
            .replace('É', "E")
            .replace('î', "i")
            .replace('ç', "c")
            .replace('ô', "o")
            .replace('â', "a")
    };
    assert_eq!(strip(accented), bare);
}

#[test]
fn titles_particles_and_legal_words_stay_clear() {
    let mut run = Run::new(
        "Monsieur DE Kervalen saisit la Cour. De plus, Madame de Kervalen cite le Conseil,\n\
         la Pièce et son père. Monsieur le juge statue.",
        &[
            ("person", "Monsieur DE Kervalen"),
            ("person", "Cour"),
            ("person", "Conseil"),
            ("person", "Pièce"),
            ("person", "père"),
            ("person", "Monsieur"),
        ],
    );
    let output = run.export(&[]).unwrap();
    for kept in [
        "Monsieur DE ",
        "la Cour. De plus, Madame de ",
        "le Conseil,",
        "la Pièce et son père. Monsieur le juge",
    ] {
        assert!(output.contains(kept), "{kept}");
    }
    assert!(!output.to_lowercase().contains("kervalen"));
}

#[test]
fn a_proven_homograph_keeps_the_lowercase_word() {
    let mut run = Run::new(
        "Mme Rose Delvaine porte une robe rose. Rose confirme.",
        &[("person", "Rose Delvaine")],
    );
    assert!(run.plan().keys.iter().all(|k| !k.question));
    let output = run.export(&[]).unwrap();
    assert!(output.contains("une robe rose."));
    assert!(!output.contains("Rose") && !output.contains("Delvaine"));
}

#[test]
fn an_unproven_homograph_blocks_until_answered_either_way() {
    let text = "Elle voit Pierre et pose la pierre. Pierre signe.";
    let seen: Seen = &[("first_name", "Pierre")];
    let mut run = Run::new(text, seen);
    let plan = run.plan();
    let id = run.key(&plan, "pierre");
    assert!(plan.keys[id.0].question);
    assert_eq!((plan.automatic.len(), plan.pending.len()), (0, 2));
    assert_eq!(run.export(&[]), Err(TxtError::ReviewRequired));

    let output = run.export(&[NameDecision::IsName { key: id }]).unwrap();
    assert!(!output.contains("Pierre") && output.contains("la pierre."));

    let mut run = Run::new(text, seen);
    let output = run.export(&[NameDecision::NotAName { key: id }]).unwrap();
    assert_eq!(output, text);
}

#[test]
fn independent_protections_win_over_names() {
    let text = "M. Xyzor Qorvex écrit de xyzor.qorvex@example.invalid au sujet du compte \
                FR76 3000 6000 0112 3456 7890 189.";
    let mut run = Run::new(
        text,
        &[
            ("person", "Xyzor Qorvex"),
            ("email", "xyzor.qorvex@example.invalid"),
        ],
    );
    let email = "xyzor.qorvex@example.invalid";
    let at = text.find(email).unwrap();
    let plan = run.plan();
    assert!(
        plan.automatic
            .iter()
            .all(|s| s.end <= at || s.start >= at + email.len())
    );
    assert!(plan.standard.entities.iter().any(|d| d.span()
        == ByteSpan {
            start: at,
            end: at + email.len()
        }));
    let output = run.export(&[]).unwrap();
    assert!(!output.contains(email) && !output.contains("FR76 3000"));
}

#[test]
fn rejecting_a_key_removes_its_occurrences_and_only_them() {
    let text = "M. Xyzor Qorvex signe. Xyzor paie, Qorvex aussi.";
    let mut run = Run::new(text, &[("person", "Xyzor Qorvex")]);
    let plan = run.plan();
    let id = run.key(&plan, "Xyzor");
    let output = run.export(&[NameDecision::NotAName { key: id }]).unwrap();
    assert!(output.starts_with("M. Xyzor ") && output.contains("Xyzor paie, "));
    assert!(!output.contains("Qorvex"));
}

#[test]
fn an_added_name_propagates_everywhere() {
    let text = "Il appelle Zentil. M. Qorvex voit ZENTIL.";
    let mut run = Run::new(text, &[("person", "Qorvex")]);
    let plan = run.plan();
    let start = text.find("Zentil").unwrap();
    let span = ByteSpan {
        start,
        end: start + "Zentil".len(),
    };
    assert!(
        plan.candidates
            .iter()
            .any(|c| c.span == span && c.reason == CandidateReason::Unlisted)
    );
    let output = run.export(&[NameDecision::AddName { span }]).unwrap();
    assert!(!output.to_lowercase().contains("zentil"));
}

#[test]
fn a_model_person_that_is_not_admitted_stays_visible() {
    let text = "La Cour entend le Conseil et zentil.";
    let run = Run::new(text, &[("person", "Conseil"), ("person", "zentil")]);
    let plan = run.plan();
    assert!(plan.keys.is_empty());
    for name in ["Conseil", "zentil"] {
        let start = text.find(name).unwrap();
        assert!(
            plan.candidates
                .iter()
                .any(|c| c.span.start == start
                    && c.reason == CandidateReason::ModelPersonNotAdmitted),
            "{name}"
        );
    }
}

#[test]
fn a_given_name_written_as_surname_needs_no_question() {
    let mut run = Run::new(
        "Mme Pauline Martin signe. Martin paie.",
        &[("person", "Pauline Martin")],
    );
    let plan = run.plan();
    assert!(plan.keys.iter().all(|k| !k.question));
    let output = run.export(&[]).unwrap();
    assert!(!output.contains("Martin"));
}

#[test]
fn stale_unknown_and_repeated_decisions_are_refused() {
    let run = Run::new("M. Xyzor signe.", &[("person", "Xyzor")]);
    let plan = run.plan();
    let try_with = |decisions: &[Decision]| {
        prepare_export(&run.session, &run.input, &run.report, decisions, &[]).map(|_| ())
    };
    let decision = |revision, key| Decision {
        revision,
        name: NameDecision::NotAName { key: KeyId(key) },
    };
    let mut stale = plan.revision;
    stale[0] ^= 1;
    assert_eq!(try_with(&[decision(stale, 0)]), Err(TxtError::StaleReport));
    assert_eq!(
        try_with(&[decision(plan.revision, 9)]),
        Err(TxtError::InvalidSpan)
    );
    let twice = [decision(plan.revision, 0), decision(plan.revision, 0)];
    assert_eq!(try_with(&twice), Err(TxtError::InvalidSpan));
}

#[test]
fn rare_typos_share_the_base_with_the_same_difference() {
    let mut run = Run::new(
        "M. Varnel signe. M. Varnel paie. M. Varnel part. M. Varnell note. M. Varnl date.",
        &[("person", "Varnel")],
    );
    let plan = run.plan();
    let base = run.key(&plan, "varnel");
    for typo in ["varnell", "varnl"] {
        let key = &plan.keys[run.key(&plan, typo).0];
        assert!(
            key.attached_automatically && key.attached_to == Some(base),
            "{typo}"
        );
    }
    let output = run.export(&[]).unwrap();
    let root = between(&output, "M. ", " signe");
    let doubled = between(&output, "part. M. ", " note");
    let missing = between(&output, "note. M. ", " date");
    assert_eq!(
        doubled.chars().count(),
        root.chars().count() + 1,
        "{doubled}"
    );
    assert_eq!(
        missing.chars().count(),
        root.chars().count() - 1,
        "{missing}"
    );
}

#[test]
fn a_ligature_spelling_is_attached_and_restores_exactly() {
    let mut run = Run::new(
        "M. Schœnberg signe. M. Schoenberg paie.",
        &[("person", "Schœnberg"), ("person", "Schoenberg")],
    );
    let output = run.export(&[]).unwrap();
    let ligature = between(&output, "M. ", " signe");
    let plain = between(&output, "signe. M. ", " paie");
    assert!(ligature.contains('œ'), "{ligature}");
    assert_eq!(plain, ligature.replace('œ', "oe"));
}

#[test]
fn an_attached_spelling_can_be_detached_and_a_candidate_attached() {
    let text = "M. Daubrel signe. M. Daubrell paie.";
    let seen: Seen = &[("person", "Daubrel"), ("person", "Daubrell")];
    let mut run = Run::new(text, seen);
    let plan = run.plan();
    let (base, variant) = (run.key(&plan, "Daubrel"), run.key(&plan, "Daubrell"));
    // Equal counts: proposed, not applied.
    assert_eq!(plan.keys[variant.0].attached_to, None);
    assert_eq!(plan.near_variants.len(), 1);
    assert!(
        plan.candidates
            .iter()
            .any(|c| c.reason == CandidateReason::NearVariant)
    );
    let output = run
        .export(&[NameDecision::Attach { variant, base }])
        .unwrap();
    let first = between(&output, "M. ", " signe");
    let second = between(&output, "signe. M. ", " paie");
    assert!(second.starts_with(first) && second.len() == first.len() + 1);

    let mut run = Run::new(
        "M. Hervé signe. M. Herve paie.",
        &[("person", "Hervé"), ("person", "Herve")],
    );
    let plan = run.plan();
    let key = run.key(&plan, "herve");
    assert!(plan.keys[key.0].attached_automatically);
    run.export(&[NameDecision::Detach { key }]).unwrap();

    // Unrelated names attached by hand share a numbered base.
    let mut run = Run::new(
        "M. Daubrel signe. M. Zorvik paie.",
        &[("person", "Daubrel"), ("person", "Zorvik")],
    );
    let plan = run.plan();
    let (base, variant) = (run.key(&plan, "Daubrel"), run.key(&plan, "Zorvik"));
    let output = run
        .export(&[NameDecision::Attach { variant, base }])
        .unwrap();
    let first = between(&output, "M. ", " signe");
    assert_eq!(
        between(&output, "signe. M. ", " paie"),
        format!("{first}-2")
    );
}

#[test]
fn an_edited_report_cannot_be_written() {
    let mut run = Run::new("M. Xyzor signe.", &[("person", "Xyzor")]);
    let mut report = prepare_export(&run.session, &run.input, &run.report, &[], &[]).unwrap();
    assert!(report.entities.pop().is_some());
    assert_eq!(
        run.session.rewrite(&run.input, report).map(|_| ()),
        Err(TxtError::UnmaskedSensitive)
    );
}

#[test]
fn bom_crlf_and_decomposed_text_restore_byte_for_byte() {
    let mut run = Run::new(
        "\u{feff}M. Herve\u{301} Daubrel signe.\r\nHERVE\u{301} DAUBREL paie ; herve\u{301} part.\r\n",
        &[("person", "Herve\u{301} Daubrel")],
    );
    let output = run.export(&[]).unwrap();
    assert!(!output.to_lowercase().contains("daubrel"));
    assert_eq!(output.matches("\r\n").count(), 2);
}

#[test]
fn a_second_document_of_the_session_keeps_the_same_pseudonyms() {
    let mut first = Run::new(
        "M. Jean-Marc Daubrel signe.",
        &[("person", "Jean-Marc Daubrel")],
    );
    let output = first.export(&[]).unwrap();
    let compound = between(&output, "M. ", " ");
    let mut second = Run::new("M. Marc Daubrel paie.", &[("person", "Marc Daubrel")]);
    second.session = first.session;
    second.report = replay_report(&second.session, "M. Marc Daubrel paie.", "Marc Daubrel");
    let again = second.export(&[]).unwrap();
    let marc = between(&again, "M. ", " ");
    assert!(compound.ends_with(&format!("-{marc}")), "{compound} {marc}");
}

/// A report inspected against an already used session.
fn replay_report(session: &TxtSession, text: &str, surface: &str) -> DetectionReport {
    let start = text.find(surface).unwrap();
    let end = start + surface.len();
    let archive = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
        "source_sha256": format!("{:x}", Sha256::digest(text.as_bytes())),
        "complete": true, "window_count": 1, "decoded_unique_rows": 1,
        "rows": [{"label": "person", "score": 0.96, "utf8": [start, end],
                  "chars": [text[..start].chars().count(), text[..end].chars().count()]}],
    }))
    .unwrap();
    replay_c11_hybrid_before_s2(text.as_bytes(), &archive, session, &[]).unwrap()
}

#[test]
fn a_model_row_that_is_no_identifier_is_cut_around_the_name() {
    let mut run = Run::new(
        "M. Varnel signe.\nJoindre Varnel bureau pour suite.\n",
        &[("person", "Varnel"), ("email", "Varnel bureau")],
    );
    let plan = run.plan();
    assert_eq!(plan.split.len(), 1);
    let output = run.export(&[]).unwrap();
    let name = between(&output, "M. ", " signe");
    assert!(
        output.contains(&format!("Joindre {name} ")),
        "one rendering"
    );
    assert!(
        output.contains(" bureau pour suite"),
        "an ordinary remainder stays"
    );

    let mut run = Run::new(
        "M. Varnel signe.\nJoindre Varnel poste7 pour suite.\n",
        &[("person", "Varnel"), ("email", "Varnel poste7")],
    );
    let output = run.export(&[]).unwrap();
    assert!(!output.contains("poste7"), "an identifier stays masked");
}

#[test]
fn an_address_found_by_a_rule_is_never_cut() {
    let email = "prenom.varnel@exemple.test";
    let text = format!("M. Varnel signe depuis {email} hier.");
    let mut run = Run::new(&text, &[("person", "Varnel"), ("email", email)]);
    let at = text.find(email).unwrap();
    let span = ByteSpan {
        start: at,
        end: at + email.len(),
    };
    let plan = run.plan();
    assert!(plan.split.is_empty());
    assert!(
        plan.standard
            .entities
            .iter()
            .any(|d| d.span() == span && d.source() == DetectionSource::Rule)
    );
    assert!(!run.export(&[]).unwrap().contains(email));
}

/// More open roles than the dedicated pool holds.
#[test]
fn sixty_ambivalent_keys_fall_back_to_surnames_and_export() {
    let letter = |i: usize| char::from(b'a' + u8::try_from(i).unwrap());
    let names: Vec<String> = (0..60)
        .map(|i| format!("Zorv{}{}x", letter(i / 26), letter(i % 26)))
        .collect();
    let text: String = names.iter().map(|n| format!("M. {n} signe.\n")).collect();
    let mut run = Run::new(&text, &[]);
    assert_eq!(run.plan().keys.len(), 60);
    let output = run.export(&[]).unwrap();
    assert!(names.iter().all(|n| !output.contains(n)));
    let rendered: std::collections::BTreeSet<_> = output.lines().collect();
    assert_eq!(rendered.len(), 60, "one distinct pseudonym per key");
}

/// Grammatical words, some of them also listed given names.
#[test]
fn grammatical_words_never_become_names_nor_questions() {
    let mut run = Run::new(
        "Si Monsieur Varnel vient. Sa demande est là. Son conseil écrit. Car Varnel paie.",
        &[
            ("person", "Si"),
            ("person", "Sa"),
            ("person", "Son"),
            ("person", "Car"),
        ],
    );
    let plan = run.plan();
    let keys: Vec<_> = plan
        .keys
        .iter()
        .map(|k| (k.key.as_str(), k.question))
        .collect();
    assert_eq!(keys, [("varnel", false)]);
    let output = run.export(&[]).unwrap();
    for kept in ["Si Monsieur ", "Sa demande", "Son conseil", "Car "] {
        assert!(output.contains(kept), "{kept}");
    }
    assert!(!output.contains("Varnel"));
}

#[test]
fn the_added_civil_titles_stay_clear_and_never_become_keys() {
    let text = "Mr Varnel, Mr. Varnel, MM. Varnel, Melle Varnel, Vve Varnel, \
                Prof. Varnel et Docteure Varnel.";
    let mut run = Run::new(
        text,
        &[
            ("person", "Mr Varnel"),
            ("person", "Vve"),
            ("person", "Prof"),
        ],
    );
    let plan = run.plan();
    let keys: Vec<_> = plan.keys.iter().map(|k| k.key.as_str()).collect();
    assert_eq!(keys, ["varnel"]);
    let output = run.export(&[]).unwrap();
    for title in [
        "Mr ",
        "Mr. ",
        "MM. ",
        "Melle ",
        "Vve ",
        "Prof. ",
        "Docteure ",
    ] {
        assert!(output.contains(title), "{title}");
    }
    assert!(!output.contains("Varnel"));
}
