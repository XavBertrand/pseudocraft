//! Read-only person variant proposals with direct documentary attachment.
//! A spelling or shape relationship never activates a link on its own.
use super::{ByteSpan, Category, DetectionReport, DetectionSource, NemoDisposition,
    ReviewPlan, ReviewReason, TxtError, TxtSession, decode,
    identity::{person_name, person_spelling, remove_accents},
    protected::ProtectedRanges, surface::{canonical, restoration_boundary},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PersonVariantShape {
    InvertedName,
    InitialAndSurname,
    Initials,
    Surname,
    TypographicalFullName,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct DocumentaryPersonVariant {
    pub full_name: ByteSpan,
    pub mention: ByteSpan,
    pub shape: PersonVariantShape,
}

fn shape(full: &str, alias: &str) -> Option<PersonVariantShape> {
    use PersonVariantShape::*;
    let parts = person_name(full)?;
    if !parts.middle.is_empty() || !parts.given.starts_with(char::is_uppercase)
        || !parts.surname.chars().any(char::is_uppercase)
        || parts.given.chars().filter(|c| c.is_alphabetic()).count() < 2
        || parts.surname.chars().filter(|c| c.is_alphabetic()).count() < 2
        || full.contains(['\n', '\r', '\t'])
        || canonical(full) == canonical(alias)
    {
        return None;
    }
    let first = parts.given.chars().next()?;
    let last = parts.surname.chars().find(|c| c.is_uppercase())?;
    if alias == format!("{} {}", parts.surname, parts.given) { return Some(InvertedName); }
    if alias == format!("{first}. {}", parts.surname) { return Some(InitialAndSurname); }
    if alias == format!("{first}. {last}.") || alias == format!("{first}{last}") { return Some(Initials); }
    if alias == parts.surname { return Some(Surname); }
    if person_name(alias).is_some()
        && remove_accents(&person_spelling(full)) == remove_accents(&person_spelling(alias))
    {
        return Some(TypographicalFullName);
    }
    None
}

pub fn inspect_documentary_person_variants(session: &TxtSession, input: &[u8], report: &DetectionReport)
    -> Result<Vec<DocumentaryPersonVariant>, TxtError>
{
    let (text, _) = decode(input)?;
    let mut prepared = report.clone();
    let plan = session.prepare_review(input, &mut prepared)?;
    documentary_variants_in_prepared_review(text, &prepared, &plan)
}

/// Read-only suggestions in the same display snapshot; never a decision.
pub fn documentary_variants_in_prepared_review(
    text: &str, prepared: &DetectionReport, plan: &ReviewPlan,
) -> Result<Vec<DocumentaryPersonVariant>, TxtError> {
    if prepared.identifier_reviews.len() != plan.pending.len() {
        return Err(TxtError::StaleReport);
    }
    if prepared.nemo_profile != Some(crate::inference::NemoProfile::ExperimentalS2)
        || prepared.nemo_llm_enabled != Some(false) { return Ok(Vec::new()); }
    let native: BTreeSet<_> = prepared.nemo_product_observations.iter().filter(|row| {
        matches!(row.raw.label.as_str(), "person_name" | "last_name")
            && row.mapped_category == Some(Category::Person)
            && row.disposition == NemoDisposition::ReviewRequired
    }).map(|row| ByteSpan { start: row.raw.start, end: row.raw.end }).collect();
    let protected = ProtectedRanges::find(text);
    let mut surfaces = BTreeMap::<String, usize>::new();
    let mut full_by_surname = BTreeMap::<String, BTreeSet<String>>::new();
    for row in prepared.entities.iter().chain(&prepared.identifier_reviews)
        .filter(|item| item.category == Category::Person)
    {
        let surface = row.span.slice(text)?;
        *surfaces.entry(canonical(surface)).or_default() += 1;
        if let Some(parts) = person_name(surface)
            && parts.given.chars().filter(|c| c.is_alphabetic()).count() >= 2
            && parts.surname.chars().filter(|c| c.is_alphabetic()).count() >= 2
        {
            full_by_surname.entry(remove_accents(&person_spelling(parts.surname)))
                .or_default().insert(remove_accents(&person_spelling(surface)));
        }
    }
    let mut pairs = Vec::new();
    let pending = &prepared.identifier_reviews;
    let eligible = |index: usize| {
        let row = &pending[index];
        row.category == Category::Person && row.source == DetectionSource::Nemo
            && native.contains(&row.span) && !protected.overlaps(row.span)
            && restoration_boundary(text, row.span.start, row.span.end)
            && !prepared.homonym_reviews.contains(&row.span)
            && !prepared.identity_claims.contains_key(&row.span)
            && matches!(plan.pending[index].reason, ReviewReason::AmbiguousIdentity)
            && plan.pending[index].candidates.is_empty()
    };
    for (index, window) in pending.windows(2).enumerate() {
        let [first, second] = window else { unreachable!() };
        if !eligible(index) || !eligible(index + 1) { continue; }
        let left = first.span;
        let right = second.span;
        if !matches!(text.get(left.end..right.start),
            Some(" (aussi nommé " | " (aussi nommée " | " (également nommé " | " (également nommée "))
            || !text.get(right.end..).is_some_and(|tail| tail.starts_with(')'))
        {
            continue;
        }
        let a = left.slice(text)?;
        let b = right.slice(text)?;
        if surfaces.get(&canonical(a)) != Some(&1) || surfaces.get(&canonical(b)) != Some(&1) {
            continue;
        }
        let overlaps = |d: ByteSpan| d.start < right.end && left.start < d.end;
        if prepared.entities.iter().any(|d| overlaps(d.span))
            || pending.iter().enumerate().any(|(i, d)| i != index && i != index + 1 && overlaps(d.span))
            || prepared.guard_context_conflicts.iter().copied().any(overlaps)
        {
            continue;
        }
        let Some(parts) = person_name(a) else { continue; };
        let key = remove_accents(&person_spelling(parts.surname));
        if full_by_surname.get(&key).is_some_and(|owners| owners.len() != 1) { continue; }
        if let Some(shape) = shape(a, b) {
            pairs.push(DocumentaryPersonVariant { full_name: left, mention: right, shape });
        }
    }
    let mut degree = BTreeMap::<ByteSpan, usize>::new();
    for pair in &pairs {
        for endpoint in [pair.full_name, pair.mention] { *degree.entry(endpoint).or_default() += 1; }
    }
    pairs.retain(|pair| degree[&pair.full_name] == 1 && degree[&pair.mention] == 1);
    Ok(pairs)
}
