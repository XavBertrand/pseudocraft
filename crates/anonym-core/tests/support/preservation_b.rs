//! Research-only proof hints for public PseudoCraft evaluations.
//! Does not change the report, eligibility, or export decision.
use anonym_core::txt::{
    ByteSpan, Category, DetectionReport, DetectionSource, NemoDisposition, ReviewPlan,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Proof {
    PieceDeclarationWithDocumentMarker,
    DocumentMarkerWithPieceDeclaration,
}

impl Proof {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PieceDeclarationWithDocumentMarker => "piece_declaration_with_document_marker",
            Self::DocumentMarkerWithPieceDeclaration => "document_marker_with_piece_declaration",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Proposal {
    pub pending_index: usize,
    pub span: ByteSpan,
    pub proof: Proof,
}

fn intersects(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

fn reference_shape(token: &str) -> bool {
    let Some((series, number)) = token.split_once('-') else {
        return false;
    };
    (1..=8).contains(&series.len())
        && (2..=6).contains(&number.len())
        && series.bytes().all(|c| c.is_ascii_alphabetic())
        && number.bytes().all(|c| c.is_ascii_digit())
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Role {
    Declaration,
    Marker,
}

fn term_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | ':' | '‐' | '‑' | '–' | '—' | '’' | '\'')
}

fn role(text: &str, span: ByteSpan) -> Option<Role> {
    let before = text.get(..span.start)?;
    let after = text.get(span.end..)?;
    let lead = before.rsplit('\n').next().unwrap_or_default();
    let tail = after.split('\n').next().unwrap_or_default();
    let head = lead.trim().to_lowercase();
    // Exact, standalone line with no suffix and mandatory horizontal
    // whitespace after the documentary cue. An arbitrary label is not a cue.
    let separator = |c: char| matches!(c, ' ' | '\u{a0}' | '\u{202f}');
    if lead.chars().next_back().is_some_and(separator)
        && tail.trim().is_empty()
        && matches!(
            head.as_str(),
            "pièce" | "pièce n°" | "référence de pièce :" | "référence de pièce:"
        )
    {
        return Some(Role::Declaration);
    }

    if !lead.chars().next_back().is_some_and(separator) {
        return None;
    }
    let marker = lead
        .trim_end_matches(separator)
        .rsplit(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or_default()
        .to_lowercase();
    (marker == "repère").then_some(Role::Marker)
}

/// A shape is necessary but never sufficient. Look for an independent
/// documentary declaration and prose marker. Any standalone reuse without
/// either verified cue vetoes the token for the whole document.
fn proof(text: &str, requested: ByteSpan) -> Option<Proof> {
    let value = text.get(requested.start..requested.end)?;
    if !reference_shape(value) {
        return None;
    }
    let mut declarations = 0;
    let mut markers = 0;
    let mut here = None;
    let ascii_folded = text.to_ascii_lowercase();
    let folded_value = value.to_ascii_lowercase();
    for (a, matched) in ascii_folded.match_indices(folded_value.as_str()) {
        let b = a + matched.len();
        let right = &text[b..];
        let dotted_continuation = right.strip_prefix('.')
            .is_some_and(|tail| tail.chars().next().is_some_and(term_char));
        if text[..a].chars().next_back().is_some_and(term_char)
            || right.chars().next().is_some_and(term_char)
            || dotted_continuation
        {
            // Different tokens that contain the same code do not corroborate it.
            if a == requested.start {
                return None;
            }
            continue;
        }
        // Case variants are searched only to detect contradictory reuse.
        // They are not positive proof of the same administrative code.
        if &text[a..b] != value {
            return None;
        }
        let same_token = ByteSpan { start: a, end: b };
        let observed = role(text, same_token)?;
        if a == requested.start && b == requested.end {
            here = Some(observed);
        }
        match observed {
            Role::Declaration => declarations += 1,
            Role::Marker => markers += 1,
        }
    }
    if declarations != 1 || markers < 1 {
        return None;
    }
    Some(match here? {
        Role::Declaration => Proof::PieceDeclarationWithDocumentMarker,
        Role::Marker => Proof::DocumentMarkerWithPieceDeclaration,
    })
}

pub fn propose(text: &str, report: &DetectionReport, plan: &ReviewPlan) -> Vec<Proposal> {
    let pending = report.identifier_reviews();
    if pending.len() != plan.pending.len() {
        return Vec::new();
    }
    let native = report.nemo_product_observations();
    pending
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            if item.category() != Category::SensitiveData || item.source() == DetectionSource::Rule {
                return None;
            }
            let span = item.span();
            let native_compatible = |o: &&anonym_core::txt::NemoProductObservation| {
                o.raw.start == span.start
                    && o.raw.end == span.end
                    && o.raw.label == "sensitive_account_id"
                    && o.raw.source == "fallback"
                    && o.mapped_category == Some(Category::SensitiveData)
                    && o.disposition == NemoDisposition::ReviewRequired
            };
            let mut matching = native.iter().filter(native_compatible);
            matching.next()?;
            if matching.next().is_some()
                || native.iter().any(|o| {
                    let raw = ByteSpan { start: o.raw.start, end: o.raw.end };
                    intersects(raw, span) && !native_compatible(&o)
                })
                || report.entities.iter().any(|d| intersects(span, d.span()))
                || report.guard_context_conflicts().iter().any(|&p| intersects(span, p))
                || pending
                    .iter()
                    .enumerate()
                    .any(|(j, d)| j != i && intersects(span, d.span()))
            {
                return None;
            }
            Some(Proposal {
                pending_index: i,
                span,
                proof: proof(text, span)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(s: &str, needle: &str) -> ByteSpan {
        let start = s.find(needle).unwrap();
        ByteSpan { start, end: start + needle.len() }
    }

    #[test]
    fn exact_piece_declaration_and_a_distinct_marker_both_count() {
        let s = "Préambule\nPièce n°\u{a0}ARR-31\nLa cote est rappelée au repère\u{202f}ARR-31.";
        assert_eq!(
            proof(s, at(s, "ARR-31")),
            Some(Proof::PieceDeclarationWithDocumentMarker)
        );
        let start = s.rfind("ARR-31").unwrap();
        assert_eq!(
            proof(s, ByteSpan { start, end: start + 6 }),
            Some(Proof::DocumentMarkerWithPieceDeclaration)
        );
    }

    #[test]
    fn shape_mixed_binding_and_single_occurrences_abstain() {
        for s in [
            "Compte individuel : SX-31\nLe solde est rattaché à SX-31.",
            "Pièce SX-31",
            "Pièce SX-31 et compte SX-31\nVoir le repère SX-31.",
            "Pièce SX-31\nVoir le repère SX-31.\nSon code d'accès est SX-31.",
            "Pièce SX-31\nVoir le repère SX-310.",
            "Pièce SX-31\nVoir le repère SX-31/2.",
            "Pièce SX-31\nVoir le repère SX-31:2.",
            "Pièce SX-31\nVoir le repère SX-31.2.",
            "Pièce SX-31\nVoir le repère SX-31.\nCompte privé : sx-31.",
            "Adresse : repère SX-31\nCompte privé : SX-31.",
            "Pièce SX-31\nPièce SX-31\nVoir le repère SX-31.",
            "Pièce SX-31\nVoir repère\tSX-31.",
        ] {
            assert_eq!(proof(s, at(s, "SX-31")), None);
        }
    }
}
