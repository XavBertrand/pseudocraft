//! Deliberately aggressive offline experiment; false positives are measured,
//! not suppressed by the product's context and category guards.
use super::{
    ByteSpan, Role, Value, blocked_ranges, json, mention_words, reverse, span, surface, token_re,
    touches, valid, verify_with_key,
};
use anonym_core::txt::identity_diagnostics::{diagnostic_person_parts, diagnostic_person_spelling};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

const MAX_COMPONENT_BYTES: usize = 512;
const MAX_COMPONENT_WORDS: usize = 16;

pub(crate) struct Exhaustive {
    pub(crate) edits: Vec<ByteSpan>,
    pub(crate) counts: Value,
    pub(crate) discovered: BTreeSet<(String, bool)>,
    /// Local retained seed offsets only. Never serialize into an aggregate.
    pub(crate) accepted_root_components: Vec<(ByteSpan, bool)>,
    pub(super) selected: Vec<Component>,
}

pub(crate) fn exhaustive_key(s: &str) -> String {
    // The existing normalization already handles curly apostrophes, accents,
    // decomposed graphemes, hyphens, and case. Also accept the modifier apostrophe.
    diagnostic_person_spelling(&s.replace('ʼ', "'"))
}

type Component = (ByteSpan, Role);

pub(super) fn alpha_component(part: &str) -> bool {
    part.split(['-', '‐', '‑'])
        .all(|p| p.chars().filter(|c| c.is_alphabetic()).take(2).count() == 2)
}

fn parsed(s: &str, start: usize) -> Option<Vec<Component>> {
    let (given, middle, surname) = diagnostic_person_parts(s)?;
    let surname_start = start + (s.len() - surname.len());
    let mut parts = Vec::new();
    if alpha_component(given) {
        parts.push((
            ByteSpan {
                start,
                end: start + given.len(),
            },
            Role::Given,
        ));
    }
    let mut from = given.len();
    for word in middle.split_whitespace() {
        let local = from + s[from..].find(word)?;
        from = local + word.len();
        if alpha_component(word) {
            parts.push((
                ByteSpan {
                    start: start + local,
                    end: start + from,
                },
                Role::Given,
            ));
        }
    }
    if surname
        .split_whitespace()
        .next_back()
        .is_some_and(alpha_component)
    {
        parts.push((
            ByteSpan {
                start: surname_start,
                end: start + s.len(),
            },
            Role::Family,
        ));
    }
    Some(parts)
}

fn bit(role: Role) -> u8 {
    if role == Role::Family { 2 } else { 1 }
}

fn name_pair(text: &str, parts: &[Component]) -> Option<(String, String)> {
    let (first, last) = (*parts.first()?, *parts.last()?);
    (first.1 == Role::Given && last.1 == Role::Family).then(|| {
        (
            exhaustive_key(surface(text, first.0)),
            exhaustive_key(surface(text, last.0)),
        )
    })
}

fn useful_key(text: &str, b: ByteSpan) -> Option<String> {
    if b.end - b.start > MAX_COMPONENT_BYTES {
        return None;
    }
    let k = exhaustive_key(surface(text, b));
    let n = k.split_whitespace().count();
    (n > 0 && n <= MAX_COMPONENT_WORDS).then_some(k)
}

fn potential_gap(text: &str, first: ByteSpan, second: ByteSpan) -> bool {
    text[first.end..second.start]
        .chars()
        .all(|c| c.is_whitespace() || matches!(c, '-' | '‐' | '‑' | '\'' | '’' | 'ʼ'))
}

pub(crate) fn evaluate_exhaustive(
    text: &str,
    people: &[ByteSpan],
    blocked: &[ByteSpan],
) -> Exhaustive {
    evaluate_exhaustive_with(text, people, blocked, &[], &mut |_, _, _| true)
}

pub(super) type RootFilters<'a> = &'a mut dyn FnMut(ByteSpan, ByteSpan, &[ByteSpan]) -> bool;

pub(super) fn evaluate_exhaustive_with(
    text: &str,
    people: &[ByteSpan],
    blocked: &[ByteSpan],
    protects: &[ByteSpan],
    allow_root: RootFilters<'_>,
) -> Exhaustive {
    let words: Vec<_> = token_re()
        .find_iter(text)
        .map(|w| ByteSpan {
            start: w.start(),
            end: w.end(),
        })
        .collect();
    let mut anchors = Vec::new();
    let mut ambiguous_order = Vec::new();
    let mut singletons = Vec::new();
    let mut unsupported = 0;
    for &range in people {
        if let Some(p) = valid(text, range)
            .then(|| mention_words(text, &words, range))
            .flatten()
        {
            let b = span(p[0], p[p.len() - 1]);
            if p.len() == 1 {
                singletons.push(b);
            } else if b.end - b.start <= 2 * MAX_COMPONENT_BYTES
                && let Some(parts) = parsed(surface(text, b), b.start)
            {
                if !allow_root(range, b, p) {
                    continue;
                }
                if let Some((r, _)) = reverse(text, p).filter(|(_, n)| *n == p.len()) {
                    ambiguous_order.push((
                        parts,
                        vec![(r.given, Role::Given), (r.family, Role::Family)],
                    ));
                } else {
                    anchors.push(parts);
                }
            } else {
                unsupported += 1;
            }
        } else {
            unsupported += 1;
        }
    }
    let corroborated: BTreeSet<_> = anchors.iter().filter_map(|p| name_pair(text, p)).collect();
    let mut confirmed_reverse = 0;
    let mut unconfirmed_order = 0;
    for (forward, reversed) in ambiguous_order {
        let known_forward = name_pair(text, &forward).is_some_and(|p| corroborated.contains(&p));
        let known_reverse = name_pair(text, &reversed).is_some_and(|p| corroborated.contains(&p));
        if known_reverse && !known_forward {
            anchors.push(reversed);
            confirmed_reverse += 1;
        } else if known_forward && !known_reverse {
            anchors.push(forward);
        } else {
            // The oriented diagnostic sticks to the production parser's
            // first/middle/last roles when no other spelling corroborates a
            // reversal. This is noisy (count it), but still masks components.
            anchors.push(forward);
            unconfirmed_order += 1;
        }
    }

    let mut dictionaries = BTreeMap::<String, u8>::new();
    let mut exact_roles = BTreeMap::<ByteSpan, u8>::new();
    let mut limited_keys = 0;
    let mut accepted_root_components = BTreeSet::new();
    for (b, role) in anchors.iter().flatten().copied() {
        if let Some(k) = useful_key(text, b) {
            accepted_root_components.insert((b, role == Role::Family));
            *dictionaries.entry(k).or_default() |= bit(role);
            *exact_roles.entry(b).or_default() |= bit(role);
        } else {
            limited_keys += 1;
        }
    }
    let mut untyped_anchors = 0;
    for b in singletons {
        if let Some(bits @ (1 | 2)) =
            useful_key(text, b).and_then(|k| dictionaries.get(&k).copied())
        {
            *exact_roles.entry(b).or_default() |= bits;
        } else {
            untyped_anchors += 1;
        }
    }
    let discovered = dictionaries
        .iter()
        .flat_map(|(k, bits)| {
            [false, true]
                .into_iter()
                .filter(move |&family| bits & if family { 2 } else { 1 } != 0)
                .map(move |family| (k.clone(), family))
        })
        .collect();
    let mut prefixes = BTreeSet::new();
    for key in dictionaries.keys() {
        for (i, c) in key.char_indices() {
            if matches!(c, ' ' | '\'') {
                prefixes.insert(&key[..i]);
            }
        }
    }
    let mut candidates = Vec::new();
    let mut dual = 0;
    let mut unresolved_role = 0;
    for (i, &first) in words.iter().enumerate() {
        for j in i..words.len().min(i + MAX_COMPONENT_WORDS) {
            let b = span(first, words[j]);
            if j > i && !potential_gap(text, words[j - 1], words[j]) {
                break;
            }
            let Some(k) = useful_key(text, b) else { break };
            if let Some(&known) = dictionaries.get(&k) {
                let votes = exact_roles.get(&b).map_or(0, |v| v & known);
                let unresolved = known == 3 && !matches!(votes, 1 | 2);
                let role = match (known, votes) {
                    (1, _) | (3, 1) => Role::Given,
                    (2, _) | (3, 2) => Role::Family,
                    _ => {
                        unresolved_role += 1;
                        // Ambiguity is a metrics outcome, not a bypass of the
                        // user's experiment. This is not a resolved owner/role.
                        Role::Family
                    }
                };
                dual += usize::from(known == 3);
                candidates.push((b, role, matches!(votes, 1 | 2), unresolved));
            }
            if !prefixes.contains(k.as_str()) {
                break;
            }
        }
    }

    // One replacement per source byte. A specifically agreed anchor beats a
    // longer speculative overlap; ties favor greater length, then leftmost.
    candidates.sort_unstable_by_key(|&(b, _, anchor, _)| (!anchor, Reverse(b.end - b.start), b));
    let mut selected = BTreeMap::<usize, Component>::new();
    let mut overlap_rejected = 0;
    let mut selected_unresolved = 0;
    let mut protected_rejected = 0;
    for (b, role, _, unresolved) in candidates {
        if touches(protects, b) {
            protected_rejected += 1;
            continue;
        }
        let occupied = selected
            .range(..b.end)
            .next_back()
            .is_some_and(|(_, (last, _))| last.end > b.start);
        if occupied {
            overlap_rejected += 1;
        } else {
            selected.insert(b.start, (b, role));
            selected_unresolved += usize::from(unresolved);
        }
    }
    let choices: Vec<_> = selected.into_values().collect();
    let (restores, given_keys, family_keys, collision_free) =
        verify_with_key(text, &choices, exhaustive_key);
    let known_people = blocked_ranges(
        text,
        people
            .iter()
            .filter(|&&b| valid(text, b))
            .copied()
            .collect(),
    );
    let known_other = blocked_ranges(
        text,
        blocked
            .iter()
            .filter(|&&b| valid(text, b))
            .copied()
            .collect(),
    );
    let selected = if restores && collision_free {
        choices
    } else {
        vec![]
    };
    let edits = selected.iter().map(|&(b, _)| b).collect::<Vec<_>>();
    let mut counts = json!({
        "status": if restores && collision_free { "ok" } else { "ledger_verification_failed" },
        "parsed_person_anchors": anchors.len(),
        "confirmed_reverse_anchors": confirmed_reverse,
        "unconfirmed_order_anchors": unconfirmed_order,
        "unsupported_or_partial_anchors": unsupported,
        "untyped_single_component_anchors": untyped_anchors,
        "keys_excluded_by_component_budget": limited_keys,
        "discovered_given_keys": dictionaries.values().filter(|&&bits| bits & 1 != 0).count(),
        "discovered_family_keys": dictionaries.values().filter(|&&bits| bits & 2 != 0).count(),
        "discovered_dual_role_keys": dictionaries.values().filter(|&&bits| bits == 3).count(),
        "candidates_with_dual_role": dual,
        "candidates_with_unresolved_role": unresolved_role,
        "edits_with_unresolved_role": if restores && collision_free { selected_unresolved } else { 0 },
        "overlap_candidates_not_applied": overlap_rejected,
        "given_keys": given_keys,
        "family_keys": family_keys,
        "component_edits": edits.len(),
        "components_outside_person_ranges": edits.iter().filter(|&&b| !touches(&known_people, b)).count(),
        "components_overlapping_other_category": edits.iter().filter(|&&b| touches(&known_other, b)).count(),
        "marker_namespace_disjoint": collision_free,
        "exact_roundtrip": restores
    });
    if !protects.is_empty() {
        counts["protected_other_category_candidates_rejected"] = json!(protected_rejected);
    }
    Exhaustive {
        counts,
        edits,
        discovered,
        accepted_root_components: accepted_root_components.into_iter().collect(),
        selected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn occurrence(text: &str, value: &str, n: usize) -> ByteSpan {
        let start = text.match_indices(value).nth(n).expect("fixture surface").0;
        ByteSpan {
            start,
            end: start + value.len(),
        }
    }

    fn output<'a>(text: &'a str, r: &Exhaustive) -> Vec<&'a str> {
        assert_eq!(r.counts["exact_roundtrip"], true);
        assert_eq!(r.counts["marker_namespace_disjoint"], true);
        r.edits.iter().map(|&b| surface(text, b)).collect()
    }

    #[test]
    fn middle_names_and_lowercase_unobserved_variants_are_scanned() {
        let text = concat!(
            "\u{feff}Mme Éléa Milène de la Clairière\r\n",
            "elea / mile\u{300}ne / DE LA CLAIRIÈRE\n",
            "Rappel eleanor, underscore_elea, elea34 et X-elea. ⟦M73LEX:0:G0⟧",
        );
        let person = occurrence(text, "Mme Éléa Milène de la Clairière", 0);
        let result = evaluate_exhaustive(text, &[person], &[]);
        assert_eq!(
            output(text, &result),
            [
                "Éléa",
                "Milène",
                "de la Clairière",
                "elea",
                "mile\u{300}ne",
                "DE LA CLAIRIÈRE"
            ]
        );
        assert_eq!(result.counts["components_outside_person_ranges"], 3);
        assert!(result.discovered.contains(&("milene".into(), false)));
        assert!(
            result
                .discovered
                .contains(&("de la clairiere".into(), true))
        );
        assert_eq!(result.counts["given_keys"], 2);
    }

    #[test]
    fn non_person_homograph_is_an_explicitly_measured_false_positive_candidate() {
        let text = "Mila Vallon ; le vallon est protégé ; Vallon SARL.";
        let person = occurrence(text, "Mila Vallon", 0);
        let other = occurrence(text, "Vallon SARL", 0);
        let result = evaluate_exhaustive(text, &[person], &[other]);
        assert_eq!(
            output(text, &result),
            ["Mila", "Vallon", "vallon", "Vallon"]
        );
        assert_eq!(result.counts["components_outside_person_ranges"], 2);
        assert_eq!(result.counts["components_overlapping_other_category"], 1);
    }

    #[test]
    fn dual_roles_mask_once_without_losing_anchor_roles() {
        let text = "Mila Saturne ; Saturne Tilleul ; saturne et SATURNE.";
        let people = [
            occurrence(text, "Mila Saturne", 0),
            occurrence(text, "Saturne Tilleul", 0),
        ];
        let result = evaluate_exhaustive(text, &people, &[]);
        assert_eq!(
            output(text, &result),
            [
                "Mila", "Saturne", "Saturne", "Tilleul", "saturne", "SATURNE"
            ]
        );
        assert_eq!(result.counts["discovered_dual_role_keys"], 1);
        assert_eq!(result.counts["candidates_with_unresolved_role"], 2);
        assert_eq!(result.counts["given_keys"], 2);
        assert_eq!(result.counts["family_keys"], 2);
    }

    #[test]
    fn exact_anchored_roles_and_geometry_win_overlapping_matches() {
        let text = "Mila Jean-Paul ; Jean Vallon ; Mila Jean Paul ; Jean-Paulette.";
        let people = [
            occurrence(text, "Mila Jean-Paul", 0),
            occurrence(text, "Jean Vallon", 0),
        ];
        let result = evaluate_exhaustive(text, &people, &[]);
        assert_eq!(
            output(text, &result),
            ["Mila", "Jean-Paul", "Jean", "Vallon", "Mila", "Jean Paul"]
        );
        assert_eq!(result.counts["overlap_candidates_not_applied"], 1);
        assert_eq!(result.counts["family_keys"], 2);
    }

    #[test]
    fn uppercase_order_is_corrected_only_with_a_known_pair() {
        let text = "Mila Vallon ; VALLON Mila ; TIMO D’ESTAING ; timo et dʼestaing.";
        let people = [
            occurrence(text, "Mila Vallon", 0),
            occurrence(text, "VALLON Mila", 0),
            occurrence(text, "TIMO D’ESTAING", 0),
        ];
        let result = evaluate_exhaustive(text, &people, &[]);
        assert_eq!(
            output(text, &result),
            [
                "Mila",
                "Vallon",
                "VALLON",
                "Mila",
                "TIMO",
                "D’ESTAING",
                "timo",
                "dʼestaing"
            ]
        );
        assert_eq!(result.counts["confirmed_reverse_anchors"], 1);
        assert_eq!(result.counts["unconfirmed_order_anchors"], 1);
        assert_eq!(result.counts["family_keys"], 2);
    }
}
