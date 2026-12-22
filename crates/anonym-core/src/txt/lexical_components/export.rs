//! CP4 desktop-independent export preparation. Final writing and inverse
//! verification remain in TxtSession::rewrite and the ordinary guards.
use super::{
    ByteSpan, DetectionReport, LexicalApproval, LexicalKey, LexicalKind, TxtError, decode,
    intersects, qualify, with_approvals,
};
use crate::txt::{Category, Confidence, Detection, DetectionSource, ReviewDecision, TxtSession};
use std::collections::BTreeMap;

#[derive(Clone)]
pub(in crate::txt) enum ExportStaging {
    Unprepared([u8; 32]),
    Ready {
        slots: BTreeMap<ByteSpan, LexicalKey>,
        state: [u8; 32],
    },
    #[cfg(feature = "nominal-dictionary")]
    Nominal {
        plan: std::sync::Arc<crate::txt::nominal_dictionary::NominalStaging>,
        state: [u8; 32],
    },
}

/// Bind the actual report payload to the detection or final guard step.
/// Rust callers can edit public entity vectors; an edited report must not
/// inherit an earlier review or export authorization.
pub(in crate::txt) fn seal(report: &DetectionReport) -> Result<[u8; 32], TxtError> {
    use sha2::{Digest, Sha256};
    let mut sha = Sha256::new();
    sha.update(report.source_digest);
    sha.update(report.dictionary_digest.unwrap_or_default());
    sha.update([u8::from(report.review_prepared)]);
    serde_json::to_writer(
        &mut sha,
        &(
            &report.entities,
            &report.identifier_reviews,
            &report.export_guard,
            &report.homonym_reviews,
            report.identity_claims.iter().collect::<Vec<_>>(),
            report.nemo_product_observations(),
        ),
    )
    .map_err(|_| TxtError::Integrity)?;
    for item in report.entities.iter().chain(&report.identifier_reviews) {
        serde_json::to_writer(&mut sha, &item.identity).map_err(|_| TxtError::Integrity)?;
    }
    if !report.keepable_remainders.is_empty() {
        serde_json::to_writer(&mut sha, &report.keepable_remainders).map_err(|_| TxtError::Integrity)?;
    }
    for (span, choice) in &report.review_choices {
        let (owner, form) = choice.owner_and_form();
        serde_json::to_writer(&mut sha, &(span, owner, form)).map_err(|_| TxtError::Integrity)?;
    }
    Ok(sha.finalize().into())
}

fn explain(whole: ByteSpan, evidence: &[(ByteSpan, bool)]) -> bool {
    let mut cursor = whole.start;
    for &(span, safe) in evidence {
        if span.end <= cursor {
            continue;
        }
        if span.start > cursor || !safe {
            return false;
        }
        cursor = cursor.max(span.end);
        if cursor >= whole.end {
            return true;
        }
    }
    false
}

pub(in crate::txt) fn standard_unprepared(report: &DetectionReport) -> DetectionReport {
    let mut staged = report.clone();
    staged.entities.retain(|d| d.category() != Category::Person);
    staged
        .identifier_reviews
        .retain(|d| d.category() != Category::Person);
    staged.homonym_reviews.clear();
    staged
        .identity_claims
        .retain(|span, _| staged.identifier_reviews.iter().any(|r| r.span() == *span));
    staged
}

/// Inspect the exact standard review that prepare_export will use alongside
/// the lexical scopes. This only displays those obligations; nothing is
/// approved or removed from the original authenticated report.
pub fn inspect_standard_review(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
) -> Result<(DetectionReport, crate::txt::ReviewPlan), TxtError> {
    session.check_inspection(report)?;
    if !matches!(report.lexical_staging,Some(ExportStaging::Unprepared(state)) if state==seal(report)?)
    {
        return Err(TxtError::StaleReport);
    }
    let mut standard = standard_unprepared(report);
    let review = session.prepare_review(input, &mut standard)?;
    Ok((standard, review))
}

/// Rebuild the plan from sealed evidence and explicit confirmations. A
/// complete range of the old report needs an explanation, not merely an
/// overlapping new pseudonym. The standard non-nominal decisions are
/// applied to the unchanged corresponding rows.
pub fn prepare_export(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    approvals: &[LexicalApproval],
    other: &[ReviewDecision],
) -> Result<DetectionReport, TxtError> {
    prepare_export_with_protections(session, input, report, approvals, &[], other)
}

pub fn prepare_export_with_protections(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    approvals: &[LexicalApproval],
    protections: &[super::LexicalProtection],
    other: &[ReviewDecision],
) -> Result<DetectionReport, TxtError> {
    session.check_inspection(report)?;
    if !matches!(report.lexical_staging, Some(ExportStaging::Unprepared(state)) if state == seal(report)?)
    {
        return Err(TxtError::StaleReport);
    }
    let (text, _) = decode(input)?;
    let q = qualify(input, report)?;
    let plan = with_approvals(input, report, approvals)?;
    let neutral = super::plan::validate_protections(input, report, protections, approvals, &plan)?;
    if plan.residual.iter().any(|row| !neutral.contains(&row.span)) {
        return Err(TxtError::ReviewRequired);
    }
    let mut slots = BTreeMap::new();
    for row in plan.occurrences {
        if slots.insert(row.span, plan.keys[row.key].clone()).is_some() {
            return Err(TxtError::InvalidSpan);
        }
    }
    let mut staged = standard_unprepared(report);
    // Independently produced person protections are not discarded unless
    // the complete old span is explained by trusted nominal occurrences
    // and exact linguistic/layout pieces of the same source.
    let mut covered: Vec<_> = slots.keys().copied().map(|s| (s, true)).collect();
    covered.extend(
        q.segments
            .iter()
            .filter(|r| {
                matches!(
                    r.kind,
                    LexicalKind::CivilTitle
                        | LexicalKind::Generic
                        | LexicalKind::Layout
                        | LexicalKind::AlreadyCovered
                )
            })
            .map(|r| (r.span, true)),
    );
    covered.extend(
        plan.certified_generic
            .iter()
            .copied()
            .map(|span| (span, true)),
    );
    covered.extend(neutral.iter().copied().map(|span| (span, true)));
    covered.sort_by_key(|r| r.0);
    for row in report
        .entities
        .iter()
        .chain(&report.identifier_reviews)
        .filter(|x| x.category() == Category::Person)
    {
        if !explain(row.span(), &covered) {
            return Err(TxtError::ReviewRequired);
        }
    }
    // Keep originals for the standard guard. Nominal pending is not an
    // export guard override; the only authority is the verified lexical
    // partition. Every independent/non-nominal protection remains present.
    let mut source = staged.clone();
    source.entities.extend(
        report
            .entities
            .iter()
            .filter(|row| row.category() == Category::Person)
            .cloned(),
    );

    for &span in slots.keys() {
        if staged
            .entities
            .iter()
            .chain(&staged.identifier_reviews)
            .any(|r| intersects(r.span(), span))
        {
            return Err(TxtError::UnmaskedCritical);
        }
        let row = Detection {
            span,
            category: Category::Person,
            confidence: Confidence(1.0),
            source: DetectionSource::Nemo,
            identity: None,
        };
        source.entities.push(row);
        span.slice(text)?;
    }
    let normal_plan = session.prepare_review(input, &mut staged)?;
    staged.entities.extend(slots.keys().map(|&span| Detection {
        span,
        category: Category::Person,
        confidence: Confidence(1.0),
        source: DetectionSource::Nemo,
        identity: None,
    }));
    for &span in &neutral {
        if staged
            .entities
            .iter()
            .chain(&staged.identifier_reviews)
            .any(|r| intersects(r.span(), span))
        {
            return Err(TxtError::UnmaskedCritical);
        }
        let row = Detection::manual(span, Category::Person);
        staged.entities.push(row.clone());
        source.entities.push(row);
        staged
            .review_choices
            .insert(span, staged.mask_choice(span)?);
    }
    staged.entities.sort_by_key(Detection::span);
    source.entities.sort_by_key(Detection::span);
    #[cfg(feature = "lexical-review-cp4-v2")]
    staged.resolve_export_review_with_lexical_proofs(
        input,
        &normal_plan,
        other,
        &source,
        report,
    )?;
    #[cfg(not(feature = "lexical-review-cp4-v2"))]
    staged.resolve_export_review(input, &normal_plan, other, &source)?;
    // A temporal certificate is not an export-guard exemption. First run
    // every existing guard, then verify the source-bound certificate again and
    // fail closed if an independently required edit intersects its bytes.
    #[cfg(feature = "lexical-temporal-hybrid")]
    for proof in report.nemo_product_observations().iter().filter(|row| {
        row.disposition == crate::txt::NemoDisposition::PreservedHybridTemporal
    }) {
        let span = ByteSpan { start: proof.raw.start, end: proof.raw.end };
        if !crate::txt::nemo_adapter::hybrid_temporal_proof(text, span, &proof.raw.label)
            || staged.entities.iter().any(|d| intersects(span, d.span()))
        {
            return Err(TxtError::UnmaskedCritical);
        }
    }
    // No silent alterations/reset of the actual component allocation.
    if slots.keys().any(|span| {
        !staged
            .entities
            .iter()
            .any(|d| d.span() == *span && d.category() == Category::Person)
    }) {
        return Err(TxtError::Integrity);
    }
    staged.lexical_staging = Some(ExportStaging::Ready {
        slots,
        state: seal(&staged)?,
    });
    Ok(staged)
}
