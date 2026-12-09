//! Single lexical namespace and local singleton coverage. No new discovery or
//! global matches; this only reuses selected exhaustive occurrences.
use super::{
    ByteSpan, Exhaustive, Role, Value, exhaustive_key, json, mention_words, span, surface,
    token_re, valid,
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Unified {
    pub(crate) edits: Vec<ByteSpan>,
    pub(crate) counts: Value,
}

fn singleton(text: &str, words: &[ByteSpan], range: ByteSpan) -> Option<ByteSpan> {
    let chunks = mention_words(text, words, range)?;
    let (begin, end) = (*chunks.first()?, *chunks.last()?);
    // A compound particle surname is one lexical component, not a generic
    // multiword name; avoid reinterpreting arbitrary given + family spans.
    if chunks.len() > 5
        || !chunks[..chunks.len() - 1]
            .iter()
            .all(|&part| super::particle(surface(text, part)))
        || !chunks
            .windows(2)
            .all(|p| super::horizontal_gap(text, p[0], p[1]))
        || !super::exhaustive::alpha_component(surface(text, end))
    {
        return None;
    }
    let b = span(begin, end);
    (b.end - b.start <= 512).then_some(b)
}

pub(crate) fn evaluate_unified(
    text: &str,
    people: &[ByteSpan],
    exhaustive: &Exhaustive,
) -> Unified {
    evaluate_unified_with(text, people, exhaustive, &[])
}

pub(super) fn evaluate_unified_with(
    text: &str,
    people: &[ByteSpan],
    exhaustive: &Exhaustive,
    protects: &[ByteSpan],
) -> Unified {
    if exhaustive.counts["status"] != "ok" {
        return Unified {
            edits: vec![],
            counts: json!({"status":"invalid_exhaustive_plan", "component_edits":0, "exact_roundtrip":false}),
        };
    }
    // All normalized keys and the selected role for old aliases remain local.
    let mut previous_roles = BTreeMap::<String, u8>::new();
    for &(b, role) in &exhaustive.selected {
        let mask = if role == Role::Given { 1 } else { 2 };
        *previous_roles
            .entry(exhaustive_key(surface(text, b)))
            .or_default() |= mask;
    }
    let coalesced = previous_roles.values().filter(|&&bits| bits == 3).count();
    let alias_edits = exhaustive
        .selected
        .iter()
        .filter(|&&(b, _)| previous_roles.get(&exhaustive_key(surface(text, b))) == Some(&3))
        .count();

    let mut planned: BTreeMap<_, _> = exhaustive.edits.iter().map(|&b| (b.start, b)).collect();
    let original_count = planned.len();
    let words: Vec<_> = token_re()
        .find_iter(text)
        .map(|w| ByteSpan {
            start: w.start(),
            end: w.end(),
        })
        .collect();
    let mut candidates = BTreeSet::new();
    for &range in people {
        if valid(text, range)
            && let Some(part) = singleton(text, &words, range)
        {
            candidates.insert(part);
        }
    }
    let mut singleton_covered = 0;
    let mut singleton_overlaps = 0;
    let mut protected_singletons = 0;
    let mut global_roles = BTreeMap::<&str, u8>::new();
    for (key, family) in &exhaustive.discovered {
        *global_roles.entry(key).or_default() |= if *family { 2 } else { 1 };
    }
    let mut local_only = BTreeSet::new();
    let mut added_spans = 0;
    let mut ordered: Vec<_> = candidates.into_iter().collect();
    ordered.sort_unstable_by_key(|b| (std::cmp::Reverse(b.end - b.start), *b));
    for part in ordered {
        if super::touches(protects, part) {
            protected_singletons += 1;
            continue;
        }
        if let Some((_, before)) = planned.range(..part.end).next_back()
            && before.end > part.start
        {
            if before.start <= part.start && before.end >= part.end {
                singleton_covered += 1;
            } else {
                singleton_overlaps += 1;
            }
            continue;
        }
        let k = exhaustive_key(surface(text, part));
        if !global_roles.contains_key(k.as_str()) {
            local_only.insert(k);
        }
        planned.insert(part.start, part);
        added_spans += 1;
    }

    let edits: Vec<_> = planned.into_values().collect();
    let (restores, unified_keys, disjoint) = verify_one_namespace(text, &edits);
    let ok = restores && disjoint;
    let mut evidence_counts = [0usize; 4];
    if ok {
        let distinct: BTreeSet<_> = edits
            .iter()
            .map(|&b| exhaustive_key(surface(text, b)))
            .collect();
        for name in distinct {
            evidence_counts[usize::from(*global_roles.get(name.as_str()).unwrap_or(&0))] += 1;
        }
    }
    let mut counts = json!({
        "status": if ok { "ok" } else { "ledger_verification_failed" },
        "unified_keys": unified_keys,
        "unified_keys_by_role_evidence": {
            "unknown": evidence_counts[0], "given_only": evidence_counts[1],
            "family_only": evidence_counts[2], "both": evidence_counts[3]
        },
        "existing_role_keys_coalesced": coalesced,
        "existing_edits_on_coalesced_keys": alias_edits,
        "existing_exhaustive_edits_retained": if ok { original_count } else { 0 },
        "additional_exact_local_singletons": if ok { added_spans } else { 0 },
        "additional_local_only_keys": if ok { local_only.len() } else { 0 },
        "additional_global_matches": 0,
        "singleton_proposals_already_covered": singleton_covered,
        "singleton_proposals_partially_overlapping": singleton_overlaps,
        "component_edits": if ok { edits.len() } else { 0 },
        "marker_namespace_disjoint": disjoint,
        "exact_roundtrip": restores
    });
    if !protects.is_empty() {
        counts["protected_other_category_singletons_rejected"] = json!(protected_singletons);
    }
    Unified {
        counts,
        edits: if ok { edits } else { vec![] },
    }
}

// Use the same verifier/byte ledger as the exhaustive experiment, but put
// every normalized key in one map with no role-dependent marker IDs.
fn verify_one_namespace(text: &str, selected: &[ByteSpan]) -> (bool, usize, bool) {
    super::verify_common(
        text,
        selected.iter().map(|&b| (b, 0usize)),
        exhaustive_key,
        ['U'],
    )
    .map_or((false, 0, false), |(restores, [keys], disjoint)| {
        (restores, keys, disjoint)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexical::evaluate_exhaustive;

    fn nth(text: &str, token: &str, n: usize) -> ByteSpan {
        let start = text.match_indices(token).nth(n).expect("fixture token").0;
        ByteSpan {
            start,
            end: start + token.len(),
        }
    }

    fn observed<'a>(text: &'a str, unified: &Unified) -> Vec<&'a str> {
        assert_eq!(unified.counts["exact_roundtrip"], true);
        assert_eq!(unified.counts["marker_namespace_disjoint"], true);
        unified.edits.iter().map(|&b| surface(text, b)).collect()
    }

    #[test]
    fn one_alias_across_both_original_roles_without_new_coverage() {
        let text = concat!(
            "Éléa Saturne ; SATURNE Tilleul ; saturne. ",
            "⟦M73LEX:0:U0⟧"
        );
        let people = [
            nth(text, "Éléa Saturne", 0),
            nth(text, "SATURNE Tilleul", 0),
        ];
        let exhaustive = evaluate_exhaustive(text, &people, &[]);
        let result = evaluate_unified(text, &people, &exhaustive);
        assert_eq!(result.edits, exhaustive.edits);
        assert_eq!(
            observed(text, &result),
            ["Éléa", "Saturne", "SATURNE", "Tilleul", "saturne"]
        );
        assert_eq!(result.counts["existing_role_keys_coalesced"], 1);
        assert_eq!(result.counts["existing_edits_on_coalesced_keys"], 3);
        assert_eq!(result.counts["unified_keys"], 3);
        assert_eq!(
            result.counts["unified_keys_by_role_evidence"],
            json!({"unknown":0,"given_only":1,"family_only":1,"both":1})
        );
        assert_eq!(result.counts["additional_exact_local_singletons"], 0);
    }

    #[test]
    fn five_local_projections_are_not_new_global_matches_or_role_keys() {
        let text = concat!(
            "\u{feff}Mitreval ; Gréaline ; D’Arclune ; Senne‑Fleur ; Mme MITREVAL\r\n",
            "mitreval et gréaliNE et d'arclune. Maison Senne-Fleur ; RIVIÈRE SARL.",
        );
        let people = [
            nth(text, "Mitreval", 0),
            nth(text, "Gréaline", 0),
            nth(text, "D’Arclune", 0),
            nth(text, "Senne‑Fleur", 0),
            nth(text, "Mme MITREVAL", 0),
        ];
        let exhaustive = evaluate_exhaustive(text, &people, &[nth(text, "RIVIÈRE SARL", 0)]);
        assert!(exhaustive.edits.is_empty());
        assert!(exhaustive.discovered.is_empty());
        let result = evaluate_unified(text, &people, &exhaustive);
        assert_eq!(
            observed(text, &result),
            [
                "Mitreval",
                "Gréaline",
                "D’Arclune",
                "Senne‑Fleur",
                "MITREVAL"
            ]
        );
        assert_eq!(result.counts["additional_exact_local_singletons"], 5);
        assert_eq!(result.counts["additional_local_only_keys"], 4);
        assert_eq!(result.counts["unified_keys_by_role_evidence"]["unknown"], 4);
        assert_eq!(result.counts["additional_global_matches"], 0);
    }

    #[test]
    fn only_whole_isolated_person_spans_and_no_initials_or_partial_overlap() {
        let text =
            "Éléa Clairière ; Mme de la Clairière ; J-P ; Timo de la Rivelle ; Mme de la Rivelle.";
        let people = [
            nth(text, "Éléa Clairière", 0),
            nth(text, "Mme de la Clairière", 0),
            nth(text, "J-P", 0),
            nth(text, "Mme de la Rivelle", 0),
        ];
        let exhaustive = evaluate_exhaustive(text, &people, &[]);
        let result = evaluate_unified(text, &people, &exhaustive);
        assert_eq!(
            observed(text, &result),
            ["Éléa", "Clairière", "Clairière", "de la Rivelle"]
        );
        assert_eq!(
            result.counts["singleton_proposals_partially_overlapping"],
            1
        );
        assert_eq!(result.counts["additional_exact_local_singletons"], 1);
    }
}
