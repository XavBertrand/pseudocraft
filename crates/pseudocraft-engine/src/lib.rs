//! Isolated Core V2 contracts for the public synthetic benchmark.
//!
//! This shell does not infer, learn identities, assign pseudonyms, or export.
//! A detector observation is evidence only. The baseline groups equal geometry
//! and kind into an unresolved mention, with an explicit review obligation.
#![forbid(unsafe_code)]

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
pub enum Error {
    InvalidSpan,
    InvalidScore,
    ForeignObservation,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::InvalidSpan => "invalid UTF-8 source span",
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
    pub identity: Option<IdentityId>,
    /// Indices into the observation slice, in original input order.
    pub evidence: Vec<usize>,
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
    mentions: Vec<Mention>,
    review_items: Vec<ReviewItem>,
    stats: StageStats,
}

impl Analysis {
    pub fn mentions(&self) -> &[Mention] {
        &self.mentions
    }

    pub fn review_items(&self) -> &[ReviewItem] {
        &self.review_items
    }

    pub fn stats(&self) -> StageStats {
        self.stats
    }
}

/// Deterministic baseline projection from observations to unresolved review.
/// Same span and kind coalesce; overlaps and competing kinds never pick a
/// winner or produce an automatic identity, replacement, or export.
pub fn analyze(doc: &Document, observations: &[Observation<'_>]) -> Result<Analysis, Error> {
    let mut grouped: BTreeMap<(Span, Kind), Vec<_>> = BTreeMap::new();
    for (index, observation) in observations.iter().enumerate() {
        if !std::ptr::eq(doc, observation.document) {
            return Err(Error::ForeignObservation);
        }
        doc.slice(observation.span)?;
        if observation.score.is_some_and(|score| !score.is_finite()) {
            return Err(Error::InvalidScore);
        }
        grouped
            .entry((observation.span, observation.kind))
            .or_default()
            .push(index);
    }
    let mentions: Vec<_> = grouped
        .into_iter()
        .enumerate()
        .map(|(index, ((span, kind), evidence))| Mention {
            id: MentionId(index),
            span,
            kind,
            sensitivity: Sensitivity::Unresolved,
            identity: None,
            evidence,
        })
        .collect();
    let mut leftmost_overlap_end = 0;
    let review_items: Vec<_> = mentions
        .iter()
        .enumerate()
        .map(|(index, mention)| {
            let competing = leftmost_overlap_end > mention.span.start()
                || mentions
                    .get(index + 1)
                    .is_some_and(|next| next.span.start() < mention.span.end());
            leftmost_overlap_end = leftmost_overlap_end.max(mention.span.end());
            ReviewItem {
                mention: mention.id,
                reason: if competing {
                    ReviewReason::CompetingGeometry
                } else {
                    ReviewReason::AdmissionRequired
                },
            }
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
        mentions,
        review_items,
        stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
