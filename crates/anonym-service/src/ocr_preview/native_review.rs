//! Reuse positioned native text only where the rendered page corroborates it.
//! One output per OCR occurrence; disagreement never introduces a second
//! hypothesis into the transcript or claims complete native coverage.
use super::structure::{self, Notice, PageStructure, Source, SourceLine, StructuredLine};
use unicode_normalization::UnicodeNormalization;

type Bounds = [f32; 4];
const MAX_LINES: usize = 512;
const MAX_RECHECKS: usize = 6;

fn valid([l, t, r, b]: Bounds) -> bool {
    l >= 0. && t >= 0. && l < r && t < b && r <= 1. && b <= 1.
}

fn area([l, t, r, b]: Bounds) -> f32 {
    (r - l) * (b - t)
}

fn overlap(a: Bounds, b: Bounds) -> f32 {
    (a[2].min(b[2]) - a[0].max(b[0])).max(0.) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.)
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn exact(a: &str, b: &str) -> bool {
    // Whitespace and NFC only. No fuzzy matching of names, digits or punctuation.
    a.nfc()
        .collect::<String>()
        .split_whitespace()
        .eq(b.nfc().collect::<String>().split_whitespace())
}

/// Replaces a rendered line only with native text accounting for the entire
/// occurrence, or for a one-to-one conflict corroborated by a fresh read of
/// the complete combined region. Initial OCR remains the coverage backstop.
pub(super) fn prefer(
    mut page: PageStructure,
    native: &[SourceLine],
    mut recheck: impl FnMut(Bounds, &str) -> bool,
) -> (PageStructure, usize) {
    if native.is_empty()
        || page.lines.is_empty()
        || native.len() > MAX_LINES
        || page.lines.len() > MAX_LINES
        || page.lines.iter().any(|l| !valid(l.bounds))
    {
        return (page, 0);
    }
    let mut groups = vec![Vec::new(); page.lines.len()];
    let mut blocked = vec![false; page.lines.len()];
    let mut unresolved = false;
    for n in native
        .iter()
        .filter(|n| valid(n.bounds) && !n.text.trim().is_empty())
    {
        let owners = page
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| overlap(n.bounds, l.bounds) >= 0.20 * area(n.bounds))
            .collect::<Vec<_>>();
        match owners.as_slice() {
            [(i, l)] if overlap(n.bounds, l.bounds) >= 0.65 * area(n.bounds) => groups[*i].push(n),
            _ => {
                unresolved = true;
                for (i, _) in owners {
                    blocked[i] = true;
                }
            }
        }
    }

    let mut output = Vec::with_capacity(page.lines.len());
    let mut count = 0;
    let mut rechecks = 0;
    for (i, line) in std::mem::take(&mut page.lines).into_iter().enumerate() {
        let g = &mut groups[i];
        g.sort_by(|a, b| a.bounds[0].total_cmp(&b.bounds[0]));
        let same_row = g.windows(2).all(|p| {
            let [_, a, right, b] = p[0].bounds;
            let [left, c, _, d] = p[1].bounds;
            // Do not turn adjacent text objects within a name or other
            // field into separate transcript lines.
            left - right >= 0.008 && b.min(d) - a.max(c) >= 0.5 * (b - a).min(d - c)
        });
        let eligible = !blocked[i] && !g.is_empty() && same_row && !line.text.trim().is_empty();
        let agreed = eligible
            && exact(
                &line.text,
                &g.iter()
                    .map(|n| n.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        let confirmed = if eligible
            && !agreed
            && let [n] = g.as_slice()
            && overlap(n.bounds, line.bounds) >= 0.75 * area(n.bounds).max(area(line.bounds))
            && rechecks < MAX_RECHECKS
        {
            rechecks += 1;
            recheck(union(n.bounds, line.bounds), &n.text)
        } else {
            false
        };
        if (agreed || confirmed) && output.len() + g.len() + (blocked.len() - i - 1) <= MAX_LINES {
            count += g.len();
            output.extend(g.iter().map(|n| StructuredLine {
                text: n.text.clone(),
                bounds: n.bounds,
                source: Source::Native,
                start: 0,
                end: 0,
            }));
        } else {
            unresolved |= !g.is_empty();
            output.push(line);
        }
    }
    page.lines = output;
    if count > 0 {
        // Preserve the established reading order. Expand only locally within
        // a corroborated row and discard indices into the old line list.
        page.table_candidate = None;
        page.text.clear();
        for (i, line) in page.lines.iter_mut().enumerate() {
            if i != 0 {
                page.text.push('\n');
            }
            line.start = page.text.len();
            page.text.push_str(&line.text);
            line.end = page.text.len();
        }
    }
    if unresolved {
        page.notices.push(Notice::ConflictingSources);
    }
    if count > 0 || unresolved {
        page.coverage = structure::Coverage::NeedsReview;
    }
    (page, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure::{Coverage, PageKind};

    fn line(text: &str, bounds: Bounds) -> SourceLine {
        SourceLine {
            text: text.into(),
            bounds,
            source: Source::Ocr,
        }
    }

    #[test]
    fn splits_only_the_complete_verified_row_and_preserves_raster_and_offsets() {
        let row = [0.1, 0.2, 0.8, 0.25];
        let scan = line("Annexe OCR", [0.1, 0.7, 0.6, 0.75]);
        let page = structure::analyze(vec![line("Épreuve 14,25", row), scan], PageKind::Unknown);
        let native = [
            line("Épreuve", [0.1, 0.2, 0.4, 0.25]),
            line("14,25", [0.6, 0.2, 0.8, 0.25]),
        ];
        let (page, n) = prefer(page, &native, |_, _| panic!("already corroborated"));
        assert_eq!(n, 2);
        assert_eq!(page.text, "Épreuve\n14,25\nAnnexe OCR");
        assert_eq!(page.lines[2].source, Source::Ocr);
        assert_eq!(page.coverage, Coverage::NeedsReview);
        assert!(
            page.lines
                .iter()
                .all(|l| page.text.get(l.start..l.end) == Some(l.text.as_str()))
        );
    }

    #[test]
    fn unmatched_text_and_an_unreadable_region_are_not_dropped() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let unknown = [0.1, 0.7, 0.5, 0.75];
        let page = structure::analyze(
            vec![line("Épreuve 14,25", bounds), line("", unknown)],
            PageKind::Unknown,
        );
        let native = [
            line("Épreuve", [0.1, 0.2, 0.4, 0.25]),
            line("Aléatoire", unknown),
        ];
        let (page, n) = prefer(page, &native, |_, _| panic!("not a complete match"));
        assert_eq!(n, 0);
        assert_eq!(page.lines[0].text, "Épreuve 14,25");
        assert_eq!(page.lines[1].text, "");
        assert!(page.notices.contains(&Notice::ConflictingSources));
    }

    #[test]
    fn a_numeric_conflict_needs_an_independent_read_of_the_combined_region() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let original = || structure::analyze(vec![line("14,25", bounds)], PageKind::Unknown);
        let native = [line("14,75", bounds)];
        let (kept, n) = prefer(original(), &native, |_, _| false);
        assert_eq!((kept.text.as_str(), n), ("14,25", 0));
        let (corrected, n) = prefer(original(), &native, |b, t| b == bounds && t == "14,75");
        assert_eq!((corrected.text.as_str(), n), ("14,75", 1));
    }

    #[test]
    fn neighbouring_text_objects_do_not_split_a_name() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let page = structure::analyze(vec![line("Nora Rivière", bounds)], PageKind::Unknown);
        let native = [
            line("Nora", [0.1, 0.2, 0.40, 0.25]),
            line("Rivière", [0.404, 0.2, 0.8, 0.25]),
        ];
        let (page, n) = prefer(page, &native, |_, _| panic!("not separated"));
        assert_eq!((page.text.as_str(), n), ("Nora Rivière", 0));
    }

    #[test]
    fn equal_text_elsewhere_is_not_a_match_and_duplicate_boxes_are_ambiguous() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let other = [0.1, 0.3, 0.8, 0.35];
        let original = || {
            structure::analyze(
                vec![line("Nora", bounds), line("Nora", other)],
                PageKind::Unknown,
            )
        };
        let (page, n) = prefer(original(), &[line("Nora", other)], |_, _| false);
        assert_eq!(n, 1);
        assert_eq!(page.lines[0].source, Source::Ocr);
        assert_eq!(page.lines[1].source, Source::Native);
        let (page, n) = prefer(
            original(),
            &[line("Nora", other), line("Nora", other)],
            |_, _| false,
        );
        assert_eq!(n, 0);
        assert_eq!(page.text, "Nora\nNora");
    }
}
