//! Headless TXT processing. Sensitive values live in the source, output and active session.

/// Notes the OCR review writes in place of what it could not read. They are
/// kept as written in every copy and hold no information of the document.
pub const PAGE_OMITTED_NOTE: &str = "[PAGE NON TRANSCRITE / PAGE NOT TRANSCRIBED]";
pub const MANUSCRIPT_NOTE: &str = "[ZONE MANUSCRITE NON TRANSCRITE]";
pub const UNREADABLE_NOTE: &str = "[PASSAGE ILLISIBLE NON TRANSCRIT]";
/// Written after a line whose number does not match the text of the PDF.
pub const CHECK_NUMBER_NOTE: &str = "[NOMBRE À VÉRIFIER]";
/// Written where the text of the PDF holds a number and nothing was read.
pub const UNREAD_NUMBER_NOTE: &str = "[UN NOMBRE DU PDF N'A PAS ÉTÉ LU ICI]";
pub const PAGE_NOTES: [&str; 5] = [
    PAGE_OMITTED_NOTE,
    MANUSCRIPT_NOTE,
    UNREADABLE_NOTE,
    CHECK_NUMBER_NOTE,
    UNREAD_NUMBER_NOTE,
];

#[cfg(feature = "nominal-dictionary")]
mod staging;
#[cfg(feature = "nominal-dictionary")]
mod temporal_lexical;

mod arbitration;
pub mod augmentation;
mod case_memory;
pub mod contextual;
mod critical_fields;
mod date;
mod detection;
#[cfg(all(
    feature = "nemo-c11",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
pub mod dynamic_c11;
#[cfg(any(feature = "nemo-live-s2", feature = "nemo-c11"))]
pub(crate) mod experimental_s2;
mod export_guard;
mod identity;
#[cfg(feature = "identity-diagnostics")]
pub mod identity_diagnostics;
mod name_recovery;
mod nemo_adapter;
#[cfg(feature = "identity-diagnostics")]
pub mod nemo_exact_group_research;
mod nemo_identity;
pub use nemo_identity::{FamilyAttributionProof, FamilyCompatibility};
#[cfg(feature = "nominal-dictionary")]
pub mod nominal_dictionary;
#[cfg(feature = "identity-diagnostics")]
mod nominal_summary;
#[cfg(feature = "identity-diagnostics")]
pub use nominal_summary::NominalSummary;
#[cfg(feature = "identity-diagnostics")]
pub mod nemo_organization_group_research;
mod nominal_context;
pub use nemo_adapter::{NemoDisposition, NemoObservationMeaning, NemoProductObservation};
pub mod observations;
mod passages;
mod protected;
mod pseudonyms;
mod review;
mod review_snapshot;
#[cfg(feature = "spoken")]
pub mod spoken;
pub use review_snapshot::{ReviewBasis, ReviewEvidenceAvailability};
mod rules;
mod surface;
mod validation;

pub use critical_fields::{ocr_nir_label_prefix, ocr_nir_value_prefix};
pub use detection::detect;
#[cfg(feature = "identity-diagnostics")]
pub use pseudonyms::ExactIdentityMention;
pub use pseudonyms::{DictionarySnapshot, RestorePlace, RestorePlaces, RestoreSearch, TxtSession};
pub use review::{
    IdentityCandidate, MappingEdit, MappingTarget, PendingReview, ReviewDecision, ReviewKeys,
    ReviewPlan, ReviewProposal, ReviewReason,
};

use crate::inference::{InferenceEngine, InferenceError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Person,
    Organization,
    Location,
    Address,
    Email,
    PhoneNumber,
    Date,
    Iban,
    Nir,
    Siren,
    Siret,
    Username,
    CaseId,
    CreditCard,
    BankAccount,
    LicensePlate,
    Passport,
    Url,
    EmployeeId,
    StudentId,
    DrivingLicence,
    IdentityCard,
    SensitiveData,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectionSource {
    Model,
    Propagation,
    Rule,
    Manual,
    Nemo,
    /// Internal overlap scoring for read-only advice only. A persisted
    /// detection or a manual review can never claim this provenance.
    #[serde(skip)]
    LocalAugmentation,
}

/// Half-open UTF-8 byte offsets in the decoded TXT body, after any UTF-8 BOM.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}

impl ByteSpan {
    pub(crate) fn slice(self, text: &str) -> Result<&str, TxtError> {
        if self.start >= self.end {
            return Err(TxtError::InvalidSpan);
        }
        text.get(self.start..self.end).ok_or(TxtError::InvalidSpan)
    }
}

/// Byte-exact OCR evidence from the local importer.
/// `end_proven` requires a geometrically separable value, not text adjacency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OcrNirField {
    pub page: ByteSpan,
    pub label: Option<ByteSpan>,
    pub value: ByteSpan,
    pub end_proven: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct Confidence(f32);

impl Confidence {
    pub fn new(value: f32) -> Option<Self> {
        (0.0..=1.0).contains(&value).then_some(Self(value))
    }
    pub fn get(self) -> f32 {
        self.0
    }
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Detection {
    #[serde(flatten)]
    span: ByteSpan,
    #[serde(rename = "label")]
    category: Category,
    confidence: Confidence,
    source: DetectionSource,
    #[serde(skip)]
    identity: Option<detection::Identity>,
}

impl Detection {
    pub fn span(&self) -> ByteSpan {
        self.span
    }
    pub fn category(&self) -> Category {
        self.category
    }
    pub fn confidence(&self) -> Confidence {
        self.confidence
    }
    pub fn source(&self) -> DetectionSource {
        self.source
    }

    /// Insert or replace a reviewed item with a new manually selected range and category.
    pub fn manual(span: ByteSpan, category: Category) -> Self {
        Self {
            span,
            category,
            confidence: Confidence(1.0),
            source: DetectionSource::Manual,
            identity: None,
        }
    }
}

/// Aggregate limits from the document-local recovery stage. No text is retained.
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct RecoveryBudget {
    pub model_pool_limited: bool,
    pub hint_pool_limited: bool,
    pub reread_limited: bool,
    pub reread_windows: usize,
}

/// Surface-free provenance for an additional safety mask. The anchor is one
/// deterministic representative of the matching key, not an identity claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GuardAddition {
    pub span: ByteSpan,
    pub representative_anchor: ByteSpan,
    pub contextual_conflict: bool,
}

#[derive(Clone, Serialize)]
pub struct DetectionReport {
    pub entities: Vec<Detection>,
    #[serde(skip)]
    observations: std::sync::Arc<[observations::Observation]>,
    #[serde(skip)]
    recovery_budget: RecoveryBudget,
    #[serde(skip)]
    nemo_profile: Option<crate::inference::NemoProfile>,
    #[serde(skip)]
    detector: Option<crate::inference::Detector>,
    nemo_llm_enabled: Option<bool>,
    #[serde(skip)]
    nemo_product_observations: std::sync::Arc<[NemoProductObservation]>,
    #[serde(skip)]
    c11_functional_nominal: std::sync::Arc<crate::inference::nominal_evidence::NominalEvidence>,
    /// What the case had already replaced when the review was opened.
    #[serde(skip)]
    case_memory: std::sync::Arc<case_memory::CaseMemory>,
    #[serde(skip)]
    family_attribution_proofs: std::sync::Arc<[FamilyAttributionProof]>,
    #[serde(skip)]
    nemo_native_evidence: std::sync::Arc<crate::inference::nemo_evidence::NemoEvidence>,
    #[cfg(feature = "nominal-dictionary")]
    #[serde(skip)]
    lexical_staging: Option<staging::ExportStaging>,
    identifier_reviews: Vec<Detection>,
    #[serde(skip)]
    homonym_reviews: std::collections::BTreeSet<ByteSpan>,
    /// Ordinary words left of a cut line, which the user may keep in clear.
    #[serde(skip)]
    keepable_remainders: std::collections::BTreeSet<ByteSpan>,
    /// Where the names a user typed for the voices of a recording are asked:
    /// hiding one of those hides a person.
    #[cfg(feature = "spoken")]
    #[serde(skip)]
    voiced: std::collections::BTreeSet<ByteSpan>,
    /// The paragraphs, cells and labels of a Word text, as ranges of it. Empty
    /// for any other source. Sealed with the report and saved with its review.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    passages: Vec<ByteSpan>,
    #[serde(skip)]
    reviewed_aliases: Vec<(ByteSpan, Category)>,
    #[serde(skip)]
    identity_claims: BTreeMap<ByteSpan, Vec<detection::Identity>>,
    #[serde(skip)]
    review_choices: BTreeMap<ByteSpan, review::IdentityChoice>,
    #[serde(skip)]
    review_prepared: bool,
    #[serde(skip)]
    export_guard: Vec<ByteSpan>,
    #[serde(skip)]
    guard_context_conflicts: Vec<ByteSpan>,
    #[serde(skip)]
    guard_additions: Vec<GuardAddition>,
    #[serde(skip)]
    guard_additions_count: usize,
    #[serde(skip)]
    source_digest: [u8; 32],
    // Restored reviews keep their own occurrence namespace while their
    // analysis and publication are checked against the current dictionary.
    #[serde(skip)]
    historical_occurrence_scope: Option<[u8; 32]>,
    #[serde(skip)]
    dictionary_digest: Option<[u8; 32]>,
}

impl DetectionReport {
    pub fn nemo_llm_enabled(&self) -> Option<bool> {
        self.nemo_llm_enabled
    }

    pub fn detector(&self) -> Option<&crate::inference::Detector> {
        self.detector.as_ref()
    }

    pub fn nemo_profile(&self) -> Option<crate::inference::NemoProfile> {
        self.nemo_profile
    }

    /// The reconciled NeMo output and each product-level disposition remain
    /// separately inspectable in memory; neither is written to application logs.
    pub fn nemo_native_evidence(&self) -> &crate::inference::nemo_evidence::NemoEvidence {
        &self.nemo_native_evidence
    }

    /// Initial documentary family links that actually produced an automatic assignment.
    /// Exact pre-review geometry, retained by bounded protected snapshots.
    pub fn family_attribution_proofs(&self) -> &[FamilyAttributionProof] {
        &self.family_attribution_proofs
    }

    pub fn c11_functional_nominal(&self) -> &crate::inference::nominal_evidence::NominalEvidence {
        &self.c11_functional_nominal
    }

    pub fn nemo_product_observations(&self) -> &[NemoProductObservation] {
        &self.nemo_product_observations
    }

    /// Classify a staged replacement for local diagnostics only. No replacement
    /// value, dictionary entry or identity is exposed.
    pub fn is_prepared_neutral_mask(&self, span: ByteSpan) -> bool {
        matches!(
            self.review_choices.get(&span),
            Some(review::IdentityChoice::Mask(_))
        )
    }

    /// Original analysis evidence stays available for local, in-memory review.
    /// Historical snapshots created without the register do not recreate it.
    pub fn observations(&self) -> &[observations::Observation] {
        &self.observations
    }

    /// Guard masks also applied over an explicitly rejected contextual role.
    /// These are diagnostic source spans; they never waive a protection.
    pub fn guard_context_conflicts(&self) -> &[ByteSpan] {
        &self.guard_context_conflicts
    }

    /// Bounded local diagnostic only; the count includes rows after the cap.
    pub fn guard_additions(&self) -> (&[GuardAddition], usize) {
        (&self.guard_additions, self.guard_additions_count)
    }

    pub fn recovery_budget(&self) -> RecoveryBudget {
        self.recovery_budget
    }

    /// Where a name was typed for a voice and is asked about: hiding it gives
    /// a fictitious name of a person.
    #[cfg(feature = "spoken")]
    pub fn voiced(&self) -> impl Iterator<Item = ByteSpan> + '_ {
        self.voiced.iter().copied()
    }

    pub fn identifier_reviews(&self) -> &[Detection] {
        &self.identifier_reviews
    }

    /// Require one explicit decision per ambiguous identifier or alias, in report order.
    /// True replaces the exact span. False keeps the source text.
    pub fn resolve_identifier_reviews(&mut self, replace: &[bool]) -> Result<(), TxtError> {
        if replace.len() != self.identifier_reviews.len() {
            return Err(TxtError::ReviewRequired);
        }
        if replace.is_empty() {
            return Ok(());
        }
        let mut selected = self.entities.clone();
        selected.extend(
            self.identifier_reviews
                .iter()
                .zip(replace)
                .filter(|&(_, replace)| *replace)
                .map(|(item, _)| Detection::manual(item.span, item.category)),
        );
        selected.sort_by_key(Detection::span);
        if selected
            .windows(2)
            .any(|pair| pair[0].span.end > pair[1].span.start)
        {
            return Err(TxtError::InvalidSpan);
        }
        self.entities = selected;
        self.reviewed_aliases.extend(
            self.identifier_reviews
                .iter()
                .filter(|item| matches!(item.category, Category::Person | Category::Organization))
                .map(|item| (item.span, item.category)),
        );
        self.reviewed_aliases.sort_unstable();
        self.reviewed_aliases.dedup();
        self.identifier_reviews.clear();
        Ok(())
    }
}

/// Canonical new identity alias plus its spelling in this occurrence.
#[derive(Serialize)]
pub struct SuggestedReviewAlias {
    pub alias: String,
    pub rendered: String,
}

pub struct PseudonymMapping {
    pub category: Category,
    pub original: String,
    pub pseudonym: String,
}

/// The exact source and output ranges of one successful substitution.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct ReplacementSpan {
    /// UTF-8 byte range in the original body, excluding any BOM.
    pub source: ByteSpan,
    /// UTF-8 byte range in the pseudonymized body, excluding any BOM.
    pub output: ByteSpan,
}

pub struct ProcessingResult {
    pub bytes: Vec<u8>,
    pub detections: DetectionReport,
    pub substitution_count: usize,
    replacement_spans: Vec<ReplacementSpan>,
    revision: std::sync::Arc<pseudonyms::Revision>,
    needs_newer_review: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TxtError {
    InvalidEncoding,
    InvalidSpan,
    StaleReport,
    Inference(InferenceError),
    RandomnessUnavailable,
    InvalidPseudonymSurface,
    PseudonymExhausted,
    PseudonymCollision,
    IdentityConflict,
    Integrity,
    /// `Integrity`, with the check which failed.
    IntegrityAt(Origin),
    UnsupportedDictionaryVersion,
    ReviewRequired,
    UnmaskedSensitive,
    UnmaskedCritical,
    /// An exported nominal key is still written in clear.
    #[cfg(feature = "nominal-dictionary")]
    NameResidual,
    /// An information the names route replaces is still written.
    #[cfg(feature = "nominal-dictionary")]
    ValueResidual,
}
/// Where an integrity check failed: a closed list of fixed codes, so that a
/// refusal can be reported without anything of the document.
macro_rules! origins {
    ($($(#[$doc:meta])* $name:ident => $code:literal,)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Origin { $($(#[$doc])* $name,)* }

        impl Origin {
            pub const ALL: &'static [Self] = &[$(Self::$name,)*];

            pub fn code(self) -> &'static str {
                match self { $(Self::$name => $code,)* }
            }
        }
    };
}

origins! {
    BirthDate => "values.birth_date",
    ValueNumber => "values.number",
    NameRole => "names.role_missing",
    AttachmentBase => "names.attachment_base",
    NamePart => "names.part_without_name",
    Matcher => "surface.matcher",
    MatchCount => "surface.match_count",
    Observations => "model.observations",
    Seal => "report.seal",
    DisplayedPseudonym => "map.pseudonym_missing",
    // The copy, from the sealed report.
    CopyProjection => "preview.projection",
    CopyEncoding => "preview.encoding",
    CopyNote => "preview.note_lost",
    CopyNameLeft => "preview.name_left",
    CopyValueLeft => "preview.value_left",
    CopyRange => "preview.range",
    CopyMatcher => "preview.matcher",
    CopyReversal => "preview.reversal",
    CopyReopened => "preview.reopened",
    CopyStale => "preview.stale_report",
    CopyReplacement => "preview.replacement_missing",
    CopyStep => "preview.step",
    // The step alone, for a check which names no origin of its own.
    DictionaryStep => "step.dictionary",
    AnalysisStep => "step.analysis",
    DecisionsStep => "step.decisions",
    PlanStep => "step.plan",
    PseudonymsStep => "step.pseudonyms",
    StandardStep => "step.standard_review",
    ValuesStep => "step.values",
    MapStep => "step.map",
}

impl TxtError {
    /// The fixed code of the check which failed, when it is known.
    pub fn origin(&self) -> Option<&'static str> {
        match self {
            Self::IntegrityAt(origin) => Some(origin.code()),
            _ => None,
        }
    }

    /// Say where an integrity failure happened, unless it already says it.
    pub fn or_at(self, origin: Origin) -> Self {
        match self {
            Self::Integrity => Self::IntegrityAt(origin),
            other => other,
        }
    }

    /// Stable variant name for diagnostics; never carries document content.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidEncoding => "invalid_encoding",
            Self::InvalidSpan => "invalid_span",
            Self::StaleReport => "stale_report",
            Self::Inference(_) => "inference",
            Self::RandomnessUnavailable => "randomness_unavailable",
            Self::InvalidPseudonymSurface => "invalid_pseudonym_surface",
            Self::PseudonymExhausted => "pseudonym_exhausted",
            Self::PseudonymCollision => "pseudonym_collision",
            Self::IdentityConflict => "identity_conflict",
            Self::Integrity | Self::IntegrityAt(_) => "integrity",
            Self::UnsupportedDictionaryVersion => "unsupported_dictionary_version",
            Self::ReviewRequired => "review_required",
            Self::UnmaskedSensitive => "unmasked_sensitive",
            Self::UnmaskedCritical => "unmasked_critical",
            #[cfg(feature = "nominal-dictionary")]
            Self::NameResidual => "name_residual",
            #[cfg(feature = "nominal-dictionary")]
            Self::ValueResidual => "value_residual",
        }
    }
}

impl std::fmt::Display for TxtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            #[cfg(feature = "nominal-dictionary")]
            Self::NameResidual => f.write_str("a dictionary name is still written in clear"),
            #[cfg(feature = "nominal-dictionary")]
            Self::ValueResidual => f.write_str("a replaced information is still written in clear"),
            Self::InvalidEncoding => {
                f.write_str("TXT requires UTF-8 with an optional UTF-8 BOM and no NUL bytes")
            }
            Self::InvalidSpan => f.write_str("invalid or overlapping TXT detection ranges"),
            Self::StaleReport => f.write_str("detection report belongs to different TXT input"),
            Self::Inference(error) => error.fmt(f),
            Self::RandomnessUnavailable => f.write_str("local randomness unavailable"),
            Self::InvalidPseudonymSurface => {
                f.write_str("source does not meet the pseudonym generator requirements")
            }
            Self::PseudonymExhausted => {
                f.write_str("could not allocate a new reversible pseudonym")
            }
            Self::PseudonymCollision => {
                f.write_str("existing session pseudonym collides with input")
            }
            Self::IdentityConflict => {
                f.write_str("linked variants have conflicting historical pseudonyms")
            }
            Self::Integrity | Self::IntegrityAt(_) => {
                f.write_str("TXT round-trip verification failed")
            }
            Self::UnsupportedDictionaryVersion => f.write_str("unsupported TXT dictionary version"),
            Self::UnmaskedCritical => {
                f.write_str("a known critical identifier would remain unmasked")
            }
            Self::UnmaskedSensitive => {
                f.write_str("a known sensitive passage would remain unmasked")
            }
            Self::ReviewRequired => {
                f.write_str("ambiguous sensitive spans require an explicit review decision")
            }
        }
    }
}
impl std::error::Error for TxtError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Inference(error) => Some(error),
            _ => None,
        }
    }
}
impl From<InferenceError> for TxtError {
    fn from(error: InferenceError) -> Self {
        Self::Inference(error)
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<(&str, bool), TxtError> {
    let (body, bom) = match bytes.strip_prefix(b"\xef\xbb\xbf") {
        Some(body) => (body, true),
        None => (bytes, false),
    };
    let text = std::str::from_utf8(body).map_err(|_| TxtError::InvalidEncoding)?;
    if text.contains('\0') {
        return Err(TxtError::InvalidEncoding);
    }
    Ok((text, bom))
}

/// Detect, assign, rewrite and verify an in-memory artifact.
pub fn process(
    input: &[u8],
    detector: &mut dyn InferenceEngine,
    session: &mut TxtSession,
) -> Result<ProcessingResult, TxtError> {
    let report = session.detect(input, detector)?;
    session.rewrite(input, report)
}

/// Where the text holds a note written by the review, in order.
pub(crate) fn note_ranges(text: &str) -> Vec<ByteSpan> {
    let mut notes: Vec<_> = PAGE_NOTES
        .iter()
        .flat_map(|note| text.match_indices(note))
        .map(|(start, note)| ByteSpan {
            start,
            end: start + note.len(),
        })
        .collect();
    notes.sort_unstable();
    notes
}

/// What is left of `span` outside the notes of `text`, trimmed to its words:
/// `span` itself when it touches none.
pub fn around_page_notes(text: &str, span: ByteSpan) -> Vec<ByteSpan> {
    outside_notes(text, span, &note_ranges(text))
}

pub(crate) fn outside_notes(text: &str, span: ByteSpan, notes: &[ByteSpan]) -> Vec<ByteSpan> {
    let touched = |note: &&ByteSpan| note.start < span.end && span.start < note.end;
    if !notes.iter().any(|note| touched(&note)) {
        return vec![span];
    }
    let mut gaps = Vec::new();
    let mut at = span.start;
    for note in notes.iter().filter(touched) {
        gaps.push((at, note.start));
        at = note.end;
    }
    gaps.push((at, span.end));
    gaps.into_iter()
        .filter_map(|(start, end)| {
            let gap = text.get(start..end)?;
            let kept = gap.trim_matches(|c: char| !c.is_alphanumeric());
            let offset = gap.find(kept)?;
            (!kept.is_empty()).then(|| ByteSpan {
                start: start + offset,
                end: start + offset + kept.len(),
            })
        })
        .collect()
}

impl DetectionReport {
    pub(crate) fn cut_around_notes(&mut self, text: &str) {
        let notes = note_ranges(text);
        if notes.is_empty() {
            return;
        }
        let mut pieces = BTreeMap::new();
        for list in [&mut self.entities, &mut self.identifier_reviews] {
            *list = list
                .drain(..)
                .flat_map(|detection| {
                    let span = detection.span;
                    let left = outside_notes(text, span, &notes);
                    if left != [span] {
                        pieces.insert(span, left.clone());
                    }
                    left.into_iter().map(move |span| Detection {
                        span,
                        ..detection.clone()
                    })
                })
                .collect();
        }
        // What was said of a whole range is said of what is left of it.
        for (span, left) in pieces {
            for set in [&mut self.homonym_reviews, &mut self.keepable_remainders] {
                if set.remove(&span) {
                    set.extend(left.iter().copied());
                }
            }
            if let Some(claims) = self.identity_claims.remove(&span) {
                for &piece in &left {
                    self.identity_claims.insert(piece, claims.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod origin_tests {
    use super::Origin;
    use std::collections::BTreeSet;

    /// The screen shows a code only under this shape.
    #[test]
    fn every_origin_code_is_distinct_and_holds_no_document_text() {
        let codes: BTreeSet<_> = Origin::ALL.iter().map(|o| o.code()).collect();
        assert_eq!(codes.len(), Origin::ALL.len());
        for code in codes {
            let (step, check) = code.split_once('.').expect("step.check");
            for (part, most) in [(step, 20), (check, 30)] {
                assert!((1..=most).contains(&part.len()), "{code}");
                assert!(
                    part.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                    "{code}"
                );
            }
        }
    }
}
