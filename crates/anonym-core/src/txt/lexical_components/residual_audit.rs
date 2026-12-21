//! CP4 diagnostic only. The detailed table contains source material and
//! stays on the user's machine. Only the aggregate type may be shared.
use super::{
    ByteSpan, DetectionReport, LexicalKind, TxtError, component_key, decode, plan, qualify,
    review_context::{LocalProof, ReviewContext},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum AuditClass {
    ConfirmedKey,
    RepeatedNominalCandidate,
    IsolatedNominalCandidate,
    CivilTitleOrGeneric,
    CompositeOrInvalidBoundary,
    DocumentedHomograph,
    UnresolvedEvidence,
}
/// These are document evidence categories, not an independent annotation.
#[derive(serde::Serialize)]
struct Record {
    span: ByteSpan,
    surface: String,
    lexical_key: String,
    class: AuditClass,
    same_as_confirmed_key: bool,
    exact_raw_nominal: bool,
    proof: LocalProof,
    occurrences_of_lexical_key_in_review_nature: usize,
    after: &'static str,
    confirmation_scope: Option<usize>,
    scope_members: Option<usize>,
    block_for_established_component: Option<super::key_review::KeyBlock>,
    composite_pieces: Option<Vec<ByteSpan>>,
    context: String,
}

#[derive(serde::Serialize, Default)]
pub struct AuditSummary {
    pub review_nature_rows: usize,
    pub distinct_lexical_spellings: usize,
    pub exact_matches_to_established_keys: usize,
    inventory_by_evidence: BTreeMap<AuditClass, usize>,
    pub title_repairs: usize,
    pub review_nature_now_automatic: usize,
    pub review_nature_now_certified_generic: usize,
    pub automated_repetitions_with_exact_c11_nominal: usize,
    pub automated_repetitions_with_overlapping_c11_nominal: usize,
    pub automated_repetitions_without_c11_nominal_overlap: usize,
    pub documented_homograph_rows: usize,
    pub homograph_rows_remaining: usize,
    pub identical_spelling_scope_count: usize,
    pub composite_repairs: usize,
    pub composite_repairs_with_boundary_residual: usize,
    pub boundary_residuals_from_composites: usize,
    pub other_boundary_residuals: usize,
    pub established_key_rows_in_collective_confirmation: usize,
    pub established_key_rows_still_in_review: usize,
    established_block_reasons_in_collective_confirmation:
        BTreeMap<super::key_review::KeyBlock, usize>,
    established_block_reasons: BTreeMap<super::key_review::KeyBlock, usize>,
    pub review_scopes_total: usize,
    pub lexical_review_scopes: usize,
    pub distinct_spellings_in_lexical_scopes: usize,
    pub repeated_spellings_spread_over_multiple_scopes: usize,
    pub singleton_lexical_scopes: usize,
    lexical_scopes_by_singleton_reason: BTreeMap<super::key_review::ConfirmationBlock, usize>,
    pub singleton_lexical_scopes_compatible_but_no_peer: usize,
    pub largest_review_scope: usize,
}
#[derive(serde::Serialize)]
pub struct PrivateNatureAudit {
    rows: Vec<Record>,
}

/// This diagnoses every initial ReviewNature row, including those reassigned
/// by the lexical plan. It never makes a confidentiality decision.
pub fn nature_audit(
    input: &[u8],
    report: &DetectionReport,
) -> Result<(AuditSummary, PrivateNatureAudit), TxtError> {
    let (text, _) = decode(input)?;
    let q = qualify(input, report)?;
    let current = plan(input, report)?;
    let context = ReviewContext::new(text, report);
    let counters = context.lexical_counterproofs(&q.segments);
    let mut keys = BTreeSet::new();
    for row in &q.segments {
        if matches!(
            row.kind,
            LexicalKind::Given | LexicalKind::Surname | LexicalKind::NominalRoleUnknown
        ) {
            keys.insert(component_key(row.span.slice(text)?));
        }
    }
    let mut all = BTreeMap::<String, usize>::new();
    for row in q
        .segments
        .iter()
        .filter(|r| r.kind == LexicalKind::ReviewNature)
    {
        *all.entry(component_key(row.span.slice(text)?)).or_default() += 1;
    }
    let now_auto = current
        .occurrences
        .iter()
        .map(|r| r.span)
        .collect::<BTreeSet<_>>();
    let now_generic = current
        .certified_generic
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    let mut audit = AuditSummary {
        distinct_lexical_spellings: all.len(),
        ..Default::default()
    };
    audit.identical_spelling_scope_count =
        current.review_scopes.iter().filter(|g| g.len() > 1).count();
    audit.largest_review_scope = current
        .review_scopes
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    for o in current.occurrences.iter().filter(|r| r.propagated) {
        if context.exact_detected(o.span) {
            audit.automated_repetitions_with_exact_c11_nominal += 1;
        } else if context.observed_overlap(o.span) {
            audit.automated_repetitions_with_overlapping_c11_nominal += 1;
        } else {
            audit.automated_repetitions_without_c11_nominal_overlap += 1;
        }
    }
    audit.composite_repairs = current.composite_repairs.len();
    let mut repaired_with_residual = BTreeSet::new();
    for row in current
        .residual
        .iter()
        .filter(|r| r.kind == LexicalKind::ReviewBoundary)
    {
        if let Some((parent, _)) = current
            .composite_repairs
            .range(
                ..=ByteSpan {
                    start: row.span.start,
                    end: usize::MAX,
                },
            )
            .next_back()
            .filter(|(container, _)| container.end >= row.span.end)
        {
            audit.boundary_residuals_from_composites += 1;
            repaired_with_residual.insert(*parent);
        } else {
            audit.other_boundary_residuals += 1;
        }
    }
    audit.composite_repairs_with_boundary_residual = repaired_with_residual.len();
    let known_index = super::key_review::originals_index(&current.keys);
    let kind_by_span: BTreeMap<_, _> = current.residual.iter().map(|r| (r.span, r.kind)).collect();
    let mut group_tallies = BTreeMap::<String, usize>::new();
    audit.review_scopes_total = current.review_scopes.len();
    for scope in &current.review_scopes {
        if scope
            .iter()
            .all(|span| kind_by_span.get(span) == Some(&LexicalKind::ReviewNature))
        {
            audit.lexical_review_scopes += 1;
            audit.singleton_lexical_scopes += usize::from(scope.len() == 1);
            let lexical = component_key(scope[0].slice(text)?);
            if scope.len() == 1 && cfg!(feature = "lexical-review-cp4-v4") {
                let span = scope[0];
                // Local reasons only; a compatible singleton may be the sole
                // occurrence of its role in a split key.
                let eligibility = super::key_review::confirmation_use(
                    text,
                    report,
                    &context,
                    span,
                    known_index.get(lexical.as_str()).copied(),
                    current.title_repairs.values().any(|&s| s == span),
                    counters.contains(&lexical),
                );
                if let Err(reason) = eligibility {
                    *audit
                        .lexical_scopes_by_singleton_reason
                        .entry(reason)
                        .or_default() += 1;
                } else {
                    audit.singleton_lexical_scopes_compatible_but_no_peer += 1;
                }
            }
            *group_tallies.entry(lexical).or_default() += 1;
        }
    }
    audit.distinct_spellings_in_lexical_scopes = group_tallies.len();
    audit.repeated_spellings_spread_over_multiple_scopes =
        group_tallies.values().filter(|&&n| n > 1).count();
    audit.title_repairs = current.title_repairs.len();
    let mut memberships = BTreeMap::new();
    for (index, scope) in current.review_scopes.iter().enumerate() {
        for span in scope {
            memberships.insert(*span, (index, scope.len()));
        }
    }
    let mut rows = Vec::new();
    for row in q
        .segments
        .iter()
        .filter(|r| r.kind == LexicalKind::ReviewNature)
    {
        let span = row.span;
        let surface = span.slice(text)?;
        let key = component_key(surface);
        let after_title = context
            .included_title(span)
            .and_then(|(_, part)| part.slice(text).ok())
            .map(component_key);
        let same =
            keys.contains(&key) || after_title.as_ref().is_some_and(|part| keys.contains(part));
        let seen = context.exact_detected(span);
        let proof = context.proof(span);
        let homograph = counters.contains(&key)
            && (same || context.origin_usable(span))
            && !matches!(
                proof,
                LocalProof::GenericCertified | LocalProof::IsolatedCivilTitle
            );
        let class = match proof {
            LocalProof::GenericCertified | LocalProof::IsolatedCivilTitle => {
                AuditClass::CivilTitleOrGeneric
            }
            LocalProof::IncompleteOrMixedSurface | LocalProof::MixedNativeGeometry => {
                AuditClass::CompositeOrInvalidBoundary
            }
            _ if homograph => AuditClass::DocumentedHomograph,
            _ if same => AuditClass::ConfirmedKey,
            _ if after_title.is_none()
                && surface.split_whitespace().count() > 1
                && crate::txt::identity::person_name(surface).is_some() =>
            {
                AuditClass::CompositeOrInvalidBoundary
            }
            _ if context.origin_usable(span) && all[&key] > 1 => {
                AuditClass::RepeatedNominalCandidate
            }
            _ if context.origin_usable(span) => AuditClass::IsolatedNominalCandidate,
            _ => AuditClass::UnresolvedEvidence,
        };
        let occurrences = all[&key];
        let composite = current.composite_repairs.get(&span);
        let full_composite = composite.is_some_and(|_| {
            !current
                .residual
                .iter()
                .any(|rem| super::intersects(rem.span, span))
        });
        let automatic = full_composite
            || now_auto.contains(&span)
            || current
                .title_repairs
                .get(&span)
                .is_some_and(|rebased| now_auto.contains(rebased));
        let generic = now_generic.contains(&span);
        audit.review_nature_rows += 1;
        audit.exact_matches_to_established_keys += usize::from(same);
        audit.documented_homograph_rows += usize::from(homograph);
        audit.homograph_rows_remaining += usize::from(homograph && !automatic && !generic);
        *audit.inventory_by_evidence.entry(class).or_default() += 1;
        audit.review_nature_now_automatic += usize::from(automatic);
        audit.review_nature_now_certified_generic += usize::from(generic);
        let start = text.ceil_char_boundary(span.start.saturating_sub(96));
        let end = text.floor_char_boundary((span.end + 96).min(text.len()));
        let current_span = current.title_repairs.get(&span).copied().unwrap_or(span);
        let scope = memberships.get(&current_span).copied();
        let component = known_index
            .get(after_title.as_deref().unwrap_or(&key))
            .copied();
        let block = if same && !automatic && !generic {
            audit.established_key_rows_still_in_review += 1;
            audit.established_key_rows_in_collective_confirmation +=
                usize::from(scope.is_some_and(|(_, size)| size > 1));
            let mut block = super::key_review::key_status(
                text,
                report,
                &context,
                current_span,
                component,
                &counters,
            );
            if block == super::key_review::KeyBlock::EligibleSameComponent {
                block = if !cfg!(feature = "lexical-review-cp4-v3") {
                    super::key_review::KeyBlock::PriorFrameNotRecognized
                } else {
                    super::key_review::KeyBlock::PartitionNotProven
                };
            }
            *audit.established_block_reasons.entry(block).or_default() += 1;
            if scope.is_some_and(|(_, size)| size > 1) {
                *audit
                    .established_block_reasons_in_collective_confirmation
                    .entry(block)
                    .or_default() += 1;
            }
            Some(block)
        } else {
            None
        };
        rows.push(Record {
            span,
            surface: surface.to_owned(),
            lexical_key: key,
            class,
            same_as_confirmed_key: same,
            exact_raw_nominal: seen,
            proof,
            occurrences_of_lexical_key_in_review_nature: occurrences,
            after: if automatic {
                "planned_automatic"
            } else if generic {
                "certified_generic"
            } else if composite.is_some() {
                "composite_partially_repaired"
            } else {
                "retained"
            },
            composite_pieces: composite.cloned(),
            block_for_established_component: block,
            confirmation_scope: scope.map(|x| x.0),
            scope_members: scope.map(|x| x.1),
            context: text[start..end].to_owned(),
        });
    }
    // Local review groups identical spellings side by side, with offsets
    // and one row per actual span. No digest of a spelling is ever exported.
    rows.sort_by(|a, b| (&a.lexical_key, a.span).cmp(&(&b.lexical_key, b.span)));
    Ok((audit, PrivateNatureAudit { rows }))
}
