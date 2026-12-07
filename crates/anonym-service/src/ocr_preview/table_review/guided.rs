//! A proposed grid can guide local reading, but cannot certify its own text.
//! The whole-page transcript remains unchanged and is the conservation check.
use super::{
    Cells, Grid, Reason, Text, area, matrix, overlap, owner, structure, valid, validate_geometry,
};

type Bounds = [f32; 4];

struct Part {
    text: String,
    bounds: Bounds,
    native: bool,
}

fn intersection(a: Bounds, b: Bounds) -> Bounds {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

pub(super) fn associate(
    page: &structure::PageStructure,
    native: &[Text],
    boxes: &[Option<Bounds>],
    grid: &Grid,
    read_cell: &mut impl FnMut(Bounds) -> Option<String>,
) -> Result<(Cells, usize, usize), Reason> {
    let extent = validate_geometry(page, boxes, grid)?;
    // The model boxes can be only text extents, not printed boundaries.
    // Overlapping proposals are not evidence of separation for cropped OCR.
    for (i, a) in boxes.iter().enumerate() {
        if let Some(a) = a
            && boxes[i + 1..]
                .iter()
                .flatten()
                .any(|b| overlap(*a, *b) > 0.)
        {
            return Err(Reason::InvalidCellBoxes);
        }
    }

    let mut readings: Vec<Vec<Part>> = (0..boxes.len()).map(|_| Vec::new()).collect();
    for line in &page.lines {
        if !valid(line.bounds) {
            return Err(Reason::UnmatchedText);
        }
        let shared = overlap(line.bounds, extent);
        if shared == 0. {
            continue;
        }
        // A straddling line is not silently discarded at a table boundary.
        if shared < 0.65 * area(line.bounds) {
            return Err(Reason::UnmatchedText);
        }
        if line.text.trim().is_empty() {
            return Err(Reason::UnreadableRegion);
        }
        if let Some(i) = owner(line.bounds, boxes) {
            readings[i].push(Part {
                text: line.text.clone(),
                bounds: line.bounds,
                native: line.source == structure::Source::Native,
            });
            continue;
        }

        // Any fragments split from a page-wide OCR line must be accounted
        // for exactly, in left-to-right order within a single logical row.
        let mut pieces = Vec::new();
        for (i, cell) in boxes.iter().enumerate() {
            let Some(cell) = cell else { continue };
            let crop = intersection(line.bounds, *cell);
            if !valid(crop) || crop[3] - crop[1] < (line.bounds[3] - line.bounds[1]) * 0.5 {
                continue;
            }
            pieces.push((i, crop));
        }
        pieces.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        if pieces.len() < 2
            || pieces.windows(2).any(|p| {
                let [a, b] = [grid.anchors[p[0].0], grid.anchors[p[1].0]];
                a.row != b.row || a.col >= b.col || a.row_span != 1 || b.row_span != 1
            })
        {
            return Err(Reason::UnmatchedText);
        }
        let mut parts = Vec::with_capacity(pieces.len());
        for (i, crop) in pieces {
            let mut candidates = native.iter().filter(|n| {
                valid(n.bounds)
                    && owner(n.bounds, boxes) == Some(i)
                    && overlap(n.bounds, crop) >= 0.85 * area(n.bounds)
            });
            let positioned = candidates.next();
            let part = match positioned {
                Some(n) if candidates.next().is_none() => Part {
                    text: n.text.clone(),
                    bounds: n.bounds,
                    native: true,
                },
                _ => Part {
                    text: read_cell(crop).ok_or(Reason::UnmatchedText)?,
                    bounds: crop,
                    native: false,
                },
            };
            if part.text.trim().is_empty() {
                return Err(Reason::UnreadableRegion);
            }
            parts.push((i, part));
        }
        if !line.text.split_whitespace().eq(parts
            .iter()
            .flat_map(|(_, part)| part.text.split_whitespace()))
        {
            return Err(Reason::ConflictingText);
        }
        for (i, part) in parts {
            readings[i].push(part);
        }
    }

    // Do not hide a different or extra native fragment behind a plausible
    // OCR cell. Every positioned occurrence in the region needs its own
    // positional/text match (never global string deduplication).
    let mut claims: Vec<Vec<bool>> = readings.iter().map(|p| vec![false; p.len()]).collect();
    for n in native
        .iter()
        .filter(|n| valid(n.bounds) && overlap(n.bounds, extent) > 0.)
    {
        let i = owner(n.bounds, boxes).ok_or(Reason::UnmatchedText)?;
        let mut matching = readings[i].iter().enumerate().filter(|(_, p)| {
            overlap(n.bounds, p.bounds) >= 0.65 * area(n.bounds)
                && super::equivalent(&p.text, &n.text)
        });
        let Some((j, _)) = matching.next() else {
            return Err(Reason::ConflictingText);
        };
        if matching.next().is_some() || std::mem::replace(&mut claims[i][j], true) {
            return Err(Reason::MultipleOwners);
        }
    }
    let mut native_cells = 0;
    let mut cells = Vec::with_capacity(boxes.len());
    for parts in &mut readings {
        parts.sort_by(|a, b| a.bounds[1].total_cmp(&b.bounds[1]));
        if parts.windows(2).any(|p| {
            let a = p[0].bounds;
            let b = p[1].bounds;
            a[3].min(b[3]) - a[1].max(b[1]) > 0.2 * (a[3] - a[1]).min(b[3] - b[1])
        }) {
            return Err(Reason::MultipleOwners);
        }
        if parts.is_empty() {
            cells.push(None);
        } else {
            native_cells += usize::from(parts.iter().all(|p| p.native));
            cells.push(Some(
                parts
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }
    }
    matrix(cells, grid, native_cells)
}

/// Only proposes an image crop; recurring alignments do not prove a grid.
/// Uses the positioned layer if available, otherwise independent OCR boxes.
pub(super) fn candidate(
    page: &structure::PageStructure,
    native: &[Text],
    dims: [u32; 2],
) -> Option<super::RasterRegion> {
    let source = if native.is_empty() {
        page.lines
            .iter()
            .filter(|l| !l.text.trim().is_empty())
            .map(|l| l.bounds)
            .collect::<Vec<_>>()
    } else {
        native.iter().map(|l| l.bounds).collect::<Vec<_>>()
    };
    if source.len() > 512 {
        return None;
    }
    let y = |b: Bounds| (b[1] + b[3]) * 0.5;
    let mut source = source.into_iter().filter(|&b| valid(b)).collect::<Vec<_>>();
    source.sort_by(|a, b| y(*a).total_cmp(&y(*b)));
    let mut rows: Vec<Vec<Bounds>> = Vec::new();
    for b in source {
        if let Some(row) = rows.last_mut()
            && (y(row[0]) - y(b)).abs() <= 0.48 * (row[0][3] - row[0][1]).min(b[3] - b[1])
        {
            row.push(b);
        } else {
            rows.push(vec![b]);
        }
    }
    let rows = rows
        .into_iter()
        .filter_map(|mut row| {
            row.sort_by(|a, b| a[0].total_cmp(&b[0]));
            if row.len() < 2 || row.len() > 12 || row.windows(2).any(|p| p[0][2] > p[1][0]) {
                return None;
            }
            let bounds = row.iter().copied().reduce(super::union)?;
            let pairs = row
                .windows(2)
                .filter(|p| p[1][0] - p[0][2] >= 0.012)
                .map(|p| [p[0][0], p[1][0]])
                .collect::<Vec<_>>();
            (!pairs.is_empty()).then_some((bounds, pairs))
        })
        .collect::<Vec<_>>();
    let mut best = None;
    for (i, (start, pairs)) in rows.iter().enumerate() {
        for pair in pairs {
            let mut extent = *start;
            let mut count = 1;
            for (bounds, other) in &rows[i + 1..] {
                if bounds[1] - extent[3] > 0.11 {
                    break;
                }
                if other
                    .iter()
                    .any(|q| (q[0] - pair[0]).abs() <= 0.022 && (q[1] - pair[1]).abs() <= 0.022)
                {
                    count += 1;
                    extent = super::union(extent, *bounds);
                }
            }
            if count >= 3 && best.is_none_or(|(n, _)| count > n) {
                best = Some((count, extent));
            }
        }
    }
    let (_, bounds) = best?;
    super::region(bounds, dims, [0.045, 0.035])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr_preview::table_review::{associate as baseline, topology};
    use structure::{Layout, PageKind, Source, SourceLine};

    fn line(text: &str, bounds: Bounds) -> SourceLine {
        SourceLine {
            text: text.into(),
            bounds,
            source: Source::Ocr,
        }
    }

    fn page(lines: Vec<SourceLine>) -> structure::PageStructure {
        let mut page = structure::analyze(lines, PageKind::Unknown);
        page.layout = Layout::Ambiguous;
        page
    }

    fn fixture() -> (Grid, Vec<Option<Bounds>>, structure::PageStructure) {
        let grid = topology(&[5, 48, 48, 6, 5, 48, 48, 6, 5, 48, 48, 6, 49]).unwrap();
        let mut boxes = Vec::new();
        let mut lines = Vec::new();
        for (i, (y0, y1)) in [(0.20, 0.30), (0.34, 0.48), (0.54, 0.77)]
            .into_iter()
            .enumerate()
        {
            boxes.extend([Some([0.1, y0, 0.4, y1]), Some([0.5, y0, 0.9, y1])]);
            lines.push(line(
                &format!("Frais {i} {i},75"),
                [0.12, y0 + 0.01, 0.8, y0 + 0.04],
            ));
        }
        lines.push(line("sur justificatif", [0.12, 0.66, 0.36, 0.70]));
        lines.push(line("En-tête hors tableau", [0.05, 0.02, 0.9, 0.06]));
        (grid, boxes, page(lines))
    }

    fn crop_oracle([l, t, _, _]: Bounds) -> Option<String> {
        let i = if t < 0.30 {
            0
        } else if t < 0.50 {
            1
        } else {
            2
        };
        Some(if l < 0.5 {
            format!("Frais {i}")
        } else {
            format!("{i},75")
        })
    }

    #[test]
    fn guides_merged_scan_rows_and_preserves_a_multiline_cell() {
        let (grid, boxes, page) = fixture();
        let before = page.text.clone();
        assert_eq!(
            baseline(&page, &[], &boxes, &grid, &mut |_, _| false).unwrap_err(),
            Reason::UnmatchedText
        );
        let mut reads = 0;
        let (cells, assigned, chosen) = associate(&page, &[], &boxes, &grid, &mut |bounds| {
            reads += 1;
            crop_oracle(bounds)
        })
        .unwrap();
        assert_eq!((assigned, chosen, reads), (6, 0, 6));
        for (i, row) in cells.iter().enumerate() {
            assert_eq!(row[1].as_deref(), Some(format!("{i},75").as_str()));
        }
        assert_eq!(cells[2][0].as_deref(), Some("Frais 2\nsur justificatif"));
        assert_eq!(page.text, before);
    }

    #[test]
    fn rejects_wrong_numbers_coverage_loss_overlapping_boxes_and_extra_native_text() {
        let (grid, mut boxes, page) = fixture();
        assert_eq!(
            associate(&page, &[], &boxes, &grid, &mut |b| {
                if b[0] >= 0.5 {
                    Some("9,99".into())
                } else {
                    crop_oracle(b)
                }
            })
            .unwrap_err(),
            Reason::ConflictingText
        );
        assert!(associate(&page, &[], &boxes, &grid, &mut |_| None).is_err());
        let stray = Text {
            text: "Valeur native non confirmée".into(),
            bounds: [0.1, 0.68, 0.3, 0.71],
        };
        assert!(associate(&page, &[stray], &boxes, &grid, &mut crop_oracle).is_err());
        boxes[0] = Some([0.1, 0.2, 0.54, 0.3]);
        assert!(associate(&page, &[], &boxes, &grid, &mut |_| panic!("unchecked crop")).is_err());
    }

    #[test]
    fn hybrid_merged_header_keeps_unknown_slot_and_limits_ocr_to_missing_source() {
        let grid = topology(&[5, 7, 10, 8, 9, 6, 5, 48, 48, 6, 5, 48, 48, 6, 49]).unwrap();
        let boxes = [
            Some([0.1, 0.1, 0.9, 0.21]),
            Some([0.1, 0.24, 0.4, 0.34]),
            Some([0.5, 0.24, 0.9, 0.34]),
            None,
            Some([0.5, 0.39, 0.9, 0.65]),
        ];
        let header = [0.12, 0.12, 0.82, 0.18];
        let value = [0.54, 0.42, 0.8, 0.47];
        let text = [0.13, 0.25, 0.35, 0.30];
        let page = page(vec![
            line("Détail des frais", header),
            line("Repas 12,40", [0.12, 0.25, 0.8, 0.30]),
            line("12,40", value),
        ]);
        let native = [Text {
            text: "Repas".into(),
            bounds: text,
        }];
        let (cells, assigned, verified) = associate(&page, &native, &boxes, &grid, &mut |b| {
            assert!(b[0] >= 0.5);
            Some("12,40".into())
        })
        .unwrap();
        assert_eq!((assigned, verified), (4, 1));
        assert_eq!(cells[0], [Some("Détail des frais".into())]);
        assert_eq!(cells[1], [Some("Repas".into()), Some("12,40".into())]);
        assert_eq!(cells[2], [None, Some("12,40".into())]);
    }

    #[test]
    fn localizes_recurrent_columns_without_header_or_footer() {
        let mut lines = vec![
            line("Hors tableau", [0.0, 0.01, 0.99, 0.05]),
            line("Pied de page", [0.0, 0.90, 0.99, 0.95]),
        ];
        for (t, b) in [(0.24, 0.27), (0.31, 0.34), (0.40, 0.43), (0.50, 0.53)] {
            lines.extend([line("A", [0.2, t, 0.42, b]), line("B", [0.62, t, 0.82, b])]);
        }
        let crop = candidate(&page(lines), &[], [1000, 1000]).unwrap();
        assert!(crop.top > 50 && crop.bottom < 900);
        assert!(crop.left < 200 && crop.right > 820);
        let not_table = page(vec![
            line("Un texte", [0.1, 0.2, 0.9, 0.25]),
            line("Deux", [0.1, 0.3, 0.9, 0.35]),
            line("Trois", [0.1, 0.4, 0.9, 0.45]),
        ]);
        assert!(candidate(&not_table, &[], [1000, 1000]).is_none());
    }
}
