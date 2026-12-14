//! Isolated Core V2 contracts for the public synthetic benchmark.
//!
//! This shell does not infer, learn identities, assign pseudonyms, or export.
//! A detector observation is evidence only. The baseline groups equal geometry
//! and kind into an unresolved mention, with an explicit review obligation.
#![forbid(unsafe_code)]

mod admission;
mod arbitration;
pub use arbitration::PreservationConsensus;
mod geometry;
mod mandates;
mod proposals;
pub use admission::{DocumentaryEvidence, DocumentaryRole};
pub use mandates::{Mandate, ProtectionMandate};
pub use proposals::{ProposalDecision, ProposalReason};

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

/// Half-open UTF-8 byte coordinates in an exact source document.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Span {
    start: usize,
    end: usize,
}

impl Span {
    pub fn start(self) -> usize {
        self.start
    }

    pub fn end(self) -> usize {
        self.end
    }

    pub fn range(self) -> Range<usize> {
        self.start..self.end
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    Person,
    Organization,
    Identifier,
    Other,
}

/// Source family, distinct from the optional detector-specific provenance tag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Neural,
    Rule,
    Manual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sensitivity {
    Unresolved,
    Protect,
    Preserve,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreservationReason {
    ExplicitExhibitHeading,
    DocumentedExhibitReference,
    ExplicitDepartmentCode,
    ExplicitFolioIndex,
    DocumentedValueRole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtectionReason {
    IndependentRule,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InitialExtension {
    pub original_surname: Span,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoundaryCompetition {
    pub previous: Span,
    pub complementary: Span,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CategoryReason {
    CorroboratedPaymentCard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NominativeValidation {
    pub title_inclusive: Span,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidSpan,
    InvalidScore,
    InvalidMandate,
    ForeignObservation,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::InvalidSpan => "invalid UTF-8 source span",
            Self::InvalidMandate => "mandate requires authenticated independent rule provenance",
            Self::InvalidScore => "observation score is not finite",
            Self::ForeignObservation => "observation belongs to another document",
        })
    }
}

impl std::error::Error for Error {}

/// Source bytes are not normalized and are deliberately absent from Debug.
pub struct Document {
    text: String,
}

impl Document {
    pub fn new(text: String) -> Self {
        Self { text }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn span(&self, start: usize, end: usize) -> Result<Span, Error> {
        let span = Span { start, end };
        self.slice(span)?;
        Ok(span)
    }

    pub fn slice(&self, span: Span) -> Result<&str, Error> {
        if span.start >= span.end {
            return Err(Error::InvalidSpan);
        }
        self.text.get(span.range()).ok_or(Error::InvalidSpan)
    }

    /// The optional finite score is native to the source and is never compared
    /// across detectors or used as an admission threshold.
    pub fn observe(
        &self,
        span: Span,
        kind: Kind,
        source: Source,
        score: Option<f64>,
    ) -> Result<Observation<'_>, Error> {
        self.slice(span)?;
        if score.is_some_and(|score| !score.is_finite()) {
            return Err(Error::InvalidScore);
        }
        Ok(Observation {
            document: self,
            span,
            kind,
            source,
            score,
            label: None,
            provenance: None,
        })
    }
}

/// Evidence for a location, not a decision to mask or preserve it.
pub struct Observation<'doc> {
    document: &'doc Document,
    pub span: Span,
    pub kind: Kind,
    pub source: Source,
    pub score: Option<f64>,
    /// Optional model-specific label, retained without conversion.
    pub label: Option<String>,
    /// Optional provenance tag selecting the detector or rule instance.
    pub provenance: Option<String>,
}

/// A frozen native row, including alternatives suppressed before the final
/// detector output. A row is evidence, never authority to create a mention.
pub struct NativeEvidence<'doc> {
    pub observation: Observation<'doc>,
    pub effective_label: Option<String>,
    pub source_instance: Option<String>,
    pub route: String,
    pub admission: String,
    pub reason: String,
    pub arbitration: String,
    pub result_id: String,
    pub observation_id: String,
}

/// Stable reporting taxonomy. Raw and effective native labels stay in evidence.
pub fn business_category(label: &str) -> &str {
    match label {
        "person_name" | "full_name" | "first_name" | "middle_name" | "last_name" => "person",
        "company_name" | "organization_name" => "organization",
        "email_address" => "email",
        "credit_debit_card" | "payment_card" => "credit_card",
        _ => label,
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct IdentityId(pub u32);

/// An identity has local scope. This baseline does not resolve or create one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub id: IdentityId,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct MentionId(pub usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mention {
    pub id: MentionId,
    pub span: Span,
    pub kind: Kind,
    pub sensitivity: Sensitivity,
    pub preservation_reason: Option<PreservationReason>,
    pub documentary_evidence: Option<DocumentaryEvidence>,
    pub proposal: Option<ProposalDecision>,
    pub protection_reason: Option<ProtectionReason>,
    pub initial_extension: Option<InitialExtension>,
    pub boundary_competition: Option<BoundaryCompetition>,
    pub category_reason: Option<CategoryReason>,
    pub nominative_validation: Option<NominativeValidation>,
    pub composed_value: Option<[Span; 3]>,
    pub corroborated_raw_indices: Vec<usize>,
    pub identity: Option<IdentityId>,
    /// Indices into the observation slice, in original input order.
    pub evidence: Vec<usize>,
    /// Effective categories supplied by the engine, not reconstructed by its caller.
    pub categories: Vec<String>,
    /// Indices of geometrically intersecting native evidence, including rejected rows.
    /// An intersection alone does not corroborate a category or a boundary.
    pub native_evidence: Vec<usize>,
}

/// Explicit replacement contract, independent of evidence, sensitivity, or
/// ownership. Do not treat this value as permission to publish a document.
pub struct Replacement {
    pub span: Span,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewReason {
    AdmissionRequired,
    CompetingGeometry,
    ProtectionRequired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReviewItem {
    pub mention: MentionId,
    pub reason: ReviewReason,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StageStats {
    pub observations: usize,
    pub mentions: usize,
    pub unresolved_reviews: usize,
    pub competing_mentions: usize,
    pub identities_assigned: usize,
    pub replacements_prepared: usize,
}

pub struct Analysis {
    preservation_consensuses: Vec<PreservationConsensus>,
    mentions: Vec<Mention>,
    review_items: Vec<ReviewItem>,
    stats: StageStats,
    mandates: Vec<Mandate>,
}

impl Analysis {
    pub fn preservation_consensuses(&self) -> &[PreservationConsensus] {
        &self.preservation_consensuses
    }
    pub fn mentions(&self) -> &[Mention] {
        &self.mentions
    }

    pub fn review_items(&self) -> &[ReviewItem] {
        &self.review_items
    }

    pub fn mandates(&self) -> &[Mandate] {
        &self.mandates
    }

    pub fn stats(&self) -> StageStats {
        self.stats
    }
}

/// Deterministic baseline projection from observations to unresolved review.
/// Same span and kind coalesce; overlaps and competing kinds never pick a
/// winner or produce an automatic identity, replacement, or export.
pub fn analyze(doc: &Document, observations: &[Observation<'_>]) -> Result<Analysis, Error> {
    analyze_with_evidence(doc, observations, &[])
}

pub fn analyze_with_evidence(
    doc: &Document,
    observations: &[Observation<'_>],
    native: &[NativeEvidence<'_>],
) -> Result<Analysis, Error> {
    analyze_with_signals(doc, observations, native, &[])
}

pub fn analyze_with_signals(
    doc: &Document,
    observations: &[Observation<'_>],
    native: &[NativeEvidence<'_>],
    raw: &[Observation<'_>],
) -> Result<Analysis, Error> {
    analyze_with_mandates(doc, observations, native, raw, &[])
}

pub fn analyze_with_mandates(
    doc: &Document,
    observations: &[Observation<'_>],
    native: &[NativeEvidence<'_>],
    raw: &[Observation<'_>],
    verified: &[ProtectionMandate<'_>],
) -> Result<Analysis, Error> {
    let mandates: Vec<_> = verified
        .iter()
        .map(|m| {
            if !std::ptr::eq(doc, m.document) {
                return Err(Error::ForeignObservation);
            }
            Ok(m.obligation.clone())
        })
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?
        .into_iter()
        .collect();
    fn validate(doc: &Document, row: &Observation<'_>) -> Result<(), Error> {
        if !std::ptr::eq(doc, row.document) {
            return Err(Error::ForeignObservation);
        }
        doc.slice(row.span)?;
        if row.score.is_some_and(|score| !score.is_finite()) {
            return Err(Error::InvalidScore);
        }
        Ok(())
    }

    for row in raw {
        validate(doc, row)?;
    }
    let mut native_by_start: Vec<_> = (0..native.len()).collect();
    for row in native {
        validate(doc, &row.observation)?;
    }
    native_by_start.sort_unstable_by_key(|&i| (native[i].observation.span, i));
    let mut grouped: BTreeMap<(Span, Kind), Vec<_>> = BTreeMap::new();
    for (index, observation) in observations.iter().enumerate() {
        validate(doc, observation)?;
        grouped
            .entry((observation.span, observation.kind))
            .or_default()
            .push(index);
    }
    let mut mentions: Vec<_> = grouped
        .into_iter()
        .enumerate()
        .map(|(index, ((span, kind), evidence))| Mention {
            id: MentionId(index),
            span,
            kind,
            sensitivity: Sensitivity::Unresolved,
            preservation_reason: None,
            documentary_evidence: None,
            proposal: None,
            protection_reason: None,
            initial_extension: None,
            boundary_competition: None,
            category_reason: None,
            nominative_validation: None,
            composed_value: None,
            corroborated_raw_indices: Vec::new(),
            identity: None,
            categories: evidence
                .iter()
                .filter_map(|&i| observations[i].label.as_deref())
                .map(business_category)
                .map(str::to_owned)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
            native_evidence: native_by_start[..native_by_start
                .partition_point(|&i| native[i].observation.span.start < span.end)]
                .iter()
                .copied()
                .filter(|&i| native[i].observation.span.end > span.start)
                .collect(),
            evidence,
        })
        .collect();
    for i in 0..mentions.len() {
        let mention = &mentions[i];
        let original = mention.span;
        if !matches!(mention.categories.as_slice(), [c] if c == "person")
            || !mention.evidence.iter().all(|&j| {
                observations[j].source == Source::Neural
                    && observations[j].label.as_deref() == Some("last_name")
            })
        {
            continue;
        }
        let Some(expanded) = admission::initial_before_surname(doc, original) else {
            continue;
        };
        let overlaps = |span: Span| span.start < expanded.end && expanded.start < span.end;
        // Look only at the actual projected rows and independent native
        // evidence. Never extend across a competing candidate or a rule.
        if mentions
            .iter()
            .enumerate()
            .any(|(j, m)| j != i && overlaps(m.span))
            || native.iter().any(|row| {
                row.observation.source != Source::Neural && overlaps(row.observation.span)
            })
        {
            continue;
        }
        let mention = &mut mentions[i];
        mention.span = expanded;
        mention.initial_extension = Some(InitialExtension {
            original_surname: original,
        });
    }

    for i in 1..mentions.len() {
        let (left, given) = (&mentions[i - 1], &mentions[i]);
        if given.initial_extension.is_some()
            || !matches!(given.categories.as_slice(), [c] if c == "person")
            || !given.evidence.iter().all(|&j| {
                observations[j].source == Source::Neural
                    && observations[j].label.as_deref() == Some("first_name")
            })
            || !matches!(left.categories.as_slice(), [c] if c == "city" || c == "person")
            || !left
                .evidence
                .iter()
                .all(|&j| observations[j].source == Source::Neural)
        {
            continue;
        }
        let Some(expanded) = admission::inverted_addressee(doc, left.span, given.span) else {
            continue;
        };
        let overlaps = |span: Span| span.start < expanded.end && expanded.start < span.end;
        // The wider proposal is only admissible without a third claim or an
        // independent overlap; the original observation and companion stay.
        if mentions
            .iter()
            .enumerate()
            .any(|(j, m)| j != i && j != i - 1 && overlaps(m.span))
            || native.iter().any(|row| {
                row.observation.source != Source::Neural && overlaps(row.observation.span)
            })
        {
            continue;
        }
        let evidence = BoundaryCompetition {
            previous: given.span,
            complementary: left.span,
        };
        let given = &mut mentions[i];
        given.span = expanded;
        given.boundary_competition = Some(evidence);
    }

    for mention in &mut mentions {
        if admission::corroborated_payment_card(doc, mention, native) {
            mention.categories = vec!["credit_card".into()];
            mention.category_reason = Some(CategoryReason::CorroboratedPaymentCard);
        }
    }

    for i in 0..mentions.len() {
        let mention = &mentions[i];
        if !matches!(mention.categories.as_slice(), [c] if c == "person")
            || mention.boundary_competition.is_some()
            || mention.initial_extension.is_some()
            || mention
                .evidence
                .iter()
                .any(|&j| observations[j].source != Source::Neural)
        {
            continue;
        }
        let previous = mention.span;
        let Some(nominal) = admission::titled_nominative(doc, previous) else {
            continue;
        };
        // A stand-alone abbreviated referent is not a full lexical name.
        // Leave the original anchored span intact rather than cutting it.
        if geometry::abbreviated_referent(doc, nominal) {
            continue;
        }
        let dropped = |span: Span| span.start < nominal.start && previous.start < span.end;
        // Never narrow protection if independent proof intersects the removed
        // prefix or if another candidate starts/ends in the title.
        if mentions
            .iter()
            .enumerate()
            .any(|(j, row)| j != i && dropped(row.span))
            || native.iter().any(|row| {
                row.observation.source != Source::Neural && dropped(row.observation.span)
            })
        {
            continue;
        }
        let mention = &mut mentions[i];
        mention.span = nominal;
        mention.nominative_validation = Some(NominativeValidation {
            title_inclusive: previous,
        });
    }

    let index = proposals::EvidenceIndex::new(doc, observations, native, raw);
    proposals::reconcile(doc, &index, &mut mentions);

    let mut recovered: BTreeMap<Span, Vec<usize>> = BTreeMap::new();
    for (index, row) in raw.iter().enumerate() {
        if row.source != Source::Neural
            || !matches!(
                row.label.as_deref(),
                Some("person" | "full_name" | "person_name")
            )
        {
            continue;
        }
        let Some(span) = admission::nominal_document_corroboration(doc, row.span) else {
            continue;
        };
        let overlaps = |other: Span| other.start < span.end && span.start < other.end;
        if mentions.iter().any(|m| overlaps(m.span))
            || native
                .iter()
                .any(|r| r.observation.source != Source::Neural && overlaps(r.observation.span))
        {
            continue;
        }
        recovered.entry(span).or_default().push(index);
    }
    for (span, indexes) in &recovered {
        // Competing recoveries are not silently expanded or selected.
        if recovered
            .keys()
            .any(|other| other != span && other.start < span.end && span.start < other.end)
        {
            continue;
        }
        let native_indices = native_by_start
            .iter()
            .copied()
            .filter(|&i| {
                let other = native[i].observation.span;
                other.start < span.end && span.start < other.end
            })
            .collect();
        mentions.push(Mention {
            id: MentionId(0),
            span: *span,
            kind: Kind::Person,
            sensitivity: Sensitivity::Unresolved,
            preservation_reason: None,
            documentary_evidence: None,
            proposal: None,
            protection_reason: None,
            initial_extension: None,
            boundary_competition: None,
            category_reason: None,
            nominative_validation: None,
            composed_value: None,
            corroborated_raw_indices: indexes.clone(),
            identity: None,
            evidence: Vec::new(),
            categories: vec!["person".into()],
            native_evidence: native_indices,
        });
    }
    proposals::recover(doc, &index, &mut mentions, raw);
    geometry::postal_values(doc, &mut mentions);
    mentions.sort_by_key(|m| (m.span, m.kind));
    for (i, m) in mentions.iter_mut().enumerate() {
        m.id = MentionId(i);
        m.native_evidence = native_by_start
            [..native_by_start.partition_point(|&j| native[j].observation.span.start < m.span.end)]
            .iter()
            .copied()
            .filter(|&j| native[j].observation.span.end > m.span.start)
            .collect();
    }

    let mut leftmost_overlap_end = 0;
    let competing: Vec<_> = mentions
        .iter()
        .enumerate()
        .map(|(index, mention)| {
            let competing = leftmost_overlap_end > mention.span.start()
                || mentions
                    .get(index + 1)
                    .is_some_and(|next| next.span.start() < mention.span.end());
            leftmost_overlap_end = leftmost_overlap_end.max(mention.span.end());
            competing
        })
        .collect();
    let legal_context = &index.context;
    let prove = |m: &Mention| {
        legal_context
            .structural_role(doc, m)
            .map(|p| (p, None))
            .or_else(|| {
                legal_context
                    .value_role(doc, m)
                    .map(|p| (PreservationReason::DocumentedValueRole, Some(p)))
            })
    };
    let (preservation_consensus, preservation_consensuses) = arbitration::unanimous_preservation(
        doc,
        &mentions,
        observations,
        native,
        raw,
        |span| {
            mandates
                .iter()
                .any(|m| mandates::intersects(m.span(), span))
        },
        prove,
    );

    let review_items: Vec<_> = mentions
        .iter_mut()
        .zip(competing)
        .zip(preservation_consensus)
        .filter_map(|((mention, competing), consensus)| {
            // Confirmed independent exact geometry is a protection mandate,
            // not a grant to replace, allocate a pseudonym, or skip review.
            if mandates.iter().any(|m| {
                let m = m.span();
                m.start <= mention.span.start && mention.span.end <= m.end
            }) {
                mention.sensitivity = Sensitivity::Protect;
                mention.protection_reason = Some(ProtectionReason::IndependentRule);
                return Some(ReviewItem {
                    mention: mention.id,
                    reason: if competing {
                        ReviewReason::CompetingGeometry
                    } else {
                        ReviewReason::ProtectionRequired
                    },
                });
            }
            let competing_proof = mention
                .evidence
                .iter()
                .any(|&i| observations[i].source != Source::Neural)
                || mention
                    .native_evidence
                    .iter()
                    .any(|&i| native[i].observation.source != Source::Neural);
            if !competing_proof
                && !mandates
                    .iter()
                    .any(|m| mandates::intersects(m.span(), mention.span))
                && let Some((reason, proof)) = if competing { consensus } else { prove(mention) }
            {
                mention.preservation_reason = Some(reason);
                mention.documentary_evidence = proof;
                mention.sensitivity = Sensitivity::Preserve;
                return None;
            }
            Some(ReviewItem {
                mention: mention.id,
                reason: if competing {
                    ReviewReason::CompetingGeometry
                } else {
                    ReviewReason::AdmissionRequired
                },
            })
        })
        .collect();
    let stats = StageStats {
        observations: observations.len(),
        mentions: mentions.len(),
        unresolved_reviews: review_items.len(),
        competing_mentions: review_items
            .iter()
            .filter(|item| item.reason == ReviewReason::CompetingGeometry)
            .count(),
        identities_assigned: 0,
        replacements_prepared: 0,
    };
    Ok(Analysis {
        preservation_consensuses,
        mentions,
        review_items,
        stats,
        mandates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postal_coverage_needs_a_complete_ordered_value_not_nearby_numbers() {
        for (sep, expected) in [
            (", ", true),
            ("\u{a0}", true),
            (" ; ", false),
            ("\n", false),
            (" compte ", false),
        ] {
            let text = format!("Plage : 7 avenue du Belvédère{sep}43210 Saint-Orme.");
            let doc = Document::new(text.clone());
            let mk = |value: &str, label: &str| {
                let i = text.find(value).unwrap();
                let mut o = doc
                    .observe(
                        doc.span(i, i + value.len()).unwrap(),
                        Kind::Other,
                        Source::Neural,
                        None,
                    )
                    .unwrap();
                o.label = Some(label.into());
                o
            };
            let obs = [
                mk("Saint-Orme", "city"),
                mk("43210", "postal_code"),
                mk("7 avenue du Belvédère", "address"),
            ];
            let a = analyze(&doc, &obs).unwrap();
            assert_eq!(a.mentions().len(), if expected { 4 } else { 3 });
            if expected {
                let m = a
                    .mentions()
                    .iter()
                    .find(|m| m.composed_value.is_some())
                    .unwrap();
                assert_eq!(
                    doc.slice(m.span).unwrap(),
                    format!("7 avenue du Belvédère{sep}43210 Saint-Orme")
                );
                assert_eq!(m.sensitivity, Sensitivity::Unresolved);
            }
        }
    }

    #[test]
    fn preserve_geometry_of_an_abbreviated_referent_without_assigning_identity() {
        for (text, expected) in [
            ("Mme É.", "Mme É."),
            ("M. J. K.", "M. J. K."),
            ("Mme Élise", "Élise"),
        ] {
            let doc = Document::new(text.into());
            let mut o = doc
                .observe(
                    doc.span(0, text.len()).unwrap(),
                    Kind::Person,
                    Source::Neural,
                    None,
                )
                .unwrap();
            o.label = Some("person_name".into());
            let a = analyze(&doc, &[o]).unwrap();
            assert_eq!(doc.slice(a.mentions()[0].span).unwrap(), expected);
            assert!(a.mentions()[0].identity.is_none());
        }
    }

    #[test]
    fn raw_name_requires_independent_context_regardless_of_score() {
        for (text, score, expected) in [
            ("Signature abrégée Z. du Castel", 0.06, 1),
            ("Formulaire Z. du Castel", 0.95, 0),
            ("Signature abrégée Bureau", 0.95, 0),
            ("Avertissement Mme Zoé du Castel", 0.12, 1),
        ] {
            let doc = Document::new(text.into());
            let start = text
                .find("Z.")
                .or_else(|| text.find("Mme"))
                .or_else(|| text.find("Bureau"))
                .unwrap();
            let span = doc.span(start, text.len()).unwrap();
            let mut raw = doc
                .observe(span, Kind::Person, Source::Neural, Some(score))
                .unwrap();
            raw.label = Some("full_name".into());
            let analysis = analyze_with_signals(&doc, &[], &[], &[raw]).unwrap();
            assert_eq!(analysis.mentions().len(), expected, "{text}");
            if let Some(mention) = analysis.mentions().first() {
                assert_eq!(mention.sensitivity, Sensitivity::Unresolved);
                assert_eq!(analysis.review_items().len(), 1);
                assert!(mention.identity.is_none());
            }
        }
    }

    #[test]
    fn nominative_validation_separates_title_syntax_and_refuses_generic_roles() {
        for (text, source, expected) in [
            ("Mme Zoé de Merle", Source::Neural, "Zoé de Merle"),
            ("Me É. Lefort", Source::Neural, "É. Lefort"),
            (
                "Madame la directrice",
                Source::Neural,
                "Madame la directrice",
            ),
            (
                "Monsieur Dumas, témoin",
                Source::Neural,
                "Monsieur Dumas, témoin",
            ),
            ("Mme Zoé de Merle", Source::Rule, "Mme Zoé de Merle"),
        ] {
            let doc = Document::new(text.into());
            let mut item = doc
                .observe(doc.span(0, text.len()).unwrap(), Kind::Person, source, None)
                .unwrap();
            item.label = Some("person_name".into());
            let result = analyze(&doc, &[item]).unwrap();
            assert_eq!(doc.slice(result.mentions()[0].span), Ok(expected));
            assert_eq!(result.review_items().len(), 1);
            assert!(result.mentions()[0].identity.is_none());
        }
    }

    #[test]
    fn checksum_and_exact_independent_card_evidence_reclassify_without_touching_bounds() {
        for (text, family, exact, expected) in [
            ("4111 1111 1111 1111", Source::Rule, true, "credit_card"),
            ("4111 1111 1111 1112", Source::Rule, true, "card_number"),
            ("4111 1111 1111 1111", Source::Rule, false, "card_number"),
            ("4111 1111 1111 1111", Source::Neural, true, "card_number"),
        ] {
            let doc = Document::new(text.into());
            let span = doc.span(0, text.len()).unwrap();
            let proof_span = doc.span(usize::from(!exact), text.len()).unwrap();
            let mut item = doc
                .observe(span, Kind::Identifier, Source::Neural, None)
                .unwrap();
            item.label = Some("card_number".into());
            let mut proof = doc
                .observe(proof_span, Kind::Identifier, family, None)
                .unwrap();
            proof.label = Some("credit_debit_card".into());
            let native = [NativeEvidence {
                observation: proof,
                effective_label: Some("credit_debit_card".into()),
                source_instance: Some("nemo-anonymizer.credit-debit-card.v1".into()),
                route: "llm_validation".into(),
                admission: "fallback_protected".into(),
                reason: "llm_disabled_review".into(),
                arbitration: "suppressed_by_overlap".into(),
                result_id: "r1".into(),
                observation_id: "o1".into(),
            }];
            let result = analyze_with_evidence(&doc, &[item], &native).unwrap();
            assert_eq!(result.mentions()[0].categories, [expected]);
            assert_eq!(result.mentions()[0].span, span);
            assert_eq!(result.mentions()[0].sensitivity, Sensitivity::Unresolved);
        }
    }

    #[test]
    fn inverted_addressee_expands_geometry_without_deciding_the_companion_category() {
        for (text, expected) in [
            ("Remis à DES-RIVES Zoé.", "DES-RIVES Zoé"),
            ("Près de DES-RIVES Zoé.", "Zoé"),
            ("Remis à DES-RIVES, Zoé.", "Zoé"),
        ] {
            let doc = Document::new(text.into());
            let left = text.find("DES-RIVES").unwrap();
            let given = text.find("Zoé").unwrap();
            let mut a = doc
                .observe(
                    doc.span(left, left + 9).unwrap(),
                    Kind::Other,
                    Source::Neural,
                    None,
                )
                .unwrap();
            a.label = Some("city".into());
            let mut b = doc
                .observe(
                    doc.span(given, given + 4).unwrap(),
                    Kind::Person,
                    Source::Neural,
                    None,
                )
                .unwrap();
            b.label = Some("first_name".into());
            let analysis = analyze(&doc, &[a, b]).unwrap();
            assert_eq!(doc.slice(analysis.mentions()[1].span), Ok(expected));
            assert_eq!(analysis.mentions()[0].categories, ["city"]);
            assert_eq!(analysis.mentions()[1].categories, ["person"]);
            assert_eq!(analysis.review_items().len(), 2);
        }
    }

    #[test]
    fn only_a_locally_documented_exhibit_reference_can_be_preserved() {
        for (text, source, expected) in [
            (
                "Pièce AB-123\nVoir le repère AB-123.",
                Source::Neural,
                Sensitivity::Preserve,
            ),
            (
                "Voir le repère AB-123.",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Pièce XY-999\nVoir le repère AB-123.",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Pièce AB-123\nCompte AB-123.",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Pièce AB-123\nVoir le repère AB-123.",
                Source::Rule,
                Sensitivity::Unresolved,
            ),
        ] {
            let doc = Document::new(text.into());
            let start = text.rfind("AB-123").unwrap();
            let span = doc.span(start, start + 6).unwrap();
            let mut item = doc.observe(span, Kind::Identifier, source, None).unwrap();
            item.label = Some("sensitive_account_id".into());
            let result = analyze(&doc, &[item]).unwrap();
            assert_eq!(result.mentions()[0].sensitivity, expected, "{text}");
        }
    }

    #[test]
    fn caller_authorized_mandates_are_independent_of_category_and_geometry() {
        let doc = Document::new("☎ A-32, fin".into());
        let span = doc.span(4, 8).unwrap();
        let other_doc = Document::new("☎ A-32, fin".into());
        let mut rule = doc.observe(span, Kind::Other, Source::Rule, None).unwrap();
        assert!(ProtectionMandate::from_authorized_rule(&rule).is_err());
        rule.provenance = Some("verified local rule".into());
        let mandate = ProtectionMandate::from_authorized_rule(&rule).unwrap();
        let missing = analyze_with_mandates(&doc, &[], &[], &[], &[mandate.clone()]).unwrap();
        assert_eq!(missing.mandates()[0].span(), span);
        assert!(missing.mentions().is_empty());
        assert!(matches!(
            analyze_with_mandates(&other_doc, &[], &[], &[], &[mandate.clone()]),
            Err(Error::ForeignObservation)
        ));
        for source in [Source::Neural, Source::Manual] {
            let mut imitation = doc.observe(span, Kind::Identifier, source, None).unwrap();
            imitation.provenance = Some("verified local rule".into());
            assert!(ProtectionMandate::from_authorized_rule(&imitation).is_err());
        }
        let mut fragment = doc
            .observe(doc.span(4, 5).unwrap(), Kind::Person, Source::Neural, None)
            .unwrap();
        fragment.label = Some("unknown_effective_label".into());
        let a = analyze_with_mandates(&doc, &[fragment], &[], &[], &[mandate.clone(), mandate])
            .unwrap();
        assert_eq!(a.mandates().len(), 1);
        assert_eq!(a.mandates()[0].span(), span);
        assert_eq!(a.review_items()[0].reason, ReviewReason::ProtectionRequired);
        assert_eq!(a.stats().replacements_prepared, 0);
    }

    #[test]
    fn overlapping_mandate_vetoes_even_a_well_formed_exhibit_heading() {
        let doc = Document::new("Pièce n° Q-03".into());
        let a = doc.text().find("Q-03").unwrap();
        let mut candidate = doc
            .observe(
                doc.span(a, a + 4).unwrap(),
                Kind::Identifier,
                Source::Neural,
                None,
            )
            .unwrap();
        candidate.label = Some("employee_id".into());
        let mut rule = doc
            .observe(
                doc.span(a + 2, a + 4).unwrap(),
                Kind::Other,
                Source::Rule,
                None,
            )
            .unwrap();
        rule.provenance = Some("other independent authority".into());
        let analysis = analyze_with_mandates(
            &doc,
            &[candidate],
            &[],
            &[],
            &[ProtectionMandate::from_authorized_rule(&rule).unwrap()],
        )
        .unwrap();
        assert_eq!(analysis.mandates()[0].span(), rule.span);
        assert_eq!(analysis.mentions()[0].sensitivity, Sensitivity::Unresolved);
    }

    #[test]
    fn only_a_labelled_and_complete_folio_index_is_preserved() {
        for (text, value, source, expected) in [
            (
                "Bordereau folio 04/12.",
                "04/12",
                Source::Neural,
                Sensitivity::Preserve,
            ),
            (
                "Le 04/12.",
                "04/12",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Folio 04/12/2025",
                "04/12",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Folio 04/12/2025",
                "04/12/2025",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Folio 13/12",
                "13/12",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Folio 04/12",
                "04/12",
                Source::Rule,
                Sensitivity::Unresolved,
            ),
        ] {
            let doc = Document::new(text.into());
            let start = text.find(value).unwrap();
            let span = doc.span(start, start + value.len()).unwrap();
            let mut item = doc.observe(span, Kind::Other, source, None).unwrap();
            item.label = Some("date".into());
            let analysis = analyze(&doc, &[item]).unwrap();
            assert_eq!(analysis.mentions()[0].sensitivity, expected, "{text}");
        }
    }

    #[test]
    fn surname_extension_only_covers_a_local_initial_and_does_not_cross_other_evidence() {
        for (text, label, expected) in [
            ("Vu É. Merle-Roux", "last_name", "É. Merle-Roux"),
            ("Vu M. Merle-Roux", "last_name", "Merle-Roux"),
            ("Vu Mme. Merle-Roux", "last_name", "Merle-Roux"),
            ("Vu É.\nMerle-Roux", "last_name", "Merle-Roux"),
            ("Vu É. Merle-Roux", "person", "Merle-Roux"),
        ] {
            let doc = Document::new(text.into());
            let start = text.find("Merle-Roux").unwrap();
            let span = doc.span(start, text.len()).unwrap();
            let mut item = doc
                .observe(span, Kind::Person, Source::Neural, None)
                .unwrap();
            item.label = Some(label.into());
            let analysis = analyze(&doc, &[item]).unwrap();
            assert_eq!(doc.slice(analysis.mentions()[0].span), Ok(expected));
            assert_eq!(analysis.review_items().len(), 1);
            assert!(analysis.mentions()[0].identity.is_none());
        }
        let doc = Document::new("D. Merle-Roux".into());
        let mut name = doc
            .observe(doc.span(3, 13).unwrap(), Kind::Person, Source::Neural, None)
            .unwrap();
        name.label = Some("last_name".into());
        let competing = doc
            .observe(
                doc.span(0, 2).unwrap(),
                Kind::Identifier,
                Source::Rule,
                None,
            )
            .unwrap();
        let analysis = analyze(&doc, &[name, competing]).unwrap();
        assert_eq!(doc.slice(analysis.mentions()[1].span), Ok("Merle-Roux"));
    }

    #[test]
    fn distinguishes_department_from_ambiguous_numbers_and_postcodes() {
        for (text, value, source, expected) in [
            (
                "Le département 82.",
                "82",
                Source::Neural,
                Sensitivity::Preserve,
            ),
            (
                "DÉPARTEMENT 2A.",
                "2A",
                Source::Neural,
                Sensitivity::Preserve,
            ),
            (
                "Le numéro 82.",
                "82",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Le département 82000.",
                "82000",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Le département 82000.",
                "82",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "département\n82",
                "82",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Le département 82.",
                "82",
                Source::Rule,
                Sensitivity::Unresolved,
            ),
        ] {
            let doc = Document::new(text.into());
            let start = text.find(value).unwrap();
            let span = doc.span(start, start + value.len()).unwrap();
            let mut item = doc.observe(span, Kind::Other, source, None).unwrap();
            item.label = Some("postcode".into());
            let analysis = analyze(&doc, &[item]).unwrap();
            assert_eq!(analysis.mentions()[0].sensitivity, expected, "{text}");
        }
    }

    #[test]
    fn only_a_clear_exhibit_heading_is_preserved_and_rules_take_priority() {
        for (text, source, expected) in [
            ("Pièce AB-123\nTexte", Source::Neural, Sensitivity::Preserve),
            (
                "PIÈCE n° AB-123\r\nSuite",
                Source::Neural,
                Sensitivity::Preserve,
            ),
            ("Repère AB-123\n", Source::Neural, Sensitivity::Unresolved),
            (
                "Pièce AB-123 émise le 7",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            (
                "Pièce d’identité AB-123\n",
                Source::Neural,
                Sensitivity::Unresolved,
            ),
            ("Pièce AB-123\n", Source::Rule, Sensitivity::Unresolved),
        ] {
            let doc = Document::new(text.into());
            let start = text.find("AB-123").unwrap();
            let span = doc.span(start, start + 6).unwrap();
            let mut item = doc.observe(span, Kind::Identifier, source, None).unwrap();
            item.label = Some("sensitive_account_id".into());
            let analysis = analyze(&doc, &[item]).unwrap();
            assert_eq!(analysis.mentions()[0].sensitivity, expected, "{text}");
            assert_eq!(
                analysis.review_items().is_empty(),
                expected == Sensitivity::Preserve
            );
        }
    }

    #[test]
    fn native_alternatives_are_retained_without_becoming_mentions() {
        let doc = Document::new("Zoé — rue".into());
        let published_span = doc.span(0, 4).unwrap();
        let other_span = doc.span(9, 12).unwrap();
        let mut published = doc
            .observe(published_span, Kind::Person, Source::Neural, Some(0.7))
            .unwrap();
        published.label = Some("full_name".into());
        let evidence = |span, reference: &str| NativeEvidence {
            observation: doc
                .observe(span, Kind::Other, Source::Neural, Some(0.8))
                .unwrap(),
            effective_label: Some("last_name".into()),
            source_instance: Some("unit".into()),
            route: "llm_validation".into(),
            admission: "fallback_protected".into(),
            reason: "llm_disabled_review".into(),
            arbitration: "suppressed_by_overlap".into(),
            result_id: "r1".into(),
            observation_id: reference.into(),
        };
        let native = [evidence(published_span, "o1"), evidence(other_span, "o2")];
        let analysis = analyze_with_evidence(&doc, &[published], &native).unwrap();
        assert_eq!(analysis.mentions().len(), 1);
        assert_eq!(analysis.mentions()[0].categories, ["person"]);
        assert_eq!(analysis.mentions()[0].native_evidence, [0]);
        assert_eq!(analysis.mentions()[0].sensitivity, Sensitivity::Unresolved);
        assert_eq!(analysis.review_items().len(), 1);
    }

    #[test]
    fn exact_utf8_geometry_and_source_binding() {
        let doc = Document::new("Zoé — Lune".into());
        assert_eq!(doc.span(0, 3), Err(Error::InvalidSpan));
        let span = doc.span(0, 4).unwrap();
        assert_eq!(doc.slice(span), Ok("Zoé"));
        let obs = doc
            .observe(span, Kind::Person, Source::Neural, None)
            .unwrap();
        // Byte-identical documents may belong to different runs; no silent carry-over.
        let other = Document::new(doc.text().into());
        assert!(matches!(
            analyze(&other, &[obs]),
            Err(Error::ForeignObservation)
        ));
    }

    #[test]
    fn observations_remain_unresolved_and_duplicates_keep_provenance() {
        let doc = Document::new("Zoé".into());
        let span = doc.span(0, doc.text().len()).unwrap();
        let mut neural = doc
            .observe(span, Kind::Person, Source::Neural, Some(0.9))
            .unwrap();
        neural.label = Some("first_name".into());
        let mut rule = doc.observe(span, Kind::Person, Source::Rule, None).unwrap();
        rule.provenance = Some("salutation".into());
        let observations = [neural, rule];
        let analysis = analyze(&doc, &observations).unwrap();
        assert_eq!(analysis.stats().observations, 2);
        assert_eq!(analysis.stats().mentions, 1);
        assert_eq!(analysis.stats().unresolved_reviews, 1);
        assert_eq!(analysis.stats().identities_assigned, 0);
        assert_eq!(analysis.stats().replacements_prepared, 0);
        let mention = &analysis.mentions()[0];
        assert_eq!(mention.sensitivity, Sensitivity::Unresolved);
        assert_eq!(mention.identity, None);
        assert_eq!(mention.evidence, vec![0, 1]);
        assert_eq!(
            observations[mention.evidence[0]].label.as_deref(),
            Some("first_name")
        );
        assert_eq!(
            observations[mention.evidence[1]].provenance.as_deref(),
            Some("salutation")
        );
    }

    #[test]
    fn overlaps_and_same_geometry_conflicts_do_not_pick_a_winner() {
        let doc = Document::new("Lune Berger Atelier".into());
        let obs = |a, b, kind| {
            doc.observe(doc.span(a, b).unwrap(), kind, Source::Neural, None)
                .unwrap()
        };
        let observations = [
            obs(0, 11, Kind::Organization),
            obs(0, 11, Kind::Person),
            obs(5, 11, Kind::Person),
            obs(12, 19, Kind::Organization),
        ];
        let analysis = analyze(&doc, &observations).unwrap();
        assert_eq!(analysis.stats().mentions, 4);
        assert_eq!(analysis.stats().competing_mentions, 3);
        assert_eq!(
            analysis.review_items().last().unwrap().reason,
            ReviewReason::AdmissionRequired
        );
    }

    #[test]
    fn non_finite_scores_and_empty_ranges_are_refused() {
        let doc = Document::new("x".into());
        let span = doc.span(0, 1).unwrap();
        assert_eq!(doc.span(0, 0), Err(Error::InvalidSpan));
        assert!(matches!(
            doc.observe(span, Kind::Other, Source::Neural, Some(f64::NAN)),
            Err(Error::InvalidScore)
        ));
    }
}
