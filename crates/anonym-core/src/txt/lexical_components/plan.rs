//! CP3 planning only: private lexical keys, proofs, and exact occurrences.
//! No pseudonyms are allocated here and no plan grants export permission.
use super::{
    ByteSpan, DetectionReport, LexicalKind, LexicalSegment, TxtError, decode, document_field,
    intersects, qualify, restoration_boundary, title_before,
};
use crate::txt::{
    identity::{name_component, surname_particle},
    nominal_context::horizontal,
    pseudonyms::GivenNameGender,
    surface::{lexical_canonical, lexical_fold_grapheme, name_hyphen, word},
};
use aho_corasick::AhoCorasick;
use std::collections::{BTreeMap, BTreeSet};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentClass {
    Given,
    Surname,
    Mixed,
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentGender {
    Feminine,
    Masculine,
    UnprovenOrConflicting,
}
// This is private and deliberately not serializable.
#[derive(Clone, Eq, PartialEq)]
pub struct LexicalKey {
    pub key: String,
    pub class: ComponentClass,
    pub gender: ComponentGender,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Occurrence {
    pub span: ByteSpan,
    pub key: usize,
    pub propagated: bool,
}
#[derive(Clone, Eq, PartialEq)]
pub struct LexicalPlan {
    pub keys: Vec<LexicalKey>,
    pub occurrences: Vec<Occurrence>,
    /// Disjoint unresolved spans. These are not suppressible by merely
    /// dropping a suggested key; the export implementation must bind choices.
    pub residual: Vec<LexicalSegment>,
    /// Newly certified non-nominal ranges. They never overlap a pinned
    /// protection and carry no authority outside the ordinary guard.
    /// Rebased geometries from exact title-included native observations.
    /// The prefix preserves the civil title and all spacing.
    pub composite_repairs: BTreeMap<ByteSpan, Vec<ByteSpan>>,
    pub title_repairs: BTreeMap<ByteSpan, ByteSpan>,
    pub certified_generic: Vec<ByteSpan>,
    pub review_scopes: Vec<Vec<ByteSpan>>,
}

#[derive(Default)]
struct Evidence {
    roles: BTreeSet<LexicalKind>,
    written: BTreeSet<ComponentGender>,
}
impl Evidence {
    fn class(&self) -> ComponentClass {
        if self.roles.len() != 1 || self.roles.contains(&LexicalKind::NominalRoleUnknown) {
            ComponentClass::Mixed
        } else if self.roles.contains(&LexicalKind::Given) {
            ComponentClass::Given
        } else {
            ComponentClass::Surname
        }
    }

    fn gender(&self) -> ComponentGender {
        self.written
            .first()
            .copied()
            .filter(|_| self.written.len() == 1)
            .unwrap_or(ComponentGender::UnprovenOrConflicting)
    }
}

pub(in crate::txt) fn key(surface: &str) -> String {
    lexical_canonical(surface)
}

fn typed_scope(text: &str, span: ByteSpan) -> Option<String> {
    document_field(text, span).filter(|field| {
        matches!(
            field.as_str(),
            "nom déclaré"
                | "nom d’usage"
                | "nom d'usage"
                | "identité déclarée"
                | "appelé"
                | "dite"
                | "dit"
        )
    })
}

pub(super) fn strict_boundary(text: &str, span: ByteSpan) -> bool {
    let apostrophe = |c| matches!(c, '’' | '\'');
    restoration_boundary(text, span.start, span.end)
        && !text[..span.start]
            .chars()
            .next_back()
            .is_some_and(apostrophe)
        && !text[span.end..].chars().next().is_some_and(apostrophe)
}
fn family_prefix(text: &str, start: usize) -> bool {
    let prefix = &text[..start];
    let trimmed = prefix.trim_end_matches(horizontal);
    if trimmed.len() == prefix.len() {
        return false;
    }
    let words: Vec<_> = trimmed
        .rsplit(|c: char| !c.is_alphabetic())
        .take(3)
        .collect();
    matches!(words.as_slice(), ["famille",det,..] if matches!(det.to_ascii_lowercase().as_str(),"la"|"cette"|"sa"))
}
fn propagated_role(text: &str, span: ByteSpan, class: ComponentClass) -> bool {
    let Ok(value) = span.slice(text) else {
        return false;
    };
    if !value.starts_with(char::is_uppercase) || !strict_boundary(text, span) {
        return false;
    }
    let title = title_before(text, span.start).is_some_and(|title| title.clearable);
    let field = document_field(text, span);
    match field.as_deref() {
        Some("nom" | "patronyme" | "nom de famille") => class != ComponentClass::Given,
        Some("prénom" | "prénoms") => class != ComponentClass::Surname,
        _ => (title || family_prefix(text, span.start)) && class != ComponentClass::Given,
    }
}

/// One Unicode-aware multi-pattern pass. A hit can only start and end at a
/// whole source grapheme. Apostrophes and hyphens enforce compound boundaries;
/// two different accent sequences are never equated by removing accents.
fn exact_hits(text: &str, keys: &[LexicalKey]) -> Result<Vec<(ByteSpan, usize)>, TxtError> {
    if keys.is_empty() {
        return Ok(vec![]);
    }
    let mut folded = String::new();
    let mut alignment = Vec::new();
    for (offset, g) in text.grapheme_indices(true) {
        alignment.push((folded.len(), offset));
        folded.extend(lexical_fold_grapheme(g));
    }
    alignment.push((folded.len(), text.len()));
    let source = |at| {
        alignment
            .binary_search_by_key(&at, |&(f, _)| f)
            .ok()
            .map(|idx| alignment[idx].1)
    };
    let dict =
        AhoCorasick::new(keys.iter().map(|k| k.key.as_str())).map_err(|_| TxtError::Integrity)?;
    let mut hits = Vec::new();
    for found in dict.find_overlapping_iter(&folded) {
        if let (Some(start), Some(end)) = (source(found.start()), source(found.end())) {
            let span = ByteSpan { start, end };
            if strict_boundary(text, span) {
                hits.push((span, found.pattern().as_usize()));
            }
        }
        // Never silently truncate a plan or expose a partial result. The
        // linear envelope covers the repository's existing document limits
        // while rejecting pathological pattern explosions.
        if hits.len() > text.len() {
            return Err(TxtError::Integrity);
        }
    }
    hits.sort_unstable_by_key(|(span, k)| (span.start, std::cmp::Reverse(span.end), *k));
    Ok(hits)
}

/// CP3 diagnostics for explicit B evaluation. This does not install a
/// layout, provide owner IDs, or feed a review decision to A.
pub fn plan(input: &[u8], report: &DetectionReport) -> Result<LexicalPlan, TxtError> {
    let (text, _) = decode(input)?;
    let q = qualify(input, report)?;
    let mut evidence = BTreeMap::<String, Evidence>::new();
    let mut original = Vec::new();
    for segment in &q.segments {
        if !matches!(
            segment.kind,
            LexicalKind::Given | LexicalKind::Surname | LexicalKind::NominalRoleUnknown
        ) {
            continue;
        }
        let surface = segment.span.slice(text)?;
        if surface.trim() != surface
            || surface
                .split(horizontal)
                .filter(|s| !s.is_empty())
                .any(|s| !name_component(s))
            || !surface.chars().any(|c| c.is_alphabetic())
        {
            return Err(TxtError::InvalidSpan);
        }
        let literal = key(surface);
        let entry = evidence.entry(literal.clone()).or_default();
        entry.roles.insert(segment.kind);
        if segment.kind == LexicalKind::Given
            && let Some(title) =
                title_before(text, segment.span.start).filter(|title| title.clearable)
            && let Some(gender) = title.gender
        {
            entry.written.insert(match gender {
                GivenNameGender::Feminine => ComponentGender::Feminine,
                GivenNameGender::Masculine => ComponentGender::Masculine,
            });
        }
        original.push((segment.span, literal));
    }
    let keys: Vec<_> = evidence
        .iter()
        .map(|(key, value)| LexicalKey {
            key: key.clone(),
            class: value.class(),
            gender: value.gender(),
        })
        .collect();
    let mut occurrences: Vec<_> = original
        .into_iter()
        .map(|(span, literal)| Occurrence {
            span,
            key: keys
                .binary_search_by_key(&literal.as_str(), |r| r.key.as_str())
                .expect("key created"),
            propagated: false,
        })
        .collect();
    let mut known: BTreeSet<_> = occurrences.iter().map(|r| r.span).collect();
    let mut pinned: Vec<_> = report
        .entities
        .iter()
        .chain(&report.identifier_reviews)
        .filter(|row| row.category() != crate::txt::Category::Person)
        .map(|d| d.span())
        .collect();
    pinned.sort_unstable();
    let protected = crate::txt::protected::ProtectedRanges::find(text);
    let mut residual = q
        .segments
        .iter()
        .filter(|seg| {
            matches!(
                seg.kind,
                LexicalKind::ReviewNature
                    | LexicalKind::ReviewBoundary
                    | LexicalKind::CriticalConflict
            )
        })
        .copied()
        .collect::<Vec<_>>();
    let context = super::review_context::ReviewContext::new(text, report);
    let homographs = context.lexical_counterproofs(&q.segments);
    let mut certified_generic = Vec::new();
    if cfg!(feature = "lexical-review-cp4-v2") {
        residual.retain(|row| {
            let cleared = row.kind == LexicalKind::ReviewNature
                && context.proof(row.span) == super::review_context::LocalProof::GenericCertified;
            if cleared {
                certified_generic.push(row.span);
            }
            !cleared
        });
    }
    let mut title_repairs = BTreeMap::new();
    let mut rebounded = BTreeMap::<ByteSpan, String>::new();
    if cfg!(feature = "lexical-review-cp4-v2") {
        residual.retain_mut(|row| {
            if row.kind != LexicalKind::ReviewNature {
                return true;
            }
            let whole = row.span;
            let Some((prefix, suffix)) = context.included_title(whole) else {
                return true;
            };
            let Ok(surface) = suffix.slice(text) else {
                return true;
            };
            let literal = key(surface);
            if homographs.contains(&literal) {
                return true;
            }
            title_repairs.insert(whole, suffix);
            certified_generic.push(prefix);
            if let Ok(index) = keys.binary_search_by_key(&literal.as_str(), |r| r.key.as_str())
                && keys[index].class != ComponentClass::Given
            {
                known.insert(suffix);
                occurrences.push(Occurrence {
                    span: suffix,
                    key: index,
                    propagated: true,
                });
                false
            } else {
                // Equality under the same title frame proposes a decision
                // about the surname's role, not fusion of its bearers.
                let class = title_before(text, suffix.start)
                    .and_then(|t| t.gender)
                    .map(|g| g as u8);
                rebounded.insert(suffix, format!("exact_title_included_surname:{class:?}"));
                row.span = suffix;
                true
            }
        });
    }
    let mut composite_repairs = BTreeMap::<ByteSpan, Vec<ByteSpan>>::new();
    let hits = exact_hits(text, &keys)?;
    if cfg!(feature = "lexical-review-cp4-v3") {
        let mut partitioned = Vec::new();
        residual.retain(|row| {
            if !matches!(
                row.kind,
                LexicalKind::ReviewNature | LexicalKind::ReviewBoundary
            ) {
                return true;
            }
            let first = hits.partition_point(|(span, _)| span.start < row.span.start);
            let last = hits.partition_point(|(span, _)| span.start < row.span.end);
            let Some(repair) = super::key_review::composite(
                text,
                report,
                &context,
                row.span,
                &hits[first..last],
                &keys,
                &homographs,
            ) else {
                return true;
            };
            if repair.hits.iter().any(|(s, _)| {
                known
                    .range(
                        ..=ByteSpan {
                            start: s.end,
                            end: usize::MAX,
                        },
                    )
                    .next_back()
                    .is_some_and(|other| intersects(*other, *s))
            }) {
                return true;
            }
            let mut pieces = Vec::new();
            for (span, index) in repair.hits {
                known.insert(span);
                pieces.push(span);
                occurrences.push(Occurrence {
                    span,
                    key: index,
                    propagated: true,
                });
            }
            composite_repairs.insert(repair.original, pieces);
            certified_generic.extend(repair.preserved);
            partitioned.extend(repair.remaining);
            false
        });
        residual.extend(partitioned);
        residual.sort_by_key(|r| r.span);
    }
    let mut restored_exact_pending = BTreeSet::new();
    let mut propagated_end = 0;
    for (span, k) in hits {
        if known.contains(&span)
            || span.start < propagated_end
            || protected.overlaps(span)
            || pinned
                .iter()
                .take_while(|x| x.start < span.end)
                .any(|x| intersects(*x, span))
        {
            continue;
        }
        let first = q.segments.partition_point(|seg| seg.span.end <= span.start);
        let exact_pending = q
            .segments
            .get(first)
            .is_some_and(|seg| seg.span == span && seg.kind == LexicalKind::ReviewNature);
        if q.segments
            .get(first)
            .is_some_and(|seg| intersects(seg.span, span))
            && !exact_pending
        {
            continue;
        }
        let surface = span.slice(text)?;
        let lexical_proof = cfg!(feature = "lexical-review-cp4-v2")
            && exact_pending
            && !homographs.contains(&keys[k].key)
            && !certified_generic.iter().any(|&r| intersects(r, span))
            && (context.same_lexeme_proven(span, keys[k].class)
                || cfg!(feature = "lexical-review-cp4-v3")
                    && super::key_review::key_status(
                        text,
                        report,
                        &context,
                        span,
                        Some(&keys[k]),
                        &homographs,
                    ) == super::key_review::KeyBlock::EligibleSameComponent);
        // The extended path concerns *already detected* review ranges only.
        // Old exact-family propagation still needs its own positive proof.
        if surname_particle(surface)
            || !surface.chars().any(word)
            || certified_generic.iter().any(|&r| intersects(r, span))
            || (exact_pending
                && cfg!(feature = "lexical-review-cp4-v2")
                && (homographs.contains(&keys[k].key)
                    || matches!(
                        context.proof(span),
                        super::review_context::LocalProof::GenericCertified
                            | super::review_context::LocalProof::IsolatedCivilTitle
                            | super::review_context::LocalProof::MixedNativeGeometry
                            | super::review_context::LocalProof::IndependentProtection
                    )))
            || (!propagated_role(text, span, keys[k].class) && !lexical_proof)
        {
            continue;
        }
        if exact_pending {
            restored_exact_pending.insert(span);
        }
        known.insert(span);
        occurrences.push(Occurrence {
            span,
            key: k,
            propagated: true,
        });
        propagated_end = span.end;
    }
    residual.retain(|row| !restored_exact_pending.contains(&row.span));
    occurrences.sort_unstable();
    if occurrences
        .windows(2)
        .any(|p| intersects(p[0].span, p[1].span))
    {
        return Err(TxtError::InvalidSpan);
    }
    if cfg!(feature = "lexical-review-cp4-v3") {
        // Raw components sometimes never reach the product rows. Do not
        // auto-admit them. A repeated exact typed role *and* independent
        // local nominal grammar can justify one additional human scope.
        // This is not a fallback for weak C11 guesses or composite residue.
        let mut missing = BTreeMap::<(String, String), BTreeSet<ByteSpan>>::new();
        for row in report.c11_functional_nominal().observations() {
            if !matches!(
                row.role,
                crate::inference::nominal_evidence::NominalRole::FirstName
                    | crate::inference::nominal_evidence::NominalRole::LastName
            ) {
                continue;
            }
            let span = ByteSpan {
                start: row.start,
                end: row.end,
            };
            let at = q.segments.partition_point(|seg| seg.span.end <= span.start);
            if q.segments
                .get(at)
                .is_some_and(|seg| intersects(seg.span, span))
                || occurrences.iter().any(|o| intersects(o.span, span))
                || residual.iter().any(|r| intersects(r.span, span))
                || !matches!(
                    context.proof(span),
                    super::review_context::LocalProof::ExactCompatibleFrame { .. }
                )
            {
                continue;
            }
            if let Some(frame) =
                super::key_review::equivalence(text, report, &context, span, &homographs)
            {
                let component = key(span.slice(text)?);
                if keys.binary_search_by(|k| k.key.cmp(&component)).is_err() {
                    missing.entry((component, frame)).or_default().insert(span);
                }
            }
        }
        let mut extra: Vec<_> = missing
            .into_values()
            .filter(|set| set.len() >= 2)
            .flatten()
            .collect();
        extra.sort_unstable();
        if extra.windows(2).any(|p| intersects(p[0], p[1])) {
            // Different proposed components at the same bytes are not a
            // reliable group. Do not change the existing plan.
            extra.clear();
        }
        residual.extend(extra.into_iter().map(|span| LexicalSegment {
            span,
            kind: LexicalKind::ReviewNature,
        }));
        residual.sort_by_key(|row| row.span);
    }
    use super::key_review::ConfirmationUse::{self, Given, Surname, Unspecified};
    let mut scopes: BTreeMap<(String, String), Vec<ByteSpan>> = BTreeMap::new();
    let mut collective = BTreeMap::<String, BTreeMap<ConfirmationUse, Vec<ByteSpan>>>::new();
    let known_index = super::key_review::originals_index(&keys);
    let mut review_scopes = Vec::new();
    for row in &residual {
        let surface = row.span.slice(text)?;
        if cfg!(feature = "lexical-review-cp4-v4") {
            if row.kind == LexicalKind::ReviewNature && strict_boundary(text, row.span) {
                let lexical = key(surface);
                // Keep documented homographs isolated; identical spelling
                // is not evidence that these divergent uses are equivalent.
                if let Ok(use_class) = super::key_review::confirmation_use(
                    text,
                    report,
                    &context,
                    row.span,
                    known_index.get(lexical.as_str()).copied(),
                    rebounded.contains_key(&row.span),
                    homographs.contains(&lexical),
                ) {
                    collective
                        .entry(lexical)
                        .or_default()
                        .entry(use_class)
                        .or_default()
                        .push(row.span);
                    continue;
                }
            }
            review_scopes.push(vec![row.span]);
            continue;
        }
        if row.kind == LexicalKind::ReviewNature
            && strict_boundary(text, row.span)
            && (name_component(surface)
                || cfg!(feature = "lexical-review-cp4-v2")
                    && surface
                        .split(horizontal)
                        .filter(|s| !s.is_empty())
                        .all(name_component))
            && let Some(field) = if cfg!(feature = "lexical-review-cp4-v2") {
                if homographs.contains(&key(surface)) {
                    None
                } else {
                    rebounded.get(&row.span).cloned().or_else(|| {
                        if cfg!(feature = "lexical-review-cp4-v3") {
                            super::key_review::equivalence(
                                text,
                                report,
                                &context,
                                row.span,
                                &homographs,
                            )
                        } else {
                            context.context_group(row.span)
                        }
                    })
                }
            } else {
                typed_scope(text, row.span)
            }
        {
            scopes
                .entry((key(surface), field))
                .or_default()
                .push(row.span);
        } else {
            review_scopes.push(vec![row.span]);
        }
    }
    for (lexical, mut uses) in collective {
        let unspecified = uses.remove(&Unspecified).unwrap_or_default();
        let established = known_index
            .get(lexical.as_str())
            .and_then(|k| match k.class {
                ComponentClass::Given => Some(Given),
                ComponentClass::Surname => Some(Surname),
                ComponentClass::Mixed => None,
            });
        // An untyped occurrence cannot choose between competing documented
        // roles. Give users a separate decision for that set of unknowns.
        let compatible_role = match (
            uses.contains_key(&Given),
            uses.contains_key(&Surname),
            established,
        ) {
            (false, false, prior) => prior,
            (true, false, None | Some(Given)) => Some(Given),
            (false, true, None | Some(Surname)) => Some(Surname),
            _ => None,
        };
        if !unspecified.is_empty() {
            uses.entry(compatible_role.unwrap_or(Unspecified))
                .or_default()
                .extend(unspecified);
        }
        for mut group in uses.into_values() {
            group.sort_unstable();
            review_scopes.push(group);
        }
    }
    review_scopes.extend(scopes.into_values());
    review_scopes.sort_by_key(|scope| scope[0]);
    Ok(LexicalPlan {
        keys,
        occurrences,
        residual,
        certified_generic,
        composite_repairs,
        title_repairs,
        review_scopes,
    })
}

/// Only one sealed lexical group can be confirmed per action; this is not
/// an exception API. Any unresolved change invalidates the displayed plan.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct LexicalApproval {
    revision: [u8; 32],
    scope: usize,
    class: ComponentClass,
}
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct LexicalRevision([u8; 32]);

fn version(report: &DetectionReport, plan: &LexicalPlan) -> LexicalRevision {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"pseudocraft-lexical-review-v1");
    hash.update(report.source_digest);
    hash.update(report.dictionary_digest.unwrap_or_default());
    for r in &plan.keys {
        hash.update(r.key.len().to_le_bytes());
        hash.update(r.key.as_bytes());
        hash.update([r.class as u8, r.gender as u8]);
    }
    for o in &plan.occurrences {
        hash.update(o.span.start.to_le_bytes());
        hash.update(o.span.end.to_le_bytes());
        hash.update(o.key.to_le_bytes());
        hash.update([u8::from(o.propagated)]);
    }
    for (original, pieces) in &plan.composite_repairs {
        hash.update(original.start.to_le_bytes());
        hash.update(original.end.to_le_bytes());
        hash.update(pieces.len().to_le_bytes());
        for span in pieces {
            hash.update(span.start.to_le_bytes());
            hash.update(span.end.to_le_bytes());
        }
    }
    for (old, new) in &plan.title_repairs {
        for span in [old, new] {
            hash.update(span.start.to_le_bytes());
            hash.update(span.end.to_le_bytes());
        }
    }
    for span in &plan.certified_generic {
        hash.update(span.start.to_le_bytes());
        hash.update(span.end.to_le_bytes());
    }
    for group in &plan.review_scopes {
        hash.update(group.len().to_le_bytes());
        for span in group {
            hash.update(span.start.to_le_bytes());
            hash.update(span.end.to_le_bytes());
        }
    }
    LexicalRevision(hash.finalize().into())
}

pub fn inspect_revision(
    input: &[u8],
    report: &DetectionReport,
) -> Result<(LexicalPlan, LexicalRevision), TxtError> {
    let candidate = plan(input, report)?;
    let revision = version(report, &candidate);
    Ok((candidate, revision))
}

impl LexicalRevision {
    pub fn confirm(self, scope: usize, class: ComponentClass) -> LexicalApproval {
        LexicalApproval {
            revision: self.0,
            scope,
            class,
        }
    }
}
/// Recompute confirmations from the same authoritative original. Undo is
/// removing a confirmation; correcting is replacing it, not mutating a
/// derived plan. No clear-text exception is accepted. An opaque, incomplete or
/// critical residual cannot be promoted by this API.
pub fn with_approvals(
    input: &[u8],
    report: &DetectionReport,
    approvals: &[LexicalApproval],
) -> Result<LexicalPlan, TxtError> {
    let (text, _) = decode(input)?;
    let (mut current, revision) = inspect_revision(input, report)?;
    let mut actions = BTreeSet::new();
    let mut consumed = BTreeSet::new();
    let remaining: BTreeMap<_, _> = current.residual.iter().map(|r| (r.span, r.kind)).collect();
    for approval in approvals {
        if approval.revision != revision.0 || !actions.insert(approval.scope) {
            return Err(TxtError::StaleReport);
        }
        let scope = current
            .review_scopes
            .get(approval.scope)
            .ok_or(TxtError::StaleReport)?;
        let mut lex = None;
        for &span in scope {
            if remaining.get(&span) != Some(&LexicalKind::ReviewNature)
                || !strict_boundary(text, span)
            {
                return Err(TxtError::ReviewRequired);
            }
            let surface = span.slice(text)?;
            if surface.trim() != surface
                || surface.chars().any(|c| {
                    !(c.is_alphabetic()
                        || horizontal(c)
                        || name_hyphen(c)
                        || matches!(c, '’' | '\'')
                        || unicode_normalization_alignments::char::is_combining_mark(c))
                })
            {
                return Err(TxtError::InvalidPseudonymSurface);
            }
            let literal = key(surface);
            if lex.as_ref().is_some_and(|existing| existing != &literal) {
                return Err(TxtError::IdentityConflict);
            }
            lex = Some(literal);
        }
        let literal = lex.ok_or(TxtError::InvalidSpan)?;
        let index = current.keys.iter().position(|k| k.key == literal);
        let index = if let Some(index) = index {
            if current.keys[index].class != approval.class {
                current.keys[index].class = ComponentClass::Mixed;
            }
            index
        } else {
            let at = current.keys.len();
            current.keys.push(LexicalKey {
                key: literal,
                class: approval.class,
                gender: ComponentGender::UnprovenOrConflicting,
            });
            at
        };
        for &span in scope {
            if !consumed.insert(span) {
                return Err(TxtError::InvalidSpan);
            }
            current.occurrences.push(Occurrence {
                span,
                key: index,
                propagated: false,
            });
        }
    }
    current.occurrences.sort_unstable();
    current.residual.retain(|row| !consumed.contains(&row.span));
    current.review_scopes = current
        .review_scopes
        .into_iter()
        .enumerate()
        .filter_map(|(i, group)| (!actions.contains(&i)).then_some(group))
        .collect();
    Ok(current)
}

/// Explicit conservative protection of a residual group. It has no
/// authority for a different source/revision, an existing critical overlap,
/// a nominal component in another scope, or preservation in clear text.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct LexicalProtection {
    revision: [u8; 32],
    scope: usize,
}
impl LexicalRevision {
    pub fn protect(self, scope: usize) -> LexicalProtection {
        LexicalProtection {
            revision: self.0,
            scope,
        }
    }
}
pub(super) fn validate_protections(
    input: &[u8],
    report: &DetectionReport,
    protections: &[LexicalProtection],
    already_approved: &[LexicalApproval],
    result: &LexicalPlan,
) -> Result<BTreeSet<ByteSpan>, TxtError> {
    if protections.is_empty() {
        return Ok(BTreeSet::new());
    }
    let (text, _) = decode(input)?;
    let (base, rev) = inspect_revision(input, report)?;
    let mut seen_scope: BTreeSet<_> = already_approved
        .iter()
        .map(|approval| approval.scope)
        .collect();
    let mut out = BTreeSet::new();
    let ctx = super::review_context::ReviewContext::new(text, report);
    for action in protections {
        if action.revision != rev.0 || !seen_scope.insert(action.scope) {
            return Err(TxtError::StaleReport);
        }
        let scope = base
            .review_scopes
            .get(action.scope)
            .ok_or(TxtError::StaleReport)?;
        for &span in scope {
            if !result.residual.iter().any(|r| {
                r.span == span
                    && matches!(
                        r.kind,
                        LexicalKind::ReviewBoundary | LexicalKind::ReviewNature
                    )
            }) || !strict_boundary(text, span)
                || ctx.pinned_at(span)
                || result.occurrences.iter().any(|r| intersects(r.span, span))
                || !out.insert(span)
            {
                return Err(TxtError::ReviewRequired);
            }
            let value = span.slice(text)?;
            if value.trim() != value
                || value.contains(['\n', '\r', '\t'])
                || !value.chars().any(|c| c.is_alphabetic())
            {
                return Err(TxtError::InvalidSpan);
            }
        }
    }
    Ok(out)
}
