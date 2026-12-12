// Adapted from NVIDIA-NeMo/Anonymizer at 9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9.
// SPDX-FileCopyrightText: Copyright (c) 2025-2026 NVIDIA CORPORATION & AFFILIATES.
// SPDX-License-Identifier: Apache-2.0

//! NeMo detection reconciliation and legacy final-entity projection.
//! Source positions count Unicode scalar values, not UTF-8 bytes.
use serde::{Deserialize, Serialize};
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, N6Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct N6Error(&'static str);

impl std::fmt::Display for N6Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for N6Error {}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceTextRef {
    pub record_id: String,
    pub field_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservationRef {
    pub detection_result_id: String,
    pub observation_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionRoute {
    LlmValidation,
    DirectAcceptance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub detection_result_id: String,
    pub observation_id: String,
    pub source_text_ref: SourceTextRef,
    pub value: String,
    pub label: String,
    pub start_position: usize,
    pub end_position: usize,
    pub source_kind: String,
    pub source_instance: String,
    pub admission_route: AdmissionRoute,
    pub native_score: Option<f64>,
}

impl Observation {
    pub fn observation_ref(&self) -> ObservationRef {
        ObservationRef {
            detection_result_id: self.detection_result_id.clone(),
            observation_id: self.observation_id.clone(),
        }
    }

    fn validate(&self) -> Result<()> {
        validate_span(&self.value, self.start_position, self.end_position)?;
        validate_names([
            self.detection_result_id.as_str(),
            self.observation_id.as_str(),
            self.source_text_ref.record_id.as_str(),
            self.source_text_ref.field_id.as_str(),
            self.label.as_str(),
            self.source_kind.as_str(),
            self.source_instance.as_str(),
        ])?;
        if self.native_score.is_some_and(|score| !score.is_finite()) {
            return Err(N6Error("native score must be finite"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionStatus {
    Accepted,
    Rejected,
    FallbackProtected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionReason {
    ValidatorKeep,
    ValidatorReclass,
    ValidatorDrop,
    MissingDecisionFallback,
    LlmDisabledReview,
    UnusableReclassFallback,
    DirectAcceptance,
    AugmenterOutput,
    IneligibleLabel,
    MissingRegexEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmissionResult {
    pub observation_ref: ObservationRef,
    pub route: AdmissionRoute,
    pub status: AdmissionStatus,
    pub effective_label: Option<String>,
    pub reason: AdmissionReason,
}

impl AdmissionResult {
    fn validate(&self) -> Result<()> {
        use AdmissionReason::*;
        let (expected, route) = match self.reason {
            ValidatorKeep | ValidatorReclass => (
                AdmissionStatus::Accepted,
                Some(AdmissionRoute::LlmValidation),
            ),
            DirectAcceptance | AugmenterOutput => (
                AdmissionStatus::Accepted,
                Some(AdmissionRoute::DirectAcceptance),
            ),
            ValidatorDrop => (
                AdmissionStatus::Rejected,
                Some(AdmissionRoute::LlmValidation),
            ),
            IneligibleLabel | MissingRegexEvidence => (AdmissionStatus::Rejected, None),
            MissingDecisionFallback | UnusableReclassFallback | LlmDisabledReview => (
                AdmissionStatus::FallbackProtected,
                Some(AdmissionRoute::LlmValidation),
            ),
        };
        if self.status != expected || route.is_some_and(|r| r != self.route) {
            return Err(N6Error("admission reason does not match status or route"));
        }
        match self.status {
            AdmissionStatus::Rejected if self.effective_label.is_none() => Ok(()),
            AdmissionStatus::Accepted | AdmissionStatus::FallbackProtected
                if self
                    .effective_label
                    .as_ref()
                    .is_some_and(|label| !label.is_empty()) =>
            {
                Ok(())
            }
            _ => Err(N6Error("unexpected effective label for admission status")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedOrigin {
    pub observation_ref: ObservationRef,
    pub source_kind: String,
    pub source_instance: String,
    pub route: AdmissionRoute,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeScore {
    pub observation_ref: ObservationRef,
    pub source_kind: String,
    pub source_instance: String,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmittedCandidate {
    pub source_text_ref: SourceTextRef,
    pub value: String,
    pub label: String,
    pub start_position: usize,
    pub end_position: usize,
    pub lineage: Vec<ObservationRef>,
    #[serde(default)]
    pub accepted_origins: Vec<AcceptedOrigin>,
    #[serde(default)]
    pub native_scores: Vec<NativeScore>,
    pub has_fallback_protection: bool,
}

impl AdmittedCandidate {
    fn explicit(&self) -> bool {
        !self.accepted_origins.is_empty()
    }

    fn validate(&self) -> Result<()> {
        validate_span(&self.value, self.start_position, self.end_position)?;
        validate_names([
            self.label.as_str(),
            self.source_text_ref.record_id.as_str(),
            self.source_text_ref.field_id.as_str(),
        ])?;
        if self.lineage.is_empty() || !(self.explicit() || self.has_fallback_protection) {
            return Err(N6Error(
                "candidate requires lineage and an admitted protection state",
            ));
        }
        for reference in &self.lineage {
            validate_names([
                reference.detection_result_id.as_str(),
                reference.observation_id.as_str(),
            ])?;
        }
        for origin in &self.accepted_origins {
            validate_names([origin.source_kind.as_str(), origin.source_instance.as_str()])?;
            if !self.lineage.contains(&origin.observation_ref) {
                return Err(N6Error("accepted origins must reference candidate lineage"));
            }
        }
        for score in &self.native_scores {
            validate_names([score.source_kind.as_str(), score.source_instance.as_str()])?;
            if !score.score.is_finite() {
                return Err(N6Error("native score must be finite"));
            }
            if !self
                .accepted_origins
                .iter()
                .any(|origin| origin.observation_ref == score.observation_ref)
            {
                return Err(N6Error("native scores must reference accepted origins"));
            }
        }
        Ok(())
    }
}

fn validate_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<()> {
    if names.into_iter().any(str::is_empty) {
        return Err(N6Error("empty identifier or label"));
    }
    Ok(())
}

fn validate_span(value: &str, start: usize, end: usize) -> Result<()> {
    if start >= end || value.chars().count() != end - start {
        return Err(N6Error("value length must match non-empty source bounds"));
    }
    Ok(())
}

/// Materialize per canonical record. Matches the upstream candidate boundary:
/// rejected observations are not checked against the exact source substring
/// and retained fallback origins supply lineage but no provenance or score.
pub fn materialize_admitted_candidates(
    canonical_text: &str,
    observations: &[Observation],
    admissions: &[AdmissionResult],
) -> Result<Vec<AdmittedCandidate>> {
    let offsets: Vec<_> = canonical_text
        .char_indices()
        .map(|(i, _)| i)
        .chain([canonical_text.len()])
        .collect();
    let mut by_ref = BTreeMap::new();
    for admission in admissions {
        admission.validate()?;
        if by_ref
            .insert(&admission.observation_ref, admission)
            .is_some()
        {
            return Err(N6Error("duplicate admission reference"));
        }
    }
    let source = observations.first().map(|o| &o.source_text_ref);
    let mut seen = BTreeSet::new();
    let mut components = BTreeMap::new();
    let mut candidates = Vec::new();
    for o in observations {
        o.validate()?;
        if source != Some(&o.source_text_ref) || o.end_position >= offsets.len() {
            return Err(N6Error(
                "observation falls outside its canonical source view",
            ));
        }
        let component = (&o.source_kind, &o.source_instance);
        if components
            .insert(&o.detection_result_id, component)
            .is_some_and(|prior| prior != component)
        {
            return Err(N6Error("observation belongs to another component"));
        }
        let reference = o.observation_ref();
        if !seen.insert(reference.clone()) {
            return Err(N6Error("duplicate observation reference"));
        }
        let admission = by_ref
            .get(&reference)
            .ok_or(N6Error("admission results must cover every observation"))?;
        if admission.route != o.admission_route {
            return Err(N6Error("admission route does not match its observation"));
        }
        if admission.status == AdmissionStatus::Rejected {
            continue;
        }
        if canonical_text[offsets[o.start_position]..offsets[o.end_position]] != o.value {
            return Err(N6Error(
                "observation value does not match canonical source offsets",
            ));
        }
        let label =
            normalize_candidate_label(admission.effective_label.as_deref().unwrap_or_default());
        if label.is_empty() {
            return Err(N6Error(
                "retained admission result has no usable effective label",
            ));
        }
        let explicit = admission.status == AdmissionStatus::Accepted;
        let mut accepted_origins = Vec::new();
        let mut native_scores = Vec::new();
        if explicit {
            accepted_origins.push(AcceptedOrigin {
                observation_ref: reference.clone(),
                source_kind: o.source_kind.clone(),
                source_instance: o.source_instance.clone(),
                route: o.admission_route,
            });
            if let Some(score) = o.native_score {
                native_scores.push(NativeScore {
                    observation_ref: reference.clone(),
                    source_kind: o.source_kind.clone(),
                    source_instance: o.source_instance.clone(),
                    score,
                });
            }
        }
        candidates.push(AdmittedCandidate {
            source_text_ref: o.source_text_ref.clone(),
            value: o.value.clone(),
            label,
            start_position: o.start_position,
            end_position: o.end_position,
            lineage: vec![reference],
            accepted_origins,
            native_scores,
            has_fallback_protection: admission.status == AdmissionStatus::FallbackProtected,
        });
    }
    if seen.len() != by_ref.len() {
        return Err(N6Error("admission results contain unknown observations"));
    }
    Ok(candidates)
}

fn source_priority(source: &str) -> usize {
    match source {
        "regex_user" => 0,
        "regex_builtin" => 1,
        "initial_detector" => 2,
        "augmenter" => 3,
        _ => 4,
    }
}

fn origin_key(origin: &AcceptedOrigin) -> (usize, &str, &str, &ObservationRef) {
    (
        source_priority(&origin.source_kind),
        &origin.source_kind,
        &origin.source_instance,
        &origin.observation_ref,
    )
}

fn score_key(score: &NativeScore) -> (&str, &str, &ObservationRef, f64) {
    (
        &score.source_kind,
        &score.source_instance,
        &score.observation_ref,
        -score.score,
    )
}

fn publish_cmp(left: &AdmittedCandidate, right: &AdmittedCandidate) -> Ordering {
    (
        &left.source_text_ref,
        left.start_position,
        left.end_position,
    )
        .cmp(&(
            &right.source_text_ref,
            right.start_position,
            right.end_position,
        ))
        .then_with(|| {
            normalize_candidate_label(&left.label).cmp(&normalize_candidate_label(&right.label))
        })
        .then_with(|| left.lineage.cmp(&right.lineage))
}

pub fn coalesce_exact_candidates(
    candidates: Vec<AdmittedCandidate>,
) -> Result<Vec<AdmittedCandidate>> {
    let mut grouped = BTreeMap::<_, AdmittedCandidate>::new();
    for mut c in candidates {
        c.validate()?;
        c.label = normalize_candidate_label(&c.label);
        if c.label.is_empty() {
            return Err(N6Error(
                "candidate label must not be empty after normalization",
            ));
        }
        let key = (
            c.source_text_ref.clone(),
            c.label.clone(),
            c.start_position,
            c.end_position,
        );
        match grouped.entry(key) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(c);
            }
            std::collections::btree_map::Entry::Occupied(slot) => {
                let prior = slot.into_mut();
                if prior.value != c.value {
                    return Err(N6Error(
                        "exact candidate identities disagree on source value",
                    ));
                }
                prior.lineage.append(&mut c.lineage);
                prior.accepted_origins.append(&mut c.accepted_origins);
                prior.native_scores.append(&mut c.native_scores);
                prior.has_fallback_protection |= c.has_fallback_protection;
            }
        }
    }
    let mut result: Vec<_> = grouped.into_values().collect();
    for c in &mut result {
        c.lineage.sort();
        c.lineage.dedup();
        c.accepted_origins
            .sort_by(|a, b| origin_key(a).cmp(&origin_key(b)));
        // Upstream deduplicates whole values through a set. Grouped keys can
        // tie on route only for an externally inconsistent observation ref.
        let mut unique = Vec::new();
        for origin in c.accepted_origins.drain(..) {
            if !unique.contains(&origin) {
                unique.push(origin);
            }
        }
        c.accepted_origins = unique;
        c.native_scores.sort_by(|a, b| {
            score_key(a)
                .partial_cmp(&score_key(b))
                .expect("validated finite scores")
        });
        c.native_scores.dedup();
    }
    result.sort_by(publish_cmp);
    Ok(result)
}

pub fn representative_source(candidate: &AdmittedCandidate) -> &str {
    candidate
        .accepted_origins
        .iter()
        .min_by(|a, b| origin_key(a).cmp(&origin_key(b)))
        .map_or("fallback", |origin| &origin.source_kind)
}

fn effective_priority(c: &AdmittedCandidate) -> usize {
    c.accepted_origins
        .iter()
        .map(|origin| source_priority(&origin.source_kind))
        .min()
        .unwrap_or(4)
}

fn calibration_domain(c: &AdmittedCandidate) -> Option<(&str, &str)> {
    let rank = effective_priority(c);
    let mut origins = c
        .accepted_origins
        .iter()
        .filter(|o| source_priority(&o.source_kind) == rank);
    let first = origins.next()?;
    let domain = (first.source_kind.as_str(), first.source_instance.as_str());
    origins
        .all(|o| (o.source_kind.as_str(), o.source_instance.as_str()) == domain)
        .then_some(domain)
}

fn rank_identical_geometry(mut items: Vec<AdmittedCandidate>) -> Vec<AdmittedCandidate> {
    let mut domains = BTreeMap::new();
    for item in &items {
        let domain = calibration_domain(item);
        domains
            .entry((item.explicit(), effective_priority(item)))
            .and_modify(|previous| {
                if *previous != domain {
                    *previous = None;
                }
            })
            .or_insert(domain);
    }
    let mut ranks: Vec<_> = items
        .iter()
        .map(|c| {
            let priority = effective_priority(c);
            let score_rank = domains[&(c.explicit(), priority)]
                .and_then(|(kind, instance)| {
                    c.native_scores
                        .iter()
                        .filter(|score| {
                            score.source_kind == kind && score.source_instance == instance
                        })
                        .map(|score| score.score)
                        .reduce(|a, b| if b > a { b } else { a })
                        .map(|score| -score)
                })
                .unwrap_or(0.0);
            (
                !c.explicit(),
                priority,
                score_rank,
                normalize_candidate_label(&c.label),
            )
        })
        .collect();
    // Own the sort keys to avoid borrowing candidates across the move.
    let mut ranked: Vec<_> = items.drain(..).zip(ranks.drain(..)).collect();
    ranked.sort_by(|(a, ka), (b, kb)| {
        (ka.0, ka.1)
            .cmp(&(kb.0, kb.1))
            .then_with(|| ka.2.partial_cmp(&kb.2).expect("validated finite scores"))
            .then_with(|| ka.3.cmp(&kb.3))
            .then_with(|| a.lineage.cmp(&b.lineage))
    });
    ranked.into_iter().map(|(c, _)| c).collect()
}

pub fn reconcile_candidates(candidates: Vec<AdmittedCandidate>) -> Result<Vec<AdmittedCandidate>> {
    type Geometry = (Reverse<usize>, usize, usize);
    let mut grouped = BTreeMap::<SourceTextRef, BTreeMap<Geometry, Vec<AdmittedCandidate>>>::new();
    for c in candidates {
        c.validate()?;
        let key = (
            Reverse(c.end_position - c.start_position),
            c.start_position,
            c.end_position,
        );
        grouped
            .entry(c.source_text_ref.clone())
            .or_default()
            .entry(key)
            .or_default()
            .push(c);
    }
    let mut result = Vec::new();
    for by_geometry in grouped.into_values() {
        let mut accepted: Vec<AdmittedCandidate> = Vec::new();
        for alternatives in by_geometry.into_values() {
            for c in rank_identical_geometry(alternatives) {
                let index = accepted.partition_point(|old| old.start_position < c.start_position);
                if index > 0 && accepted[index - 1].end_position > c.start_position {
                    continue;
                }
                if index < accepted.len() && accepted[index].start_position < c.end_position {
                    continue;
                }
                accepted.insert(index, c);
            }
        }
        result.extend(accepted);
    }
    result.sort_by(publish_cmp);
    Ok(result)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalEntity {
    pub id: String,
    pub value: String,
    pub label: String,
    pub start_position: usize,
    pub end_position: usize,
    pub score: f64,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalEntities {
    pub entities: Vec<FinalEntity>,
}

pub fn publish_final_entities(
    candidates: &[AdmittedCandidate],
    allowed: Option<&[String]>,
    excluded: &[String],
) -> FinalEntities {
    let normalized_set = |labels: &[String]| -> BTreeSet<String> {
        labels
            .iter()
            .map(|s| normalize_candidate_label(s))
            .filter(|s| !s.is_empty())
            .collect()
    };
    let allowed = allowed.map(normalized_set);
    let excluded = normalized_set(excluded);
    let entities = candidates
        .iter()
        .filter_map(|c| {
            let label = normalize_candidate_label(&c.label);
            if allowed.as_ref().is_some_and(|set| !set.contains(&label))
                || excluded.contains(&label)
            {
                return None;
            }
            let source = representative_source(c);
            Some(FinalEntity {
                id: format!("{}_{}_{}", c.label, c.start_position, c.end_position),
                value: c.value.clone(),
                label: c.label.clone(),
                start_position: c.start_position,
                end_position: c.end_position,
                score: c
                    .native_scores
                    .iter()
                    .map(|score| score.score)
                    .reduce(|a, b| if b > a { b } else { a })
                    .unwrap_or(0.0),
                source: if source == "initial_detector" {
                    "detector"
                } else {
                    source
                }
                .to_owned(),
            })
        })
        .collect();
    FinalEntities { entities }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reconciliation {
    pub coalesced: Vec<AdmittedCandidate>,
    pub reconciled: Vec<AdmittedCandidate>,
    pub final_entities: FinalEntities,
}

pub fn merge_and_finalize(
    seeds: Vec<AdmittedCandidate>,
    augmented: Vec<AdmittedCandidate>,
    allowed: Option<&[String]>,
    excluded: &[String],
) -> Result<Reconciliation> {
    let coalesced = coalesce_exact_candidates(seeds.into_iter().chain(augmented).collect())?;
    let reconciled = reconcile_candidates(coalesced.clone())?;
    let final_entities = publish_final_entities(&reconciled, allowed, excluded);
    Ok(Reconciliation {
        coalesced,
        reconciled,
        final_entities,
    })
}

include!("label_casefold.rs");

/// CPython 3.12 `str.strip().casefold()`, using the pinned Unicode 15.0 data.
pub fn normalize_candidate_label(label: &str) -> String {
    let stripped =
        label.trim_matches(|c: char| STRIP_CODEPOINTS.binary_search(&u32::from(c)).is_ok());
    if stripped.is_ascii() {
        return stripped.to_ascii_lowercase();
    }
    let mut result = String::with_capacity(stripped.len());
    for c in stripped.chars() {
        let cp = u32::from(c);
        if let Ok(i) = FOLD_MULTI.binary_search_by_key(&cp, |(key, _)| *key) {
            result.push_str(FOLD_MULTI[i].1);
            continue;
        }
        let range = FOLD_RANGES
            .partition_point(|range| range.0 <= cp)
            .checked_sub(1);
        let delta = range
            .and_then(|i| {
                let (start, end, stride, delta) = FOLD_RANGES[i];
                (cp <= end && (cp - start).is_multiple_of(stride)).then_some(delta)
            })
            .or_else(|| {
                FOLD_SINGLE
                    .binary_search_by_key(&cp, |(key, _)| *key)
                    .ok()
                    .map(|i| FOLD_SINGLE[i].1)
            });
        result.push(delta.map_or(c, |delta| {
            char::from_u32(
                cp.checked_add_signed(delta)
                    .expect("casefold table delta overflows"),
            )
            .expect("casefold table maps to valid scalar")
        }));
    }
    result
}

#[cfg(test)]
#[path = "n6_test.rs"]
mod n6_test;
