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

fn add_identity_count(rows: &mut Counts, key: &'static str, value: usize) {
    *rows.entry(key).or_default() += value;
}

fn score_identity_pairs(
    oracle: &IdentityOracle,
    groups: &Groups,
    output: &mut BTreeMap<&'static str, Counts>,
) {
    let gold: Vec<_> = oracle
        .spans
        .iter()
        .filter_map(|row| row.identity.as_ref().map(|owner| (row, owner)))
        .collect();
    for (i, (a, a_owner)) in gold.iter().enumerate() {
        for (b, b_owner) in &gold[i + 1..] {
            let result = match (
                groups.get(&a.span()),
                groups.get(&b.span()),
                a_owner == b_owner,
            ) {
                (Some(left), Some(right), true) if left == right => "correct_same",
                (Some(left), Some(right), false) if left == right => "false_merge",
                (Some(_), Some(_), true) => "false_split",
                (Some(_), Some(_), false) => "correct_distinct",
                (_, _, true) => "abstained_same",
                (_, _, false) => "abstained_distinct",
            };
            let category = match (a.category.as_str(), b.category.as_str()) {
                ("person", "person") => "person",
                ("organization", "organization") => "organization",
                _ => "cross_category",
            };
            for slice in ["all", category] {
                add_identity_count(output.entry(slice).or_default(), result, 1);
            }
            if category == "person"
                && a_owner != b_owner
                && a.surface.to_lowercase() == b.surface.to_lowercase()
            {
                add_identity_count(output.entry("exact_homonym").or_default(), result, 1);
            }
            // Conservative proxy: component-like single token or an occurrence with
            // an initial. It is not a relabeling of the official public annotations.
            let partial = |r: &IdentityGold| {
                r.surface.split_whitespace().count() == 1
                    || r.surface.split_whitespace().any(|t| {
                        t.strip_suffix('.')
                            .is_some_and(|initial| initial.chars().count() == 1)
                    })
            };
            if category == "person" && (partial(a) || partial(b)) {
                add_identity_count(output.entry("person_partial_proxy").or_default(), result, 1);
            }
        }
    }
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
                score_identity_pairs(&oracle, &Groups::new(), &mut confirmed);
                continue;
            }
        };
        let plan: ReviewPlan = match store.prepare_txt_review(&case.id, head, &mut draft) {
            Ok(plan) => plan,
            Err(_) => {
                add_identity_count(&mut counts, "review_preparation_blocked_documents", 1);
                score_identity_pairs(&oracle, &Groups::new(), &mut advisory);
                score_identity_pairs(&oracle, &Groups::new(), &mut confirmed);
                continue;
            }
        };
        add_identity_count(&mut counts, "review_ready_documents", 1);
        let pending = draft.report().identifier_reviews();
        assert_eq!(pending.len(), plan.pending.len());
        add_identity_count(&mut counts, "mandatory_rows", pending.len());

        let lookup = |span| pending.iter().position(|row| row.span() == span);
        let exact_owner = |span: ByteSpan, category: Category| {
            oracle.spans.iter().find_map(|row| {
                (row.span() == span && row.status == "sensitive" && row.is_category(category))
                    .then_some(row.identity.as_deref())
                    .flatten()
            })
        };
        let mut proposed = Groups::new();
        let mut accepted = Groups::new();
        let mut selected_anchors = BTreeSet::new();
        for (item, choice) in pending.iter().zip(&plan.pending) {
            let Some(anchor) = choice.s2_identity_anchor else {
                continue;
            };
            let member = item.span();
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
            match (
                exact_owner(anchor, item.category()),
                exact_owner(member, item.category()),
            ) {
                (Some(a), Some(b)) if a == b => {
                    accepted.insert(anchor, anchor);
                    accepted.insert(member, anchor);
                    selected_anchors.insert(anchor);
                    add_identity_count(&mut counts, "oracle_supported_edges", 1);
                }
                (Some(_), Some(_)) => add_identity_count(&mut counts, "rejected_wrong_owner", 1),
                _ => add_identity_count(&mut counts, "uncertain_edge_not_confirmed", 1),
            }
        }
        score_identity_pairs(&oracle, &proposed, &mut advisory);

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
        let candidate_result = draft
            .resolve_safe_export_review(&mut candidate_report, &plan, &recorded)
            .and_then(|_| {
                let mut revision = store.revision(&case.id, head).unwrap();
                revision
                    .dictionary
                    .rewrite(&original, candidate_report.clone())
                    .map_err(Into::into)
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
        *draft.report_mut() = candidate_report;
        let preview = store.preview_txt(&case.id, head, &mut draft).unwrap();
        assert!(preview.text.as_bytes() == candidate.bytes);
        let target = root.path().join(format!("{id}.txt"));
        let export = store.export_txt(&case.id, head, draft, &target).unwrap();
        store.verify_export(&export.id).unwrap();
        assert!(fs::read(target).unwrap() == candidate.bytes);
        count_identity_coverage(&baseline, &oracle, &mut baseline_coverage);
        count_identity_coverage(&candidate, &oracle, &mut candidate_coverage);
        score_identity_pairs(&oracle, &accepted, &mut confirmed);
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
        "confirmed_stage": "explicit_choices_validated_by_rust_and_export_roundtrip",
        "counts": counts,
        "before_choices_no_owner_committed": before,
        "advisory_proposals": advisory,
        "confirmed_and_published": confirmed,
        "baseline_guarded_coverage": baseline_coverage,
        "candidate_published_coverage": candidate_coverage,
    });
    println!("\nS2_IDENTITY_QUALIFICATION {report}");
}
