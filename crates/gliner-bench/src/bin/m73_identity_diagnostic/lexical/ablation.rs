//! Developer-only independent ablations for the experimental lexical projection.
use super::{ByteSpan, Unified, blocked_ranges, horizontal_gap, json, surface, touches, valid};
use super::{exhaustive::evaluate_exhaustive_with, unified::evaluate_unified_with};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default)]
pub(crate) struct AblationPolicy {
    pub(crate) independent_seed_only: bool,
    pub(crate) corroborated_fragments: bool,
    pub(crate) protect_other: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct LexicalEvidence<'a> {
    pub(crate) admitted_model: &'a [ByteSpan],
    pub(crate) admitted_rule: &'a [ByteSpan],
    pub(crate) directly_detected: &'a [ByteSpan],
    pub(crate) complete: bool,
}

struct Evidence {
    // De-duplicated exact spans and a prefix maximum end for a containing
    // individual event. Never merge overlapping spans to manufacture evidence.
    exact: BTreeSet<ByteSpan>,
    ends: Vec<(usize, usize)>,
}

impl Evidence {
    fn new(text: &str, ranges: &[ByteSpan]) -> Self {
        let exact: BTreeSet<_> = ranges.iter().copied().filter(|&b| valid(text, b)).collect();
        let mut max_end = 0;
        let ends = exact
            .iter()
            .map(|&b| {
                max_end = max_end.max(b.end);
                (b.start, max_end)
            })
            .collect();
        Self { exact, ends }
    }

    fn covers(&self, b: ByteSpan) -> bool {
        let i = self.ends.partition_point(|(start, _)| *start <= b.start);
        i > 0 && self.ends[i - 1].1 >= b.end
    }
}

fn capital_head(s: &str) -> bool {
    let candidate = s
        .strip_prefix("d’")
        .or_else(|| s.strip_prefix("d'"))
        .or_else(|| s.strip_prefix("dʼ"))
        .unwrap_or(s);
    candidate.starts_with(char::is_uppercase) && super::exhaustive::alpha_component(candidate)
}

// One orthographically formed full name can corroborate contained proper
// components. No name list, per-key occurrence threshold, or substring count.
fn structural_root(text: &str, words: &[ByteSpan]) -> bool {
    words.len() >= 2
        && words.windows(2).all(|p| horizontal_gap(text, p[0], p[1]))
        && capital_head(surface(text, words[0]))
        && capital_head(surface(text, words[words.len() - 1]))
        && words[1..words.len() - 1].iter().all(|&b| {
            let word = surface(text, b);
            capital_head(word) || super::particle(word)
        })
}

pub(crate) fn evaluate_ablation(
    text: &str,
    people: &[ByteSpan],
    blocked: &[ByteSpan],
    evidence: LexicalEvidence<'_>,
    policy: AblationPolicy,
) -> Unified {
    if !evidence.complete && policy.independent_seed_only {
        return Unified {
            edits: vec![],
            counts: json!({
                "status":"incomplete_seed_evidence", "native_execution":false,
                "ablation_policy": {
                    "independent_seed_only": policy.independent_seed_only,
                    "corroborated_fragments": policy.corroborated_fragments,
                    "protect_other": policy.protect_other
                },
                "component_edits":0,"exact_roundtrip":false
            }),
        };
    }

    let model = Evidence::new(text, evidence.admitted_model);
    let rule = Evidence::new(text, evidence.admitted_rule);
    let direct = Evidence::new(text, evidence.directly_detected);
    let other_ranges = blocked_ranges(
        text,
        blocked
            .iter()
            .copied()
            .filter(|&b| valid(text, b))
            .collect(),
    );
    let protects = if policy.protect_other {
        other_ranges.as_slice()
    } else {
        &[]
    };
    let (mut evaluated, mut model_roots, mut rule_roots, mut direct_roots) =
        (0usize, 0usize, 0usize, 0usize);
    let (mut rejected_independent, mut rejected_structure, mut rejected_structure_exact) =
        (0usize, 0usize, 0usize);
    let (mut accepted_exact, mut accepted_derived) = (0usize, 0usize);
    let mut accept = |whole: ByteSpan, body: ByteSpan, words: &[ByteSpan]| {
        evaluated += 1;
        let model_cover = model.covers(body);
        let rule_cover = rule.covers(body);
        model_roots += usize::from(model_cover);
        rule_roots += usize::from(rule_cover);
        direct_roots += usize::from(direct.covers(body));
        if policy.independent_seed_only && !(model_cover || rule_cover) {
            rejected_independent += 1;
            return false;
        }
        let exact = [whole, body]
            .iter()
            .any(|b| model.exact.contains(b) || rule.exact.contains(b));
        // A detector can admit the entire parent without corroborating its
        // decomposition. V2 tests structure independently of provenance, even
        // for exact model spans. Only V1 imposes prior admission.
        if policy.corroborated_fragments && !structural_root(text, words) {
            rejected_structure += 1;
            rejected_structure_exact += usize::from(exact);
            return false;
        }
        if exact {
            accepted_exact += 1;
        } else {
            accepted_derived += 1;
        }
        true
    };
    let exhaustive = evaluate_exhaustive_with(text, people, blocked, protects, &mut accept);
    let mut unified = evaluate_unified_with(text, people, &exhaustive, protects);
    unified.counts["native_execution"] = json!(true);
    unified.counts["ablation_policy"] = json!({
        "independent_seed_only": policy.independent_seed_only,
        "corroborated_fragments": policy.corroborated_fragments,
        "protect_other": policy.protect_other,
    });
    unified.counts["root_evidence"] = json!({
        "complete": evidence.complete,
        "roots_evaluated": evaluated,
        "covered_by_admitted_model": model_roots,
        "covered_by_admitted_rule": rule_roots,
        "rejected_missing_independent_parent": rejected_independent,
        "covered_by_direct_final_detection": direct_roots,
        "rejected_fragment_structure": rejected_structure,
        "rejected_fragment_structure_exact_parent": rejected_structure_exact,
        "accepted_exact_model_or_rule_root": accepted_exact,
        "accepted_other_or_derived_root": accepted_derived
    });
    unified.counts["global_edits_rejected_other_category"] = json!(
        exhaustive.counts["protected_other_category_candidates_rejected"]
            .as_u64()
            .unwrap_or(0)
    );
    unified.counts["local_edits_rejected_other_category"] = json!(
        unified.counts["protected_other_category_singletons_rejected"]
            .as_u64()
            .unwrap_or(0)
    );
    unified.counts["edits_overlapping_other_category"] = json!(
        unified
            .edits
            .iter()
            .filter(|&&b| touches(&other_ranges, b))
            .count()
    );
    unified
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexical::{evaluate_exhaustive, evaluate_unified};

    fn nth(text: &str, phrase: &str, n: usize) -> ByteSpan {
        let start = text.match_indices(phrase).nth(n).expect("fixture phrase").0;
        ByteSpan {
            start,
            end: start + phrase.len(),
        }
    }

    fn output<'a>(text: &'a str, out: &Unified) -> Vec<&'a str> {
        assert_eq!(out.counts["exact_roundtrip"], true);
        out.edits.iter().map(|&b| surface(text, b)).collect()
    }

    #[test]
    fn v1_containing_admission_required_no_self_or_composed_evidence() {
        let text = concat!(
            "Mila Vallon ; Ludo Pierre ; Nadia Galet ; Mila vallon ; ",
            "ludo et pierre ; nadia et galet ; Mme Isalune."
        );
        let people = [
            nth(text, "Mila Vallon", 0),
            nth(text, "Ludo Pierre", 0),
            nth(text, "Nadia Galet", 0),
            nth(text, "Mme Isalune", 0),
        ];
        let model = [people[0], nth(text, "Ludo", 0), nth(text, "Nadia", 0)];
        let rule = [nth(text, "Pierre", 0)];
        let bare = evaluate_unified(text, &people, &evaluate_exhaustive(text, &people, &[]));
        let out = evaluate_ablation(
            text,
            &people,
            &[],
            LexicalEvidence {
                admitted_model: &model,
                admitted_rule: &rule,
                directly_detected: &people,
                complete: true,
            },
            AblationPolicy {
                independent_seed_only: true,
                ..AblationPolicy::default()
            },
        );
        assert!(bare.edits.len() > out.edits.len());
        assert_eq!(
            output(text, &out),
            ["Mila", "Vallon", "Mila", "vallon", "Isalune"]
        );
        assert_eq!(
            out.counts["root_evidence"]["rejected_missing_independent_parent"],
            2
        );
    }

    #[test]
    fn v2_judges_decomposition_without_repeating_v1_provenance_gate() {
        let text = concat!(
            "Mme Éléa Milène Clairière ; Mila sans rapport ; ",
            "M. Nino Balise ; Nilo pierre ; balise ; Mme Isalune."
        );
        let people = [
            nth(text, "Éléa Milène Clairière", 0), // final Person, no independent admission
            nth(text, "Mila sans rapport", 0),     // exact whole-model parent, poor components
            nth(text, "Nino Balise", 0),
            nth(text, "Nilo pierre", 0),
            nth(text, "Mme Isalune", 0),
        ];
        let model = [people[1], people[2]];
        let evidence = LexicalEvidence {
            admitted_model: &model,
            directly_detected: &model,
            complete: true,
            ..LexicalEvidence::default()
        };
        let v1 = evaluate_ablation(
            text,
            &people,
            &[],
            evidence,
            AblationPolicy {
                independent_seed_only: true,
                ..AblationPolicy::default()
            },
        );
        assert_eq!(
            output(text, &v1),
            [
                "Mila", "sans", "rapport", "Nino", "Balise", "balise", "Isalune"
            ]
        );
        let v2 = evaluate_ablation(
            text,
            &people,
            &[],
            evidence,
            AblationPolicy {
                corroborated_fragments: true,
                ..AblationPolicy::default()
            },
        );
        assert_eq!(
            output(text, &v2),
            [
                "Éléa",
                "Milène",
                "Clairière",
                "Nino",
                "Balise",
                "balise",
                "Isalune"
            ]
        );
        assert_eq!(
            v2.counts["root_evidence"]["accepted_other_or_derived_root"],
            1
        );
        assert_eq!(
            v2.counts["root_evidence"]["accepted_exact_model_or_rule_root"],
            1
        );
        assert_eq!(v2.counts["root_evidence"]["rejected_fragment_structure"], 2);
        assert_eq!(
            v2.counts["root_evidence"]["rejected_fragment_structure_exact_parent"],
            1
        );
        assert_eq!(
            v2.counts["root_evidence"]["rejected_missing_independent_parent"],
            0
        );
        let v2_without_seed_evidence = evaluate_ablation(
            text,
            &people,
            &[],
            LexicalEvidence::default(),
            AblationPolicy {
                corroborated_fragments: true,
                ..AblationPolicy::default()
            },
        );
        assert_eq!(v2_without_seed_evidence.edits, v2.edits);
    }

    #[test]
    fn v3_protects_competing_categories_in_global_and_local_edits_without_relearning() {
        let text = "Mila Vallon ; Vallon SARL ; Mme Isaline ; Mme Timaline ; vallon.";
        let people = [
            nth(text, "Mila Vallon", 0),
            nth(text, "Mme Isaline", 0),
            nth(text, "Mme Timaline", 0),
        ];
        let denied = [nth(text, "Vallon SARL", 0), nth(text, "Isaline", 0)];
        let out = evaluate_ablation(
            text,
            &people,
            &denied,
            LexicalEvidence::default(),
            AblationPolicy {
                protect_other: true,
                ..AblationPolicy::default()
            },
        );
        assert_eq!(output(text, &out), ["Mila", "Vallon", "Timaline", "vallon"]);
        assert_eq!(out.counts["global_edits_rejected_other_category"], 1);
        assert_eq!(out.counts["local_edits_rejected_other_category"], 1);
        assert_eq!(out.counts["edits_overlapping_other_category"], 0);
        assert_eq!(
            out.counts["unified_keys_by_role_evidence"]["family_only"],
            1
        );
    }

    #[test]
    fn missing_observations_are_not_scored_as_native_and_zero_gates_match_v0() {
        let text = "Mila Vallon ; Vallon ; Mme Isaline.";
        let people = [nth(text, "Mila Vallon", 0), nth(text, "Mme Isaline", 0)];
        let incomplete = evaluate_ablation(
            text,
            &people,
            &[],
            LexicalEvidence::default(),
            AblationPolicy {
                independent_seed_only: true,
                ..AblationPolicy::default()
            },
        );
        assert_eq!(incomplete.counts["status"], "incomplete_seed_evidence");
        assert_eq!(incomplete.counts["native_execution"], false);
        assert!(incomplete.edits.is_empty());
        let v0 = evaluate_unified(text, &people, &evaluate_exhaustive(text, &people, &[]));
        let off = evaluate_ablation(
            text,
            &people,
            &[],
            LexicalEvidence::default(),
            AblationPolicy::default(),
        );
        assert_eq!(off.edits, v0.edits);
        assert_eq!(off.counts["exact_roundtrip"], v0.counts["exact_roundtrip"]);
    }
}
