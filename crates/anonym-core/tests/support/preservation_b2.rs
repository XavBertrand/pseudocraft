//! Test-only B2. Neither certificate creation nor verification authorizes an export.
use super::preservation_b::{self, Proposal};
use anonym_core::txt::{ByteSpan, DetectionReport, ReviewPlan};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Certificate {
    source_sha256: [u8; 32],
    declaration: ByteSpan,
    supporting_marker: ByteSpan,
    pub(super) requested: ByteSpan,
    pub(super) pending_index: usize,
}

fn intersects(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

enum Role {
    Declaration,
    Marker,
}

// Deliberately small grammar. A heading or generic cue alone is not proof.
// Require complete lines, not prefixes of prose with personal qualifiers.
fn exact_line_role(text: &str, span: ByteSpan) -> Option<Role> {
    let head = text.get(..span.start)?.rsplit('\n').next()?;
    let tail = text.get(span.end..)?.split('\n').next()?;
    let ws = |c: char| matches!(c, ' ' | '\u{a0}' | '\u{202f}');
    if !head.chars().next_back().is_some_and(ws) {
        return None;
    }
    let head = head.trim_matches(ws).to_lowercase();
    let tail = tail.strip_suffix('\r').unwrap_or(tail).trim_matches(ws);
    match (head.as_str(), tail) {
        ("pièce" | "pièce n°" | "référence de pièce :" | "référence de pièce:", "") => {
            Some(Role::Declaration)
        }
        ("voir le repère" | "la cote est rappelée au repère" | "le document renvoie au repère", "." | "") => {
            Some(Role::Marker)
        }
        _ => None,
    }
}

fn proof_for(
    source: &str,
    proposal: &Proposal,
    report: &DetectionReport,
    plan: &ReviewPlan,
    source_sha256: [u8; 32],
) -> Option<Certificate> {
    let token = source.get(proposal.span.start..proposal.span.end)?;
    let fold = source.to_ascii_lowercase();
    let target = token.to_ascii_lowercase();
    let mut declaration = None;
    let mut supporting_marker = None;

    // Reject even prefix/suffix lookalikes elsewhere when they cannot be
    // resolved by this narrow grammar. No Unicode normalization of byte spans.
    for (start, found) in fold.match_indices(target.as_str()) {
        let span = ByteSpan { start, end: start + found.len() };
        if source.get(span.start..span.end)? != token
            || report.entities.iter().any(|d| intersects(span, d.span()))
            || report.guard_context_conflicts().iter().any(|&p| intersects(span, p))
            || report.identifier_reviews().iter().any(|d| {
                intersects(span, d.span()) && (d.span() != span || d.source() == anonym_core::txt::DetectionSource::Rule)
            })
            || report.nemo_product_observations().iter().any(|o| {
                let raw = ByteSpan { start: o.raw.start, end: o.raw.end };
                intersects(span, raw) && (span != raw || o.raw.label != "sensitive_account_id"
                    || o.raw.source != "fallback"
                    || o.disposition != anonym_core::txt::NemoDisposition::ReviewRequired)
            })
        {
            return None;
        }
        match exact_line_role(source, span)? {
            Role::Declaration => {
                if declaration.is_some() {
                    return None;
                }
                declaration = Some(span);
            }
            Role::Marker => {
                if supporting_marker.is_none() {
                    supporting_marker = Some(span);
                }
            }
        }
    }
    plan.pending.get(proposal.pending_index)?;
    Some(Certificate {
        source_sha256,
        declaration: declaration?,
        supporting_marker: supporting_marker?,
        requested: proposal.span,
        pending_index: proposal.pending_index,
    })
}

pub fn propose(source: &str, report: &DetectionReport, plan: &ReviewPlan) -> Vec<Certificate> {
    let digest = Sha256::digest(source.as_bytes()).into();
    preservation_b::propose(source, report, plan)
        .iter()
        .filter_map(|p| proof_for(source, p, report, plan, digest))
        .collect()
}

pub fn independently_matches(
    current_source: &str,
    current_report: &DetectionReport,
    current_plan: &ReviewPlan,
    untrusted: &Certificate,
) -> bool {
    // All inputs except the opaque claim must come from the authoritative
    // live operation. This intentionally does not rewrite, resolve or export.
    let digest: [u8; 32] = Sha256::digest(current_source.as_bytes()).into();
    digest == untrusted.source_sha256
        && propose(current_source, current_report, current_plan).contains(untrusted)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_roles_respect_geometry_and_full_line_syntax() {
        let starts = |start: usize| ByteSpan { start, end: start + "PX-42".len() };
        let s = "Préambule\r\nPièce n°\u{202f}PX-42\r\nVoir le repère\u{a0}PX-42.";
        assert!(matches!(exact_line_role(s, starts(s.find("PX-42").unwrap())), Some(Role::Declaration)));
        assert!(matches!(exact_line_role(s, starts(s.rfind("PX-42").unwrap())), Some(Role::Marker)));
        assert!(exact_line_role(s, starts(1)).is_none());
        for s in ["Pièce PX-42/7", "Pièce PX-42.7", "Pièce PX-42, matricule",
            "Pièce PX-42 ; compte", "Voir le repère PX-42 de son compte",
            "Code du compte au repère PX-42.", "Référence PX-42", "Dossier PX-42",
            "Pièce\tPX-42", "Voir le repère PX-42 qui identifie Mme Untel."]
        {
            assert!(exact_line_role(s, ByteSpan { start: s.find("PX-42").unwrap(), end: s.find("PX-42").unwrap() + 5 }).is_none());
        }
    }
}
