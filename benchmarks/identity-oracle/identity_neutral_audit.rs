//! Offline comparison on the six public ACC v2 TXT documents. No shipped code.
use anonym_core::inference::{
    InferenceEngine, InferenceError, InferenceInput, EntitySpan, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use anonym_core::txt::{ByteSpan, Category, Detection, ReviewDecision, TxtSession};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::PathBuf};

#[derive(Deserialize)]
struct Row {
    start: usize,
    end: usize,
    label: String,
    source: String,
    score: Option<f64>,
}

#[derive(Deserialize)]
struct Gold {
    start: usize,
    end: usize,
    category: String,
    status: String,
    critical: bool,
    identity: Option<String>,
    #[serde(default)]
    possible_identities: Vec<String>,
}

impl Gold {
    fn span(&self) -> ByteSpan {
        ByteSpan {
            start: self.start,
            end: self.end,
        }
    }

    fn exact(&self, detection: &Detection) -> bool {
        self.span() == detection.span()
            && serde_json::to_value(detection.category()).unwrap()
                == if self.category == "phone" {
                    "phone_number"
                } else {
                    &self.category
                }
    }
}

struct Replay<'a> {
    nemo: Option<NemoOutput>,
    source: &'a str,
}

impl InferenceEngine for Replay<'_> {
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        assert!(text == self.source);
        Ok(self.nemo.take())
    }

    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        assert!(input.text == self.source);
        Err(InferenceError::IncompleteAnalysis)
    }

    fn reread_people(
        &mut self,
        _: &str,
        _: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        assert!(self.nemo.is_none());

        Ok(None)
    }
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

fn contains(a: ByteSpan, b: ByteSpan) -> bool {
    a.start <= b.start && b.end <= a.end
}

fn covered(target: ByteSpan, spans: &[ByteSpan]) -> bool {
    let mut at = target.start;
    for span in spans {
        if span.start > at {
            return false;
        }
        at = at.max(span.end);
        if at >= target.end {
            return true;
        }
    }
    false
}

fn pairs<T: Eq>(gold: &[&Gold], owners: &[Option<T>]) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::from([
        ("correct_same", 0),
        ("correct_distinct", 0),
        ("false_merge", 0),
        ("false_split", 0),
        ("unobserved_same", 0),
        ("unobserved_distinct", 0),
    ]);
    for (i, a) in gold.iter().enumerate() {
        for (j, b) in gold.iter().enumerate().skip(i + 1) {
            let same = a.category == b.category && a.identity == b.identity;
            let observed = owners[i]
                .as_ref()
                .zip(owners[j].as_ref())
                .map(|(x, y)| x == y);
            let key = match (same, observed) {
                (true, Some(true)) => "correct_same",
                (false, Some(false)) => "correct_distinct",
                (false, Some(true)) => "false_merge",
                (true, Some(false)) => "false_split",
                (true, None) => "unobserved_same",
                (false, None) => "unobserved_distinct",
            };
            *counts.get_mut(key).unwrap() += 1;
        }
    }
    counts
}

// Associate an actual emitted alias with a unique dictionary owner. A neutral
// mask and an alias with insufficient or conflicting evidence stay unobserved.
fn emitted_owner(
    snapshot: &Value,
    category: Category,
    surface: &str,
    alias: &str,
) -> Option<String> {
    let category = serde_json::to_value(category).ok()?;
    let matching = |r: &&Value| r["category"] == category && r["original"] == surface;
    let rows = |key| snapshot[key].as_array().into_iter().flatten();
    let mut owners: Vec<&str> = rows("reviewed")
        .filter(matching)
        .filter(|r| r["pseudonym"] == alias)
        .filter_map(|r| r["owner"].as_str())
        .collect();
    if rows("substitutions")
        .filter(matching)
        .any(|r| r["pseudonym"] == alias)
    {
        if !owners.is_empty() {
            return None;
        }
        owners.extend(
            rows("alias_owners")
                .filter(matching)
                .filter(|r| !r["form"].is_null())
                .filter_map(|r| r["owner"].as_str()),
        );
        if surface.is_ascii() && owners.is_empty() {
            owners.extend(
                rows("name_bases")
                    .filter(|r| {
                        r["category"] == category
                            && r["pseudonym"] == alias
                            && r["original"] == surface.to_ascii_lowercase()
                    })
                    .filter_map(|r| r["original"].as_str()),
            );
        }
    }
    let [owner] = owners.as_slice() else {
        return None;
    };
    rows("name_bases")
        .any(|r| r["category"] == category && r["original"] == *owner)
        .then(|| format!("{category}:{owner}"))
}

fn measure(source: &str, mut model: Replay<'_>, gold: &[Gold], trial: bool) -> Value {
    let bytes = source.as_bytes();
    let mut session = TxtSession::with_seed([42; 32]);
    let mut report = match session.detect(bytes, &mut model) {
        Ok(report) => report,
        Err(error) => return json!({"blocked":format!("detect:{error:?}")}),
    };
    let plan = match session.prepare_review(bytes, &mut report) {
        Ok(plan) => plan,
        Err(error) => return json!({"blocked":format!("prepare:{error:?}")}),
    };
    let audit = identity_audit(source, gold, &report, &plan);
    let sensitive: Vec<_> = gold.iter().filter(|g| g.status == "sensitive").collect();
    let known: Vec<_> = sensitive
        .iter()
        .copied()
        .filter(|g| g.identity.is_some())
        .collect();
    let automatic: Vec<_> = known
        .iter()
        .map(|g| {
            report
                .entities
                .iter()
                .zip(&plan.proposed)
                .find(|(d, p)| p.pseudonym.is_some() && g.exact(d))
                .map(|(_, p)| p.group)
        })
        .collect();
    let pending = report.identifier_reviews();
    let mut ranges: Vec<_> = report
        .entities
        .iter()
        .chain(pending)
        .map(Detection::span)
        .collect();
    ranges.sort_unstable();
    let mut neutral_offered = 0;
    let mut neutral_eligible_positive = 0;
    let mut neutral_repeated_owner = 0;
    let mut neutral_owner_unscored = 0;
    let mut neutral_selected = 0;
    let mut mixed = 0;
    let mut mixed_multiple = 0;
    let decisions: Vec<_> = pending
        .iter()
        .zip(&plan.pending)
        .map(|(d, review)| {
            let span = d.span();
            let hits: Vec<_> = sensitive
                .iter()
                .filter(|g| overlaps(g.span(), span))
                .collect();
            let offered = serde_json::to_value(review).expect("known review contract")["canMaskAmbiguousPerson"] == true;
            neutral_offered += usize::from(offered);
            if hits.is_empty() {
                return ReviewDecision::Keep;
            }
            let mixed_preservation = gold.iter().any(|g| g.status == "preserve" && overlaps(g.span(),span));
            if offered && hits.len() == 1 && contains(hits[0].span(),span) && !mixed_preservation {
                neutral_eligible_positive += 1;
                let id = owner(gold,d);
                neutral_owner_unscored += usize::from(id.is_none());
                neutral_repeated_owner += usize::from(id.is_some_and(|id| {
                    known.iter().filter(|g| g.identity.as_deref() == Some(id)
                        && serde_json::to_value(d.category()).unwrap() == g.category).count() > 1
                }));
                if trial {
                    neutral_selected += 1;
                    return ReviewDecision::MaskAmbiguousPerson;
                }
            }
            if !hits.iter().any(|g| contains(g.span(), span)) {
                mixed += 1;
                mixed_multiple += usize::from(hits.len() > 1);
            }
            ReviewDecision::Automatic
        })
        .collect();
    let mut metrics = json!({
        "new_identity_observations":audit,
        "neutral_offered":neutral_offered,
        "neutral_eligible_on_known_sensitive_geometry":neutral_eligible_positive,
        "neutral_markers_on_repeated_known_owners_geometry_upper_bound":neutral_repeated_owner,
        "neutral_owner_unscored":neutral_owner_unscored,
        "simulated_explicit_neutral_choices":neutral_selected,
        "ui_actions_measured":null,
        "potentially_covered":sensitive.iter().filter(|g| covered(g.span(), &ranges)).count(),
        "sensitive":sensitive.len(),
        "exact":sensitive.iter().filter(|g| report.entities.iter().chain(pending).any(|d| g.exact(d))).count(),
        "reported":ranges.len(),
        "critical":sensitive.iter().filter(|g|g.critical).count(),
        "potentially_covered_critical":sensitive.iter().filter(|g|g.critical && covered(g.span(),&ranges)).count(),
        "manual_decisions":pending.len(), "mixed_ranges":mixed,
        "mixed_multiple_sensitive":mixed_multiple, "new_neural_inference":false,
        "saved_owner_options":plan.pending.iter().flat_map(|p| &p.candidates)
            .filter(|candidate|candidate.saved && candidate.compatible).count(),
        "automatic_substitutions":plan.proposed.iter().filter(|p|p.pseudonym.is_some()).count(),
        "automatic_owner_pairs":pairs(&known,&automatic), "export":null,
    });
    if mixed > 0 {
        metrics["blocked"] = json!("review:mixed_unresolved_ranges");
        return metrics;
    }
    let original = report.clone();
    if let Err(error) = report.resolve_export_review(bytes, &plan, &decisions, &original) {
        metrics["blocked"] = json!(format!("resolve:{error:?}"));
        return metrics;
    }
    let result = match session.rewrite(bytes, report) {
        Ok(result) => result,
        Err(error) => {
            metrics["blocked"] = json!(format!("rewrite:{error:?}"));
            return metrics;
        }
    };
    let output = std::str::from_utf8(&result.bytes).unwrap();
    let snapshot = session.snapshot();
    let reopened = TxtSession::from_snapshot(snapshot).unwrap();
    let snapshot = serde_json::to_value(reopened.snapshot()).unwrap();
    let written: Vec<_> = result
        .replacement_spans()
        .iter()
        .map(|r| r.source)
        .collect();
    let owners: Vec<_> = known
        .iter()
        .map(|g| {
            let sub = result
                .replacement_spans()
                .iter()
                .find(|r| r.source == g.span())?;
            let detection = result.detections.entities.iter().find(|d| g.exact(d))?;
            emitted_owner(
                &snapshot,
                detection.category(),
                source.get(g.start..g.end)?,
                output.get(sub.output.start..sub.output.end)?,
            )
        })
        .collect();
    metrics["export"] = json!({
        "restored_exact":reopened.restore(output).plain_text.as_bytes() == bytes,
        "protected":sensitive.iter().filter(|g|covered(g.span(),&written)).count(),
        "unprotected_critical":sensitive.iter().filter(|g|g.critical && !covered(g.span(),&written)).count(),
        "preservation_violations":gold.iter().filter(|g|g.status == "preserve" &&
            written.iter().any(|&s|overlaps(s,g.span()))).count(),
        "owner_pairs":pairs(&known,&owners),
    });
    metrics
}

#[test]
#[ignore = "requires the verified public ACC v2 corpus and decompressed capture from benchmarks/core-v2/run.py"]
fn pinned_public_identity_neutral_audit() {
    let root = PathBuf::from(
        std::env::var_os("PSEUDOCRAFT_IDENTITY_REPLAY").expect("public replay directory"),
    );
    let bytes = fs::read(root.join("s2-acceptance-v2.json")).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
    );
    let capture: Value = serde_json::from_slice(&bytes).unwrap();
    let panel: Value = serde_json::from_str(include_str!(
        "../../../benchmarks/functional-baseline/expected.json"
    ))
    .unwrap();
    let docs = capture["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 6);
    let mut results = Vec::new();
    for (index, doc) in docs.iter().enumerate() {
        let id = format!("ACC-{:02}", index + 1);
        assert_eq!(doc["id"], id);
        let source = fs::read_to_string(root.join(format!("corpus/{id}.txt"))).unwrap();
        assert_eq!(
            doc["source_sha256"],
            format!("{:x}", Sha256::digest(source.as_bytes()))
        );
        let annotation = fs::read(root.join(format!("corpus/{id}.json"))).unwrap();
        assert_eq!(panel["documents"][index]["id"], id);
        assert_eq!(
            panel["documents"][index]["annotation_sha256"],
            format!("{:x}", Sha256::digest(&annotation))
        );
        let annotation: Value = serde_json::from_slice(&annotation).unwrap();
        let gold: Vec<Gold> = serde_json::from_value(annotation["spans"].clone()).unwrap();
        let make_replay = || {
            let rows: Vec<Row> = serde_json::from_value(doc["entities"].clone()).unwrap();
            let nemo = NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: serde_json::from_value::<NemoEvidence>(doc["observations"].clone()).unwrap(),
                entities: rows
                    .into_iter()
                    .map(|r| NemoEntity {
                        start: r.start,
                        end: r.end,
                        label: r.label,
                        source: r.source,
                        score: r.score,
                    })
                    .collect(),
            };
            Replay { nemo: Some(nemo), source: &source }
        };
        results.push(json!({"document":id,"b1":measure(&source,make_replay(),&gold,false),
            "neutral_explicit_oracle":measure(&source,make_replay(),&gold,true)}));
    }
    use std::{fs::OpenOptions, io::Write};
    let output = PathBuf::from(std::env::var_os("PSEUDOCRAFT_IDENTITY_AUDIT_OUTPUT")
        .expect("new aggregate output path"));
    let revision = std::env::var("PSEUDOCRAFT_IDENTITY_AUDIT_REVISION").expect("explicit arm revision");
    let report = json!({"schema":1,"reference_revision":revision,
        "capture_sha256":"ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9",
        "scope":"six_public_ACC_v2_existing_captures",
        "neutral_contract":"simulation of explicit B1-allowed user decisions, not automatic export","documents":results});
    OpenOptions::new().write(true).create_new(true).open(output).unwrap()
        .write_all(&serde_json::to_vec_pretty(&report).unwrap()).unwrap();
}

// Research-only sidecar. References are used only for scoring, never fed back
// to the plan, review decisions, or dictionary.
use anonym_core::txt::{DetectionReport, DetectionSource, NemoDisposition, ReviewPlan};

fn count_key<K: Ord>(counts: &mut BTreeMap<K, usize>, key: K) {
    *counts.entry(key).or_default() += 1;
}

fn owner<'a>(gold: &'a [Gold], det: &Detection) -> Option<&'a str> {
    let mut matched = gold.iter().filter(|g| g.status == "sensitive" && g.exact(det));
    let first = matched.next()?;
    if matched.next().is_some() || !first.possible_identities.is_empty() {
        return None;
    }
    first.identity.as_deref()
}

fn identity_type(category: Category) -> bool {
    matches!(category, Category::Person | Category::Organization)
}

fn title_token(token: &str) -> bool {
    matches!(
        token.trim_end_matches('.').to_lowercase().as_str(),
        "m" | "monsieur" | "mme" | "madame" | "mlle" | "mademoiselle"
    )
}

fn title_geometry(text: &str, span: ByteSpan) -> &'static str {
    let Some(surface) = text.get(span.start..span.end) else { return "invalid" };
    if surface.split_whitespace().next().is_some_and(title_token) {
        return "included";
    }
    let Some(prefix) = text.get(..span.start) else { return "invalid" };
    let adjacent = prefix.trim_end_matches(|c: char| c.is_whitespace() && !c.is_control());
    if adjacent.len() < prefix.len()
        && adjacent.rsplit(|c: char| !c.is_alphabetic() && c != '.').next().is_some_and(title_token)
    {
        return "outside";
    }
    "none"
}

fn audit_candidate(
    target: Option<&str>,
    anchor_owners: Option<&BTreeSet<Option<&str>>>,
    compatible: bool,
) -> &'static str {
    if !compatible {
        return "not_selectable";
    }
    match (target, anchor_owners) {
        (Some(t), Some(owners)) if owners.len() == 1 => match owners.first() {
            Some(Some(a)) if *a == t => "correct",
            Some(Some(_)) => "incorrect",
            _ => "unscored",
        },
        _ => "unscored",
    }
}

fn identity_audit(
    text: &str,
    gold: &[Gold],
    report: &DetectionReport,
    plan: &ReviewPlan,
) -> Value {
    let final_rows = report.nemo_product_observations();
    let mut dispositions = BTreeMap::new();
    let mut native_name_titles = BTreeMap::new();
    for row in final_rows {
        use NemoDisposition::*;
        let tag = match row.disposition {
            PreservedByProfile => "preserved_by_profile",
            CoveredByIndependentRule => "covered_by_independent_rule",
            ReviewRequired => "review_required",
            CivilTitleReview => "civil_title_review",
            NeutralGeneratorReview => "neutral_generator_review",
            PartialIndependentCoverage { .. } => "partial_independent_coverage",
            OptionalRuleConflict { .. } => "optional_rule_conflict",
            Accepted => "accepted",
        };
        count_key(&mut dispositions, tag);
        if row.mapped_category == Some(Category::Person) {
            count_key(&mut native_name_titles, title_geometry(text, ByteSpan {
                start: row.raw.start, end: row.raw.end,
            }));
        }
    }
    let native_evidence = report.nemo_native_evidence().observations().map(|rows| {
        let mut sources = BTreeMap::new();
        let mut admissions = BTreeMap::new();
        let mut arbitration = BTreeMap::new();
        let mut changed_labels = 0;
        for row in rows {
            let tag = |v: Value| v.as_str().unwrap_or("unclassified").to_owned();
            count_key(&mut sources, tag(json!(row.source)));
            count_key(&mut admissions, tag(json!(row.admission)));
            count_key(&mut arbitration, tag(json!(row.arbitration)));
            changed_labels += usize::from(row.effective_label.as_ref().is_some_and(|label| label != &row.proposed_label));
        }
        json!({"rows":rows.len(),"sources":sources,"admissions":admissions,
               "arbitration":arbitration,"effective_label_changes":changed_labels})
    });

    let mut anchors = BTreeMap::<(Category, usize), BTreeSet<Option<&str>>>::new();
    let mut auto_rows = BTreeMap::new();
    let mut planned_categories = BTreeMap::new();
    let mut spelling_counts = BTreeMap::new();
    let mut known_owner_spellings = BTreeMap::<_, BTreeSet<_>>::new();
    for det in report.entities.iter().chain(report.identifier_reviews()) {
        count_key(&mut planned_categories, det.category());
        if identity_type(det.category()) {
            let span = det.span();
            if let Some(surface) = text.get(span.start..span.end) {
                count_key(&mut spelling_counts, (det.category(), surface));
                if let Some(id) = owner(gold, det) {
                    known_owner_spellings.entry((det.category(), id)).or_default().insert(surface);
                }
            }
        }
    }
    for (det, proposal) in report.entities.iter().zip(&plan.proposed) {
        if identity_type(det.category()) && proposal.pseudonym.is_some() {
            count_key(&mut auto_rows, det.category());
            anchors.entry((det.category(), proposal.group)).or_default().insert(owner(gold, det));
        }
    }
    let mut pending_reasons = BTreeMap::new();
    let mut independent_rule_pending = 0;
    let mut pending_with_candidate = 0;
    let mut pending_with_compatible = 0;
    let mut candidate_results = BTreeMap::new();
    let mut explicit_preserve_only = 0;
    let mut mixed_with_preserve = 0;
    let mut noncontained_sensitive = 0;
    let mut explicit_identity_ambiguity = 0;
    let mut grouped = BTreeMap::<_, usize>::new();
    for (proposal, det) in plan.pending.iter().zip(report.identifier_reviews()) {
        let reason = proposal.reason as u8;
        let key = serde_json::to_value(proposal.reason).expect("fixed review reason");
        count_key(&mut pending_reasons, key.as_str().unwrap_or("unclassified").to_owned());
        independent_rule_pending += usize::from(det.source() == DetectionSource::Rule);
        pending_with_candidate += usize::from(!proposal.candidates.is_empty());
        pending_with_compatible += usize::from(proposal.candidates.iter().any(|c| c.compatible));
        let span = det.span();
        let mut sensitive = false;
        let mut contained_sensitive = false;
        let mut preserve = false;
        let mut contained_preserve = false;
        let mut ambiguous = false;
        for g in gold.iter().filter(|g| overlaps(g.span(), span)) {
            if g.status == "sensitive" {
                sensitive = true;
                contained_sensitive |= contains(g.span(), span);
                ambiguous |= !g.possible_identities.is_empty();
            } else {
                preserve = true;
                contained_preserve |= contains(g.span(), span);
            }
        }
        explicit_preserve_only += usize::from(contained_preserve && !sensitive);
        mixed_with_preserve += usize::from(preserve && sensitive);
        noncontained_sensitive += usize::from(sensitive && !contained_sensitive);
        explicit_identity_ambiguity += usize::from(ambiguous);
        let id = owner(gold, det);
        for candidate in &proposal.candidates {
            count_key(&mut candidate_results,
                audit_candidate(id, anchors.get(&(det.category(), candidate.id)), candidate.compatible));
        }
        if !proposal.candidates.is_empty() && proposal.candidates.iter().all(|c| c.compatible)
            && let Some(surface) = text.get(span.start..span.end)
        {
            let mut ids: Vec<_> = proposal.candidates.iter().map(|c| c.id).collect();
            ids.sort_unstable();
            count_key(&mut grouped, (det.category(), reason, surface, ids));
        }
    }
    json!({
        "measurement_status":"prepared_plan",
        "alignment":{"automatic":report.entities.len()==plan.proposed.len(),
                     "pending":report.identifier_reviews().len()==plan.pending.len()},
        "native_evidence":native_evidence,
        "product_observation_count":final_rows.len(),
        "product_dispositions":dispositions,
        "native_person_title_geometry":native_name_titles,
        "mentions_by_category":planned_categories,
        "planned_automatic_nominal_mentions_by_category":auto_rows,
        "planned_automatic_identity_groups":anchors.len(),
        "nominal_repeated_exact_surfaces_beyond_first":spelling_counts.values().map(|n|n-1).sum::<usize>(),
        "known_owner_distinct_surface_excess":known_owner_spellings.values().map(|s|s.len()-1).sum::<usize>(),
        "mandatory_rows":plan.pending.len(),
        "pending_reasons":pending_reasons,
        "pending_rule_source":independent_rule_pending,
        "pending_with_candidates":pending_with_candidate,
        "pending_without_candidates":plan.pending.len()-pending_with_candidate,
        "pending_with_compatible_candidate":pending_with_compatible,
        "compatible_candidates_by_ground_truth":candidate_results,
        "pending_explicit_preserve_only":explicit_preserve_only,
        "pending_mixed_sensitive_preserve":mixed_with_preserve,
        "pending_noncontained_sensitive":noncontained_sensitive,
        "pending_explicit_identity_ambiguity":explicit_identity_ambiguity,
        "grouped_cohorts_theoretical":grouped.values().filter(|&&n|n>1).count(),
        "grouped_savings_theoretical":grouped.values().map(|n|n-1).sum::<usize>(),
        "ui_actions_measured":null,
    })
}

#[test]
fn legal_identity_audit_preserves_unknown_owner_and_checks_exact_anchors() {
    assert_eq!(audit_candidate(Some("A"), Some(&BTreeSet::from([Some("A")])), true), "correct");
    assert_eq!(audit_candidate(Some("A"), Some(&BTreeSet::from([Some("B")])), true), "incorrect");
    assert_eq!(audit_candidate(Some("A"), Some(&BTreeSet::from([Some("A"), None])), true), "unscored");
    assert_eq!(audit_candidate(Some("A"), Some(&BTreeSet::from([Some("A")])), false), "not_selectable");
    assert_eq!(audit_candidate(None, None, true), "unscored");
}

#[test]
fn legal_identity_audit_distinguishes_title_geometry() {
    let text = "Mme Marie Dupont";
    assert_eq!(title_geometry(text, ByteSpan { start: 0, end: text.len() }), "included");
    assert_eq!(title_geometry(text, ByteSpan { start: 4, end: text.len() }), "outside");
    assert_eq!(title_geometry("Mme\nMarie Dupont", ByteSpan { start: 4, end: text.len() }), "none");
}
