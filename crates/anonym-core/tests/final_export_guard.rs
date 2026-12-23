use anonym_core::{
    inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
    txt::{Category, DictionarySnapshot, ReviewDecision, TxtError, TxtSession, process},
};

struct Model<'a>(&'a [(&'a str, &'a str, f32)]);
impl InferenceEngine for Model<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(self
            .0
            .iter()
            .map(|&(surface, label, score)| {
                let start = input.text.find(surface).unwrap();
                EntitySpan {
                    start,
                    end: start + surface.len(),
                    label: label.into(),
                    score,
                }
            })
            .collect())
    }
}

#[test]
fn raw_name_and_generated_alias_component_are_not_confused() {
    let mut session = TxtSession::with_seed([74; 32]);
    let b = "Alba Verdejon";
    let first = process(
        b.as_bytes(),
        &mut Model(&[(b, "person", 0.97)]),
        &mut session,
    )
    .unwrap();
    let alias_b = String::from_utf8(first.bytes).unwrap();
    let alias_first = alias_b.split_whitespace().next().unwrap();
    let a = format!("{alias_first} Rochedor");
    let source = format!("{a} écrit. {b} signe. Copie : {alias_first}.");
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Model(&[(&a, "person", 0.97), (b, "person", 0.97)]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    assert_eq!(
        report
            .resolve_export_review(
                source.as_bytes(),
                &plan,
                &vec![ReviewDecision::Automatic; plan.pending.len()],
                &known
            )
            .unwrap(),
        1
    );
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains(&format!("{alias_b} signe.")));
    assert!(output.contains("Copie : [IDENTITE_A_VERIFIER_"));
    assert!(!output.contains(&format!("Copie : {alias_first}.")));
    let snapshot: DictionarySnapshot =
        serde_json::from_slice(&serde_json::to_vec(&session.snapshot()).unwrap()).unwrap();
    assert_eq!(
        TxtSession::from_snapshot(snapshot)
            .unwrap()
            .restore(output)
            .plain_text,
        source
    );
}

#[test]
fn leaves_a_common_lowercase_word_and_never_joins_uncertain_names() {
    let source = "Rose Rochedor répond. Pierre Rochedor confirme. rose décorative. Copie : Rochedor. Annexe : Rochedor.";
    let mut session = TxtSession::with_seed([75; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Model(&[
                ("Rose Rochedor", "person", 0.97),
                ("Pierre Rochedor", "person", 0.97),
            ]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    assert_eq!(
        report
            .resolve_export_review(
                source.as_bytes(),
                &plan,
                &vec![ReviewDecision::Automatic; plan.pending.len()],
                &known
            )
            .unwrap(),
        2
    );
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(output.contains("rose décorative."));
    let marker: Vec<_> = output
        .match_indices("[IDENTITE_A_VERIFIER_")
        .map(|(i, _)| &output[i..i + output[i..].find(']').unwrap() + 1])
        .collect();
    assert_eq!(marker.len(), 2);
    assert_ne!(marker[0], marker[1]);
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn explicitly_masks_each_ambiguous_person_without_attributing_an_identity() {
    let source = "Rose Rochedor répond. Pierre Rochedor confirme. Copie : Mme Rochedor. Annexe : Mme Rochedor. Total : 36,40 €.";
    let mut session = TxtSession::with_seed([75; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Model(&[
                ("Rose Rochedor", "person", 0.97),
                ("Pierre Rochedor", "person", 0.97),
            ]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 2);
    for pending in &plan.pending {
        assert_eq!(
            serde_json::to_value(pending).unwrap()["canMaskAmbiguousPerson"],
            true
        );
    }
    let action = ReviewDecision::MaskAmbiguousPerson;
    assert_eq!(
        serde_json::to_value(action).unwrap()["action"],
        "mask_ambiguous_person"
    );
    let decisions = [action, action];
    let historical = plan.restore_decisions(&plan.historical_keys(), &decisions);
    assert!(
        historical
            .iter()
            .all(|choice| matches!(choice, Some(ReviewDecision::MaskAmbiguousPerson)))
    );
    let known = report.clone();
    assert_eq!(
        report.resolve_export_review(source.as_bytes(), &plan, &[action], &known),
        Err(TxtError::ReviewRequired)
    );
    report
        .resolve_export_review(source.as_bytes(), &plan, &decisions, &known)
        .unwrap();
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.contains("Rochedor"));
    assert!(output.contains("Total : 36,40 €."));
    let markers: Vec<_> = output
        .split_whitespace()
        .filter(|value| value.starts_with("[IDENTITE_A_VERIFIER_"))
        .collect();
    assert_eq!(markers.len(), 2);
    assert_ne!(markers[0], markers[1]);
    assert_eq!(result.restore(output).plain_text, source);
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(output)
            .plain_text,
        source
    );
}

#[test]
fn neutral_person_action_does_not_clear_an_identifier_review() {
    let source = "IBAN : FR14-2004. Total : 36,40 €.";
    let session = TxtSession::with_seed([76; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Model(&[("FR14-2004", "iban", 0.98)]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 1);
    assert_eq!(report.identifier_reviews()[0].category(), Category::Iban);
    assert_eq!(
        serde_json::to_value(&plan.pending[0]).unwrap()["canMaskAmbiguousPerson"],
        false
    );
    let known = report.clone();
    assert_eq!(
        report.resolve_export_review(
            source.as_bytes(),
            &plan,
            &[ReviewDecision::MaskAmbiguousPerson],
            &known
        ),
        Err(TxtError::InvalidSpan)
    );
    assert_eq!(report.identifier_reviews().len(), 1);
}

#[test]
fn critical_value_cannot_be_excluded_and_the_guard_is_replayed_after_edits() {
    let source = "IBAN : FR76 3000 6000 0112 3456 7890 189";
    let mut session = TxtSession::with_seed([76; 32]);
    let mut report = session.detect(source.as_bytes(), &mut Model(&[])).unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    assert!(
        known
            .entities
            .iter()
            .any(|d| d.category() == Category::Iban)
    );
    report.entities.clear();
    let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
    assert_eq!(
        report.resolve_export_review(source.as_bytes(), &plan, &decisions, &known),
        Err(TxtError::UnmaskedCritical)
    );
    report = known.clone();
    report
        .resolve_export_review(source.as_bytes(), &plan, &decisions, &known)
        .unwrap();
    report.entities.clear();
    assert!(matches!(
        session.rewrite(source.as_bytes(), report),
        Err(TxtError::UnmaskedSensitive)
    ));
}

#[test]
fn retains_source_whitespace_and_rejects_a_stale_source() {
    let source = "Mme Alba Rochedor répond. Copie : ALBA\u{a0}ROCHEDOR.";
    let mut session = TxtSession::with_seed([77; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Model(&[("Alba Rochedor", "person", 0.69)]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    let choices = vec![ReviewDecision::Automatic; plan.pending.len()];
    assert_eq!(
        report.resolve_export_review(b"other", &plan, &choices, &known),
        Err(TxtError::StaleReport)
    );
    report
        .resolve_export_review(source.as_bytes(), &plan, &choices, &known)
        .unwrap();
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert_eq!(
        source.matches('\u{a0}').count(),
        output.matches('\u{a0}').count()
    );
    assert_eq!(result.restore(output).plain_text, source);
    assert!(output.contains("[IDENTITE_A_VERIFIER_"));
    let fresh = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(fresh.restore(output).plain_text, source);
}

#[test]
fn literal_components_remain_checked_when_a_full_match_crosses_a_replacement() {
    let source = "Alba Rochedor confirme. Copie : ALBA ROCHEDOR.";
    let mut session = TxtSession::with_seed([78; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Model(&[("Alba Rochedor", "person", 0.83), ("ALBA", "person", 0.93)]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    assert!(report.identifier_reviews().is_empty());
    assert_eq!(
        report
            .resolve_export_review(source.as_bytes(), &plan, &[], &known)
            .unwrap(),
        1
    );
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!output.contains("ROCHEDOR"));
    assert!(output.contains("[IDENTITE_A_VERIFIER_"));
    assert_eq!(result.restore(output).plain_text, source);
}

#[test]
fn a_neutral_marker_is_not_an_identity_anchor_in_the_next_document() {
    let source = "Alba Rochedor confirme. Copie : Rochedor.";
    let mut session = TxtSession::with_seed([79; 32]);
    let mut first = session
        .detect(
            source.as_bytes(),
            &mut Model(&[("Alba Rochedor", "person", 0.96)]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut first)
        .unwrap();
    let known = first.clone();
    first
        .resolve_export_review(
            source.as_bytes(),
            &plan,
            &vec![ReviewDecision::Automatic; plan.pending.len()],
            &known,
        )
        .unwrap();
    let initial = session.rewrite(source.as_bytes(), first).unwrap();
    let mut session = TxtSession::from_snapshot(session.snapshot()).unwrap();
    let source = "Rochedor répond.";
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut Model(&[("Rochedor", "person", 0.98)]),
        )
        .unwrap();
    assert!(
        session
            .prepare_review(source.as_bytes(), &mut report)
            .unwrap()
            .pending
            .is_empty()
    );
    let result = session.rewrite(source.as_bytes(), report).unwrap();
    assert!(!String::from_utf8_lossy(&result.bytes).contains("[IDENTITE_A_VERIFIER_"));
    assert_eq!(
        session
            .restore(&String::from_utf8_lossy(&initial.bytes))
            .plain_text,
        "Alba Rochedor confirme. Copie : Rochedor."
    );
}

#[test]
fn identity_card_uses_the_same_closed_export_and_restoration_guards() {
    let source = "Pièce jointe — Carte nationale d’identité : ZZZ98761X\nPrix retenu : 36,40 €\n";
    let mut session = TxtSession::with_seed([91; 32]);
    let mut report = session.detect(source.as_bytes(), &mut Model(&[])).unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    assert!(
        known
            .entities
            .iter()
            .any(|d| d.category() == Category::IdentityCard)
    );
    report.entities.clear();
    let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
    assert_eq!(
        report.resolve_export_review(source.as_bytes(), &plan, &decisions, &known),
        Err(TxtError::UnmaskedCritical)
    );
    let mut report = known.clone();
    report
        .resolve_export_review(source.as_bytes(), &plan, &decisions, &known)
        .unwrap();
    let export = session.rewrite(source.as_bytes(), report).unwrap();
    let text = std::str::from_utf8(&export.bytes).unwrap();
    assert!(!text.contains("ZZZ98761X"));
    assert!(text.contains("Prix retenu : 36,40 €"));
    assert_eq!(export.restore(text).plain_text, source);
    let restored = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert!(
        restored
            .mappings()
            .any(|m| m.category == Category::IdentityCard && m.original == "ZZZ98761X")
    );
}

#[test]
fn explicit_mapping_edits_preserve_historical_restoration() {
    use anonym_core::txt::{ByteSpan, MappingEdit, MappingTarget};
    let names = [
        ("Alice Monval", "person", 0.97),
        ("Marc Bruneval", "person", 0.97),
    ];
    let source = "Alice Monval écrit. Marc Bruneval répond.";
    let span = |value: &str| {
        let start = source.find(value).unwrap();
        ByteSpan {
            start,
            end: start + value.len(),
        }
    };
    let mut session = TxtSession::with_seed([42; 32]);
    let first = process(source.as_bytes(), &mut Model(&names), &mut session).unwrap();
    let revision_one = session.snapshot();
    let mut report = session
        .detect(source.as_bytes(), &mut Model(&names))
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    report
        .resolve_export_review(
            source.as_bytes(),
            &plan,
            &vec![ReviewDecision::Automatic; plan.pending.len()],
            &known,
        )
        .unwrap();
    let anchor = span(names[0].0);
    let other = span(names[1].0);
    let edit = MappingEdit {
        span: other,
        target: MappingTarget::New { anchor },
    };
    assert!(matches!(
        report.apply_mapping(&plan, std::slice::from_ref(&edit)),
        Err(TxtError::InvalidSpan)
    ));
    assert!(matches!(
        report.apply_mapping(
            &plan,
            &[MappingEdit {
                span: anchor,
                target: MappingTarget::Existing { group: usize::MAX },
            }]
        ),
        Err(TxtError::InvalidSpan)
    ));
    assert!(matches!(
        report.apply_mapping(
            &plan,
            &[MappingEdit {
                span: ByteSpan { start: 1, end: 4 },
                target: MappingTarget::New { anchor },
            }]
        ),
        Err(TxtError::InvalidSpan)
    ));
    report
        .apply_mapping(
            &plan,
            &[
                MappingEdit {
                    span: anchor,
                    target: MappingTarget::New { anchor },
                },
                edit,
            ],
        )
        .unwrap();
    let second = session.rewrite(source.as_bytes(), report).unwrap();
    assert_ne!(first.bytes, second.bytes);
    let before = String::from_utf8(first.bytes).unwrap();
    let after = String::from_utf8(second.bytes).unwrap();
    assert!(!after.contains(names[0].0) && !after.contains(names[1].0));
    assert_eq!(session.restore(&after).plain_text, source);
    // The later dictionary still restores the earlier export.
    assert_eq!(session.restore(&before).plain_text, source);
    assert_eq!(
        TxtSession::from_snapshot(revision_one)
            .unwrap()
            .restore(&before)
            .plain_text,
        source
    );
}

#[test]
fn explicit_alias_replacement_validates_collisions_and_keeps_each_export_restorable() {
    use anonym_core::txt::{ByteSpan, MappingEdit, MappingTarget};
    let names = [
        ("Alice Monval", "person", 0.97),
        ("Marc Bruneval", "person", 0.97),
    ];
    let source = "Alice Monval écrit. Marc Bruneval répond.";
    let anchor = ByteSpan {
        start: 0,
        end: names[0].0.len(),
    };
    let mut session = TxtSession::with_seed([44; 32]);
    let first = process(source.as_bytes(), &mut Model(&names), &mut session).unwrap();
    let revision_bytes = serde_json::to_vec(&session.snapshot()).unwrap();
    let revision_one = || serde_json::from_slice::<DictionarySnapshot>(&revision_bytes).unwrap();
    let (fresh, plan) = {
        let mut report = session
            .detect(source.as_bytes(), &mut Model(&names))
            .unwrap();
        let plan = session
            .prepare_review(source.as_bytes(), &mut report)
            .unwrap();
        let known = report.clone();
        let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
        report
            .resolve_export_review(source.as_bytes(), &plan, &decisions, &known)
            .unwrap();
        (report, plan)
    };
    let use_alias = |alias: Option<&str>, generation| {
        let mut report = fresh.clone();
        let edits = [MappingEdit {
            span: anchor,
            target: MappingTarget::Replacement {
                anchor,
                generation,
                alias: alias.map(str::to_owned),
            },
        }];
        report.apply_mapping(&plan, &edits).map(|()| report)
    };
    assert!(matches!(
        use_alias(Some("Léa\nColin"), 1),
        Err(TxtError::InvalidSpan)
    ));
    assert!(matches!(use_alias(None, 0), Err(TxtError::InvalidSpan)));
    assert!(matches!(
        use_alias(Some("Thaïs de Rivecourt"), 1),
        Err(TxtError::InvalidSpan)
    ));
    assert!(matches!(
        session.rewrite(
            source.as_bytes(),
            use_alias(Some("Marc Bruneval"), 1).unwrap()
        ),
        Err(TxtError::PseudonymCollision)
    ));
    let baseline = TxtSession::from_snapshot(revision_one()).unwrap();
    let mut custom = TxtSession::from_snapshot(revision_one()).unwrap();
    let manual = custom
        .rewrite(
            source.as_bytes(),
            use_alias(Some("Thaïs Rivecourt"), 1).unwrap(),
        )
        .unwrap();
    let output_manual = String::from_utf8(manual.bytes).unwrap();
    assert!(output_manual.contains("Thaïs Rivecourt"));
    assert_eq!(custom.restore(&output_manual).plain_text, source);
    let mut regen = TxtSession::from_snapshot(revision_one()).unwrap();
    let generated = regen
        .rewrite(source.as_bytes(), use_alias(None, 2).unwrap())
        .unwrap();
    let output_generated = String::from_utf8(generated.bytes).unwrap();
    let previous = String::from_utf8(first.bytes).unwrap();
    assert_ne!(previous, output_generated);
    assert_ne!(output_manual, output_generated);
    assert_eq!(regen.restore(&output_generated).plain_text, source);
    assert_eq!(baseline.restore(&previous).plain_text, source);
    // After a changed pseudonym, typed or generated, the earlier one stays.
    assert_eq!(custom.restore(&previous).plain_text, source);
    assert_eq!(regen.restore(&previous).plain_text, source);
}

#[test]
fn explicit_location_group_is_reversible_and_never_accepts_another_category() {
    use anonym_core::txt::{ByteSpan, MappingEdit, MappingTarget};

    let source = "Valfroide accueille Albremont. Alice Monval signe.";
    let fixture = [
        ("Valfroide", "location", 0.97),
        ("Albremont", "location", 0.97),
        ("Alice Monval", "person", 0.97),
    ];
    let span = |value: &str| {
        let start = source.find(value).unwrap();
        ByteSpan {
            start,
            end: start + value.len(),
        }
    };
    let mut session = TxtSession::with_seed([42; 32]);
    let first = process(source.as_bytes(), &mut Model(&fixture), &mut session).unwrap();
    let historical = session.snapshot();
    let mut report = session
        .detect(source.as_bytes(), &mut Model(&fixture))
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    let known = report.clone();
    report
        .resolve_export_review(source.as_bytes(), &plan, &[], &known)
        .unwrap();

    let anchor = span("Valfroide");
    let suggestion = session
        .suggest_review_alias(source.as_bytes(), &report, anchor, Category::Location, &[])
        .unwrap();
    let target = MappingTarget::Replacement {
        anchor,
        generation: 1,
        alias: Some(suggestion.alias),
    };
    let edit = |value: &str| MappingEdit {
        span: span(value),
        target: target.clone(),
    };
    assert!(matches!(
        report.apply_mapping(&plan, &[edit("Valfroide"), edit("Alice Monval")]),
        Err(TxtError::InvalidSpan)
    ));
    report
        .apply_mapping(&plan, &[edit("Valfroide"), edit("Albremont")])
        .unwrap();
    let second = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&second.bytes).unwrap();
    assert_eq!(output.matches(&suggestion.rendered).count(), 2);
    assert!(!output.contains("Valfroide") && !output.contains("Albremont"));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(output).plain_text, source);
    let old_output = std::str::from_utf8(&first.bytes).unwrap();
    let historical = TxtSession::from_snapshot(historical).unwrap();
    assert_eq!(historical.restore(old_output).plain_text, source);
    assert!(reopened.preserves(&historical));
    assert_ne!(first.bytes, second.bytes);
}

#[test]
fn explicit_alias_keeps_the_destination_spelling_after_an_earlier_mention_is_linked() {
    use anonym_core::txt::{ByteSpan, Category, Detection, MappingEdit, MappingTarget};
    let text = "Le gabarit reste à relire. Cette page porte un repère de suivi.";
    let span = |word: &str| {
        let start = text.find(word).unwrap();
        ByteSpan {
            start,
            end: start + word.len(),
        }
    };
    let moved = span("gabarit");
    let destination = span("repère");
    let session = TxtSession::with_seed([44; 32]);
    let mut report = session.detect(text.as_bytes(), &mut Model(&[])).unwrap();
    let plan = session
        .prepare_review(text.as_bytes(), &mut report)
        .unwrap();
    let suggestion = session
        .suggest_review_alias(text.as_bytes(), &report, destination, Category::Person, &[])
        .unwrap();
    let mut resolved = report.clone();
    resolved
        .resolve_export_review(text.as_bytes(), &plan, &[], &report)
        .unwrap();
    resolved
        .entities
        .extend([moved, destination].map(|span| Detection::manual(span, Category::Person)));
    let target = MappingTarget::Replacement {
        anchor: destination,
        generation: 1,
        alias: Some(suggestion.alias),
    };
    resolved
        .apply_mapping(
            &plan,
            &[moved, destination].map(|span| MappingEdit {
                span,
                target: target.clone(),
            }),
        )
        .unwrap();
    let mut session = session;
    let rewritten = session.rewrite(text.as_bytes(), resolved).unwrap();
    let output = String::from_utf8(rewritten.bytes).unwrap();
    let restored = session.restore(&output);
    assert_eq!(restored.plain_text, text);
    let at_destination = restored
        .segments
        .iter()
        .find(|segment| segment.original_pseudonym.is_some() && segment.text == "repère")
        .and_then(|segment| segment.original_pseudonym.as_deref());
    assert_eq!(at_destination, Some(suggestion.rendered.as_str()));
}

struct AllOccurrences<'a>(&'a [(&'a str, f32)]);

impl InferenceEngine for AllOccurrences<'_> {
    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        Ok(self
            .0
            .iter()
            .flat_map(|&(value, score)| {
                input
                    .text
                    .match_indices(value)
                    .map(move |(start, _)| EntitySpan {
                        start,
                        end: start + value.len(),
                        label: "person".to_owned(),
                        score,
                    })
            })
            .collect())
    }
}

#[test]
fn same_full_spelling_with_contradictory_titles_stays_protected_without_merging() {
    let source = "M. Alex Bredon confirme.\nMme Alex Bredon signe.\n";
    let mut session = TxtSession::with_seed([41; 32]);
    let first = "Alex Bredon confirme.";
    let original = process(
        first.as_bytes(),
        &mut AllOccurrences(&[("Alex Bredon", 0.97)]),
        &mut session,
    )
    .unwrap();
    let historical = TxtSession::from_snapshot(session.snapshot()).unwrap();

    let report = session
        .detect(
            source.as_bytes(),
            &mut AllOccurrences(&[("Alex Bredon", 0.97)]),
        )
        .unwrap();
    assert!(report.entities.is_empty());
    assert_eq!(report.identifier_reviews().len(), 2);
    let basis = anonym_core::txt::ReviewBasis::capture(&report).unwrap();
    let mut legacy = serde_json::to_value(&basis).unwrap();
    legacy.as_object_mut().unwrap().remove("homonym_reviews");
    let legacy: anonym_core::txt::ReviewBasis = serde_json::from_value(legacy).unwrap();
    let mut restored_legacy = legacy
        .restore(source.as_bytes(), &historical, &session)
        .unwrap();
    let historical_plan = session
        .prepare_review(source.as_bytes(), &mut restored_legacy)
        .unwrap();
    assert!(
        historical_plan
            .pending
            .iter()
            .all(|item| !item.candidates.is_empty()),
        "older reviews keep their recorded owner choices"
    );
    let mut tampered = serde_json::to_value(&basis).unwrap();
    tampered["homonym_reviews"] = serde_json::json!([{"start": 0, "end": 1}]);
    let tampered: anonym_core::txt::ReviewBasis = serde_json::from_value(tampered).unwrap();
    assert!(matches!(
        tampered.restore(source.as_bytes(), &historical, &session),
        Err(TxtError::Integrity)
    ));
    let persisted = serde_json::to_vec(&basis).unwrap();
    let basis: anonym_core::txt::ReviewBasis = serde_json::from_slice(&persisted).unwrap();
    let known = basis
        .restore(source.as_bytes(), &historical, &session)
        .unwrap();
    let mut reloaded = known.clone();
    let plan = session
        .prepare_review(source.as_bytes(), &mut reloaded)
        .unwrap();
    assert_eq!(plan.pending.len(), 2);
    assert!(plan.pending.iter().all(|item| {
        let wire = serde_json::to_value(item).unwrap();
        item.candidates.is_empty()
            && wire["canExcludeAsFalsePositive"] == false
            && wire["canMaskAmbiguousPerson"] == true
    }));
    assert_eq!(
        reloaded
            .resolve_export_review(
                source.as_bytes(),
                &plan,
                &[ReviewDecision::Automatic; 2],
                &known
            )
            .unwrap(),
        2
    );
    let output = session.rewrite(source.as_bytes(), reloaded).unwrap();
    let output_text = std::str::from_utf8(&output.bytes).unwrap();
    let masks: Vec<_> = output_text
        .split_whitespace()
        .filter(|value| value.starts_with("[IDENTITE_A_VERIFIER_"))
        .collect();
    assert_eq!(masks.len(), 2);
    assert_ne!(masks[0], masks[1]);
    assert_eq!(output.restore(output_text).plain_text, source);
    assert_eq!(
        historical
            .restore(std::str::from_utf8(&original.bytes).unwrap())
            .plain_text,
        first
    );
}

#[test]
fn the_guard_reports_a_contextual_disagreement_without_waiving_protection() {
    let source = "Claire Maire confirme.\nFonction : Maire.\n";
    let mut session = TxtSession::with_seed([41; 32]);
    let known = session
        .detect(
            source.as_bytes(),
            &mut AllOccurrences(&[("Claire Maire", 0.98), ("Maire", 0.89)]),
        )
        .unwrap();
    let mut report = known.clone();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert!(plan.pending.is_empty());
    assert_eq!(
        report
            .resolve_export_review(source.as_bytes(), &plan, &[], &known)
            .unwrap(),
        1
    );
    let [span] = report.guard_context_conflicts() else {
        panic!("expected guarded role disagreement");
    };
    assert_eq!(span.start, source.rfind("Maire").unwrap());
    assert_eq!(&source[span.start..span.end], "Maire");
    let output = session.rewrite(source.as_bytes(), report).unwrap();
    assert_eq!(
        output
            .restore(std::str::from_utf8(&output.bytes).unwrap())
            .plain_text,
        source
    );
}

#[cfg(feature = "local-llm")]
#[test]
#[ignore = "requires the exact pinned local GGUF model"]
fn real_contextual_model_advice_does_not_authorize_review_or_change_restoration() {
    use anonym_core::txt::contextual::{
        LocalContextualValidator, Sensitivity, SuggestedDecision, advise_review,
    };
    let path = std::env::var_os("PSEUDOCRAFT_CONTEXTUAL_GGUF").expect("pin the local test asset");
    let validator = LocalContextualValidator::load(std::path::Path::new(&path)).unwrap();
    let source = "M. Alex Bredon confirme. Mme Alex Bredon signe. 36,40 €.";
    let mut session = TxtSession::with_seed([41; 32]);
    let mut report = session
        .detect(
            source.as_bytes(),
            &mut AllOccurrences(&[("Alex Bredon", 0.97)]),
        )
        .unwrap();
    let plan = session
        .prepare_review(source.as_bytes(), &mut report)
        .unwrap();
    assert_eq!(plan.pending.len(), 2);

    let advice = advise_review(&validator, source, &plan);
    assert_eq!(advice.len(), 2);
    assert!(advice.iter().all(|advice| {
        advice.sensitivity == Sensitivity::Sensitive
            && advice.category == Some(Category::Person)
            && advice.suggestion == SuggestedDecision::Protect
            && source.get(advice.span.start..advice.span.end) == Some("Alex Bredon")
    }));
    assert!(matches!(
        session.rewrite(source.as_bytes(), report.clone()),
        Err(TxtError::ReviewRequired)
    ));

    let known = report.clone();
    report
        .resolve_export_review(
            source.as_bytes(),
            &plan,
            &[ReviewDecision::MaskAmbiguousPerson; 2],
            &known,
        )
        .unwrap();
    let output = session.rewrite(source.as_bytes(), report).unwrap();
    let output = std::str::from_utf8(&output.bytes).unwrap();
    assert!(!output.contains("Alex Bredon"));
    assert!(output.contains("36,40 €"));
    assert_eq!(session.restore(output).plain_text, source);
}
