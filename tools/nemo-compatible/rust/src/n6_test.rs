use super::*;

fn obs(
    id: &str,
    value: &str,
    label: &str,
    start: usize,
    source: &str,
    instance: &str,
    score: Option<f64>,
) -> Observation {
    Observation {
        detection_result_id: format!("result-{source}-{instance}"),
        observation_id: id.into(),
        source_text_ref: SourceTextRef {
            record_id: "record".into(),
            field_id: "text".into(),
        },
        value: value.into(),
        label: label.into(),
        start_position: start,
        end_position: start + value.chars().count(),
        source_kind: source.into(),
        source_instance: instance.into(),
        admission_route: if source == "initial_detector" {
            AdmissionRoute::LlmValidation
        } else {
            AdmissionRoute::DirectAcceptance
        },
        native_score: score,
    }
}

fn accept(o: &Observation) -> AdmissionResult {
    AdmissionResult {
        observation_ref: o.observation_ref(),
        route: o.admission_route,
        status: AdmissionStatus::Accepted,
        effective_label: Some(o.label.clone()),
        reason: if o.admission_route == AdmissionRoute::LlmValidation {
            AdmissionReason::ValidatorKeep
        } else {
            AdmissionReason::DirectAcceptance
        },
    }
}

fn fallback(o: &Observation) -> AdmissionResult {
    AdmissionResult {
        observation_ref: o.observation_ref(),
        route: o.admission_route,
        status: AdmissionStatus::FallbackProtected,
        effective_label: Some(o.label.clone()),
        reason: AdmissionReason::MissingDecisionFallback,
    }
}

#[test]
fn materializes_unicode_characters_and_preserves_coalesced_authority() {
    let source = "🧪Straße";
    let o = obs(
        "o1",
        "Straße",
        "\u{1c}Straße ",
        1,
        "initial_detector",
        "g",
        Some(0.9),
    );
    let regex = obs("o2", "Straße", "STRASSE", 1, "regex_user", "r", None);
    let augmentation = obs("o3", "Straße", "strasse", 1, "augmenter", "a", Some(0.3));
    let seeds = materialize_admitted_candidates(
        source,
        &[o.clone(), regex.clone()],
        &[fallback(&o), accept(&regex)],
    )
    .unwrap();
    let aug = materialize_admitted_candidates(
        source,
        std::slice::from_ref(&augmentation),
        &[accept(&augmentation)],
    )
    .unwrap();
    let result = merge_and_finalize(seeds, aug, None, &[]).unwrap();
    let c = &result.coalesced[0];
    assert_eq!(c.label, "strasse");
    assert_eq!(c.lineage.len(), 3);
    assert_eq!(c.accepted_origins.len(), 2);
    assert_eq!(
        c.native_scores.iter().map(|n| n.score).collect::<Vec<_>>(),
        [0.3]
    );
    assert!(c.has_fallback_protection);
    let entity = &result.final_entities.entities[0];
    assert_eq!(entity.id, "strasse_1_7");
    assert_eq!(entity.source, "regex_user");
    // Score is projected across accepted provenance, even if representative source has none.
    assert_eq!(entity.score, 0.3);
}

#[test]
fn checks_authority_coverage_and_source_provenance() {
    let o = obs("o1", "é", "name", 1, "initial_detector", "g", Some(0.8));
    let admission = accept(&o);
    assert!(materialize_admitted_candidates("⛄é", std::slice::from_ref(&o), &[]).is_err());
    assert!(
        materialize_admitted_candidates(
            "⛄é",
            std::slice::from_ref(&o),
            &[admission.clone(), admission.clone()]
        )
        .is_err()
    );
    assert!(
        materialize_admitted_candidates(
            "⛄e",
            std::slice::from_ref(&o),
            std::slice::from_ref(&admission)
        )
        .is_err()
    );
    let mut conflicting = o.clone();
    conflicting.observation_id = "o2".into();
    conflicting.source_instance = "wrong component".into();
    assert!(
        materialize_admitted_candidates(
            "⛄é",
            &[o.clone(), conflicting.clone()],
            &[admission, accept(&conflicting)]
        )
        .is_err()
    );
    assert_eq!(
        representative_source(
            &materialize_admitted_candidates("⛄é", std::slice::from_ref(&o), &[fallback(&o)])
                .unwrap()[0]
        ),
        "fallback"
    );
}

#[test]
fn longer_span_wins_before_admission_rank_and_publication_filter_does_not_rerank() {
    let text = "abcdefgh";
    let left = obs("left", "abcd", "left", 0, "regex_user", "r", None);
    let right = obs("right", "efgh", "right", 4, "regex_user", "r", None);
    let large = obs(
        "large",
        "abcdef",
        "large",
        0,
        "initial_detector",
        "g",
        Some(0.99),
    );
    let candidates = materialize_admitted_candidates(
        text,
        &[left.clone(), large.clone(), right.clone()],
        &[accept(&left), fallback(&large), accept(&right)],
    )
    .unwrap();
    let result = merge_and_finalize(candidates, vec![], None, &["LARGE".into()]).unwrap();
    assert_eq!(
        result
            .reconciled
            .iter()
            .map(|c| c.label.as_str())
            .collect::<Vec<_>>(),
        ["large"]
    );
    assert!(result.final_entities.entities.is_empty());
    let touching = materialize_admitted_candidates(
        text,
        &[left.clone(), right.clone()],
        &[accept(&left), accept(&right)],
    )
    .unwrap();
    let keep = merge_and_finalize(touching, vec![], None, &[]).unwrap();
    assert_eq!(
        keep.reconciled
            .iter()
            .map(|c| c.label.as_str())
            .collect::<Vec<_>>(),
        ["left", "right"]
    );
}

#[test]
fn equal_bounds_compare_scores_only_in_single_shared_calibration_domain() {
    let text = "May";
    let a = obs("a", "May", "city", 0, "initial_detector", "g", Some(0.4));
    let b = obs("b", "May", "name", 0, "initial_detector", "g", Some(0.8));
    let c = obs(
        "c",
        "May",
        "postal",
        0,
        "initial_detector",
        "different",
        Some(0.9),
    );
    let aug = obs("d", "May", "a", 0, "augmenter", "aug", Some(1.0));
    let winner = |observations: &[&Observation]| {
        let admissions: Vec<_> = observations.iter().map(|o| accept(o)).collect();
        let owned: Vec<_> = observations.iter().map(|o| (*o).clone()).collect();
        let candidates = materialize_admitted_candidates(text, &owned, &admissions).unwrap();
        merge_and_finalize(candidates, vec![], None, &[])
            .unwrap()
            .reconciled[0]
            .label
            .clone()
    };
    assert_eq!(winner(&[&a, &b, &aug]), "name");
    assert_eq!(winner(&[&a, &b, &c, &aug]), "city");
    assert_eq!(winner(&[&aug, &c, &b, &a]), "city");
}

#[test]
fn casefold_matches_unicode_expansions_not_just_lowercase() {
    assert_eq!(normalize_candidate_label("\u{1c}ſTRaẞe\u{85}"), "strasse");
    assert_eq!(
        normalize_candidate_label("ΣΟΣ ﬁ İ µ Ꭰꭰ"),
        "σοσ fi i\u{307} μ ᎠᎠ"
    );
    assert_eq!(normalize_candidate_label(""), "");
}
