//! Diagnostic-only scoped lexical substitution. Never exposes strings or its restoration ledger.
#[path = "lexical/exhaustive.rs"]
mod exhaustive;
pub(super) use exhaustive::{Exhaustive, evaluate_exhaustive, exhaustive_key};
#[path = "lexical/unified.rs"]
mod unified;
pub(super) use unified::{Unified, evaluate_unified};
#[path = "lexical/ablation.rs"]
mod ablation;
pub(super) use ablation::{AblationPolicy, LexicalEvidence, evaluate_ablation};
#[path = "lexical/v5.rs"]
mod v5;
pub(super) use v5::evaluate_v5;

use anonym_core::txt::ByteSpan;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

pub(super) struct Lexical {
    pub(super) edits: Vec<ByteSpan>,
    pub(super) counts: Value,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Role {
    Given,
    Family,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Pair {
    given: ByteSpan,
    family: ByteSpan,
}
impl Pair {
    fn hull(self) -> ByteSpan {
        ByteSpan {
            start: self.given.start.min(self.family.start),
            end: self.given.end.max(self.family.end),
        }
    }
}

fn key(surface: &str) -> String {
    surface
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace(['’', 'ʼ'], "'")
        .replace(['‐', '‑'], "-")
}

fn token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b\p{L}[\p{L}\p{M}]*(?:[-‐‑'’ʼ]\p{L}[\p{L}\p{M}]*)*\b")
            .expect("static lexical token pattern")
    })
}
fn title_word(s: &str) -> bool {
    matches!(
        key(s).as_str(),
        "m" | "mme"
            | "mmes"
            | "mr"
            | "mrs"
            | "ms"
            | "mlle"
            | "me"
            | "dr"
            | "pr"
            | "monsieur"
            | "madame"
            | "mademoiselle"
            | "maître"
            | "maitre"
    )
}

fn is_name_word(s: &str, family: bool) -> bool {
    let candidate = if family {
        s.strip_prefix("d’")
            .or_else(|| s.strip_prefix("d'"))
            .or_else(|| s.strip_prefix("dʼ"))
            .unwrap_or(s)
    } else {
        s
    };
    !title_word(s)
        && candidate.chars().next().is_some_and(char::is_uppercase)
        && candidate
            .split(['-', '‐', '‑'])
            .all(|piece| piece.chars().filter(|c| c.is_alphabetic()).take(2).count() == 2)
}

fn uppercase(s: &str) -> bool {
    s.chars().any(char::is_uppercase) && !s.chars().any(char::is_lowercase)
}

fn horizontal_gap(text: &str, left: ByteSpan, right: ByteSpan) -> bool {
    let gap = &text[left.end..right.start];
    !gap.is_empty()
        && gap
            .chars()
            .all(|c| matches!(c, ' ' | '\t' | '\u{a0}' | '\u{202f}'))
}

fn particle(s: &str) -> bool {
    matches!(
        key(s).as_str(),
        "de" | "du" | "des" | "la" | "le" | "van" | "von" | "der" | "den" | "da" | "del"
    )
}

fn family_len(text: &str, words: &[ByteSpan]) -> Option<usize> {
    let mut i = 0;
    while i < 3 && i < words.len() && particle(surface(text, words[i])) {
        i += 1;
    }
    let head = *words.get(i)?;
    if !is_name_word(surface(text, head), true)
        || !words[..=i]
            .windows(2)
            .all(|w| horizontal_gap(text, w[0], w[1]))
    {
        return None;
    }
    Some(i + 1)
}

fn surface(text: &str, span: ByteSpan) -> &str {
    &text[span.start..span.end]
}

fn span(head: ByteSpan, tail: ByteSpan) -> ByteSpan {
    ByteSpan {
        start: head.start,
        end: tail.end,
    }
}

fn forward(text: &str, words: &[ByteSpan]) -> Option<(Pair, usize)> {
    let first = *words.first()?;
    if !is_name_word(surface(text, first), false) || !horizontal_gap(text, first, *words.get(1)?) {
        return None;
    }
    let n = 1 + family_len(text, &words[1..])?;
    Some((
        Pair {
            given: first,
            family: span(words[1], words[n - 1]),
        },
        n,
    ))
}

// A surface in the leading uppercase position is not enough to assign a role.
// The caller must additionally corroborate the entire pair against a forward anchor.
fn reverse(text: &str, words: &[ByteSpan]) -> Option<(Pair, usize)> {
    let n = family_len(text, words)?;
    let family = span(words[0], words[n - 1]);
    let given = *words.get(n)?;
    if !uppercase(surface(text, family))
        || !is_name_word(surface(text, given), false)
        || !horizontal_gap(text, words[n - 1], given)
    {
        return None;
    }
    Some((Pair { given, family }, n + 1))
}

fn mention_words<'a>(text: &str, words: &'a [ByteSpan], range: ByteSpan) -> Option<&'a [ByteSpan]> {
    let a = words.partition_point(|w| w.end <= range.start);
    let b = words.partition_point(|w| w.start < range.end);
    let all = &words[a..b];
    let (begin, end) = (*all.first()?, *all.last()?);
    if begin.start < range.start
        || end.end > range.end
        || !surface(
            text,
            ByteSpan {
                start: range.start,
                end: begin.start,
            },
        )
        .trim()
        .is_empty()
        || !surface(
            text,
            ByteSpan {
                start: end.end,
                end: range.end,
            },
        )
        .trim()
        .is_empty()
    {
        return None;
    }
    if title_word(surface(text, begin)) {
        let next = *all.get(1)?;
        if !title_gap(text, begin, next) {
            return None;
        }
        Some(&all[1..])
    } else {
        Some(all)
    }
}

fn anchor(text: &str, words: &[ByteSpan], range: ByteSpan) -> Option<(Pair, bool)> {
    let name = mention_words(text, words, range)?;
    // Reject unsupported boundaries and initialisms. Do not silently drop a
    // third word from a detected span to manufacture a trusted full name.
    let f = forward(text, name)
        .filter(|(_, n)| *n == name.len())
        .map(|(p, _)| p);
    let r = reverse(text, name)
        .filter(|(_, n)| *n == name.len())
        .map(|(p, _)| p);
    match (f, r) {
        (Some(p), None) => Some((p, !uppercase(surface(text, p.given)))),
        (Some(p), Some(_)) if !uppercase(surface(text, p.given)) => Some((p, true)),
        (_, Some(p)) => Some((p, false)),
        _ => None,
    }
}

fn title_gap(text: &str, title: ByteSpan, next: ByteSpan) -> bool {
    let gap = &text[title.end..next.start];
    let remainder = gap.strip_prefix('.').unwrap_or(gap);
    !remainder.is_empty()
        && remainder
            .chars()
            .all(|c| matches!(c, ' ' | '\t' | '\u{a0}' | '\u{202f}'))
}

fn valid(text: &str, s: ByteSpan) -> bool {
    s.start < s.end && text.get(s.start..s.end).is_some()
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

fn blocked_ranges(text: &str, mut blocked: Vec<ByteSpan>) -> Vec<ByteSpan> {
    // Invalid ranges are treated as whole-document blocking by evaluate.
    blocked.sort_unstable();
    let mut merged: Vec<ByteSpan> = Vec::new();
    for b in blocked {
        debug_assert!(valid(text, b));
        if let Some(last) = merged.last_mut().filter(|x| x.end >= b.start) {
            last.end = last.end.max(b.end);
        } else {
            merged.push(b);
        }
    }
    merged
}

fn touches(blocked: &[ByteSpan], b: ByteSpan) -> bool {
    blocked
        .get(blocked.partition_point(|s| s.end <= b.start))
        .is_some_and(|s| overlaps(*s, b))
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Candidate {
    hull: ByteSpan,
    // Source coordinates hold increasing byte offsets, independent of role.
    slots: Vec<(ByteSpan, Role)>,
}
impl From<Pair> for Candidate {
    fn from(pair: Pair) -> Self {
        let mut slots = vec![(pair.given, Role::Given), (pair.family, Role::Family)];
        slots.sort_unstable();
        Self {
            hull: pair.hull(),
            slots,
        }
    }
}

fn pair_keys(text: &str, p: Pair) -> (String, String) {
    (key(surface(text, p.given)), key(surface(text, p.family)))
}

pub(super) fn evaluate(text: &str, people: &[ByteSpan], blocked: &[ByteSpan]) -> Lexical {
    if blocked.iter().any(|b| !valid(text, *b)) {
        return Lexical {
            edits: vec![],
            counts: json!({"status":"invalid_blocked_span", "exact_roundtrip":true, "component_edits":0}),
        };
    }
    let blocked = blocked_ranges(text, blocked.to_vec());
    let words: Vec<_> = token_re()
        .find_iter(text)
        .map(|w| ByteSpan {
            start: w.start(),
            end: w.end(),
        })
        .collect();
    let mut anchors = BTreeSet::new();
    let mut needs_proof = BTreeSet::new();
    let mut partial = Vec::new();
    let mut unsupported = 0;
    let mut protected_anchors = 0;
    for &range in people {
        if !valid(text, range) {
            unsupported += 1;
        } else if touches(&blocked, range) {
            protected_anchors += 1;
        } else if let Some((pair, credible)) = anchor(text, &words, range) {
            if credible {
                anchors.insert(pair);
            } else {
                needs_proof.insert(pair);
            }
        } else {
            partial.push(range);
        }
    }
    let pairs: BTreeSet<_> = anchors.iter().map(|&p| pair_keys(text, p)).collect();
    let given: BTreeSet<_> = pairs.iter().map(|(g, _)| g.clone()).collect();
    let family: BTreeSet<_> = pairs.iter().map(|(_, f)| f.clone()).collect();
    let mixed: BTreeSet<_> = given.intersection(&family).collect();

    let mut candidates: BTreeSet<Candidate> = anchors.iter().copied().map(Into::into).collect();
    let mut uncorroborated = 0;
    for p in needs_proof {
        if pairs.contains(&pair_keys(text, p)) {
            candidates.insert(p.into());
        } else {
            uncorroborated += 1;
        }
    }
    let mut full = candidates.clone();
    let mut single_in_person = 0;
    for range in partial {
        let singleton = mention_words(text, &words, range).and_then(|name| {
            let b = span(*name.first()?, *name.last()?);
            match (
                given.contains(&key(surface(text, b))),
                family.contains(&key(surface(text, b))),
            ) {
                (true, false) if name.len() == 1 && is_name_word(surface(text, b), false) => {
                    Some((b, Role::Given))
                }
                (false, true) if family_len(text, name) == Some(name.len()) => {
                    Some((b, Role::Family))
                }
                _ => None,
            }
        });
        if let Some((b, role)) = singleton {
            candidates.insert(Candidate {
                hull: b,
                slots: vec![(b, role)],
            });
            single_in_person += 1;
        } else {
            unsupported += 1;
        }
    }
    if !pairs.is_empty() {
        for (i, &first) in words.iter().enumerate() {
            let suffix = &words[i..];
            let f = forward(text, suffix)
                .map(|(p, _)| p)
                .filter(|&p| pairs.contains(&pair_keys(text, p)));
            let r = reverse(text, suffix)
                .map(|(p, _)| p)
                .filter(|&p| pairs.contains(&pair_keys(text, p)));
            match (f, r) {
                (Some(p), None) | (None, Some(p)) => {
                    let c = Candidate::from(p);
                    full.insert(c.clone());
                    candidates.insert(c);
                }
                (Some(p), Some(q)) => {
                    // Both plausible parses enter overlap resolution, which
                    // vetoes their whole group if either assigns different slots.
                    full.insert(p.into());
                    full.insert(q.into());
                    candidates.insert(p.into());
                    candidates.insert(q.into());
                }
                (None, None) => {}
            }
            if i > 0
                && title_word(surface(text, words[i - 1]))
                && title_gap(text, words[i - 1], first)
                // Do not mistake the initial in e.g. "Mme M. Surname"
                // for a second independently trusted title.
                && !(i > 1
                    && title_word(surface(text, words[i - 2]))
                    && title_gap(text, words[i - 2], words[i - 1]))
                && let Some(n) = family_len(text, suffix)
            {
                let b = span(first, suffix[n - 1]);
                if family.contains(&key(surface(text, b))) {
                    candidates.insert(Candidate {
                        hull: b,
                        slots: vec![(b, Role::Family)],
                    });
                }
            }
        }
    }

    // A singleton matching a known full candidate's exact slot adds no
    // conflicting evidence and must not veto that full candidate.
    let full_slots: BTreeSet<_> = full.iter().flat_map(|c| c.slots.iter().copied()).collect();
    candidates.retain(|c| c.slots.len() > 1 || !full_slots.contains(&c.slots[0]));
    let mut selected = Vec::new();
    let mut hits = [0usize; 3]; // mixed role, protected, overlap
    let mut group = Vec::new();
    let mut group_end = 0;
    let mut finish_group = |group: &mut Vec<Candidate>| {
        if group.len() > 1 {
            hits[2] += group.len();
            group.clear();
            return;
        }
        if let Some(c) = group.pop() {
            if touches(&blocked, c.hull) {
                hits[1] += 1;
            } else if c
                .slots
                .iter()
                .any(|&(s, _)| mixed.contains(&key(surface(text, s))))
            {
                hits[0] += 1;
            } else {
                selected.extend(c.slots);
            }
        }
    };
    for c in candidates {
        if c.hull.start >= group_end {
            finish_group(&mut group);
            group_end = c.hull.end;
        } else {
            group_end = group_end.max(c.hull.end);
        }
        group.push(c);
    }
    finish_group(&mut group);

    let (restores, given_keys, family_keys, collision_free) = verify(text, &selected);
    let recognized = blocked_ranges(
        text,
        people
            .iter()
            .filter(|&&b| valid(text, b))
            .copied()
            .collect(),
    );
    let outside = selected
        .iter()
        .filter(|&&(b, _)| !touches(&recognized, b))
        .count();
    let edits = selected.into_iter().map(|(b, _)| b).collect::<Vec<_>>();
    Lexical {
        counts: json!({
            "status": if restores && collision_free { "ok" } else { "ledger_verification_failed" },
            "credible_anchors": anchors.len(),
            "uncorroborated_anchors": uncorroborated,
            "unsupported_or_partial_anchors": unsupported,
            "protected_anchors": protected_anchors,
            "single_component_candidates_in_person_ranges": single_in_person,
            "corroborated_full_candidates": full.len(),
            "mixed_role_keys": mixed.len(),
            "mixed_role_candidates_abstained": hits[0],
            "protected_candidates_abstained": hits[1],
            "overlap_candidates_abstained": hits[2],
            "given_keys": given_keys,
            "family_keys": family_keys,
            "component_edits": if restores && collision_free { edits.len() } else { 0 },
            "components_outside_person_ranges": if restores && collision_free { outside } else { 0 },
            "marker_namespace_disjoint": collision_free,
            "exact_roundtrip": restores
        }),
        edits: if restores && collision_free {
            edits
        } else {
            vec![]
        },
    }
}

// One exact marker per (role, canonical key), never present in original input.
// The ordered byte ledger (not a canonicalization-based inverse) is required
// where one normalized key replaces multiple distinct original graphies.
fn verify(text: &str, selected: &[(ByteSpan, Role)]) -> (bool, usize, usize, bool) {
    verify_with_key(text, selected, key)
}

fn verify_with_key(
    text: &str,
    selected: &[(ByteSpan, Role)],
    normalizer: impl Fn(&str) -> String,
) -> (bool, usize, usize, bool) {
    verify_common(
        text,
        selected.iter().map(|&(b, role)| {
            (
                b,
                match role {
                    Role::Given => 0,
                    Role::Family => 1,
                },
            )
        }),
        normalizer,
        ['G', 'F'],
    )
    .map_or(
        (false, 0, 0, false),
        |(restores, [given, family], disjoint)| (restores, given, family, disjoint),
    )
}

fn verify_common<const N: usize>(
    text: &str,
    selected: impl IntoIterator<Item = (ByteSpan, usize)>,
    normalizer: impl Fn(&str) -> String,
    codes: [char; N],
) -> Option<(bool, [usize; N], bool)> {
    const STEM: &str = "⟦M73LEX:";
    let used: BTreeSet<usize> = text
        .match_indices(STEM)
        .filter_map(|(i, _)| text[i + STEM.len()..].split_once(':')?.0.parse().ok())
        .collect();
    let nonce = (0..=used.len())
        .find(|i| !used.contains(i))
        .expect("unused marker nonce");
    let prefix = format!("{STEM}{nonce}:");
    let mut maps: [BTreeMap<String, usize>; N] = std::array::from_fn(|_| BTreeMap::new());
    let (mut output, mut ledger) = (String::with_capacity(text.len()), Vec::new());
    let mut at = 0;
    for (b, namespace) in selected {
        let untouched = text.get(at..b.start)?;
        let original = text.get(b.start..b.end)?;
        let keys = maps.get_mut(namespace)?;
        let next = keys.len();
        let id = *keys.entry(normalizer(original)).or_insert(next);
        output.push_str(untouched);
        let marker = format!("{prefix}{}{id}⟧", codes[namespace]);
        let index = output.len();
        output.push_str(&marker);
        ledger.push((index, marker, original));
        at = b.end;
    }
    output.push_str(&text[at..]);
    let mut restored = String::with_capacity(text.len());
    let mut previous = 0;
    let collision_free =
        !text.contains(&prefix) && output.match_indices(&prefix).count() == ledger.len();
    let counts = maps.each_ref().map(BTreeMap::len);
    for (index, marker, original) in ledger {
        let unedited = output.get(previous..index)?;
        let end = index.checked_add(marker.len())?;
        if output.get(index..end) != Some(marker.as_str()) {
            return Some((false, counts, collision_free));
        }
        restored.push_str(unedited);
        restored.push_str(original);
        previous = end;
    }
    restored.push_str(&output[previous..]);
    Some((
        restored.as_bytes() == text.as_bytes(),
        counts,
        collision_free,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nth(text: &str, term: &str, n: usize) -> ByteSpan {
        let start = text.match_indices(term).nth(n).expect("fixture surface").0;
        ByteSpan {
            start,
            end: start + term.len(),
        }
    }

    fn edited<'a>(text: &'a str, result: &Lexical) -> Vec<&'a str> {
        assert_eq!(result.counts["exact_roundtrip"], true);
        assert_eq!(result.counts["marker_namespace_disjoint"], true);
        assert!(result.edits.windows(2).all(|p| p[0].end <= p[1].start));
        result.edits.iter().map(|&b| surface(text, b)).collect()
    }

    #[test]
    fn exact_original_graphies_with_disjoint_namespace_and_reverse() {
        let text = concat!(
            "\u{feff}Mme Éléa d’Épinay-Fleur\r\n",
            "Éléa d'Épinay‑Fleur\n",
            "d’Épinay-Fleur Éléa\n",
            "D’ÉPINAY-FLEUR Éléa\n",
            " ⟦M73LEX:0:G0⟧ ",
        );
        let report = evaluate(text, &[nth(text, "Mme Éléa d’Épinay-Fleur", 0)], &[]);
        assert_eq!(
            edited(text, &report),
            [
                "Éléa",
                "d’Épinay-Fleur",
                "Éléa",
                "d'Épinay‑Fleur",
                "D’ÉPINAY-FLEUR",
                "Éléa"
            ]
        );
        assert_eq!(report.counts["given_keys"], 1);
        assert_eq!(report.counts["family_keys"], 1);
        assert_eq!(report.counts["components_outside_person_ranges"], 4);
    }

    #[test]
    fn same_family_maps_lexically_without_merging_owners() {
        let text = concat!(
            "Éléa de la Clairière ; Timo de la Clairière.\n",
            "Mme de la Clairière / de la Clairière / Éléa / Éléa.\n",
            "TIMO DE LA CLAIRIÈRE\n",
        );
        let anchors = [
            nth(text, "Éléa de la Clairière", 0),
            nth(text, "Timo de la Clairière", 0),
            nth(text, "Éléa", 1),
        ];
        let report = evaluate(text, &anchors, &[]);
        assert_eq!(
            edited(text, &report),
            [
                "Éléa",
                "de la Clairière",
                "Timo",
                "de la Clairière",
                "de la Clairière",
                "Éléa",
                "TIMO",
                "DE LA CLAIRIÈRE"
            ]
        );
        assert_eq!(report.counts["given_keys"], 2);
        assert_eq!(report.counts["family_keys"], 1);
        assert_eq!(
            report.counts["single_component_candidates_in_person_ranges"],
            1
        );
    }

    #[test]
    fn both_roles_blocked_mixed_homonyms_and_protected_other_categories() {
        let text = concat!(
            "Éléa Saturne ; Saturne Tilleul ; Mme Saturne ; Saturne.\n",
            "Mila Vallon ; Mila Vallon SARL ; Mme Vallon ; VALENCE Rémi.\n",
            "Mme M. Vallon ; J-P Vallon ; Mila\nVallon.",
        );
        let anchors = [
            nth(text, "Éléa Saturne", 0),
            nth(text, "Saturne Tilleul", 0),
            nth(text, "Saturne", 3),
            nth(text, "Mila Vallon", 0),
            nth(text, "Mila Vallon", 1),
            nth(text, "VALENCE Rémi", 0),
            nth(text, "J-P Vallon", 0),
        ];
        let protected = [nth(text, "Mila Vallon SARL", 0)];
        let report = evaluate(text, &anchors, &protected);
        assert_eq!(edited(text, &report), ["Mila", "Vallon", "Vallon"]);
        assert_eq!(report.counts["mixed_role_keys"], 1);
        assert_eq!(report.counts["protected_anchors"], 1);
        assert_eq!(report.counts["uncorroborated_anchors"], 1);
    }

    #[test]
    fn incompatible_overlapping_components_abstain_without_reordering() {
        let text =
            "Éléa de la Clairière ; de la Clairière Éléa ; Éléa Clairière ; Éléa de la Clairière.";
        let full = nth(text, "Éléa de la Clairière", 0);
        let short = nth(text, "la Clairière", 0);
        let report = evaluate(text, &[full, short, nth(text, "Éléa Clairière", 0)], &[]);
        assert_eq!(
            edited(text, &report),
            [
                "Éléa",
                "de la Clairière",
                "Éléa",
                "Clairière",
                "Éléa",
                "de la Clairière"
            ]
        );
    }

    #[test]
    fn invalid_protected_offsets_fail_closed() {
        let text = concat!(
            "Éléa de la Clairière ; Clairière Timo ; Éléa de la Clairière Timo. ",
            "Mila Vallon ; VALENCE Rémi.",
        );
        let report = evaluate(
            text,
            &[
                nth(text, "Éléa de la Clairière", 0),
                nth(text, "Clairière Timo", 0),
                nth(text, "Mila Vallon", 0),
                nth(text, "VALENCE Rémi", 0),
            ],
            &[],
        );
        assert_eq!(
            edited(text, &report),
            [
                "Éléa",
                "de la Clairière",
                "Clairière",
                "Timo",
                "Mila",
                "Vallon"
            ]
        );
        assert_eq!(report.counts["overlap_candidates_abstained"], 2);
    }
}
