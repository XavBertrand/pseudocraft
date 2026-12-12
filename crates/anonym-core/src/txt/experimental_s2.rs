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
