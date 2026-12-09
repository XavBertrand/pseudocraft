//! Diagnostic projection: preserve accepted historic Person coverage when a
//! whole-span local edit is compatible with every competing observation.
use super::{ByteSpan, Unified, Value, blocked_ranges, exhaustive_key, json, touches, valid};
use crate::name_coverage;

pub(crate) struct V5 {
    pub(crate) edits: Vec<ByteSpan>,
    pub(crate) fallback: Vec<ByteSpan>,
    pub(crate) counts: Value,
}

fn fail(status: &str, pending: usize) -> V5 {
    V5 {
        edits: Vec::new(),
        fallback: Vec::new(),
        counts: json!({
            "status": status,
            "exact_roundtrip": false,
            "pending_reviews_unchanged": pending,
            "pending_auto_approved": 0,
            "diagnostic_only": true,
        }),
    }
}

/// Existing V0 edits and accepted/pending observations all index the same
/// source. A competing range is a retained or pending non-Person observation.
/// Review ranges are counted but never approved by hypothetical replacements.
pub(crate) fn evaluate_v5(
    text: &str,
    v0: &Unified,
    accepted_people: &[ByteSpan],
    competing: &[ByteSpan],
    pending: &[ByteSpan],
) -> V5 {
    if v0.counts["status"] != "ok" {
        return fail("invalid_v0_projection", pending.len());
    }
    if v0.edits.windows(2).any(|p| p[0].end > p[1].start)
        || v0
            .edits
            .iter()
            .chain(accepted_people)
            .chain(competing)
            .chain(pending)
            .any(|&b| !valid(text, b))
    {
        return fail("invalid_input_ranges", pending.len());
    }

    let competing = blocked_ranges(text, competing.to_vec());
    let review_ranges = blocked_ranges(text, pending.to_vec());
    // Drop a whole edit, never a clipped remainder of a pseudonym operation.
    let safe_v0: Vec<_> = v0
        .edits
        .iter()
        .copied()
        .filter(|&b| !touches(&competing, b))
        .collect();

    let mut historical = accepted_people.to_vec();
    historical.sort_unstable();
    historical.dedup();

    let mut fallback = Vec::new();
    let mut suppression = vec![false; safe_v0.len()];
    let (mut leading_end, mut conflicts, mut pending_conflicts, mut crossing_conflicts) =
        (0, 0, 0, 0);
    let (mut competing_conflicts, mut historical_overlap, mut uncovered) = (0, 0, 0);
    for (i, &b) in historical.iter().enumerate() {
        let overlaps_historical =
            leading_end > b.start || historical.get(i + 1).is_some_and(|next| next.start < b.end);
        leading_end = leading_end.max(b.end);

        if name_coverage(text, b, &safe_v0) == 2
            || !text[b.start..b.end].chars().any(|c| c.is_alphabetic())
        {
            continue;
        }
        uncovered += 1;

        let from = safe_v0.partition_point(|p| p.end <= b.start);
        let to = safe_v0.partition_point(|p| p.start < b.end);
        let crossing = safe_v0[from..to]
            .iter()
            .any(|p| p.start < b.start || p.end > b.end);
        let competing = touches(&competing, b);
        let awaiting_review = touches(&review_ranges, b);
        if competing || awaiting_review || crossing || overlaps_historical {
            conflicts += 1;
            competing_conflicts += usize::from(competing);
            pending_conflicts += usize::from(awaiting_review);
            crossing_conflicts += usize::from(crossing);
            historical_overlap += usize::from(overlaps_historical);
            continue;
        }
        suppression[from..to].fill(true);
        fallback.push(b);
    }

    let mut plan: Vec<_> = safe_v0
        .iter()
        .copied()
        .zip(&suppression)
        .filter_map(|(b, &suppress)| (!suppress).then_some((b, 0)))
        .chain(fallback.iter().copied().map(|b| (b, 1)))
        .collect();
    plan.sort_unstable();
    let (restores, [v0_keys, fallback_keys], collision_free) =
        super::verify_common(text, plan.iter().copied(), exhaustive_key, ['U', 'F']).unwrap_or((
            false,
            [0, 0],
            false,
        ));
    if !restores || !collision_free {
        return fail("ledger_verification_failed", pending.len());
    }
    let edits: Vec<_> = plan.iter().map(|(b, _)| *b).collect();
    let retained_count = plan.len() - fallback.len();

    V5 {
        counts: json!({
            "status": "ok",
            "diagnostic_only": true,
            "v0_input_edits": v0.edits.len(),
            "v0_retained_edits": retained_count,
            "v0_suppressed_by_non_person": v0.edits.len() - safe_v0.len(),
            "v0_suppressed_by_whole_historical_person": safe_v0.len() - retained_count,
            "whole_historical_person_fallbacks": fallback.len(),
            "uncovered_historical_person_before_fallback": uncovered,
            "historical_person_blocked_fallbacks": conflicts,
            "historical_fallback_non_person_conflicts": competing_conflicts,
            "historical_fallback_pending_conflicts": pending_conflicts,
            "historical_fallback_crossing_v0_conflicts": crossing_conflicts,
            "historical_fallback_overlapping_historical_conflicts": historical_overlap,
            "historical_person_fully_covered": historical.iter()
                .filter(|&&b| name_coverage(text, b, &edits) == 2).count(),
            "distinct_retained_lexical_keys": v0_keys,
            "distinct_whole_person_fallback_keys": fallback_keys,
            "fallback_global_keys_learned": 0,
            "pending_reviews_unchanged": pending.len(),
            "pending_auto_approved": 0,
            "component_edits": edits.len(),
            "marker_namespace_disjoint": collision_free,
            "exact_roundtrip": restores,
        }),
        edits,
        fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, token: &str) -> ByteSpan {
        let start = text.find(token).unwrap();
        ByteSpan {
            start,
            end: start + token.len(),
        }
    }

    fn v0(edits: Vec<ByteSpan>) -> Unified {
        Unified {
            edits,
            counts: json!({"status":"ok"}),
        }
    }

    #[test]
    fn restores_whole_accepted_person_over_multiple_components() {
        let text = "Élodie de Valdepin adresse équipe; ⟦M73LEX:0:F0⟧.";
        let a = span(text, "Élodie");
        let b = span(text, "Valdepin");
        let separate = span(text, "équipe");
        let person = span(text, "Élodie de Valdepin");
        let result = evaluate_v5(text, &v0(vec![a, b, separate]), &[person], &[], &[]);
        assert_eq!(result.edits, vec![person, separate]);
        assert_eq!(result.fallback, vec![person]);
        assert_eq!(result.counts["v0_suppressed_by_whole_historical_person"], 2);
        assert_eq!(result.counts["exact_roundtrip"], true);
        assert_eq!(result.counts["marker_namespace_disjoint"], true);
        assert_eq!(result.counts["fallback_global_keys_learned"], 0);
    }

    #[test]
    fn respects_three_exact_or_partial_username_competitors_and_reviews() {
        let text = "Elise Dumas; @Nadia Martin; Sami Legrand_2; Zoé Vernet";
        let people =
            ["Elise Dumas", "Nadia Martin", "Sami Legrand", "Zoé Vernet"].map(|w| span(text, w));
        let usernames = ["Elise Dumas", "@Nadia", "Legrand_2"].map(|w| span(text, w));
        let review = span(text, "Zoé Vernet");
        let pending = [usernames[2], review];
        let base = v0(vec![
            span(text, "Elise"),
            span(text, "Nadia Martin"),
            span(text, "Legrand_2"),
        ]);
        let result = evaluate_v5(text, &base, &people, &usernames, &pending);
        assert!(result.edits.is_empty());
        assert!(result.fallback.is_empty());
        assert_eq!(result.counts["v0_suppressed_by_non_person"], 3);
        assert_eq!(result.counts["historical_fallback_non_person_conflicts"], 3);
        assert_eq!(result.counts["historical_fallback_pending_conflicts"], 2);
        assert_eq!(result.counts["pending_reviews_unchanged"], 2);
        assert_eq!(result.counts["pending_auto_approved"], 0);
    }

    #[test]
    fn crossing_v0_edit_blocks_fallback_without_clipping_or_union() {
        let text = "Alix du Lac voisine.";
        let crossing = span(text, "Lac voisine");
        let person = span(text, "Alix du Lac");
        let result = evaluate_v5(text, &v0(vec![crossing]), &[person], &[], &[]);
        assert_eq!(result.edits, vec![crossing]);
        assert!(result.fallback.is_empty());
        assert_eq!(
            result.counts["historical_fallback_crossing_v0_conflicts"],
            1
        );
    }

    #[test]
    fn existing_pending_person_projection_does_not_authorize_review() {
        let text = "Alice";
        let range = span(text, "Alice");
        let result = evaluate_v5(text, &v0(vec![range]), &[], &[], &[range]);
        assert_eq!(result.edits, vec![range]);
        assert_eq!(result.counts["pending_reviews_unchanged"], 1);
        assert_eq!(result.counts["pending_auto_approved"], 0);
    }

    #[test]
    fn preserves_v0_when_every_person_letter_is_already_covered() {
        let text = "Élodie Valdepin; Zoé Vernet";
        let base = vec![
            span(text, "Élodie"),
            span(text, "Valdepin"),
            span(text, "Zoé"),
            span(text, "Vernet"),
        ];
        let people = [span(text, "Zoé Vernet"), span(text, "Élodie Valdepin")];
        let result = evaluate_v5(text, &v0(base.clone()), &people, &[], &[]);
        assert_eq!(result.edits, base);
        assert!(result.fallback.is_empty());
        assert_eq!(result.counts["historical_person_fully_covered"], 2);
    }

    #[test]
    fn does_not_ignore_exposed_combining_marks() {
        let text = "Ame\u{301}lie";
        let person = span(text, text);
        let base = v0(vec![span(text, "Ame"), span(text, "lie")]);
        let result = evaluate_v5(text, &base, &[person], &[], &[]);
        assert_eq!(result.edits, vec![person]);
        assert_eq!(result.fallback, vec![person]);
        assert_eq!(result.counts["exact_roundtrip"], true);
    }

    #[test]
    fn rejects_invalid_utf8_and_competing_historical_bounds() {
        let text = "Éva de Lune";
        let broken = ByteSpan { start: 1, end: 4 };
        let rejected = evaluate_v5(text, &v0(vec![broken]), &[], &[], &[]);
        assert_eq!(rejected.counts["status"], "invalid_input_ranges");

        let historical = [span(text, "Éva de"), span(text, "de Lune")];
        let result = evaluate_v5(text, &v0(Vec::new()), &historical, &[], &[]);
        assert!(result.edits.is_empty());
        assert_eq!(
            result.counts["historical_fallback_overlapping_historical_conflicts"],
            2
        );
    }
}
