//! Conservative fusion for PDFium's experimental review. No export or
//! completeness decision can originate here.
use super::structure::{self, Notice, PageKind, PageStructure, Source, SourceLine};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

type Bounds = [f32; 4];

/// Visibility is not proof of meaningful Unicode or of complete coverage.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NativeEvidence {
    /// Caller verified visible glyphs, geometry, decoding and position.
    VerifiedVisible,
    /// The parser found painted glyph candidates and the viewport has ink.
    /// Clipping, occlusion and Unicode correctness are not certified.
    PaintedCandidate,
    /// Ordinary extraction, invisible layer, or unavailable verification.
    Unverified,
}

pub struct NativeLine {
    pub line: SourceLine,
    pub reading_bounds: Bounds,
    pub evidence: NativeEvidence,
}

#[derive(Clone, Copy)]
pub struct OcrRegion<'a> {
    pub text: &'a str,
    pub source_bounds: Bounds,
    pub reading_bounds: Bounds,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionStats {
    pub merged_identical: usize,
    pub conflicting_native_candidates: usize,
    pub unverified_native_candidates: usize,
    pub unresolved_raster_regions: usize,
    pub painted_candidate_lines: usize,
    pub corroborated_native_fragments: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FusedPreview {
    pub structure: PageStructure,
    pub fusion: FusionStats,
}

const MAX_REGIONS: usize = 512;

fn valid([l, t, r, b]: Bounds) -> bool {
    l >= 0. && t >= 0. && r <= 1. && b <= 1. && l < r && t < b
}

fn normalized(s: &str) -> String {
    s.nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn intersection(a: Bounds, b: Bounds) -> f32 {
    (a[2].min(b[2]) - a[0].max(b[0])).max(0.) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.)
}

fn area(a: Bounds) -> f32 {
    (a[2] - a[0]) * (a[3] - a[1])
}

fn same_position(a: Bounds, b: Bounds) -> bool {
    valid(a) && valid(b) && intersection(a, b) >= 0.74 * area(a).max(area(b))
}

fn regions_overlap(a: Bounds, b: Bounds) -> bool {
    valid(a) && valid(b) && intersection(a, b) >= 0.25 * area(a).min(area(b))
}

fn exact_unique_fragment(fragment: &SourceLine, region: OcrRegion<'_>) -> bool {
    let a = fragment.bounds;
    let b = region.source_bounds;
    if intersection(a, b) < 0.65 * area(a)
        || (a[1] + a[3]) * 0.5 < b[1]
        || (a[1] + a[3]) * 0.5 > b[3]
    {
        return false;
    }
    let native = normalized(&fragment.text);
    let primary = normalized(region.text);
    if native == primary || native.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return false;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    primary
        .match_indices(&native)
        .filter(|(start, hit)| {
            !primary[..*start].chars().next_back().is_some_and(word)
                && !primary[*start + hit.len()..]
                    .chars()
                    .next()
                    .is_some_and(word)
        })
        .take(2)
        .count()
        == 1
}

/// Hypotheses must have original displayed page bounds and bounds rectified
/// to the same reading orientation. Use OCR over all raster areas (or the
/// full page when inventory or projection is unknown) before calling.
/// `unread_regions` reports omitted, unprocessed or ambiguously aligned areas.
/// By design no result can carry VerifiedNative; the existing PDFCraft path
/// alone can build that value. Over budget returns no partial silent result.
pub fn fuse(
    native: Vec<NativeLine>,
    ocr: &[OcrRegion<'_>],
    unread_regions: usize,
) -> Option<FusedPreview> {
    if native.len().checked_add(ocr.len())? > MAX_REGIONS {
        return None;
    }
    let kind = match (native.is_empty(), ocr.is_empty()) {
        (false, _) => PageKind::Mixed,
        (true, false) => PageKind::Scan,
        (true, true) => PageKind::Unknown,
    };
    let mut fusion = FusionStats {
        merged_identical: 0,
        conflicting_native_candidates: 0,
        unverified_native_candidates: 0,
        unresolved_raster_regions: unread_regions,
        painted_candidate_lines: 0,
        corroborated_native_fragments: 0,
    };
    let mut used = vec![false; ocr.len()];
    let mut lines = Vec::with_capacity(native.len() + ocr.len());
    for candidate in native {
        let NativeLine {
            mut line,
            reading_bounds,
            evidence,
        } = candidate;
        line.source = Source::Native;
        if evidence == NativeEvidence::Unverified
            || !valid(line.bounds)
            || !valid(reading_bounds)
            || line.text.trim().is_empty()
        {
            fusion.unverified_native_candidates += 1;
            continue;
        }
        if evidence == NativeEvidence::PaintedCandidate {
            fusion.painted_candidate_lines += 1;
        }
        let overlaps: Vec<_> = ocr
            .iter()
            .enumerate()
            .filter(|(_, other)| regions_overlap(line.bounds, other.source_bounds))
            .collect();
        if let [(i, ocr)] = overlaps.as_slice() {
            if evidence == NativeEvidence::PaintedCandidate
                && !used[*i]
                && exact_unique_fragment(&line, **ocr)
            {
                fusion.corroborated_native_fragments += 1;
                // The exact field already occurs once in this same OCR box.
                // Keep the entire OCR line; do not emit its fragment twice.
                continue;
            }
            if !used[*i]
                && same_position(line.bounds, ocr.source_bounds)
                && normalized(&line.text) == normalized(ocr.text)
            {
                fusion.merged_identical += 1;
                used[*i] = true;
            } else {
                // Both hypotheses remain available to review. Never select one
                // automatically and never resolve overlaps by string anywhere.
                fusion.conflicting_native_candidates += 1;
            }
        } else if !overlaps.is_empty() {
            fusion.conflicting_native_candidates += 1;
        }
        lines.push((line, reading_bounds));
    }
    lines.extend(
        ocr.iter()
            .zip(used)
            .filter(|(_, merged)| !merged)
            .map(|(ocr, _)| {
                (
                    SourceLine {
                        text: ocr.text.to_owned(),
                        bounds: ocr.source_bounds,
                        source: Source::Ocr,
                    },
                    ocr.reading_bounds,
                )
            }),
    );
    let mut structure = structure::analyze_with_order_bounds(lines, kind);
    for (count, notice) in [
        (
            fusion.conflicting_native_candidates,
            Notice::ConflictingSources,
        ),
        (
            fusion.painted_candidate_lines,
            Notice::UnverifiedNativeCandidate,
        ),
        (
            fusion.unverified_native_candidates,
            Notice::UnverifiedTextLayer,
        ),
        (fusion.unresolved_raster_regions, Notice::UncoveredRegion),
    ] {
        if count > 0 {
            structure.notices.push(notice);
            structure.coverage = structure::Coverage::NeedsReview;
        }
    }
    Some(FusedPreview { structure, fusion })
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure::Coverage;

    fn native(text: &str, bounds: Bounds, evidence: NativeEvidence) -> NativeLine {
        NativeLine {
            line: SourceLine {
                text: text.into(),
                bounds,
                source: Source::Native,
            },
            reading_bounds: bounds,
            evidence,
        }
    }

    fn ocr(text: &str, bounds: Bounds) -> OcrRegion<'_> {
        OcrRegion {
            text,
            source_bounds: bounds,
            reading_bounds: bounds,
        }
    }

    #[test]
    fn native_and_ocr_agreement_deduplicates_only_the_same_position() {
        let a = [0.1, 0.1, 0.2, 0.2];
        let b = [0.1, 0.5, 0.2, 0.6];
        let preview = fuse(
            vec![native("Éloïse", a, NativeEvidence::VerifiedVisible)],
            &[ocr("E\u{301}loïse", a), ocr("Éloïse", b)],
            0,
        )
        .unwrap();
        assert_eq!(preview.fusion.merged_identical, 1);
        assert_eq!(preview.structure.lines.len(), 2);
        assert_eq!(preview.structure.lines[0].source, Source::Native);
        assert_eq!(preview.structure.lines[1].source, Source::Ocr);
        assert_eq!(preview.structure.coverage, Coverage::Unverified);
    }

    #[test]
    fn exact_unique_local_fragment_does_not_duplicate_a_wider_ocr_line() {
        let ocr_bounds = [0.1, 0.1, 0.8, 0.2];
        let n_bounds = [0.32, 0.11, 0.48, 0.19];
        let simple = fuse(
            vec![native(
                "TÉMO-411",
                n_bounds,
                NativeEvidence::PaintedCandidate,
            )],
            &[ocr("Pièce TÉMO-411 : texte à conserver", ocr_bounds)],
            0,
        )
        .unwrap();
        assert_eq!(simple.structure.lines.len(), 1);
        assert_eq!(simple.fusion.corroborated_native_fragments, 1);
        let repeated = fuse(
            vec![native(
                "TÉMO-411",
                n_bounds,
                NativeEvidence::PaintedCandidate,
            )],
            &[ocr("TÉMO-411 : TÉMO-411", ocr_bounds)],
            0,
        )
        .unwrap();
        assert_eq!(repeated.fusion.conflicting_native_candidates, 1);
    }

    #[test]
    fn invisible_text_does_not_replace_raster_and_conflicts_are_signaled() {
        let a = [0.1, 0.1, 0.2, 0.2];
        let b = [0.1, 0.5, 0.2, 0.6];
        let preview = fuse(
            vec![
                native("Ancienne couche", a, NativeEvidence::Unverified),
                native("9,15 €", b, NativeEvidence::VerifiedVisible),
            ],
            &[ocr("14,50 €", a), ocr("9,75 €", b)],
            1,
        )
        .unwrap();
        assert_eq!(preview.structure.lines.len(), 3);
        assert!(!preview.structure.text.contains("Ancienne"));
        assert!(preview.structure.text.contains("14,50"));
        assert!(preview.structure.text.contains("9,15"));
        assert!(preview.structure.text.contains("9,75"));
        assert_eq!(preview.fusion.conflicting_native_candidates, 1);
        assert_eq!(preview.structure.coverage, Coverage::NeedsReview);
        assert!(preview.structure.notices.contains(&Notice::UncoveredRegion));
    }
}
