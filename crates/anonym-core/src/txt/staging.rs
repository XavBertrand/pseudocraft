//! What a detection still owes before export, sealed with the report it is for.
#[cfg(feature = "lexical-components-v1")]
use super::lexical_components::LexicalKey;
#[cfg(feature = "lexical-components-v1")]
use super::ByteSpan;
use super::{Category, DetectionReport, TxtError};
#[cfg(feature = "lexical-components-v1")]
use std::collections::BTreeMap;

#[derive(Clone)]
pub(in crate::txt) enum ExportStaging {
    Unprepared([u8; 32]),
    #[cfg(feature = "lexical-components-v1")]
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

/// The report without its person rows, which another plan decides.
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
