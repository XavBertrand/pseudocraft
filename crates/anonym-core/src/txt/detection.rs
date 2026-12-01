use super::protected::ProtectedRanges;
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError, decode,
    rules,
    surface::{boundary, canonical, fold_grapheme},
};
use crate::inference::{InferenceEngine, InferenceError, InferenceInput};
use aho_corasick::AhoCorasick;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Form {
    Full,
    Surname,
    Initial,
    Acronym,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Identity {
    pub canonical: String,
    pub form: Form,
}

const LABELS: [(&str, Category); 13] = [
    ("person", Category::Person),
    ("organization", Category::Organization),
    ("location", Category::Location),
    ("email", Category::Email),
    ("phone_number", Category::PhoneNumber),
    ("iban", Category::Iban),
    ("credit_card", Category::CreditCard),
    ("bank_account", Category::BankAccount),
    ("address", Category::Address),
    ("license_plate", Category::LicensePlate),
    ("passport", Category::Passport),
    ("username", Category::Username),
    ("url", Category::Url),
];

pub fn detect(input: &[u8], model: &mut dyn InferenceEngine) -> Result<DetectionReport, TxtError> {
    let (text, _) = decode(input)?;
    let labels: Vec<_> = LABELS.iter().map(|(label, _)| label.to_string()).collect();
    let protected = ProtectedRanges::find(text);
    let mut candidates = rules::detections(text);
    candidates.retain(|candidate| !protected.overlaps(candidate.span));
    let mut identifier_reviews = Vec::new();
    for span in model.infer(InferenceInput {
        text,
        labels: &labels,
        threshold: 0.55,
    })? {
        span.surface(text)?;
        let category = LABELS
            .iter()
            .find_map(|&(label, category)| (label == span.label).then_some(category))
            .ok_or(InferenceError::InvalidOutput)?;
        if span.score <= 0.55 {
            continue;
        }
        let mut detection = Detection {
            span: ByteSpan {
                start: span.start,
                end: span.end,
            },
            category,
            confidence: Confidence(span.score),
            source: DetectionSource::Model,
            identity: None,
        };
        refine(text, &mut detection, &protected);
        if category == Category::Iban
            && let Ok(surface) = detection.span.slice(text)
            && let Some(prefix) = rules::iban_field_prefix(surface)
        {
            detection.span.start += prefix;
        }
        if let Ok(surface) = detection.span.slice(text)
            && !protected.overlaps(detection.span)
            && surface.chars().any(char::is_alphanumeric)
            && !(category == Category::Person
                && matches!(
                    canonical(surface).as_str(),
                    "les parties"
                        | "parties"
                        | "la partie"
                        | "maître"
                        | "maitre"
                        | "madame"
                        | "monsieur"
                ))
        {
            let ByteSpan { start, end } = detection.span;
            match rules::validate_model(category, surface, &text[..start], &text[end..]) {
                rules::ModelValidation::Accept => candidates.push(detection),
                rules::ModelValidation::Review => identifier_reviews.push(detection),
                rules::ModelValidation::Reject => {}
            }
        }
    }
    identifier_reviews.sort_by_key(|item| (item.span, item.category));
    identifier_reviews.dedup_by_key(|item| (item.span, item.category));
    // Withhold automatic candidates overlapping any pending identifier. This
    // also keeps those candidates from seeding document-wide propagation.
    without_review_overlaps(&mut candidates, &identifier_reviews);
    let seeds = resolve(candidates);
    let mut entities = propagate(text, seeds, &protected)?;
    without_review_overlaps(&mut entities, &identifier_reviews);
    Ok(DetectionReport {
        entities,
        identifier_reviews,
        source_digest: Sha256::digest(input).into(),
    })
}

fn without_review_overlaps(candidates: &mut Vec<Detection>, reviews: &[Detection]) {
    if reviews.is_empty() {
        return;
    }
    candidates.sort_by_key(Detection::span);
    let mut reviews = reviews.iter().peekable();
    let mut furthest_end = 0;
    // Candidate ends need not be sorted until after overlap resolution. Check
    // upcoming reviews separately so a wide candidate cannot hide a disjoint one.
    candidates.retain(|candidate| {
        while let Some(review) = reviews.next_if(|review| review.span.start <= candidate.span.start)
        {
            furthest_end = furthest_end.max(review.span.end);
        }
        furthest_end <= candidate.span.start
            && reviews
                .peek()
                .is_none_or(|review| review.span.start >= candidate.span.end)
    });
}

fn refine(text: &str, detection: &mut Detection, protected: &ProtectedRanges) {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:mme\.?|m\.|monsieur|madame|mlle\.?|me|maître|dr\.?)\s+").unwrap()
    });
    static ORGANIZATION_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^(?:(?:sas|sarl|sasu|eurl|sa)[ \t]+|(?:établissement|dénomination|raison sociale)[ \t]*[:\t][ \t]*|pôle[ \t]+conformité[ \t]*\r?\n)"
    ).unwrap()
    });
    static CABINET_ROLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^cabinet(?:[\p{Zs}\t]*:[\p{Zs}\t]*|[\p{Zs}\t]+)").unwrap()
    });
    static LOCATION_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:salle[ \t]+de|commune[ \t]+de|ville[ \t]+de)[ \t]+").unwrap()
    });
    let surface = &text[detection.span.start..detection.span.end];
    let pattern = match detection.category {
        Category::Person => Some(&*TITLE),
        Category::Organization => Some(&*ORGANIZATION_FIELD),
        Category::Location => Some(&*LOCATION_FIELD),
        _ => None,
    };
    let prefix = pattern
        .and_then(|pattern| pattern.find(surface))
        .or_else(|| {
            (detection.category == Category::Organization)
                .then(|| CABINET_ROLE.find(surface))
                .flatten()
                .filter(|prefix| {
                    protected.overlaps(ByteSpan {
                        start: detection.span.start,
                        end: detection.span.start + prefix.end(),
                    })
                })
        });
    if let Some(prefix) = prefix
        && surface[prefix.end()..].starts_with(char::is_uppercase)
    {
        detection.span.start += prefix.end();
    }
    let surface = &text[detection.span.start..detection.span.end];
    detection.span.start += surface.len() - surface.trim_start().len();
    detection.span.end = detection.span.start + surface.trim().len();
}

fn resolve(mut candidates: Vec<Detection>) -> Vec<Detection> {
    candidates.sort_by(|a, b| {
        // A contextual, seed-backed alias beats a model category disagreement.
        let priority = |item: &Detection| match (item.source, &item.identity) {
            (DetectionSource::Manual, _) => 4,
            (DetectionSource::Rule, _) => 3,
            (DetectionSource::Propagation, Some(identity)) if identity.form != Form::Full => 2,
            (DetectionSource::Model, _) => 1,
            _ => 0,
        };
        priority(b)
            .cmp(&priority(a))
            .then_with(|| b.confidence.0.total_cmp(&a.confidence.0))
            .then_with(|| {
                (Reverse(a.span.end - a.span.start), a.span, a.category).cmp(&(
                    Reverse(b.span.end - b.span.start),
                    b.span,
                    b.category,
                ))
            })
    });
    let mut accepted = BTreeMap::<usize, Detection>::new();
    for candidate in candidates {
        if accepted
            .range(..candidate.span.end)
            .next_back()
            .is_some_and(|(_, item)| item.span.end > candidate.span.start)
        {
            continue;
        }
        accepted.insert(candidate.span.start, candidate);
    }
    accepted.into_values().collect()
}

#[derive(Default)]
struct Claims {
    full: BTreeMap<String, BTreeSet<Category>>,
    surnames: BTreeMap<String, BTreeSet<String>>,
    initials: BTreeMap<String, BTreeSet<String>>,
    acronyms: BTreeMap<String, BTreeSet<String>>,
}

fn propagate(
    text: &str,
    mut seeds: Vec<Detection>,
    protected: &ProtectedRanges,
) -> Result<Vec<Detection>, TxtError> {
    static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:[ \t]*\([ \t]*ci-après|[ \t]*,[ \t]*dite?)[ \t]+«[ \t\x{a0}]*(?-i:([A-Z]{2,8}))[ \t\x{a0}]*»"
    ).unwrap()
    });
    let mut claims = Claims::default();
    for seed in &seeds {
        let surface = seed.span.slice(text)?;
        let parts: Vec<_> = surface.split_whitespace().collect();
        let key = canonical(surface);
        if key.chars().count() >= 4 {
            claims
                .full
                .entry(key.clone())
                .or_default()
                .insert(seed.category);
        }
        // A weaker plausible full person can block an alias. It cannot establish one.
        if seed.category == Category::Person && name_parts(&parts) {
            let last = canonical(parts[parts.len() - 1]);
            if last.chars().count() >= 4 {
                claims
                    .surnames
                    .entry(last.clone())
                    .or_default()
                    .insert(key.clone());
                let first = canonical(parts[0]);
                if let Some(initial) = first.chars().next() {
                    claims
                        .initials
                        .entry(format!("{initial}. {last}"))
                        .or_default()
                        .insert(key.clone());
                }
            }
        }
        if seed.category == Category::Organization
            && seed.confidence.0 >= 0.90
            && name_parts(&parts)
            && let Some(alias) = DECLARATION
                .captures(&text[seed.span.end..])
                .and_then(|m| m.get(1))
        {
            claims
                .acronyms
                .entry(canonical(alias.as_str()))
                .or_default()
                .insert(key);
        }
    }

    let mut patterns: BTreeMap<String, Vec<(Category, Identity)>> = BTreeMap::new();
    for seed in &seeds {
        let surface = seed.span.slice(text)?;
        let key = canonical(surface);
        let eligible = match seed.category {
            Category::Person | Category::Organization => {
                name_parts(&surface.split_whitespace().collect::<Vec<_>>())
            }
            Category::Location => {
                surface.chars().count() >= 5 && surface.starts_with(char::is_uppercase)
            }
            Category::Date | Category::Username => false,
            _ => seed.source == DetectionSource::Rule,
        };
        if eligible
            && seed.confidence.0 >= 0.90
            && claims.full.get(&key).is_some_and(|set| set.len() == 1)
        {
            patterns.insert(
                key.clone(),
                vec![(
                    seed.category,
                    Identity {
                        canonical: key,
                        form: Form::Full,
                    },
                )],
            );
        }
    }
    for (aliases, category, form) in [
        (claims.surnames, Category::Person, Form::Surname),
        (claims.initials, Category::Person, Form::Initial),
        (claims.acronyms, Category::Organization, Form::Acronym),
    ] {
        for (alias, owners) in aliases {
            if owners.len() != 1 {
                continue;
            }
            let owner = owners.into_iter().next().expect("single owner");
            if patterns.get(&owner).is_some_and(|entries| {
                entries
                    .iter()
                    .any(|(c, i)| *c == category && i.form == Form::Full)
            }) {
                patterns.entry(alias).or_default().push((
                    category,
                    Identity {
                        canonical: owner,
                        form,
                    },
                ));
            }
        }
    }
    if patterns.is_empty() {
        return Ok(seeds);
    }
    let matcher = AhoCorasick::new(patterns.keys()).map_err(|_| TxtError::Integrity)?;
    let assignments: Vec<_> = patterns.values().collect();
    let mut coordinates = Vec::new();
    let folded = if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        let mut folded = String::with_capacity(text.len());
        coordinates.push(0);
        for (start, grapheme) in text.grapheme_indices(true) {
            folded.extend(fold_grapheme(grapheme));
            coordinates.resize(folded.len() + 1, usize::MAX);
            coordinates[folded.len()] = start + grapheme.len();
        }
        folded
    };
    let mut additions = Vec::new();
    for found in matcher.find_overlapping_iter(&folded) {
        let entries = assignments[found.pattern().as_usize()];
        let [(category, identity)] = entries.as_slice() else {
            continue;
        };
        let offset = |index| coordinates.get(index).copied().unwrap_or(index);
        let (start, end) = (offset(found.start()), offset(found.end()));
        if start == usize::MAX || end == usize::MAX {
            continue;
        }
        if !boundary(text, start, end, true) || !alias_context(text, start, end, identity.form) {
            continue;
        }
        let span = ByteSpan { start, end };
        if protected.overlaps(span) {
            continue;
        }
        if let Ok(index) = seeds.binary_search_by_key(&span.start, |seed| seed.span.start) {
            let seed = &mut seeds[index];
            if seed.span == span && seed.category == *category {
                seed.identity = Some(identity.clone());
                continue;
            }
        }
        // A corroborated alias may correct an exact model category or expand a fragment.
        // Leave crossing overlaps and validated structured ranges to the original candidate.
        let first = seeds.partition_point(|seed| seed.span.end <= start);
        if seeds[first..]
            .iter()
            .take_while(|seed| seed.span.start < end)
            .any(|seed| {
                seed.span.start < start
                    || seed.span.end > end
                    || seed.source == DetectionSource::Rule
                    || (identity.form == Form::Full && seed.category != *category)
            })
        {
            continue;
        }
        additions.push(Detection {
            span,
            category: *category,
            confidence: Confidence(0.90),
            source: DetectionSource::Propagation,
            identity: Some(identity.clone()),
        });
    }
    // Replace strictly contained same-category model fragments using corroborated full names.
    let full: BTreeMap<_, _> = additions
        .iter()
        .filter(|item| {
            item.identity
                .as_ref()
                .is_some_and(|identity| identity.form == Form::Full)
        })
        .map(|item| (item.span.start, item))
        .collect();
    let max_width = full
        .values()
        .map(|item| item.span.end - item.span.start)
        .max()
        .unwrap_or_default();
    seeds.retain(|seed| {
        let earliest = seed.span.end.saturating_sub(max_width);
        seed.source != DetectionSource::Model
            || earliest > seed.span.start
            || !full
                .range(earliest..=seed.span.start)
                .any(|(_, item)| item.span.end >= seed.span.end && item.category == seed.category)
    });
    seeds.extend(additions);
    Ok(resolve(seeds))
}

fn name_parts(parts: &[&str]) -> bool {
    (2..=6).contains(&parts.len())
        && parts[0].starts_with(char::is_uppercase)
        && parts[parts.len() - 1].starts_with(char::is_uppercase)
        && parts.iter().all(|part| {
            part.starts_with(char::is_uppercase)
                && part.chars().all(|c| {
                    super::surface::word(c) && !c.is_numeric() || matches!(c, '-' | '\'' | '’')
                })
                || matches!(canonical(part).as_str(), "de" | "du" | "des" | "et")
                || canonical(part).starts_with("d'")
        })
}

fn alias_context(text: &str, start: usize, end: usize, form: Form) -> bool {
    static SURNAME_CUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:\b(?:mme|m\.|monsieur|madame|me|maître|dr\.)[ \t]+|(?:^|\n)[ \t]*(?:dest\.|destinataire|en copie|copie|nom)[ \t]*:[ \t]*)$"
    ).unwrap()
    });
    let surface = &text[start..end];
    match form {
        Form::Full => true,
        Form::Acronym => surface.bytes().all(|b| b.is_ascii_uppercase()),
        Form::Initial => {
            surface.starts_with(char::is_uppercase)
                && surface
                    .split_whitespace()
                    .last()
                    .is_some_and(|name| name.starts_with(char::is_uppercase))
        }
        Form::Surname => {
            surface.starts_with(char::is_uppercase) && SURNAME_CUE.is_match(&text[..start])
        }
    }
}
