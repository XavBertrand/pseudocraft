//! Model-free experiment path. This module is not part of the application
//! feature set. It never writes an export, guesses decisions, or applies a
//! historical decision from another scope.
use crate::{
    inference::{
        EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoOutput,
        NemoProductFailure, NemoProfile,
    },
    nemo_projection::{map_offsets, project, source_offsets},
    txt::{DetectionReport, OcrNirField, ReviewPlan, TxtError, TxtSession, decode},
};
use nemo_gliner2_qualification::native::{NativeResult, replay_without_llm};

pub use nemo_gliner2_qualification::{
    capture::{Capture, CpuCapture, capture_cpu},
    infer::{Entity, EntityMap},
    prepare::labels as effective_labels,
};

/// Use the same BOM/UTF-8 contract as the product, without touching line endings.
pub fn canonical_source(input: &[u8]) -> Result<&str, ReplayError> {
    decode(input)
        .map(|(source, _)| source)
        .map_err(|_| ReplayError::Source)
}

/// A technical failure is not an empty or successful review.
pub enum ProductPhase {
    Ready {
        report: Box<DetectionReport>,
        review: Box<ReviewPlan>,
    },
    MappingBlocked {
        reason: Option<NemoProductFailure>,
        completed: usize,
        total: usize,
    },
    ReviewBlocked,
}

pub struct Replay {
    /// Contains source-derived data. Keep in memory or a local encrypted store.
    pub native: NativeResult,
    pub product: ProductPhase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplayError {
    Source,
    Native,
    OffsetContract,
}

struct ReplayedModel {
    output: Option<NemoOutput>,
    failure: Option<(NemoProductFailure, usize, usize)>,
}

impl InferenceEngine for ReplayedModel {
    fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.output
            .take()
            .map(Some)
            .ok_or(InferenceError::IncompleteAnalysis)
    }

    fn report_nemo_product_failure(
        &mut self,
        reason: NemoProductFailure,
        completed: usize,
        total: usize,
    ) {
        self.failure = Some((reason, completed, total));
    }

    fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        // The replay cannot fall through to a legacy detector.
        Err(InferenceError::IncompleteAnalysis)
    }
}

/// Replay post-detector stages under the frozen rules, explicit profile and
/// caller-supplied dictionary revision. No human choices are applied.
pub fn replay(
    input: &[u8],
    neural: &EntityMap,
    session: &TxtSession,
    fields: &[OcrNirField],
    profile: NemoProfile,
) -> Result<Replay, ReplayError> {
    let (source, _) = decode(input).map_err(|_| ReplayError::Source)?;
    let native = replay_without_llm(source, neural).map_err(|_| ReplayError::Native)?;
    let offsets = source_offsets(source);
    let entities =
        map_offsets(source, &offsets, &native.final_entities).ok_or(ReplayError::OffsetContract)?;
    let mut model = ReplayedModel {
        output: Some(NemoOutput {
            profile,
            llm_enabled: false,
            entities,
            evidence: project(source, &offsets, &native.evidence, &native.final_entities),
        }),
        failure: None,
    };
    let product = match session.detect_ocr_nir(input, &mut model, fields) {
        Ok(mut report) => match session.prepare_review(input, &mut report) {
            Ok(review) => ProductPhase::Ready {
                report: Box::new(report),
                review: Box::new(review),
            },
            Err(_) => ProductPhase::ReviewBlocked,
        },
        Err(TxtError::Inference(InferenceError::IncompleteAnalysis)) => {
            let (reason, completed, total) = model.failure.map_or(
                (None, 0, native.final_entities.entities.len()),
                |(reason, index, total)| (Some(reason), index, total),
            );
            ProductPhase::MappingBlocked {
                reason,
                completed,
                total,
            }
        }
        Err(_) => ProductPhase::MappingBlocked {
            reason: None,
            completed: 0,
            total: native.final_entities.entities.len(),
        },
    };
    Ok(Replay { native, product })
}

// Only these nonmandatory deterministic patterns have a stable experimental
// identifier at this pinned revision. The application does not enable this
// feature. No experiment invokes the final guard or an export.
const OPTIONAL_REGEX: [(usize, &str, crate::txt::Category); 5] = [
    (2, "siret_labelled", crate::txt::Category::Siret),
    (3, "siren_or_rcs_labelled", crate::txt::Category::Siren),
    (5, "case_id_labelled", crate::txt::Category::CaseId),
    (12, "address_domicile", crate::txt::Category::Address),
    (13, "address_number_postcode", crate::txt::Category::Address),
];
thread_local! {
    static SHADOW_SKIP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static SHADOW_HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn skips_optional_regex(index: usize, category: crate::txt::Category) -> bool {
    !category.requires_masking()
        && OPTIONAL_REGEX
            .iter()
            .any(|(i, _, c)| *i == index && *c == category)
        && SHADOW_SKIP.with(|s| s.get() == Some(index))
}
pub(crate) fn record_skipped_optional_regex() {
    SHADOW_HITS.with(|s| s.set(s.get().saturating_add(1)));
}
fn without_optional_rule<T>(index: usize, run: impl FnOnce() -> T) -> (T, usize) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            SHADOW_SKIP.with(|s| s.set(None));
            SHADOW_HITS.with(|s| s.set(0));
        }
    }
    SHADOW_SKIP.with(|s| assert!(s.replace(Some(index)).is_none()));
    let _reset = Reset;
    let result = run();
    (result, SHADOW_HITS.with(std::cell::Cell::get))
}

/// Local research only. Returns a private trace, never a document or an export.
/// The historical detector, masks and guards are not configured by this mode.
pub fn calibration_record(
    input: &[u8],
    capture: &Capture<'_>,
    thresholds: &std::collections::BTreeMap<String, f32>,
) -> Result<serde_json::Value, ReplayError> {
    use serde_json::json;
    let start = std::time::Instant::now();
    if thresholds.values().any(|t| !(0.05..=0.95).contains(t)) {
        return Err(ReplayError::Native);
    }
    let source = canonical_source(input)?;
    let frozen = capture.replay(source).map_err(|_| ReplayError::Native)?;
    let defaults = std::collections::BTreeMap::new();
    let gated = capture
        .replay_configured(source, 0.05, &defaults, true)
        .map_err(|_| ReplayError::Native)?;
    let ungated = capture
        .replay_configured(source, 0.05, &defaults, false)
        .map_err(|_| ReplayError::Native)?;
    let (windows, count_gate_zero_windows) = capture
        .count_gate_summary()
        .map_err(|_| ReplayError::Native)?;
    let invalid_geometry = capture
        .grounding_diagnostic(source)
        .map_err(|_| ReplayError::Native)?;
    let projection = |result: Replay| -> Result<serde_json::Value, ReplayError> {
        let product = match result.product {
            ProductPhase::Ready { report, review } => {
                if review.proposed.len() != report.entities.len()
                    || review.pending.len() != report.identifier_reviews().len()
                {
                    return Err(ReplayError::OffsetContract);
                }
                let pending = report
                    .identifier_reviews()
                    .iter()
                    .zip(&review.pending)
                    .map(|(r, p)| {
                        json!({
                            "span": r.span(), "category": r.category(), "source": r.source(),
                            "reason": p.reason, "identity_options": p.candidates.len(),
                        })
                    })
                    .collect::<Vec<_>>();
                let groups = report.entities.iter().zip(&review.proposed).map(|(r,p)| json!({
                    "span": r.span(), "category": r.category(), "group": p.group, "source": r.source(),
                })).collect::<Vec<_>>();
                let mapping = report.nemo_product_observations().iter().map(|p|json!({
                    "start":p.raw.start,"end":p.raw.end,"native_label":p.raw.label,
                    "category":p.mapped_category, "disposition":format!("{:?}",p.disposition),
                })).collect::<Vec<_>>();
                let rules = report.observations().iter().filter(|o| {
                    o.origin == crate::txt::observations::ObservationOrigin::Rule
                }).map(|o|json!({
                    "span":o.span, "category":o.category, "evaluated":o.evaluated,
                    "state":format!("{:?}",o.admission), "arbitration":format!("{:?}",o.arbitration),
                })).collect::<Vec<_>>();
                json!({"status":"review_ready", "automatic":groups, "pending":pending,
                    "mapping":mapping, "rule_observations":rules})
            }
            ProductPhase::MappingBlocked {
                reason,
                completed,
                total,
            } => {
                json!({"status":"mapping_blocked","reason":reason,"completed":completed,"total":total})
            }
            ProductPhase::ReviewBlocked => json!({"status":"review_blocked"}),
        };
        Ok(
            json!({"nemo":result.native.evidence,"final_entities":result.native.final_entities.entities,
            "product":product,"human_decisions":"not_loaded","historical_identities":"not_loaded",
            "export":"not_attempted"}),
        )
    };
    let session = TxtSession::with_seed([42; 32]);
    let reference = projection(replay(input, &frozen, &session, &[], NemoProfile::LegalFr)?)?;
    let mut counterfactuals = std::collections::BTreeMap::new();
    for (index, id, category) in OPTIONAL_REGEX {
        if category.requires_masking() {
            return Err(ReplayError::Native);
        }
        let (shadow, hits) = without_optional_rule(index, || {
            replay(input, &frozen, &session, &[], NemoProfile::LegalFr)
        });
        if hits != 0 {
            let comparison = projection(shadow?)?;
            // Native evidence is replayed identically; only the product rule
            // candidate was omitted. A technical block remains a block.
            if comparison["nemo"] != reference["nemo"]
                || comparison["final_entities"] != reference["final_entities"]
            {
                return Err(ReplayError::Native);
            }
            counterfactuals.insert(
                id,
                json!({"matched_and_removed":hits,"product":comparison["product"]}),
            );
        }
    }
    let configured = if thresholds.is_empty() {
        None
    } else {
        let candidates = capture
            .replay_configured(source, 0.30, thresholds, true)
            .map_err(|_| ReplayError::Native)?;
        Some(projection(replay(
            input,
            &candidates,
            &session,
            &[],
            NemoProfile::LegalFr,
        )?)?)
    };
    let frozen = serde_json::to_value(frozen.values().collect::<Vec<_>>())
        .map_err(|_| ReplayError::Native)?;
    let threshold_at_reference = serde_json::to_value(
        gated
            .values()
            .filter(|e| e.score >= 0.30)
            .collect::<Vec<_>>(),
    )
    .map_err(|_| ReplayError::Native)?;
    if frozen != threshold_at_reference {
        return Err(ReplayError::Native);
    }
    Ok(json!({
        "version":1,"private":true,"windows":windows,"count_gate_zero_windows":count_gate_zero_windows,
        "grounding_invalid_positions":{"ungated":invalid_geometry.0,"gated":invalid_geometry.1},
        "score_floor":0.05,"gated":gated.values().collect::<Vec<_>>(),
        "ungated":ungated.values().collect::<Vec<_>>(),"baseline_neural":frozen,
        "baseline":reference,"configured_shadow":configured,
        "optional_rule_shadows":counterfactuals,
        "timing_ms":{"replay_total":start.elapsed().as_millis()},
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::txt::Category;

    #[test]
    fn optional_shadow_is_scoped_and_keeps_mandatory_email() {
        let input = "Référence dossier : J-2026-AA. Contact : preuve@example.test.";
        let session = TxtSession::with_seed([42; 32]);
        let run = || {
            replay(
                input.as_bytes(),
                &EntityMap::new(),
                &session,
                &[],
                NemoProfile::LegalFr,
            )
            .unwrap()
        };
        let summary = |result: Replay| {
            let ProductPhase::Ready { report, .. } = result.product else {
                panic!("no review")
            };
            report
                .entities
                .iter()
                .map(|d| d.category())
                .collect::<Vec<_>>()
        };
        let baseline = summary(run());
        assert!(baseline.contains(&Category::CaseId));
        assert!(baseline.contains(&Category::Email));
        let (shadow, hits) = without_optional_rule(5, run);
        let shadow = summary(shadow);
        assert!(hits > 0);
        assert!(!shadow.contains(&Category::CaseId));
        assert!(shadow.contains(&Category::Email));
        assert!(!skips_optional_regex(5, Category::CaseId));
        assert!(!skips_optional_regex(0, Category::Email));
        assert_eq!(baseline, summary(run()));
    }

    #[test]
    fn replay_keeps_review_obligations_p1_and_independent_masks_without_human_choices() {
        let input = "\u{feff}Élodie Martin écrit à preuve@example.test.\r\n";
        let value = "Élodie";
        let entity = Entity {
            char: [0, value.chars().count()],
            utf8: [0, value.len()],
            label: "first_name".into(),
            score: 0.81,
        };
        let seed = EntityMap::from([((entity.char, entity.label.clone()), entity)]);
        let mut session = TxtSession::with_seed([42; 32]);
        let run = replay(input.as_bytes(), &seed, &session, &[], NemoProfile::LegalFr).unwrap();
        assert_eq!(run.native.validation_calls, 0);
        assert_eq!(run.native.augmentation_calls, 0);
        assert!(!run.native.evidence["llm_enabled"].as_bool().unwrap());
        let ProductPhase::Ready { report, review } = run.product else {
            panic!("expected a reviewable replay");
        };
        assert_eq!(report.nemo_llm_enabled(), Some(false));
        assert!(
            report
                .entities
                .iter()
                .any(|e| e.category() == Category::Email)
        );
        assert!(
            report
                .identifier_reviews()
                .iter()
                .any(|e| e.category() == Category::Person)
        );
        assert!(!review.pending.is_empty());
        assert_eq!(report.nemo_product_observations()[0].raw.start, 0);
        assert!(session.rewrite(input.as_bytes(), *report).is_err());
    }
}

/// A verified synthetic annotation, available to qualification only after replay.
#[derive(serde::Deserialize)]
pub struct OracleSpan {
    start: usize,
    end: usize,
    status: OracleStatus,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum OracleStatus {
    Sensitive,
    Preserve,
    Indeterminate,
}

fn synthetic_review(
    input: &[u8],
    report: &mut DetectionReport,
    plan: &ReviewPlan,
    truth: &[OracleSpan],
) -> Result<bool, TxtError> {
    use crate::txt::ReviewDecision;
    let decisions: Option<Vec<_>> = report
        .identifier_reviews()
        .iter()
        .map(|item| {
            let span = item.span();
            let mut overlaps = truth
                .iter()
                .filter(|row| row.start < span.end && span.start < row.end);
            let hit = overlaps.next()?;
            if overlaps.next().is_some() || hit.start > span.start || span.end > hit.end {
                return None;
            }
            match hit.status {
                OracleStatus::Sensitive => Some(ReviewDecision::Automatic),
                OracleStatus::Preserve => Some(ReviewDecision::Keep),
                OracleStatus::Indeterminate => None,
            }
        })
        .collect();
    let Some(decisions) = decisions else {
        return Ok(false);
    };
    let original = report.clone();
    report.resolve_export_review(input, plan, &decisions, &original)?;
    Ok(true)
}

/// Single fixed S2 candidate or pinned S0 comparator. Returns private,
/// occurrence-level metrics inputs; the caller owns aggregation.
pub fn candidate_evaluation(
    input: &[u8],
    capture: &Capture<'_>,
    candidate: bool,
    diagnose: bool,
    oracle: impl FnOnce() -> Result<Option<Vec<OracleSpan>>, ReplayError>,
) -> Result<serde_json::Value, ReplayError> {
    use crate::txt::experimental_s2;
    use serde_json::json;
    let start = std::time::Instant::now();
    let source = canonical_source(input)?;
    let (detected, reconciled) = if candidate {
        let evidence = capture
            .replay_configured(
                source,
                0.30,
                &experimental_s2::review_evidence_thresholds(),
                true,
            )
            .map_err(|_| ReplayError::Native)?;
        let detected = experimental_s2::admitted(&evidence);
        let names = experimental_s2::with_review_evidence(source, &detected, &evidence)
            .map_err(|_| ReplayError::OffsetContract)?;
        (detected, Some(names))
    } else {
        (
            capture.replay(source).map_err(|_| ReplayError::Native)?,
            None,
        )
    };
    let neural = reconciled.as_ref().unwrap_or(&detected);
    let mut session = TxtSession::with_seed([42; 32]);
    let result = replay(input, neural, &session, &[], NemoProfile::LegalFr)?;
    let replay_us = start.elapsed().as_micros();
    let rules = &result.native.evidence["_regex_detection_results"];
    let rule_trace = &result.native.evidence["_regex_validation_trace"];
    let outcome = match result.product {
        ProductPhase::Ready { mut report, review } => {
            if review.proposed.len() != report.entities.len()
                || review.pending.len() != report.identifier_reviews().len()
            {
                return Err(ReplayError::OffsetContract);
            }
            let automatic: Vec<_> = report.entities.iter().zip(&review.proposed).map(|(r,p)| {
                json!({"span":r.span(),"category":r.category(),"group":p.group,"source":r.source()})
            }).collect();
            let pending: Vec<_> = report
                .identifier_reviews()
                .iter()
                .zip(&review.pending)
                .map(|(r, p)| json!({"span":r.span(),"category":r.category(),"reason":p.reason}))
                .collect();
            // The private run uses no decisions. The synthetic oracle resolves
            // only explicitly annotated spans; mixed or unknown cases wait.
            let permission = if review.pending.is_empty() {
                Ok(true)
            } else if let Some(truth) = oracle()? {
                synthetic_review(input, &mut report, &review, &truth)
            } else {
                Ok(false)
            };
            let (rewrite, replacements, inverse) = match permission {
                Ok(true) => match session.rewrite(input, *report) {
                    Ok(processed) => {
                        let masked = canonical_source(&processed.bytes)?;
                        let restored = processed.restore(masked);
                        let changed: Vec<_> = processed
                            .replacement_spans()
                            .iter()
                            .filter(|row| {
                                source.get(row.source.start..row.source.end)
                                    != masked.get(row.output.start..row.output.end)
                            })
                            .collect();
                        (
                            "completed",
                            json!(changed),
                            Some(restored.plain_text == source),
                        )
                    }
                    Err(_) => ("blocked", serde_json::Value::Null, None),
                },
                Ok(false) => ("review_required", serde_json::Value::Null, None),
                Err(_) => ("guard_blocked", serde_json::Value::Null, None),
            };
            json!({"status":"review_ready","automatic":automatic,"pending":pending,
                "rewrite":rewrite,"replacements":replacements,"inverse_exact":inverse})
        }
        ProductPhase::MappingBlocked { .. } => json!({"status":"mapping_blocked"}),
        ProductPhase::ReviewBlocked => json!({"status":"review_blocked"}),
    };
    let trace = if diagnose {
        let defaults = std::collections::BTreeMap::new();
        let floor = |gated| {
            capture
                .replay_configured(source, 0.05, &defaults, gated)
                .map_err(|_| ReplayError::Native)
        };
        json!({
            "ungated_floor":floor(false)?.into_values().collect::<Vec<_>>(),
            "gated_floor":floor(true)?.into_values().collect::<Vec<_>>(),
            "threshold":detected.values().collect::<Vec<_>>(),
            "name_policy":neural.values().collect::<Vec<_>>(),
            "native_seed":result.native.evidence["_seed_detection_result"]["observations"],
            "native_admitted":result.native.evidence["_admitted_candidates"]["candidates"],
            "native_reconciled":result.native.evidence["_reconciled_candidates"]["candidates"],
            "native_final":result.native.final_entities.entities,
        })
    } else {
        serde_json::Value::Null
    };
    Ok(
        json!({"product":outcome,"replay_us":replay_us,"rules":rules,"rule_trace":rule_trace,"diagnostic":trace}),
    )
}
