//! Read-only, opt-in trial: explicit documentary organization aliases.
//! An edge is not a review decision, merge, or authorization to change export.
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource, NemoDisposition, TxtError, decode,
    identity::{organization_name, organization_spelling},
    protected::ProtectedRanges,
    surface::{canonical, restoration_boundary},
};
use crate::inference::NemoProfile;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// An exact pair of original byte ranges, visible only inside the calling
/// research process. No stable identifier, original string, or pseudonym.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentaryOrganizationAlias {
    pub legal_name: ByteSpan,
    pub declared_alias: ByteSpan,
}

/// Inspect the exact admitted pending ranges and explicit declaration in the
/// same immutable input. No proposal is inserted in a product review plan.
pub fn documentary_organization_aliases(
    input: &[u8],
    report: &DetectionReport,
) -> Result<Vec<DocumentaryOrganizationAlias>, TxtError> {
    let digest: [u8; 32] = Sha256::digest(input).into();
    if report.source_digest != digest {
        return Err(TxtError::StaleReport);
    }
    if report.nemo_profile != Some(NemoProfile::ExperimentalS2) || report.nemo_llm_enabled != Some(false) {
        return Ok(Vec::new());
    }
    let (text, _) = decode(input)?;
    let protected = ProtectedRanges::find(text);
    let mut native = BTreeMap::<ByteSpan, usize>::new();
    for row in &*report.nemo_product_observations {
        if row.raw.label == "organization_name"
            && row.mapped_category == Some(Category::Organization)
            && row.disposition == NemoDisposition::ReviewRequired
        {
            *native.entry(ByteSpan { start: row.raw.start, end: row.raw.end }).or_default() += 1;
        }
    }
    let mut all_org_spelling = BTreeMap::<String, usize>::new();
    for entry in report.entities.iter().chain(&report.identifier_reviews) {
        if entry.category == Category::Organization {
            if let Ok(surface) = entry.span.slice(text) {
                *all_org_spelling.entry(canonical(organization_name(surface).body)).or_default() += 1;
            }
        }
    }
    let eligible = |entry: &super::Detection| {
        entry.category == Category::Organization
            && entry.source == DetectionSource::Nemo
            && native.get(&entry.span) == Some(&1)
            && restoration_boundary(text, entry.span.start, entry.span.end)
            && !protected.overlaps(entry.span)
            && !report.guard_context_conflicts.iter().any(|span| overlaps(*span, entry.span))
            && !report.homonym_reviews.contains(&entry.span)
            && !report.identity_claims.contains_key(&entry.span)
    };
    let mut pairs = Vec::<DocumentaryOrganizationAlias>::new();
    let pending = &report.identifier_reviews;
    for (index, window) in pending.windows(2).enumerate() {
        let [first, second] = window else { unreachable!() };
        if !eligible(first) || !eligible(second) {
            continue;
        }
        let left = first.span;
        let right = second.span;
        // Exact, local, explicitly aliasing grammar. Juxtaposition, acronyms
        // and matching lexical roots are not proof.
        if text.get(left.end..right.start) != Some(" (ci-après « ")
            || !text.get(right.end..).is_some_and(|tail| tail.starts_with(" »)"))
        {
            continue;
        }
        let first = organization_name(left.slice(text)?);
        let second = organization_name(right.slice(text)?);
        let forms: BTreeSet<_> = first.legal_forms().chain(second.legal_forms()).collect();
        if !first.has_uppercase_legal_form() || forms.len() != 1
            || organization_spelling(first.body).is_none() || organization_spelling(second.body).is_none()
            || !first.body.starts_with(char::is_uppercase) || !second.body.starts_with(char::is_uppercase)
            || first.body.chars().any(|c| matches!(c, '\r' | '\n' | '\t'))
            || second.body.chars().any(|c| matches!(c, '\r' | '\n' | '\t'))
        {
            continue;
        }
        let left_key = canonical(first.body);
        let right_key = canonical(second.body);
        if left_key == right_key || all_org_spelling.get(&left_key) != Some(&1)
            || all_org_spelling.get(&right_key) != Some(&1)
        {
            continue;
        }
        let joint = ByteSpan { start: left.start, end: right.end };
        if pending.iter().enumerate().any(|(i, entry)| {
            i != index && i != index + 1 && overlaps(joint, entry.span)
        }) || report.entities.iter().any(|entry| overlaps(joint, entry.span)) {
            continue;
        }
        pairs.push(DocumentaryOrganizationAlias { legal_name: left, declared_alias: right });
    }
    // Never use a transitive closure. Both orientations of any reused
    // occurrence are excluded, even when each local edge was well formed.
    let mut degree = BTreeMap::<ByteSpan, usize>::new();
    for pair in &pairs {
        for endpoint in [pair.legal_name, pair.declared_alias] {
            *degree.entry(endpoint).or_default() += 1;
        }
    }
    pairs.retain(|pair| degree[&pair.legal_name] == 1 && degree[&pair.declared_alias] == 1);
    Ok(pairs)
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}
