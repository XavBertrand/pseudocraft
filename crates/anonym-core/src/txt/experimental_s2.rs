//! Fixed S2 n°2 evidence policy for the opt-in distribution.
use super::surface::{canonical, name_hyphen, restoration_boundary};
use nemo_gliner2_qualification::infer::{Entity, EntityMap};

#[derive(Debug)]
pub(crate) struct SourceGeometry;
use std::collections::{BTreeMap, BTreeSet};

const NAME_EVIDENCE: [&str; 6] = [
    "person",
    "full_name",
    "first_name",
    "last_name",
    "organization_name",
    "company_name",
];

fn admission_threshold(label: &str) -> f32 {
    if matches!(label, "person" | "full_name") {
        0.15
    } else {
        0.30
    }
}

/// Weak evidence is read only for the existing name labels. It never becomes
/// an ordinary detection without passing the unchanged admission threshold.
pub(crate) fn review_evidence_thresholds() -> BTreeMap<String, f32> {
    NAME_EVIDENCE
        .into_iter()
        .map(|label| (label.to_owned(), 0.05))
        .collect()
}

pub(crate) fn admitted(candidates: &EntityMap) -> EntityMap {
    candidates
        .iter()
        .filter(|(_, row)| row.score >= admission_threshold(&row.label))
        .map(|(key, row)| (key.clone(), row.clone()))
        .collect()
}

fn words(text: &str) -> impl DoubleEndedIterator<Item = &str> {
    text.split(|c: char| !c.is_alphabetic() && c != '-' && c != '\'' && c != '’')
        .filter(|word| word.chars().any(char::is_alphabetic))
}

fn immediate_title(prefix: &str) -> bool {
    let line = prefix.rsplit(['\n', '\r']).next().unwrap_or_default();
    let trimmed = line.trim_end_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    if trimmed.len() == line.len() {
        return false;
    }
    let previous = trimmed.split_whitespace().next_back().unwrap_or_default();
    matches!(
        previous.to_ascii_lowercase().as_str(),
        "m." | "mme"
            | "mme."
            | "mlle"
            | "madame"
            | "monsieur"
            | "me"
            | "me."
            | "maître"
            | "maitre"
            | "dr"
            | "dr."
    )
}

fn insert(result: &mut EntityMap, entity: &Entity, label: &str) {
    let key = (entity.utf8, label.to_owned());
    if result.get(&key).is_none_or(|old| old.score < entity.score) {
        result.insert(
            key,
            Entity {
                label: label.to_owned(),
                ..entity.clone()
            },
        );
    }
}

fn route(label: &str) -> &str {
    match label {
        "username" => "user_name",
        "state_or_region" => "state",
        "postal_code" => "postcode",
        "routing_number" => "bank_routing_number",
        "payment_card" => "credit_debit_card",
        _ => label,
    }
}

fn reconcile(source: &str, candidates: &EntityMap) -> Result<EntityMap, SourceGeometry> {
    let surface = |entity: &Entity| {
        source
            .get(entity.utf8[0]..entity.utf8[1])
            .ok_or(SourceGeometry)
    };
    let mut full = BTreeMap::<[usize; 2], &Entity>::new();
    let mut surnames = BTreeSet::new();
    for entity in candidates
        .values()
        .filter(|e| matches!(e.label.as_str(), "person" | "full_name"))
    {
        let value = surface(entity)?;
        let mut parts = words(value);
        let first = parts.next();
        let last = parts.next_back();
        if let (Some(_), Some(surname)) = (first, last) {
            let at = full.entry(entity.utf8).or_insert(entity);
            if entity.score > at.score {
                *at = entity;
            }
            // Only a confident complete name or an agreeing surname
            // component may corroborate another occurrence in the document.
            let start = entity.utf8[0] + value.rfind(surname).ok_or(SourceGeometry)?;
            let component = [start, start + surname.len()];
            if entity.score >= 0.30 || candidates.contains_key(&(component, "last_name".into())) {
                surnames.insert(canonical(surname));
            }
        }
    }

    // Prefix maximum end lets each component find a containing full span
    // without joining crossing ranges or building transitive overlap groups.
    let mut enclosing = Vec::new();
    let mut max_end = 0;
    for &[start, end] in full.keys() {
        max_end = max_end.max(end);
        enclosing.push((start, max_end));
    }
    let covered = |[start, end]: [usize; 2]| {
        let i = enclosing.partition_point(|(left, _)| *left <= start);
        i > 0 && end <= enclosing[i - 1].1
    };

    let mut result = EntityMap::new();
    for entity in full.into_values() {
        insert(&mut result, entity, "person_name");
    }
    for entity in candidates.values() {
        let [start, _] = entity.utf8;
        let label = entity.label.as_str();
        match label {
            "first_name" | "last_name" | "person" | "full_name" if covered(entity.utf8) => {}
            "last_name" => {
                let value = surface(entity)?;
                if surnames.contains(&canonical(value)) || immediate_title(&source[..start]) {
                    insert(&mut result, entity, label);
                }
            }
            "person" | "full_name" => {
                // A competing one-token surname cannot bypass corroboration.
                if !candidates.contains_key(&(entity.utf8, "last_name".into()))
                    && words(surface(entity)?).next().is_some()
                {
                    insert(&mut result, entity, "person_name");
                }
            }
            _ => insert(&mut result, entity, route(label)),
        }
    }
    Ok(result)
}

fn includes(outer: [usize; 2], inner: [usize; 2]) -> bool {
    outer[0] <= inner[0] && inner[1] <= outer[1]
}

fn capitalized_parts(value: &str) -> usize {
    words(value)
        .filter(|word| word.chars().next().is_some_and(char::is_uppercase))
        .count()
}

fn initial(value: &str) -> bool {
    let Some(letter) = value.trim_end().strip_suffix('.') else {
        return false;
    };
    let mut chars = letter.chars();
    chars.next().is_some_and(char::is_uppercase) && chars.next().is_none()
}

fn compound(source: &str, span: [usize; 2], evidence: &EntityMap) -> bool {
    let [start, end] = span;
    // Whole-span evidence plus two distinct name components and an explicit
    // compound connector. Case or proximity alone never creates this range.
    let mut parts = source[start..end].split(name_hyphen);
    let (Some(first), Some(last)) = (parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    let first = first.trim_end();
    let last = last.trim_start();
    if capitalized_parts(first) != 1
        || capitalized_parts(last) != 1
        || words(first).count() != 1
        || words(last).count() != 1
    {
        return false;
    }
    let left = [start, start + first.len()];
    let right = [end - last.len(), end];
    match (
        evidence.get(&(left, "first_name".into())),
        evidence.get(&(right, "last_name".into())),
    ) {
        (Some(first), Some(last)) => {
            first.score >= admission_threshold("person")
                || last.score >= admission_threshold("person")
        }
        _ => false,
    }
}

/// Native GLiNER2 indexes its map in Unicode scalar positions. The S2
/// geometry rules use UTF-8 byte positions to index the original source.
pub(crate) fn project_native_evidence(
    source: &str,
    native: &EntityMap,
) -> Result<EntityMap, SourceGeometry> {
    let evidence: EntityMap = native
        .values()
        .map(|entity| ((entity.utf8, entity.label.clone()), entity.clone()))
        .collect();
    with_review_evidence(source, &admitted(&evidence), &evidence)
}

/// C11's shared boundary pool can present both an oversized PERSON and
/// independently admitted inner names. Only remove the oversized candidate
/// if exact inner observations and a closed grammatical proof account for
/// every byte. This does not invent an observation, an owner, or a new score.
#[cfg(feature = "nemo-c11")]
pub(crate) fn project_c11_native_evidence(
    source: &str,
    native: &EntityMap,
) -> Result<EntityMap, SourceGeometry> {
    let mut evidence: EntityMap = native
        .values()
        .map(|entity| ((entity.utf8, entity.label.clone()), entity.clone()))
        .collect();
    let ordinary = admitted(&evidence);
    let overshoots: Vec<_> = ordinary
        .iter()
        .filter(|(_, row)| matches!(row.label.as_str(), "person" | "full_name"))
        .filter_map(|(key, row)| c11_name_partition(source, &ordinary, row).then(|| key.clone()))
        .collect();
    for key in overshoots {
        // Remove the exact oversized span under both synonymous name labels,
        // including a weaker duplicate that could otherwise re-enter review.
        for label in ["person", "full_name"] {
            evidence.remove(&(key.0, label.into()));
        }
    }
    with_review_evidence(source, &admitted(&evidence), &evidence)
}

#[cfg(feature = "nemo-c11")]
fn c11_name_partition(source: &str, candidates: &EntityMap, outer: &Entity) -> bool {
    use super::identity::{person_name, person_title_end, surname_particle};

    let [start, end] = outer.utf8;
    if start >= end || source.get(start..end).is_none() {
        return false;
    }
    let h = |ch| matches!(ch, ' ' | '\u{a0}' | '\u{202f}');
    let title_only = |gap: &str| {
        let gap = gap.trim_start_matches(h);
        !gap.contains('\t') && person_title_end(gap) == Some(gap.len())
    };
    let plain_name = |span: [usize; 2]| {
        let [left, right] = span;
        let Some(value) = source.get(left..right) else {
            return false;
        };
        !value.contains(['\t', '\r', '\n'])
            && person_title_end(value).is_none()
            && person_name(value).is_some_and(|parts| {
                parts.middle.is_empty()
                    && parts
                        .surname
                        .split_whitespace()
                        .next_back()
                        .is_some_and(|last| !surname_particle(last))
            })
            && value.split_whitespace().all(|word| {
                surname_particle(word)
                    || (word.starts_with(char::is_uppercase)
                        && word.chars().filter(|ch| ch.is_alphabetic()).count() >= 2)
            })
            && restoration_boundary(source, left, right)
    };

    let inside: BTreeSet<_> = candidates
        .range(([start, 0], String::new())..([end, 0], String::new()))
        .filter_map(|(_, row)| {
            let span = row.utf8;
            (span != outer.utf8
                && includes(outer.utf8, span)
                && matches!(row.label.as_str(), "person" | "full_name")
                && plain_name(span))
            .then_some(span)
        })
        .collect();
    if !(1..=2).contains(&inside.len()) {
        return false;
    }
    let spans: Vec<_> = inside.into_iter().collect();
    let prefix = &source[start..spans[0][0]];
    let suffix = &source[spans[spans.len() - 1][1]..end];
    let predicate = |value: &str| {
        // No unconstrained lower-case wildcard: a surname, identifier,
        // circumstance, or other unknown atom blocks the correction.
        matches!(
            value,
            "signe"
                | "signent"
                | "a signé"
                | "ont signé"
                | "ne signe pas"
                | "ne signent pas"
                | "n'a pas signé"
                | "n'ont pas signé"
                | "répond"
                | "a répondu"
                | "ne répond pas"
                | "n'a pas répondu"
                | "confirme"
                | "a confirmé"
                | "ne confirme pas"
                | "n'a pas confirmé"
        )
    };
    let grammar = |gap: &str| {
        if gap.chars().any(|ch| ch.is_control() || ch.is_uppercase()) {
            return None;
        }
        Some(
            canonical(gap)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        )
    };
    let known_join = |gap: &str| {
        let known = |fragment: &str| {
            grammar(fragment).is_some_and(|normalized| {
                [
                    "et",
                    "ou",
                    "mais",
                    "contrairement à",
                    "n'est pas",
                    "n'est pas la même personne que",
                ]
                .contains(&normalized.as_str())
                    || [
                        " et",
                        " ou",
                        ", mais",
                        " mais",
                        ", contrairement à",
                        " contrairement à",
                    ]
                    .iter()
                    .any(|connector| normalized.strip_suffix(connector).is_some_and(predicate))
            })
        };
        // Account for an explicit title of the second name, if present,
        // while validating all remaining bytes as the same closed grammar.
        known(gap)
            || gap.char_indices().any(|(i, _)| {
                i > 0 && gap[..i].ends_with(h) && title_only(&gap[i..]) && known(&gap[..i])
            })
    };
    if (spans.len() == 1 && prefix.chars().all(h) && suffix.chars().all(h))
        || (!prefix.chars().all(h) && !title_only(prefix))
        || (!suffix.chars().all(h) && !grammar(suffix).is_some_and(|value| predicate(&value)))
        || (spans.len() == 2
            && (spans[0][1] >= spans[1][0] || !known_join(&source[spans[0][1]..spans[1][0]])))
    {
        return false;
    }

    // Do not reinterpret a competing admitted observation in material that
    // would be removed. Independent, wholly preserved inner components stay.
    !candidates.values().any(|row| {
        let [left, right] = row.utf8;
        left < end
            && start < right
            && !(row.utf8 == outer.utf8 && matches!(row.label.as_str(), "person" | "full_name"))
            && !spans.iter().any(|span| includes(*span, row.utf8))
            && !(includes(outer.utf8, row.utf8)
                && matches!(row.label.as_str(), "person" | "full_name")
                && spans.iter().any(|span| {
                    let [a, b] = *span;
                    b == right && left < a && source.get(left..a).is_some_and(title_only)
                }))
    })
}

/// A second route exclusively for named spans that the product already sends
/// to review in no-Qwen mode. It uses actual model geometry, creates no owner,
/// and leaves intersecting non-name candidates to the existing policy.
pub(crate) fn with_review_evidence(
    source: &str,
    admitted: &EntityMap,
    evidence: &EntityMap,
) -> Result<EntityMap, SourceGeometry> {
    let mut result = reconcile(source, admitted)?;
    let automatic: Vec<_> = result.values().collect();
    let max_ends: Vec<_> = automatic
        .iter()
        .scan(0, |max, row| {
            *max = (*max).max(row.utf8[1]);
            Some(*max)
        })
        .collect();
    let mut reviewed = EntityMap::new();
    for row in evidence.values() {
        let span @ [start, end] = row.utf8;
        let label = row.label.as_str();
        let kind = match label {
            "last_name" if row.score >= admission_threshold(label) => "person_name",
            "person" | "full_name" if row.score < admission_threshold(label) => "person_name",
            "organization_name" if row.score < admission_threshold(label) => "organization_name",
            _ => continue,
        };
        let value = source.get(start..end).ok_or(SourceGeometry)?;
        if !restoration_boundary(source, start, end) || capitalized_parts(value) == 0 {
            continue;
        }
        let left = max_ends.partition_point(|max| *max <= start);
        let right = automatic.partition_point(|r| r.utf8[0] < end);
        let overlapping = automatic[left..right]
            .iter()
            .copied()
            .filter(|r| r.utf8[1] > start);
        // A wider review must not consume an unrelated candidate, cross its
        // boundary, or replace a named span that already covers it.
        if overlapping.clone().any(|r| {
            !includes(span, r.utf8)
                || span == r.utf8
                || !matches!(r.label.as_str(), "person_name" | "first_name" | "last_name")
        }) {
            continue;
        }
        let suffix = overlapping.clone().find(|r| r.utf8[1] == end);
        let eligible = match label {
            "last_name" => {
                capitalized_parts(value) >= 2 || evidence.contains_key(&(span, "full_name".into()))
            }
            "person" | "full_name" => {
                suffix
                    .is_some_and(|r| r.label == "first_name" && initial(&source[start..r.utf8[0]]))
                    || compound(source, span, evidence)
            }
            "organization_name" => {
                suffix.is_some()
                    && capitalized_parts(value) >= 2
                    && evidence.contains_key(&(span, "company_name".into()))
            }
            _ => false,
        };
        if eligible {
            insert(&mut reviewed, row, kind);
        }
    }
    for entity in reviewed.into_values() {
        insert(&mut result, &entity, &entity.label);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "nemo-c11")]
    fn c11_native(source: &str, observations: &[(&str, &str, f32)]) -> EntityMap {
        observations
            .iter()
            .map(|(surface, label, score)| {
                let start = source.find(surface).unwrap();
                let utf8 = [start, start + surface.len()];
                let char = utf8.map(|offset| source[..offset].chars().count());
                let entity = Entity {
                    label: (*label).into(),
                    utf8,
                    char,
                    score: *score,
                };
                ((char, (*label).into()), entity)
            })
            .collect()
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_exact_inner_names_keep_titles_and_signed_negation_outside_replacement() {
        let source = "Écho : Mme Élodie Varnel n’a pas signé, contrairement à M. Luc Méran.";
        let oversized = "Mme Élodie Varnel n’a pas signé, contrairement à M. Luc Méran";
        let native = c11_native(
            source,
            &[
                (oversized, "person", 0.99),
                (oversized, "full_name", 0.12),
                ("Élodie Varnel", "full_name", 0.81),
                ("Luc Méran", "person", 0.77),
                ("Élodie", "first_name", 0.78),
                ("Méran", "last_name", 0.76),
            ],
        );
        assert!(
            project_native_evidence(source, &native)
                .unwrap()
                .values()
                .any(|row| row.utf8 == [source.find(oversized).unwrap(), source.len() - 1])
        );
        let result = project_c11_native_evidence(source, &native).unwrap();
        let actual: Vec<_> = result
            .values()
            .map(|e| {
                assert_eq!(
                    e.char
                        .map(|offset| source.char_indices().nth(offset).unwrap().0),
                    e.utf8
                );
                (&source[e.utf8[0]..e.utf8[1]], e.label.as_str())
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("Élodie Varnel", "person_name"),
                ("Luc Méran", "person_name")
            ]
        );
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_trim_is_conservative_for_temporal_mixed_unknown_and_weak_geometry() {
        for (source, outer, inner, competitor) in [
            (
                "Mme Élodie Varnel a signé.",
                "Mme Élodie Varnel a signé",
                "Élodie Varnel",
                None,
            ),
            (
                "Mme Élodie Varnel 4 avril.",
                "Mme Élodie Varnel 4 avril",
                "Élodie Varnel",
                Some(("4 avril", "date_of_birth", 0.91)),
            ),
            (
                "Mme Élodie Varnel était malade.",
                "Mme Élodie Varnel était malade",
                "Élodie Varnel",
                None,
            ),
            (
                "Mme Élodie Varnel n’a pas signé.",
                "Mme Élodie Varnel n’a pas signé",
                "Élodie Varnel",
                Some(("signé", "employee_id", 0.91)),
            ),
        ] {
            let mut rows = vec![(outer, "person", 0.99), (inner, "full_name", 0.81)];
            rows.extend(competitor);
            let native = c11_native(source, &rows);
            let result = project_c11_native_evidence(source, &native).unwrap();
            let oversized = result
                .values()
                .any(|e| &source[e.utf8[0]..e.utf8[1]] == outer);
            assert_eq!(oversized, source != "Mme Élodie Varnel a signé.");
        }
        let source = "Mme Élodie Varnel ne signe pas.";
        let native = c11_native(
            source,
            &[
                ("Mme Élodie Varnel ne signe pas", "person", 0.91),
                ("Élodie Varnel", "full_name", 0.10),
            ],
        );
        assert_eq!(
            project_c11_native_evidence(source, &native)
                .unwrap()
                .values()
                .map(|e| e.utf8)
                .collect::<Vec<_>>(),
            [[0, source.len() - 1]],
        );
    }

    #[cfg(all(feature = "nemo-c11", feature = "nemo-replay"))]
    #[test]
    fn c11_replay_preserves_the_verb_and_restores_both_names_exactly() {
        use crate::inference::NemoProfile;
        use crate::nemo_replay::{ProductPhase, replay};
        use crate::txt::{ReviewDecision, TxtSession};

        let source = "Élodie Varnel n’a pas signé, contrairement à Luc Méran.\r\n";
        let native = c11_native(
            source,
            &[
                (source.trim_end().trim_end_matches('.'), "person", 0.99),
                ("Élodie Varnel", "full_name", 0.81),
                ("Luc Méran", "person", 0.77),
            ],
        );
        let projected = project_c11_native_evidence(source, &native).unwrap();
        let mut session = TxtSession::with_seed([42; 32]);
        let result = replay(
            source.as_bytes(),
            &projected,
            &session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .unwrap();
        let ProductPhase::Ready { mut report, review } = result.product else {
            panic!("expected two safely bounded names in review");
        };
        assert_eq!(review.pending.len(), 2);
        assert!(
            session
                .rewrite(source.as_bytes(), (*report).clone())
                .is_err()
        );
        let original = (*report).clone();
        report
            .resolve_export_review(
                source.as_bytes(),
                &review,
                &[ReviewDecision::Automatic; 2],
                &original,
            )
            .unwrap();
        let output = session.rewrite(source.as_bytes(), *report).unwrap();
        let masked = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!masked.contains("Élodie Varnel") && !masked.contains("Luc Méran"));
        assert!(masked.contains(" n’a pas signé, contrairement à ") && masked.ends_with(".\r\n"));
        assert_eq!(
            output.restore(masked).plain_text.as_bytes(),
            source.as_bytes()
        );
    }

    #[test]
    fn resolves_nested_evidence_and_checks_isolated_surnames() {
        let source = "Émile Durand, Durand, Mme Aubry, Société et Duranton.";
        let mut candidates = EntityMap::new();
        for (text, label, all) in [
            ("Émile Durand", "full_name", false),
            ("Émile Durand", "person", false),
            ("Émile", "first_name", false),
            ("Durand", "last_name", true),
            ("Aubry", "last_name", false),
            ("Société", "last_name", false),
            ("Société", "person", false),
            ("Duranton", "last_name", false),
            ("Société", "organization_name", false),
        ] {
            for (start, _) in source.match_indices(text).take(if all { 2 } else { 1 }) {
                let utf8 = [start, start + text.len()];
                candidates.insert(
                    (utf8, label.to_owned()),
                    Entity {
                        label: label.into(),
                        utf8,
                        char: [0; 2],
                        score: 0.31,
                    },
                );
            }
        }
        let result = reconcile(source, &candidates).unwrap();
        let got: Vec<_> = result
            .values()
            .map(|e| (&source[e.utf8[0]..e.utf8[1]], e.label.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("Émile Durand", "person_name"),
                ("Durand", "last_name"),
                ("Aubry", "last_name"),
                ("Société", "organization_name"),
            ]
        );
    }
    #[test]
    fn corroborated_weak_names_become_review_seeds_without_widening_other_types() {
        let source = "B. Luc, ALPHA ‑ LUNE, Éloi Berger, Ateliers des Peupliers, Bruit.";
        let mut evidence = EntityMap::new();
        for (text, label, score) in [
            ("B. Luc", "person", 0.12),
            ("Luc", "first_name", 0.90),
            ("ALPHA ‑ LUNE", "person", 0.13),
            ("ALPHA", "first_name", 0.25),
            ("LUNE", "last_name", 0.11),
            ("Éloi Berger", "last_name", 0.37),
            ("Ateliers des Peupliers", "organization_name", 0.07),
            ("Ateliers des Peupliers", "company_name", 0.09),
            ("Peupliers", "first_name", 0.71),
            ("Bruit", "person", 0.14),
        ] {
            let start = source.find(text).unwrap();
            let utf8 = [start, start + text.len()];
            let char = utf8.map(|offset| source[..offset].chars().count());
            let entity = Entity {
                label: label.into(),
                utf8,
                char,
                score,
            };
            evidence.insert((utf8, label.into()), entity);
        }
        let ordinary = admitted(&evidence);
        assert!(
            ordinary
                .values()
                .all(|e| e.score >= admission_threshold(&e.label))
        );
        let reviewed = with_review_evidence(source, &ordinary, &evidence).unwrap();
        for (text, label) in [
            ("B. Luc", "person_name"),
            ("ALPHA ‑ LUNE", "person_name"),
            ("Éloi Berger", "person_name"),
            ("Ateliers des Peupliers", "organization_name"),
        ] {
            let start = source.find(text).unwrap();
            assert!(reviewed.contains_key(&([start, start + text.len()], label.into())));
        }
        assert!(
            !reviewed
                .values()
                .any(|row| row.utf8[0] == source.find("Bruit").unwrap())
        );
    }
    #[test]
    fn native_unicode_keys_are_converted_before_checking_independent_name_parts() {
        let source = "Écho : ALPHA ‑ LUNE.";
        let mut native = EntityMap::new();
        for (text, label, score) in [
            ("ALPHA ‑ LUNE", "person", 0.13),
            ("ALPHA", "first_name", 0.25),
            ("LUNE", "last_name", 0.11),
        ] {
            let start = source.find(text).unwrap();
            let utf8 = [start, start + text.len()];
            let char = utf8.map(|offset| source[..offset].chars().count());
            assert_ne!(char, utf8);
            native.insert(
                (char, label.into()),
                Entity {
                    label: label.into(),
                    utf8,
                    char,
                    score,
                },
            );
        }
        let target = [source.find("ALPHA").unwrap(), source.len() - 1];
        let key = (target, "person_name".into());
        let wrong = with_review_evidence(source, &admitted(&native), &native).unwrap();
        assert!(!wrong.contains_key(&key));
        let correct = project_native_evidence(source, &native).unwrap();
        assert!(correct.contains_key(&key));
    }

    #[cfg(feature = "nemo-replay")]
    #[test]
    fn extended_name_requires_review_and_guarded_rewrite_restores_exactly() {
        use crate::inference::NemoProfile;
        use crate::nemo_replay::{ProductPhase, replay};
        use crate::txt::{ReviewDecision, TxtSession};
        let source = "B. Luc répond à contact@example.test.\r\n";
        let evidence = [("B. Luc", "person", 0.13), ("Luc", "first_name", 0.91)]
            .into_iter()
            .map(|(surface, label, score)| {
                let start = source.find(surface).unwrap();
                let utf8 = [start, start + surface.len()];
                let char = utf8.map(|i| source[..i].chars().count());
                (
                    (utf8, label.into()),
                    Entity {
                        label: label.into(),
                        utf8,
                        char,
                        score,
                    },
                )
            })
            .collect();
        let candidates = with_review_evidence(source, &admitted(&evidence), &evidence).unwrap();
        let bytes = source.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let result = replay(bytes, &candidates, &session, &[], NemoProfile::LegalFr).unwrap();
        let ProductPhase::Ready { mut report, review } = result.product else {
            panic!("review blocked");
        };
        assert_eq!(report.identifier_reviews()[0].span().end, "B. Luc".len());
        assert!(session.rewrite(bytes, (*report).clone()).is_err());
        let original = (*report).clone();
        let choices = vec![ReviewDecision::Automatic; review.pending.len()];
        report
            .resolve_export_review(bytes, &review, &choices, &original)
            .unwrap();
        let output = session.rewrite(bytes, *report).unwrap();
        let masked = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!masked.contains("B. Luc"));
        assert!(!masked.contains("contact@example.test"));
        assert_eq!(output.restore(masked).plain_text.as_bytes(), bytes);
    }
}
