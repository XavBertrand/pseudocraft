//! Model-free original SynthDoc-FR fixture and paired replay.
use crate::inference::{
    EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
    NemoProfile, nemo_evidence::NemoEvidence,
};
use crate::txt::{ByteSpan, Category, Detection, ReviewDecision, TxtSession};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Gold {
    start: usize,
    end: usize,
    category: String,
    status: String,
    critical: bool,
    identity: Option<String>,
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
    legacy: Option<Vec<EntitySpan>>,
    source: &'a str,
    rereads: usize,
    nominal: crate::inference::nominal_evidence::NominalEvidence,
}

impl InferenceEngine for Replay<'_> {
    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        assert!(text == self.source);
        Ok(self.nemo.take())
    }

    fn take_c11_functional_nominal(
        &mut self,
    ) -> crate::inference::nominal_evidence::NominalEvidence {
        std::mem::take(&mut self.nominal)
    }

    fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        assert!(input.text == self.source);
        self.legacy.take().ok_or(InferenceError::IncompleteAnalysis)
    }

    fn reread_people(
        &mut self,
        _: &str,
        _: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        assert!(self.nemo.is_none());
        self.rereads += 1;
        Ok(None)
    }
}

// Estimate group decisions without counting an occurrence twice or giving
// overlapping/explicit-selection proposals free confirmations.
fn rust_group_effort(
    pending: usize,
    scopes: &[(bool, BTreeSet<ByteSpan>)],
) -> (usize, usize, usize) {
    let mut membership = BTreeMap::<ByteSpan, Vec<usize>>::new();
    for (index, (_, spans)) in scopes.iter().enumerate() {
        for span in spans {
            membership.entry(*span).or_default().push(index);
        }
    }
    let uncovered = pending.saturating_sub(membership.len());
    let mut lower = uncovered;
    let mut remaining: BTreeSet<_> = (0..scopes.len()).collect();
    while let Some(index) = remaining.pop_first() {
        let mut batch = vec![index];
        let mut covered = BTreeSet::new();
        let mut largest = 0;
        while let Some(index) = batch.pop() {
            largest = largest.max(scopes[index].1.len());
            for span in &scopes[index].1 {
                if covered.insert(*span) {
                    batch.extend(
                        membership[span]
                            .iter()
                            .filter_map(|&i| remaining.remove(&i).then_some(i)),
                    );
                }
            }
        }
        lower += covered.len().div_ceil(largest);
    }
    let mut conservative = pending;
    for (_, spans) in scopes.iter().filter(|(explicit, spans)| {
        !explicit && spans.iter().all(|span| membership[span].len() == 1)
    }) {
        conservative = conservative.saturating_sub(spans.len() - 1);
    }
    (uncovered, lower, conservative)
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
        if span.end <= at {
            continue;
        }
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

// Full-name oracle anchors are independently annotated by the fixture, never
// inferred from groups, pseudonyms, or their majority membership. Explicitly
// ambiguous homonym keys are not used to credit an owner assignment.
fn normalized_owner(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn oracle_keys<'a>(source: &str, gold: &'a [Gold]) -> BTreeMap<String, BTreeSet<&'a str>> {
    let mut keys = BTreeMap::<String, BTreeSet<&str>>::new();
    for g in gold {
        let surface = &source[g.start..g.end];
        if surface.split_whitespace().count() > 1 {
            if let Some(id) = g.identity.as_deref() {
                keys.entry(normalized_owner(surface))
                    .or_default()
                    .insert(id);
            }
        }
    }
    keys
}

fn owner_match(
    keys: &BTreeMap<String, BTreeSet<&str>>,
    expected: &str,
    observed: &str,
) -> &'static str {
    match keys.get(&normalized_owner(observed)) {
        Some(owners) if !owners.contains(expected) => "wrong_owner",
        Some(owners) if owners.len() == 1 => "correct_owner",
        _ => "owner_unverifiable",
    }
}

fn occurrence_scores(
    target: &[&Gold],
    observed: impl IntoIterator<Item = Option<String>>,
    keys: &BTreeMap<String, BTreeSet<&str>>,
) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::from([
        ("correct_owner", 0),
        ("wrong_owner", 0),
        ("owner_unverifiable", 0),
        ("no_owner", 0),
    ]);
    let observed: Vec<_> = observed.into_iter().collect();
    assert_eq!(target.len(), observed.len());
    for (g, key) in target.iter().zip(&observed) {
        let bucket = key.as_deref().map_or("no_owner", |owner| {
            owner_match(
                keys,
                g.identity.as_deref().expect("known oracle identity"),
                owner,
            )
        });
        *counts.get_mut(bucket).unwrap() += 1;
    }
    counts
}

#[test]
fn occurrence_attribution_oracle_never_credits_an_unresolved_homonym() {
    let keys = BTreeMap::from([
        ("élowen nérac".into(), BTreeSet::from(["owner-a"])),
        (
            "camille valérac".into(),
            BTreeSet::from(["owner-b", "owner-c"]),
        ),
    ]);
    assert_eq!(
        owner_match(&keys, "owner-a", "ÉLOWEN  Nérac"),
        "correct_owner"
    );
    assert_eq!(owner_match(&keys, "owner-b", "Élowen Nérac"), "wrong_owner");
    assert_eq!(
        owner_match(&keys, "owner-c", "Camille Valérac"),
        "owner_unverifiable"
    );
    assert_eq!(
        owner_match(&keys, "owner-a", "Camille Valérac"),
        "wrong_owner"
    );
    assert_eq!(
        owner_match(&keys, "owner-a", "Inconnu"),
        "owner_unverifiable"
    );
}

fn measure(source: &str, mut model: Replay<'_>, gold: &[Gold]) -> Value {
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
    let sensitive: Vec<_> = gold
        .iter()
        .filter(|g| matches!(g.status.as_str(), "sensitive" | "abstain"))
        .collect();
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
    let oracle = oracle_keys(source, gold);
    let known_attributable: Vec<_> = known
        .iter()
        .copied()
        .filter(|g| g.status == "sensitive")
        .collect();
    let automatic_occurrences = occurrence_scores(
        &known_attributable,
        known
            .iter()
            .zip(&automatic)
            .filter(|(g, _)| g.status == "sensitive")
            .map(|(_, group)| {
                group
                    .and_then(|id| plan.benchmark_identity_key(id))
                    .filter(|(category, _)| *category == Category::Person)
                    .map(|(_, owner)| owner.clone())
            }),
        &oracle,
    );
    let pending = report.identifier_reviews();
    let mut ranges: Vec<_> = report
        .entities
        .iter()
        .chain(pending)
        .map(Detection::span)
        .collect();
    ranges.sort_unstable();
    let groups = crate::txt::nemo_exact_group_research::exact_person_groups_in_prepared_review(
        source, &report, &plan,
    );
    let mut group_members = BTreeSet::new();
    let mut eligible = BTreeSet::new();
    let mut vetoes = BTreeMap::<String, usize>::new();
    let mut accepted_scopes = Vec::new();
    for group in groups.iter().flatten() {
        for veto in &group.vetoes {
            *vetoes.entry(format!("group:{veto:?}")).or_default() += 1;
        }
        if group.vetoes.is_empty() {
            let reaches: BTreeSet<_> = group
                .members
                .iter()
                .filter(|member| member.vetoes.is_empty())
                .map(|member| member.span)
                .collect();
            if reaches.len() >= 2 {
                accepted_scopes.push((group.explicit_selection, reaches));
            }
        }
        for member in &group.members {
            group_members.insert(member.span);
            for veto in &member.vetoes {
                *vetoes.entry(format!("member:{veto:?}")).or_default() += 1;
            }
            if group.vetoes.is_empty() && member.vetoes.is_empty() {
                eligible.insert(member.span);
            }
        }
    }
    let mut mixed = 0;
    let mut mixed_multiple = 0;
    let decisions: Vec<_> = pending
        .iter()
        .map(|d| {
            let span = d.span();
            let hits: Vec<_> = sensitive
                .iter()
                .filter(|g| overlaps(g.span(), span))
                .collect();
            if hits.is_empty() {
                return ReviewDecision::Keep;
            }
            if !hits.iter().any(|g| contains(g.span(), span)) {
                mixed += 1;
                mixed_multiple += usize::from(hits.len() > 1);
            }
            ReviewDecision::Automatic
        })
        .collect();
    let must_abstain = gold
        .iter()
        .filter(|g| g.status == "abstain")
        .filter(|g| {
            report
                .entities
                .iter()
                .zip(&plan.proposed)
                .any(|(d, p)| p.pseudonym.is_some() && overlaps(g.span(), d.span()))
        })
        .count();
    let mut candidate_quality = BTreeMap::from([
        ("known_pending_occurrences", 0),
        ("known_with_correct_option", 0),
        ("known_with_wrong_option", 0),
        ("known_with_unverifiable_option", 0),
        ("unknown_or_abstain_with_options", 0),
    ]);
    for (d, choices) in pending.iter().zip(&plan.pending) {
        let Some(g) = sensitive.iter().find(|g| g.exact(d)) else {
            continue;
        };
        let labels: BTreeSet<_> = choices
            .candidates
            .iter()
            .filter(|c| c.compatible)
            .map(|c| c.original.as_str())
            .collect();
        if let Some(id) = g.identity.as_deref().filter(|_| g.status == "sensitive") {
            *candidate_quality
                .get_mut("known_pending_occurrences")
                .unwrap() += 1;
            let kinds: BTreeSet<_> = labels
                .iter()
                .map(|label| owner_match(&oracle, id, label))
                .collect();
            for (bucket, key) in [
                ("correct_owner", "known_with_correct_option"),
                ("wrong_owner", "known_with_wrong_option"),
                ("owner_unverifiable", "known_with_unverifiable_option"),
            ] {
                *candidate_quality.get_mut(key).unwrap() += usize::from(kinds.contains(bucket));
            }
        } else if !labels.is_empty() {
            *candidate_quality
                .get_mut("unknown_or_abstain_with_options")
                .unwrap() += 1;
        }
    }
    let (outside_rust_group, rust_lower_bound, rust_conservative) =
        rust_group_effort(pending.len(), &accepted_scopes);
    let mut metrics = json!({
        "must_abstain_violations":must_abstain,
        "automatic_preserve_violations":gold.iter().filter(|g|g.status=="preserve").filter(|g|report.entities.iter().zip(&plan.proposed).any(|(d,p)|p.pseudonym.is_some() && overlaps(g.span(),d.span()))).count(),
        "candidate_rows":plan.pending.iter().filter(|p| !p.candidates.is_empty()).count(),
        "groups":groups.as_ref().map(Vec::len).ok(),
        "group_members":group_members.len(), "rust_eligible_members":eligible.len(), "vetoes":vetoes,
        "potentially_covered":sensitive.iter().filter(|g| covered(g.span(), &ranges)).count(),
        "sensitive":sensitive.len(),
        "exact":sensitive.iter().filter(|g| report.entities.iter().chain(pending).any(|d| g.exact(d))).count(),
        "reported":ranges.len(),
        "critical":sensitive.iter().filter(|g|g.critical).count(),
        "potentially_covered_critical":sensitive.iter().filter(|g|g.critical && covered(g.span(),&ranges)).count(),
        "manual_decisions":pending.len(), "mixed_ranges":mixed,
        "mixed_multiple_sensitive":mixed_multiple, "detector_rereads_withheld":model.rereads,
        "saved_owner_options":plan.pending.iter().flat_map(|p| &p.candidates)
            .filter(|candidate|candidate.saved && candidate.compatible).count(),
        "automatic_substitutions":plan.proposed.iter().filter(|p|p.pseudonym.is_some()).count(),
        "outside_any_rust_proposal":pending.len().saturating_sub(group_members.len()),
        "supported_rust_group_scopes":accepted_scopes.len(),
        "outside_eligible_rust_group_scope":outside_rust_group,
        "rust_only_lower_bound":rust_lower_bound,
        "rust_only_conservative":rust_conservative,
        "automatic_owner_pairs":pairs(&known,&automatic), "automatic_owner_occurrences":automatic_occurrences, "candidate_option_quality":candidate_quality, "export":null,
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
    let neutral_masks = report
        .entities
        .iter()
        .filter(|item| report.is_prepared_neutral_mask(item.span()))
        .count();
    let guard_additions = report.guard_additions().1;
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
    let exported_occurrences = occurrence_scores(
        &known_attributable,
        known
            .iter()
            .zip(&owners)
            .filter(|(g, _)| g.status == "sensitive")
            .map(|(_, owner)| {
                owner
                    .as_deref()
                    .and_then(|encoded| encoded.split_once(':'))
                    .map(|(_, name)| name.to_owned())
            }),
        &oracle,
    );
    metrics["export"] = json!({
        "restored_exact":reopened.restore(output).plain_text.as_bytes() == bytes,
        "neutral_masks_before_rewrite":neutral_masks,
        "guard_additions_after_decisions":guard_additions,
        "protected":sensitive.iter().filter(|g|covered(g.span(),&written)).count(),
        "unprotected_critical":sensitive.iter().filter(|g|g.critical && !covered(g.span(),&written)).count(),
        "preservation_violations":gold.iter().filter(|g|g.status == "preserve" &&
            written.iter().any(|&s|overlaps(s,g.span()))).count(),
        "owner_pairs":pairs(&known,&owners), "owner_occurrences":exported_occurrences,
    });
    metrics
}

use super::{NominalCollector, NominalWindow, finalize_observed};
use nemo_gliner2_qualification::infer::{Entity, EntityMap};

struct Fixture {
    source: String,
    gold: Vec<Gold>,
    raw: EntityMap,
    direct: Vec<NemoEntity>,
}

impl Fixture {
    fn observation(&mut self, start: usize, end: usize, label: &str, score: f32, direct: bool) {
        let entity = Entity {
            char: [
                self.source[..start].chars().count(),
                self.source[..end].chars().count(),
            ],
            utf8: [start, end],
            label: label.into(),
            score,
        };
        self.raw.insert((entity.char, entity.label.clone()), entity);
        if direct {
            self.direct.push(NemoEntity {
                start,
                end,
                label: if label == "person" || label == "full_name" {
                    "person_name"
                } else {
                    label
                }
                .into(),
                source: "detector".into(),
                score: Some(score.into()),
            });
        }
    }
    fn mention(&mut self, name: &str, owner: Option<&str>, status: &str, label: &str, score: f32) {
        let start = self.source.len();
        self.source.push_str(name);
        let end = self.source.len();
        self.gold.push(Gold {
            start,
            end,
            category: "person".into(),
            status: status.into(),
            critical: status != "preserve",
            identity: owner.map(str::to_owned),
        });
        self.observation(start, end, label, score, true);
        if let Some((a, _)) = name.split_once(' ') {
            self.observation(start, start + a.len(), "first_name", 0.86, false);
            self.observation(start + a.len() + 1, end, "last_name", 0.92, false);
        }
    }
}
fn fixture(variant: usize) -> Fixture {
    let mut f = Fixture {
        source: "DOSSIER FAMILIAL FICTIF – Chronologie contradictoire\n".into(),
        gold: vec![],
        raw: EntityMap::new(),
        direct: vec![],
    };
    let names = match variant {
        0 => [
            "Éloïse Vautrel",
            "Louis Dervan",
            "Paul Dervan",
            "Nora Silvent",
            "Aude Silvent",
            "Éloïse",
            "Dervan",
            "Silvent",
        ],
        1 => [
            "Maëline Varnot",
            "Luc Berlac",
            "Émile Berlac",
            "Anna Verdot",
            "Agnès Verdot",
            "Maëline",
            "Berlac",
            "Verdot",
        ],
        _ => [
            "Anaïs de Valmont",
            "Louis de Faverne",
            "Émile de Faverne",
            "Nora Savelle",
            "Aude Savelle",
            "Anaïs",
            "Faverne",
            "Savelle",
        ],
    };
    let anchors = |f: &mut Fixture| {
        f.source.push_str("\nACTE DE COMPARUTION\n");
        for (i, (title, role)) in [
            ("Mme ", "demanderesse"),
            ("M. ", "père"),
            ("Monsieur ", "frère"),
            ("Madame ", "mère"),
            ("Mme ", "tante"),
        ]
        .into_iter()
        .enumerate()
        {
            f.source.push_str(title);
            f.mention(
                names[i],
                Some(["a", "b1", "b2", "c1", "c2"][i]),
                "sensitive",
                if i % 2 == 0 { "person" } else { "full_name" },
                0.97,
            );
            f.source
                .push_str(&format!(", {role}, comparaît ou est représenté.\n"));
        }
    };
    if variant != 1 {
        anchors(&mut f);
    }
    let intro = [
        "Correspondance au greffe",
        "Déclaration écrite",
        "Audience",
        "Pièces communiquées",
    ];
    for i in 0..50usize {
        if i % 5 == 0 {
            f.source.push_str(&format!(
                "\n{} — dossier annexe {}\n",
                intro[(i / 5) % 4],
                i / 5 + 1
            ));
        }
        for p in (0..3).map(|p| (p + variant + i) % 3) {
            let k = (i * 17 + variant * 7) % 50;
            let (a, b) = if variant == 2 {
                [(22, 40), (18, 43), (30, 45)][p]
            } else {
                [(32, 43), (26, 48), (24, 49)][p]
            };
            let label = if k < a {
                "person"
            } else if k < b {
                "last_name"
            } else {
                "first_name"
            };
            let score = [0.58, 0.78, 0.93, 0.99][(i + p) % 4];
            let title = if p == 0 {
                ""
            } else if p == 1 {
                ["M. ", "Monsieur ", "Mr ", ""][i % 4]
            } else {
                ["Mme ", "Madame ", "Mme ", "M. ", ""][i % 5]
            };
            let prefix = [
                "La correspondance de ",
                "Le témoin cite « ",
                "Dans la lettre, ",
                "Le greffe met en copie ",
                "D’après la déposition, ",
            ][(i + p) % 5];
            let suffix = [
                " porte sur la remise du dossier. ",
                " » sans préciser le destinataire. ",
                " demande le renvoi de la séance. ",
                " a reçu les pièces au même titre que les autres parties. ",
                " figure à l’index ; la remise effective reste à vérifier. ",
            ][(i + 2 * p) % 5];
            f.source.push_str(prefix);
            f.source.push_str(title);
            let name = if i % 11 == 0 {
                names[p + 5].to_uppercase()
            } else {
                names[p + 5].into()
            };
            // Shared surnames have no resolved owner in these sentences.
            f.mention(
                &name,
                if p == 0 { Some("a") } else { None },
                if p == 0 { "sensitive" } else { "abstain" },
                label,
                score,
            );
            let end = f.source.len();
            let start = end - name.len();
            f.source.push_str(suffix);
            if i % 13 == 0 {
                f.observation(
                    start,
                    end,
                    if label == "person" {
                        "last_name"
                    } else {
                        "person"
                    },
                    0.64,
                    false,
                );
                if let Some((off, _)) = name.char_indices().nth(2) {
                    f.observation(start + off, end, "person", 0.09, false);
                }
                f.observation(start, end + 1, "full_name", 0.13, false);
            }
            f.source.push('\n');
        }
    }
    if variant == 1 {
        anchors(&mut f);
    }
    if variant == 2 {
        f.source.push_str("\nIDENTITÉS DISTINCTES — Deux personnes homonymes interviennent sous des mandats qui ne se confondent pas : ");
        f.mention(
            "Camille de Lornac",
            Some("d1"),
            "abstain",
            "full_name",
            0.96,
        );
        f.source.push_str(", la médiatrice, et ");
        f.mention("Camille de Lornac", Some("d2"), "abstain", "person", 0.95);
        f.source
            .push_str(", le représentant. « Camille » dans la citation reste non attribué.\n");
        f.source.push_str("Entendu : « ");
        f.mention("Camille", None, "abstain", "person", 0.96);
        f.source
            .push_str(" attend la remise. »\nLa signature du tiers porte ");
        f.mention("Alix Anaïs", Some("e"), "sensitive", "full_name", 0.96);
        f.source.push_str(
            " : le patronyme est donc aussi une graphie utilisée comme prénom plus haut.\n",
        );
    }
    f.source.push_str("\nNOTE DE CLASSEMENT — Le terme ");
    f.mention("Madame", None, "preserve", "person", 0.91);
    f.source
        .push_str(" est une civilité sans désignation autonome.\n");
    f
}

#[test]
fn paired_synthdoc_familial_c11_benchmark() {
    for version in 0..3 {
        let mut f = fixture(version);
        let mut collector = NominalCollector::new(1);
        for row in f.raw.values() {
            collector.observe(
                &f.source,
                NominalWindow {
                    ordinal: 0,
                    start: 0,
                    end: f.source.len(),
                },
                row,
            );
        }
        let (native, functional, _) = finalize_observed(&f.source, &f.raw, 1, Some(&collector))
            .expect("fixture has valid native evidence");
        let offsets = crate::nemo_projection::source_offsets(&f.source);
        let projected =
            crate::nemo_projection::map_offsets(&f.source, &offsets, &native.final_entities)
                .expect("native offsets valid");
        let native_evidence = crate::nemo_projection::project(
            &f.source,
            &offsets,
            &native.evidence,
            &native.final_entities,
        );
        f.direct.sort_by_key(|r| (r.start, r.end));
        assert_eq!(f.gold.len(), 156 + if version == 2 { 4 } else { 0 });
        for (stage, entities) in [
            ("native_before_projection", projected),
            ("product_after_projection", f.direct),
        ] {
            let rows = entities.len();
            let model = Replay {
                nemo: Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: if stage == "native_before_projection" {
                        native_evidence.clone()
                    } else {
                        NemoEvidence::default()
                    },
                    entities,
                }),
                legacy: None,
                source: &f.source,
                rereads: 0,
                nominal: if stage == "native_before_projection" {
                    functional.clone()
                } else {
                    Default::default()
                },
            };
            let t = std::time::Instant::now();
            let outcome = measure(&f.source, model, &f.gold);
            println!(
                "C11_SYNTH {}",
                json!({"variant":version,"stage":stage,"bytes":f.source.len(),"rows":rows,"native_observations":f.raw.len(),"elapsed_micros":t.elapsed().as_micros(),"outcome":outcome})
            );
            assert!(
                !outcome["sensitive"].is_null(),
                "pipeline did not produce a review plan: {outcome}"
            );
            assert_eq!(
                outcome["automatic_owner_pairs"]["false_merge"], 0,
                "{outcome}"
            );
            assert_eq!(outcome["must_abstain_violations"], 0, "{outcome}");
            assert_eq!(outcome["automatic_preserve_violations"], 0, "{outcome}");
            assert_eq!(outcome["export"]["unprotected_critical"], 0, "{outcome}");
            assert_eq!(outcome["export"]["preservation_violations"], 0, "{outcome}");
            assert_eq!(outcome["export"]["restored_exact"], true, "{outcome}");
        }
    }
}
