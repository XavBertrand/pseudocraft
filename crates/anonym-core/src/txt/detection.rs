use super::protected::ProtectedRanges;
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError, decode,
    identity::{
        following_legal_form, organization_name, organization_owners, organization_seed,
        person_name, person_owners, preceding_legal_form, same_person_spelling, surname_particle,
    },
    rules,
    surface::{boundary, canonical, fold_grapheme, name_hyphen},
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
            && (category != Category::Person || !person_coordination(surface))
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
    let seeds = resolve_seeds(text, candidates);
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
        Regex::new(r"(?i)^(?:mme\.?|m\.|monsieur|madame|mlle\.?|me|maître|dr\.?|docteur|docteure)[\p{Zs}\t]+").unwrap()
    });
    static ORGANIZATION_FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^(?:(?:établissement|dénomination|raison sociale)[ \t]*[:\t][ \t]*|pôle[ \t]+conformité[ \t]*\r?\n)"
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
    if let Some(prefix) = prefix {
        let value = &surface[prefix.end()..];
        if value.starts_with(char::is_uppercase)
            || (detection.category == Category::Person
                && value
                    .split_whitespace()
                    .next()
                    .is_some_and(surname_particle)
                && value.chars().any(char::is_uppercase))
        {
            detection.span.start += prefix.end();
        }
    }
    let surface = &text[detection.span.start..detection.span.end];
    detection.span.start += surface.len() - surface.trim_start().len();
    detection.span.end = detection.span.start + surface.trim().len();
    if detection.category == Category::Organization && detection.span.start < detection.span.end {
        let name = organization_name(&text[detection.span.start..detection.span.end]);
        if name.prefix.is_empty()
            && let Some(width) = preceding_legal_form(&text[..detection.span.start])
        {
            detection.span.start -= width;
        }
        if name.suffix.is_empty()
            && let Some(width) = following_legal_form(&text[detection.span.end..])
            && bounded_end(text, detection.span.end + width)
        {
            detection.span.end += width;
        }
    }
}

fn resolve(mut candidates: Vec<Detection>) -> Vec<Detection> {
    candidates.sort_by(|a, b| {
        // A contextual, seed-backed alias beats a model category disagreement.
        let priority = |item: &Detection| match (item.source, &item.identity) {
            (DetectionSource::Manual, _) => 5,
            (DetectionSource::Rule, _) => 4,
            (DetectionSource::Model, _) if structured(item.category) => 3,
            (DetectionSource::Propagation, Some(identity)) if identity.form != Form::Full => 2,
            (DetectionSource::Model, _) => 1,
            _ => 0,
        };
        priority(b)
            .cmp(&priority(a))
            .then_with(|| b.confidence.0.total_cmp(&a.confidence.0))
            .then_with(|| {
                let width = |item: &Detection| {
                    let bytes = (item.span.end - item.span.start) as isize;
                    if matches!(item.category, Category::Person | Category::Organization) {
                        bytes
                    } else {
                        -bytes
                    }
                };
                (width(a), a.span, a.category).cmp(&(width(b), b.span, b.category))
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

fn structured(category: Category) -> bool {
    matches!(
        category,
        Category::Email
            | Category::PhoneNumber
            | Category::Iban
            | Category::CreditCard
            | Category::BankAccount
            | Category::Passport
            | Category::LicensePlate
    )
}

fn person_coordination(surface: &str) -> bool {
    surface
        .split(|c: char| !c.is_alphabetic())
        .any(|token| token.eq_ignore_ascii_case("et") || token.eq_ignore_ascii_case("ou"))
        || surface.contains('&')
}

/// Keep the ordinary resolver for crossing spans. Reconsider containment only
/// when the complete candidate has evidence beyond its own model score.
fn resolve_seeds(text: &str, candidates: Vec<Detection>) -> Vec<Detection> {
    let named = |item: &Detection| {
        item.source == DetectionSource::Model
            && matches!(item.category, Category::Person | Category::Organization)
    };
    let mut witnesses = BTreeMap::<_, (usize, usize)>::new();
    for item in candidates
        .iter()
        .filter(|item| named(item) && item.confidence.0 >= 0.90)
    {
        let span = item.span;
        let key = (item.category, canonical(&text[span.start..span.end]));
        let edges = witnesses.entry(key).or_insert((span.end, span.start));
        edges.0 = edges.0.min(span.end);
        edges.1 = edges.1.max(span.start);
    }
    let mut complete: Vec<_> = candidates
        .iter()
        .filter(|item| named(item))
        .filter(|item| {
            let ByteSpan { start, end } = item.span;
            let surface = &text[start..end];
            let parts: Vec<_> = surface.split_whitespace().collect();
            if !boundary(text, start, end, true) {
                return false;
            }
            let repeated = witnesses
                .get(&(item.category, canonical(surface)))
                .is_some_and(|&(first_end, last_start)| first_end <= start || last_start >= end);
            match item.category {
                Category::Person => {
                    name_parts(&parts) && (repeated || titled_name(text, start, end))
                }
                Category::Organization => {
                    let name = organization_name(surface);
                    organization_seed(surface)
                        && (repeated
                            || ((!name.prefix.is_empty() || !name.suffix.is_empty())
                                && bounded_end(text, end)))
                }
                _ => false,
            }
        })
        .cloned()
        .collect();
    complete.sort_by_key(|item| (Reverse(item.span.end - item.span.start), item.span));

    let mut accepted: BTreeMap<_, _> = resolve(candidates)
        .into_iter()
        .map(|item| (item.span.start, item))
        .collect();
    for item in complete {
        let ByteSpan { start, end } = item.span;
        if accepted
            .range(..start)
            .next_back()
            .is_some_and(|(_, prev)| prev.span.end > start)
        {
            continue;
        }
        // Never join several accepted people, even if a model labels the
        // combined surface as a single name. Do not displace other categories.
        let mut overlaps = accepted.range(start..end).map(|(_, item)| item);
        if let Some(fragment) = overlaps.next()
            && overlaps.next().is_none()
            && fragment.source == DetectionSource::Model
            && fragment.category == item.category
            && fragment.span.end <= end
            && fragment.span != item.span
        {
            let fragment_start = fragment.span.start;
            accepted.remove(&fragment_start);
            accepted.insert(start, item);
        }
    }
    accepted.into_values().collect()
}

fn bounded_end(text: &str, end: usize) -> bool {
    text[end..]
        .trim_start_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n'))
        .starts_with([',', '.', ';', ':', ')', '\r', '\n'])
        || text[end..].trim().is_empty()
}

fn titled_name(text: &str, start: usize, end: usize) -> bool {
    bounded_end(text, end) && surname_context(text, start)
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
    let people = person_owners(text, &seeds);
    let organizations = organization_owners(text, &seeds);
    let mut claims = Claims::default();
    for seed in &mut seeds {
        let surface = seed.span.slice(text)?;
        let key = canonical(surface);
        if key.chars().count() >= 4 {
            claims
                .full
                .entry(key.clone())
                .or_default()
                .insert(seed.category);
        }
        // A weaker plausible full person can block an alias. It cannot establish one.
        if seed.category == Category::Person
            && let Some(parts) = person_name(surface)
        {
            let owner = people.get(&key).cloned().unwrap_or_else(|| key.clone());
            if owner != key {
                seed.identity = Some(Identity {
                    canonical: owner.clone(),
                    form: Form::Full,
                });
            }
            let owner_parts = person_name(&owner).unwrap_or(parts);
            let mut surnames = vec![canonical(owner_parts.surname)];
            if same_person_spelling(owner_parts.surname, parts.surname) {
                surnames.push(canonical(parts.surname));
            }
            let initials: BTreeSet<_> = [owner_parts.given, parts.given]
                .map(canonical)
                .iter()
                .filter_map(|given| given.chars().next())
                .collect();
            for last in surnames
                .into_iter()
                .filter(|last| last.chars().count() >= 4)
            {
                claims
                    .surnames
                    .entry(last.clone())
                    .or_default()
                    .insert(owner.clone());
                for initial in &initials {
                    claims
                        .initials
                        .entry(format!("{initial}. {last}"))
                        .or_default()
                        .insert(owner.clone());
                }
            }
        }
        if seed.category == Category::Organization
            && let Some(owner) = organizations.get(&key)
            && owner != &key
        {
            seed.identity = Some(Identity {
                canonical: owner.clone(),
                form: Form::Full,
            });
        }
        if seed.category == Category::Organization
            && seed.confidence.0 >= 0.90
            && organization_seed(surface)
            && let Some(alias) = DECLARATION
                .captures(&text[seed.span.end..])
                .and_then(|m| m.get(1))
        {
            claims
                .acronyms
                .entry(canonical(alias.as_str()))
                .or_default()
                .insert(
                    seed.identity
                        .as_ref()
                        .map_or_else(|| key.clone(), |item| item.canonical.clone()),
                );
        }
    }

    let mut patterns: BTreeMap<String, Vec<(Category, Identity)>> = BTreeMap::new();
    let mut strong_owners = BTreeSet::new();
    for seed in &seeds {
        let surface = seed.span.slice(text)?;
        let key = canonical(surface);
        let eligible = match seed.category {
            Category::Person => {
                person_name(surface).is_some()
                    && name_parts(&surface.split_whitespace().collect::<Vec<_>>())
            }
            Category::Organization => organization_seed(surface),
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
            let owner = seed
                .identity
                .as_ref()
                .map_or_else(|| key.clone(), |item| item.canonical.clone());
            strong_owners.insert((seed.category, owner.clone()));
            patterns.insert(
                key,
                vec![(
                    seed.category,
                    Identity {
                        canonical: owner,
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
            if strong_owners.contains(&(category, owner.clone())) {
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
        if *category == Category::Organization
            && identity.form == Form::Full
            && organization_name(&text[start..end]).suffix.is_empty()
            && (following_legal_form(&text[end..]).is_some()
                || preceding_legal_form(&text[..start]).is_some())
        {
            continue;
        }
        // Compound surname and initial forms can link existing detections.
        // Discovering additional short forms belongs to the contextual recovery stage.
        let words = text[start..end].split_whitespace().count();
        if (identity.form == Form::Surname && words > 1)
            || (identity.form == Form::Initial && words > 2)
        {
            continue;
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
                    super::surface::word(c) && !c.is_numeric()
                        || name_hyphen(c)
                        || matches!(c, '\'' | '’')
                })
                || matches!(canonical(part).as_str(), "de" | "du" | "des" | "et")
                || canonical(part).starts_with("d'")
        })
}

fn surname_context(text: &str, start: usize) -> bool {
    static SURNAME_CUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:\b(?:mme|m\.|monsieur|madame|me|maître|dr\.)[ \t]+|(?:^|\n)[ \t]*(?:dest\.|destinataire|en copie|copie|nom)[ \t]*:[ \t]*)$"
    ).unwrap()
    });
    SURNAME_CUE.is_match(&text[..start])
}

fn alias_context(text: &str, start: usize, end: usize, form: Form) -> bool {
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
            surface
                .split_whitespace()
                .next_back()
                .is_some_and(|part| part.starts_with(char::is_uppercase))
                && surname_context(text, start)
        }
    }
}
