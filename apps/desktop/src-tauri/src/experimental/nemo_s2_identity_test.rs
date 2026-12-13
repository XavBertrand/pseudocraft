// Windows qualification, public synthetic corpus only. No surfaces, aliases, offsets,
// model observations or examples leave the process; the workflow reports counts only.
use anonym_core::txt::{ByteSpan, ProcessingResult, ReviewPlan};
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Deserialize)]
struct IdentityOracle {
    id: String,
    spans: Vec<IdentityGold>,
}

#[derive(serde::Deserialize)]
struct IdentityGold {
    start: usize,
    end: usize,
    surface: String,
    status: String,
    category: String,
    critical: bool,
    identity: Option<String>,
    possible_identities: Option<Vec<String>>,
}

impl IdentityGold {
    fn span(&self) -> ByteSpan {
        ByteSpan {
            start: self.start,
            end: self.end,
        }
    }

    fn is_category(&self, category: Category) -> bool {
        matches!(
            (self.category.as_str(), category),
            ("person", Category::Person) | ("organization", Category::Organization)
        )
    }
}

type Counts = BTreeMap<&'static str, usize>;
type Groups = BTreeMap<ByteSpan, ByteSpan>;

#[derive(serde::Deserialize)]
struct QualificationSnapshot {
    reviewed: Vec<QualificationAssignment>,
}

#[derive(serde::Deserialize)]
struct QualificationAssignment {
    category: Category,
    original: String,
    owner: String,
    pseudonym: String,
}

type Slices = BTreeMap<&'static str, Counts>;
type Edge = (ByteSpan, ByteSpan);

fn ordered_edge(a: ByteSpan, b: ByteSpan) -> Edge {
    (a.min(b), a.max(b))
}

// Mirrors matchingPassages in the existing UI: exact surface, same reason and
// category, and the same nonempty ordered list of compatible candidates.
fn historical_cohort(
    text: &str,
    rows: &[anonym_core::txt::Detection],
    plan: &ReviewPlan,
) -> BTreeSet<ByteSpan> {
    let mut buckets = BTreeMap::<_, Vec<ByteSpan>>::new();
    for (row, choice) in rows.iter().zip(&plan.pending) {
        if choice.candidates.is_empty() || choice.candidates.iter().any(|c| !c.compatible) {
            continue;
        }
        let span = row.span();
        buckets
            .entry((
                &text[span.start..span.end],
                choice.reason as u8,
                row.category(),
                choice.candidates.iter().map(|c| c.id).collect::<Vec<_>>(),
            ))
            .or_default()
            .push(span);
    }
    buckets
        .into_values()
        .filter(|spans| spans.len() > 1)
        .flatten()
        .collect()
}

fn group_histogram(groups: &Groups, histogram: &mut BTreeMap<usize, usize>) -> usize {
    let mut groups_by_size = BTreeMap::<_, usize>::new();
    for anchor in groups.values() {
        *groups_by_size.entry(anchor).or_default() += 1;
    }
    for size in groups_by_size.values() {
        *histogram.entry(*size).or_default() += 1;
    }
    groups_by_size.len()
}

fn add_identity_count(rows: &mut Counts, key: &'static str, value: usize) {
    *rows.entry(key).or_default() += value;
}

fn score_identity_pairs(oracle: &IdentityOracle, groups: &Groups, output: &mut Slices) {
    visit_identity_pairs(oracle, |a, b, same, slices| {
        let result = match (groups.get(&a.span()), groups.get(&b.span()), same) {
            (Some(left), Some(right), true) if left == right => "correct_same",
            (Some(left), Some(right), false) if left == right => "false_merge",
            (Some(_), Some(_), true) => "false_split",
            (Some(_), Some(_), false) => "correct_distinct",
            (_, _, true) => "abstained_same",
            (_, _, false) => "abstained_distinct",
        };
        for slice in slices {
            add_identity_count(output.entry(slice).or_default(), result, 1);
        }
    });
}

fn visit_identity_pairs(
    oracle: &IdentityOracle,
    mut score: impl FnMut(&IdentityGold, &IdentityGold, bool, Vec<&'static str>),
) {
    let gold: Vec<_> = oracle
        .spans
        .iter()
        .filter(|row| row.status == "sensitive" && row.possible_identities.is_none())
        .filter_map(|row| row.identity.as_ref().map(|owner| (row, owner)))
        .collect();
    for (i, (a, a_owner)) in gold.iter().enumerate() {
        for (b, b_owner) in &gold[i + 1..] {
            let category = match (a.category.as_str(), b.category.as_str()) {
                ("person", "person") => "person",
                ("organization", "organization") => "organization",
                _ => "cross_category",
            };
            let mut slices = vec!["all", category];
            let equal = a.surface.to_lowercase() == b.surface.to_lowercase();
            if category == "person" && a_owner != b_owner && equal {
                slices.push("exact_homonym");
            }
            // Proxy only: component-like single tokens and dotted initials do
            // not change the official identity annotations.
            let partial = |r: &IdentityGold| {
                r.surface.split_whitespace().count() == 1
                    || r.surface.split_whitespace().any(|t| {
                        t.strip_suffix('.')
                            .is_some_and(|initial| initial.chars().count() == 1)
                    })
            };
            if category == "person" && (partial(a) || partial(b)) {
                slices.push("person_partial_proxy");
            } else if category == "person" && equal {
                slices.push("person_repeated_full_name_proxy");
            }
            score(a, b, a_owner == b_owner, slices);
        }
    }
}

// Individual choices are independent options, not clusters. In particular,
// offering A-B and B-C never counts as offering A-C.
fn score_individual_options(oracle: &IdentityOracle, edges: &BTreeSet<Edge>, output: &mut Slices) {
    visit_identity_pairs(oracle, |a, b, same, slices| {
        let offered = edges.contains(&ordered_edge(a.span(), b.span()));
        let result = match (offered, same) {
            (true, true) => "offered_same",
            (true, false) => "offered_distinct",
            (false, true) => "not_offered_same",
            (false, false) => "not_offered_distinct",
        };
        for slice in slices {
            add_identity_count(output.entry(slice).or_default(), result, 1);
        }
    });
}

fn identity_coverage(result: &ProcessingResult, target: ByteSpan) -> usize {
    let mut reached = target.start;
    let mut touches = false;
    for item in result.replacement_spans() {
        let span = item.source;
        if span.end <= target.start {
            continue;
        }
        if span.start >= target.end {
            break;
        }
        touches = true;
        if span.start <= reached {
            reached = reached.max(span.end);
        }
    }
    if reached >= target.end {
        2
    } else {
        usize::from(touches)
    }
}

fn retains_identity_masked_bytes(
    before: &ProcessingResult,
    after: &ProcessingResult,
    target: ByteSpan,
) -> bool {
    before.replacement_spans().iter().all(|item| {
        let start = target.start.max(item.source.start);
        let end = target.end.min(item.source.end);
        start >= end || identity_coverage(after, ByteSpan { start, end }) == 2
    })
}

fn count_identity_coverage(
    result: &ProcessingResult,
    oracle: &IdentityOracle,
    counts: &mut Counts,
) {
    for row in &oracle.spans {
        let coverage = identity_coverage(result, row.span());
        if row.status == "sensitive" {
            add_identity_count(
                counts,
                [
                    "sensitive_absent",
                    "sensitive_partial",
                    "sensitive_complete",
                ][coverage],
                1,
            );
            if row.critical {
                add_identity_count(
                    counts,
                    ["critical_absent", "critical_partial", "critical_complete"][coverage],
                    1,
                );
            }
        } else if row.status == "preserve" && coverage > 0 {
            add_identity_count(counts, "preserve_touched", 1);
        }
    }
}

// One detector pass per document. The two arms share an inspected draft, revision,
// staged dictionary, clearance policy and runtime; only recorded group selections differ.
#[test]
#[ignore = "requires pinned local GLiNER2, ONNX Runtime and frozen public DEV/REG corpus"]
fn s2_public_identity_review_qualification() {
    let corpus = PathBuf::from(
        std::env::var_os("PSEUDOCRAFT_S2_TEST_IDENTITY_CORPUS")
            .expect("checked public synthetic identity corpus"),
    );
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("cases.db");
    let mut store = Store::open_test_native(&db).unwrap();
    let mut counts = Counts::new();
    let mut before = BTreeMap::new();
    let mut advisory = BTreeMap::new();
    let mut confirmed = BTreeMap::new();
    let mut individual = BTreeMap::new();
    let mut group_sizes = BTreeMap::new();
    let mut individual_option_sizes = BTreeMap::<usize, usize>::new();
    let mut prepare_review_wall_micros = 0u128;
    let mut resolver_wall_micros = 0u128;
    let mut baseline_coverage = Counts::new();
    let mut candidate_coverage = Counts::new();
    let mut published = Vec::new();

    let docs = (1..=22)
        .map(|n| format!("DEV-{n:02}"))
        .chain((1..=4).map(|n| format!("REG-{n:02}")));
    for id in docs {
        add_identity_count(&mut counts, "documents_examined", 1);
        let source = corpus.join(format!("{id}.txt"));
        let original = fs::read(&source).unwrap();
        let text = std::str::from_utf8(&original).unwrap();
        let oracle: IdentityOracle =
            serde_json::from_slice(&fs::read(corpus.join(format!("{id}.json"))).unwrap()).unwrap();
        assert_eq!(oracle.id, id);
        for span in &oracle.spans {
            assert!(text.get(span.start..span.end) == Some(span.surface.as_str()));
            if span.possible_identities.is_some() {
                add_identity_count(&mut counts, "ambiguous_gold_not_scored", 1);
            }
        }

        let case = store.create_case(&id).unwrap();
        let head = &case.active_revision;
        score_identity_pairs(&oracle, &Groups::new(), &mut before);
        let mut draft = match inspect_s2_test_result(
            &store,
            &case.id,
            head,
            &source,
            NemoProfile::ExperimentalS2,
        ) {
            Ok(draft) => draft,
            Err(_) => {
                add_identity_count(&mut counts, "inspection_blocked_documents", 1);
                score_identity_pairs(&oracle, &Groups::new(), &mut advisory);
                score_individual_options(&oracle, &BTreeSet::new(), &mut individual);
                score_identity_pairs(&oracle, &Groups::new(), &mut confirmed);
                continue;
            }
        };
        let prepare_start = std::time::Instant::now();
        let prepared = store.prepare_txt_review(&case.id, head, &mut draft);
        prepare_review_wall_micros += prepare_start.elapsed().as_micros();
        let plan: ReviewPlan = match prepared {
            Ok(plan) => plan,
            Err(_) => {
                add_identity_count(&mut counts, "review_preparation_blocked_documents", 1);
                score_identity_pairs(&oracle, &Groups::new(), &mut advisory);
                score_individual_options(&oracle, &BTreeSet::new(), &mut individual);
                score_identity_pairs(&oracle, &Groups::new(), &mut confirmed);
                continue;
            }
        };
        resolver_wall_micros += u128::from(plan.s2_identity_elapsed_micros);
        add_identity_count(&mut counts, "review_ready_documents", 1);
        let pending = draft.report().identifier_reviews();
        assert_eq!(pending.len(), plan.pending.len());
        add_identity_count(&mut counts, "mandatory_rows", pending.len());

        let lookup = |span| pending.iter().position(|row| row.span() == span);
        let historically_groupable = historical_cohort(text, pending, &plan);
        add_identity_count(
            &mut counts,
            "historical_group_eligible_rows",
            historically_groupable.len(),
        );
        let exact_owner = |span: ByteSpan, category: Category| {
            oracle.spans.iter().find_map(|row| {
                (row.span() == span
                    && row.status == "sensitive"
                    && row.is_category(category)
                    && row.possible_identities.is_none())
                .then_some(row.identity.as_deref())
                .flatten()
            })
        };
        let mut proposed = Groups::new();
        let mut accepted = Groups::new();
        let mut selected_anchors = BTreeSet::new();
        let mut individual_edges = BTreeSet::new();
        for (item, choice) in pending.iter().zip(&plan.pending) {
            let category = item.category();
            let member = item.span();
            let options = &choice.s2_identity_suggestions;
            if !options.is_empty() {
                assert!(
                    choice.s2_identity_anchor.is_none(),
                    "individual suggestion was group eligible"
                );
                *individual_option_sizes.entry(options.len()).or_default() += 1;
                add_identity_count(&mut counts, "individual_suggestion_rows", 1);
            }
            for &owner in options {
                let index = lookup(owner).expect("individual option must stay in the same review");
                assert!(owner != member);
                assert!(pending[index].category() == category);
                assert!(
                    plan.pending[index].s2_identity_anchor.is_none()
                        && plan.pending[index].s2_identity_suggestions.is_empty(),
                    "suggestion points to a non-root occurrence"
                );
                if individual_edges.insert(ordered_edge(member, owner)) {
                    let result = match (exact_owner(member, category), exact_owner(owner, category))
                    {
                        (Some(a), Some(b)) if a == b => "individual_edge_same_identity",
                        (Some(_), Some(_)) => "individual_edge_distinct_identity",
                        _ => "individual_edge_unadjudicated",
                    };
                    add_identity_count(&mut counts, result, 1);
                }
            }
            let Some(anchor) = choice.s2_identity_anchor else {
                continue;
            };
            let index = lookup(anchor).expect("anchor must be in same review");
            assert!(anchor != member);
            assert!(pending[index].category() == item.category());
            assert!(
                plan.pending[index].s2_identity_anchor.is_none(),
                "chained anchor"
            );
            proposed.insert(anchor, anchor);
            proposed.insert(member, anchor);
            add_identity_count(&mut counts, "advisory_edges", 1);
            if !historically_groupable.contains(&member) {
                add_identity_count(
                    &mut counts,
                    "potential_group_gestures_saved_outside_legacy_cohorts",
                    1,
                );
            }
            match (
                exact_owner(anchor, item.category()),
                exact_owner(member, item.category()),
            ) {
                (Some(a), Some(b)) if a == b => {
                    accepted.insert(anchor, anchor);
                    accepted.insert(member, anchor);
                    selected_anchors.insert(anchor);
                    add_identity_count(&mut counts, "oracle_supported_edges", 1);
                    if !historically_groupable.contains(&member) {
                        add_identity_count(
                            &mut counts,
                            "oracle_supported_gesture_ceiling_outside_legacy_cohorts",
                            1,
                        );
                    }
                }
                (Some(_), Some(_)) => add_identity_count(&mut counts, "rejected_wrong_owner", 1),
                _ => add_identity_count(&mut counts, "uncertain_edge_not_confirmed", 1),
            }
        }
        add_identity_count(
            &mut counts,
            "advisory_groups",
            group_histogram(&proposed, &mut group_sizes),
        );
        add_identity_count(&mut counts, "individual_edges", individual_edges.len());
        score_identity_pairs(&oracle, &proposed, &mut advisory);
        score_individual_options(&oracle, &individual_edges, &mut individual);

        // A decision is recorded only for ranges explicitly annotated with a
        // consistent sensitivity in this synthetic fixture. Unknown ranges block.
        let baseline = pending
            .iter()
            .map(|item| {
                let item = item.span();
                let mut covers = oracle
                    .spans
                    .iter()
                    .filter(|row| row.start <= item.start && item.end <= row.end);
                let row = covers.next()?;
                if covers.next().is_some() {
                    return None;
                }
                match row.status.as_str() {
                    "sensitive" => Some(ReviewDecision::Automatic),
                    "preserve" => Some(ReviewDecision::Keep),
                    _ => None,
                }
            })
            .collect::<Option<Vec<_>>>();
        let Some(baseline) = baseline else {
            add_identity_count(&mut counts, "unresolved_annotation_documents", 1);
            score_identity_pairs(&oracle, &Groups::new(), &mut confirmed);
            assert!(store.preview_txt(&case.id, head, &mut draft).is_err());
            continue;
        };
        let mut recorded = baseline.clone();
        for (&member, &anchor) in &accepted {
            let i = lookup(member).unwrap();
            assert!(matches!(baseline[i], ReviewDecision::Automatic));
            recorded[i] = if member == anchor {
                ReviewDecision::Separate
            } else {
                ReviewDecision::LinkS2 { anchor }
            };
        }
        let mut baseline_report = draft.report().clone();
        let baseline_result = draft
            .resolve_safe_export_review(&mut baseline_report, &plan, &baseline)
            .and_then(|_| {
                let mut revision = store.revision(&case.id, head).unwrap();
                revision
                    .dictionary
                    .rewrite(&original, baseline_report)
                    .map_err(Into::into)
            });
        let mut candidate_report = draft.report().clone();
        let mut confirmed_owners = Vec::new();
        let candidate_result = draft
            .resolve_safe_export_review(&mut candidate_report, &plan, &recorded)
            .and_then(|_| {
                let mut revision = store.revision(&case.id, head).unwrap();
                let artifact = revision
                    .dictionary
                    .rewrite(&original, candidate_report.clone())?;
                if !accepted.is_empty() {
                    let snapshot = serde_json::to_value(revision.dictionary.snapshot())
                        .expect("serialize synthetic dictionary in memory");
                    confirmed_owners = serde_json::from_value::<QualificationSnapshot>(snapshot)
                        .expect("read synthetic reviewed owner assignments")
                        .reviewed;
                }
                Ok(artifact)
            });
        let (baseline, candidate) = match (baseline_result, candidate_result) {
            (Ok(baseline), Ok(candidate)) => {
                for row in &oracle.spans {
                    assert!(
                        row.status != "sensitive"
                            || retains_identity_masked_bytes(&baseline, &candidate, row.span()),
                        "coverage regression"
                    );
                    assert!(
                        row.status != "preserve"
                            || retains_identity_masked_bytes(&candidate, &baseline, row.span()),
                        "new preserve masking"
                    );
                }
                (baseline, candidate)
            }
            (Err(_), Err(_)) => {
                add_identity_count(&mut counts, "both_guarded_rewrites_blocked", 1);
                score_identity_pairs(&oracle, &Groups::new(), &mut confirmed);
                continue;
            }
            (Err(_), Ok(_)) => panic!("identity routing bypassed a baseline guard failure"),
            (Ok(_), Err(_)) => panic!("recorded identity review regressed guarded rewrite"),
        };

        // Audit the exact trace from the same revision and bytes that are finally
        // published, not the planned masks nor matching pseudonym text.
        if candidate.substitution_count == 0 {
            add_identity_count(&mut counts, "both_have_no_publishable_substitutions", 1);
            score_identity_pairs(&oracle, &Groups::new(), &mut confirmed);
            continue;
        }
        let categories: BTreeMap<_, _> = pending.iter()
            .map(|row| (row.span(), row.category()))
            .collect();
        *draft.report_mut() = candidate_report;
        let preview = store.preview_txt(&case.id, head, &mut draft).unwrap();
        assert!(preview.text.as_bytes() == candidate.bytes);
        let mut rendered_groups = Groups::new();
        for (&member, &anchor) in &accepted {
            let rendered = preview
                .rendered_replacement(member)
                .expect("confirmed span was not masked");
            let category = categories[&member];
            let confirmed_entry = |span: ByteSpan, alias: &str| {
                confirmed_owners
                    .iter()
                    .find(|row| {
                        row.category == category
                            && row.original == text[span.start..span.end]
                            && row.pseudonym == alias
                    })
                    .expect("exported alias has no matching reviewed owner in the new dictionary")
            };
            let anchor_alias = preview
                .rendered_replacement(anchor)
                .expect("anchor was not masked");
            assert!(
                confirmed_entry(member, rendered).owner
                    == confirmed_entry(anchor, anchor_alias).owner,
                "confirmed member and anchor have different effective owners"
            );
            rendered_groups.insert(member, anchor);
            add_identity_count(
                &mut counts,
                "published_confirmed_spans_with_verified_owner_and_alias",
                1,
            );
        }
        let target = root.path().join(format!("{id}.txt"));
        let export = store.export_txt(&case.id, head, draft, &target).unwrap();
        store.verify_export(&export.id).unwrap();
        assert!(fs::read(target).unwrap() == candidate.bytes);
        count_identity_coverage(&baseline, &oracle, &mut baseline_coverage);
        count_identity_coverage(&candidate, &oracle, &mut candidate_coverage);
        score_identity_pairs(&oracle, &rendered_groups, &mut confirmed);
        add_identity_count(&mut counts, "paired_guarded_outputs", 1);
        add_identity_count(
            &mut counts,
            "baseline_individual_review_actions_modelled",
            recorded.len(),
        );
        add_identity_count(
            &mut counts,
            "group_review_actions_modelled",
            recorded.len() - accepted.len() + selected_anchors.len(),
        );
        add_identity_count(
            &mut counts,
            "committed_identity_groups",
            selected_anchors.len(),
        );
        add_identity_count(
            &mut counts,
            "committed_identity_members",
            accepted.len() - selected_anchors.len(),
        );
        published.push((case.id, export.revision_id, preview.text, original));
    }
    assert!(counts.get("review_ready_documents").copied().unwrap_or(0) > 0);
    assert!(
        !published.is_empty(),
        "no guarded synthetic case was published"
    );
    drop(store);
    let reopened = Store::open_test_native(&db).unwrap();
    for (case, revision, text, original) in published {
        let restored = reopened
            .revision(&case, &revision)
            .unwrap()
            .dictionary
            .restore(&text);
        assert!(restored.plain_text.as_bytes() == original);
        add_identity_count(&mut counts, "published_and_exactly_restored", 1);
    }
    let report = serde_json::json!({
        "scope": "public_synthetic_dev_reg",
        "choices": "strict_oracle_supported_synthetic_inputs_not_human_measurement",
        "confirmed_stage": "oracle_selected_group_choices_validated_by_rust_with_owner_alias_and_export_roundtrip",
        "individual_stage": "unfiltered_direct_options_never_auto_selected_or_clustered",
        "incremental_gesture_estimate": "upper_bound_vs_individual_actions_after_excluding_rows_already_eligible_for_historical_grouping_not_user_time",
        "timing_scope": "wall_clock_review_preparation_includes_more_than_identity_reconciliation",
        "prepare_review_wall_micros": prepare_review_wall_micros,
        "resolver_wall_micros": resolver_wall_micros,
        "group_size_histogram_including_anchor": group_sizes,
        "individual_option_count_histogram": individual_option_sizes,
        "counts": counts,
        "before_choices_no_owner_committed": before,
        "advisory_proposals": advisory,
        "individual_options": individual,
        "confirmed_and_published": confirmed,
        "baseline_guarded_coverage": baseline_coverage,
        "candidate_published_coverage": candidate_coverage,
    });
    println!("\nS2_IDENTITY_QUALIFICATION {report}");
}

#[test]
fn advisory_metric_does_not_conflate_groups_options_or_oracle_choices() {
    let gold = |start, surface: &str, owner: &str| IdentityGold {
        start,
        end: start + surface.len(),
        surface: surface.to_owned(),
        identity: Some(owner.to_owned()),
        status: "sensitive".into(),
        category: "person".into(),
        critical: false,
        possible_identities: None,
    };
    let oracle = IdentityOracle {
        id: "synthetic-metric-regression".into(),
        spans: vec![
            gold(0, "Jeanne Martin", "one"),
            gold(17, "Jeanne Martin", "one"),
            gold(34, "Jeanne Martin", "two"),
            gold(51, "Martin", "one"),
        ],
    };
    let [a, b, c, d] = std::array::from_fn(|i| oracle.spans[i].span());
    let groups = Groups::from([(a, a), (b, a), (c, a)]);
    let mut scores = Slices::new();
    score_identity_pairs(&oracle, &groups, &mut scores);
    assert_eq!(scores["all"]["correct_same"], 1);
    assert_eq!(scores["all"]["false_merge"], 2);
    assert_eq!(scores["all"]["abstained_same"], 2);
    assert_eq!(scores["exact_homonym"]["false_merge"], 2);
    assert_eq!(scores["person_repeated_full_name_proxy"]["correct_same"], 1);

    let mut histogram = BTreeMap::new();
    assert_eq!(group_histogram(&groups, &mut histogram), 1);
    assert_eq!(histogram, BTreeMap::from([(3, 1)]));

    let options = BTreeSet::from([ordered_edge(a, d), ordered_edge(c, d)]);
    let mut choices = Slices::new();
    score_individual_options(&oracle, &options, &mut choices);
    assert_eq!(choices["all"]["offered_same"], 1);
    assert_eq!(choices["all"]["offered_distinct"], 1);
    assert_eq!(choices["all"]["not_offered_same"], 2);
    assert_eq!(choices["all"]["not_offered_distinct"], 2);
    assert_eq!(choices["person_partial_proxy"]["offered_same"], 1);
    assert_eq!(choices["exact_homonym"]["not_offered_distinct"], 2);
}
