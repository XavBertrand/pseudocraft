//! Native reading within independently reconstructed cell contours. The PDF
//! layer is preferred only in a region provably free of raster objects, with
//! a spatial check that there is no visible ink left outside its fragments.
use super::{
    Bounds, LocatedTable, ReadingEvidence, area, cell_proof::Splits, owner, shared, valid,
};
use crate::ocr_preview::{
    structure::{Source, StructuredLine},
    table_review::Text,
};

struct Image<'a> {
    pixels: &'a [u8],
    dims: [u32; 2],
}

impl Image<'_> {
    fn interior(&self, b: Bounds) -> Option<[u32; 4]> {
        let [w, h] = self.dims;
        let [l, t, r, b] = b;
        let x0 = (l * w as f32).ceil() as u32 + 3;
        let y0 = (t * h as f32).ceil() as u32 + 3;
        let x1 = ((r * w as f32).floor() as u32).saturating_sub(3);
        let y1 = ((b * h as f32).floor() as u32).saturating_sub(3);
        (x0 < x1 && y0 < y1 && x1 <= w && y1 <= h).then_some([x0, y0, x1, y1])
    }
    fn white(&self, b: Bounds) -> bool {
        if !valid(b) {
            return true;
        }
        let [w, h] = self.dims;
        let x0 = (b[0] * w as f32).ceil() as u32;
        let y0 = (b[1] * h as f32).ceil() as u32;
        let x1 = (b[2] * w as f32).floor() as u32;
        let y1 = (b[3] * h as f32).floor() as u32;
        x0 >= x1
            || y0 >= y1
            || (y0..y1).all(|y| {
                self.pixels[(y * w + x0) as usize..(y * w + x1) as usize]
                    .iter()
                    .all(|&p| p >= 242)
            })
    }

    fn extends_only_into_whitespace(&self, line: Bounds, table: Bounds) -> bool {
        let [w, h] = self.dims;
        let edge = 4. / w.min(h) as f32;
        let [l, t, r, b] = line;
        let [a, c, d, e] = table;
        [
            [l, t, r, b.min(c - edge)],
            [l, t.max(e + edge), r, b],
            [l, t.max(c), r.min(a - edge), b.min(e)],
            [l.max(d + edge), t.max(c), r, b.min(e)],
        ]
        .into_iter()
        .all(|band| self.white(band))
    }

    fn gaps_are_empty(&self, table: &LocatedTable) -> bool {
        let eps = 3. / self.dims[1] as f32;
        let [l, _, r, _] = table.bounds;
        let mut spans = table
            .cells
            .iter()
            .map(|c| [c.bounds[1], c.bounds[3]])
            .collect::<Vec<_>>();
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let Some(first) = spans.first() else {
            return false;
        };
        let mut last = first[1];
        for [start, end] in spans.into_iter().skip(1) {
            if start > last + 2. * eps && !self.white([l, last + eps, r, start - eps]) {
                return false;
            }
            last = last.max(end);
        }
        true
    }

    fn proves(&self, b: Bounds, parts: &[&Text]) -> bool {
        let Some([l, t, r, b]) = self.interior(b) else {
            return false;
        };
        let [w, h] = self.dims;
        let width = (r - l) as usize;
        let height = (b - t) as usize;
        let Some(area) = width.checked_mul(height) else {
            return false;
        };
        if area > 400_000 || parts.len() > 80 {
            return false;
        }
        let mut hist = [0usize; 256];
        for y in t..b {
            let at = (y * w + l) as usize;
            for &x in &self.pixels[at..at + width] {
                hist[x as usize] += 1;
            }
        }
        let Some((bg, _)) = hist.iter().enumerate().max_by_key(|(_, n)| *n) else {
            return false;
        };
        let near = hist[bg.saturating_sub(8)..=(bg + 8).min(255)]
            .iter()
            .sum::<usize>();
        if near * 100 < area * 72 {
            return false;
        }
        let bg = bg as u8;
        let mut explained = vec![false; area];
        for n in parts {
            let [x0, y0, x1, y1] = n.bounds;
            let x0 = ((x0 * w as f32).floor() as u32).saturating_sub(2).max(l);
            let y0 = ((y0 * h as f32).floor() as u32).saturating_sub(2).max(t);
            let x1 = (((x1 * w as f32).ceil() as u32) + 2).min(r);
            let y1 = (((y1 * h as f32).ceil() as u32) + 2).min(b);
            if x0 >= x1 || y0 >= y1 {
                return false;
            }
            let mut ink = 0;
            for y in y0..y1 {
                let idx = ((y - t) * width as u32 + x0 - l) as usize;
                explained[idx..idx + (x1 - x0) as usize].fill(true);
                let idx = (y * w + x0) as usize;
                ink += self.pixels[idx..idx + (x1 - x0) as usize]
                    .iter()
                    .filter(|&&p| p.abs_diff(bg) > 22)
                    .count();
            }
            if ink < 2 {
                return false;
            }
        }
        // Do not miss a raster mark or a missing text line. Isolated
        // antialiasing pixels are tolerated; a connected stroke is not.
        let mut previous = vec![false; width];
        let mut unexplained = 0;
        for y in t..b {
            let mut left = false;
            for x in l..r {
                let j = (x - l) as usize;
                let out = !explained[(y - t) as usize * width + j]
                    && self.pixels[(y * w + x) as usize].abs_diff(bg) > 22;
                if out {
                    unexplained += 1;
                    if left || previous[j] || unexplained > 8 {
                        return false;
                    }
                }
                left = out;
                previous[j] = out;
            }
        }
        true
    }
}

/// Replace only the original table's contiguous projection range. The
/// replacement comes exclusively from indivisible native fragments; OCR
/// outside the region remains byte-for-byte identical. Callers keep the
/// conflict warning and require the usual approved-text export path.
pub(super) fn project(
    table: &mut LocatedTable,
    lines: &[StructuredLine],
    reading: &ReadingEvidence<'_>,
    absent: &[(usize, usize)],
    pixels: &[u8],
    dims: [u32; 2],
    next: &mut usize,
) -> Option<Splits> {
    let images = reading.known_images?;
    if reading.positioned.is_empty() || images.iter().any(|&r| shared(r, table.bounds) > 0.) {
        return None;
    }
    let mut by_cell = vec![Vec::<&Text>::new(); table.cells.len()];
    for n in reading.positioned {
        if !valid(n.bounds) {
            return None;
        }
        let intersect = shared(table.bounds, n.bounds);
        if intersect < 0.10 * area(n.bounds) {
            continue;
        }
        if n.text.trim().is_empty() || intersect < 0.94 * area(n.bounds) {
            return None;
        }
        let i = owner(table, n.bounds)?;
        let c = &table.cells[i];
        if absent.contains(&(c.row, c.col))
            || shared(c.bounds, n.bounds) < 0.94 * area(n.bounds)
            || by_cell[i]
                .iter()
                .any(|m| shared(m.bounds, n.bounds) >= 0.35 * area(m.bounds).min(area(n.bounds)))
        {
            return None;
        }
        by_cell[i].push(n);
    }
    let image = Image { pixels, dims };
    if !image.gaps_are_empty(table) {
        return None;
    }
    let mut claimed = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if !valid(l.bounds) {
            return None;
        }
        let overlap = shared(table.bounds, l.bounds);
        if overlap < 0.10 * area(l.bounds) {
            continue;
        }
        if !image.extends_only_into_whitespace(l.bounds, table.bounds) {
            return None;
        }
        claimed.push(i);
    }
    let first = *claimed.first()?;
    let last = *claimed.last()?;
    if last - first + 1 != claimed.len() {
        return None;
    }

    let mut output = Vec::new();
    let mut covered_rows = vec![false; table.rows];
    for (cell, parts) in table.cells.iter_mut().zip(&mut by_cell) {
        cell.lines.clear();
        if !image.proves(cell.bounds, parts) {
            return None;
        }
        if !parts.is_empty() {
            covered_rows[cell.row..cell.row + cell.rs].fill(true);
        }
        parts.sort_by(|a, b| {
            a.bounds[1]
                .total_cmp(&b.bounds[1])
                .then(a.bounds[0].total_cmp(&b.bounds[0]))
        });
        for part in parts {
            output.push((
                *next,
                StructuredLine {
                    text: part.text.clone(),
                    bounds: part.bounds,
                    source: Source::Native,
                    start: 0,
                    end: 0,
                },
            ));
            cell.lines.push(*next);
            *next += 1;
        }
    }
    if output.is_empty()
        || (!reading.allow_verified_empty_rows && !covered_rows.into_iter().all(|v| v))
    {
        return None;
    }
    let mut edits = Splits::new();
    for i in claimed {
        edits.insert(i, Vec::new());
    }
    edits.insert(first, output);
    Some(edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr_preview::{
        structure::{self, PageKind, SourceLine},
        tatr_review::{LocatedCell, cell_proof},
    };

    fn table() -> LocatedTable {
        let mut cells = Vec::new();
        for row in 0..2 {
            for col in 0..2 {
                let x = 0.1 + 0.4 * col as f32;
                let y = 0.1 + 0.4 * row as f32;
                cells.push(LocatedCell {
                    bounds: [x, y, x + 0.4, y + 0.4],
                    row,
                    col,
                    rs: 1,
                    cs: 1,
                    lines: Vec::new(),
                });
            }
        }
        LocatedTable {
            bounds: [0.1, 0.1, 0.9, 0.9],
            rows: 2,
            cols: 2,
            cells,
        }
    }

    fn fixture() -> (structure::PageStructure, Vec<Text>, Vec<u8>) {
        let l = |text: &str, bounds: Bounds| SourceLine {
            text: text.into(),
            bounds,
            source: Source::Ocr,
        };
        let page = structure::analyze(
            vec![
                l("Hors tableau", [0.2, 0.02, 0.4, 0.07]),
                l("Nom 74,inexact", [0.2, 0.25, 0.75, 0.32]),
                l("Autre 18,confondu", [0.25, 0.65, 0.75, 0.72]),
            ],
            PageKind::Mixed,
        );
        let mut ink = vec![235; 200 * 200];
        let parts = table()
            .cells
            .iter()
            .zip(["Maëlle", "74,52", "Noyers", "18,69"])
            .map(|(c, text)| {
                let [l, t, _, _] = c.bounds;
                let bounds = [l + 0.09, t + 0.12, l + 0.33, t + 0.24];
                let x = (bounds[0] * 200.) as usize + 4;
                let y = (bounds[1] * 200.) as usize + 4;
                ink[y * 200 + x..y * 200 + x + 12].fill(0);
                Text {
                    text: text.into(),
                    bounds,
                }
            })
            .collect();
        (page, parts, ink)
    }

    #[test]
    fn native_cell_text_replaces_conflicting_full_width_ocr_without_touching_other_lines() {
        let (mut page, parts, ink) = fixture();
        let evidence = ReadingEvidence {
            positioned: &parts,
            known_images: Some(&[]),
            allow_reflow: true,
            allow_verified_empty_rows: false,
        };
        let mut table = table();
        let mut next = page.lines.len();
        let patch = project(
            &mut table,
            &page.lines,
            &evidence,
            &[],
            &ink,
            [200, 200],
            &mut next,
        )
        .unwrap();
        cell_proof::apply(&mut page, patch, std::slice::from_mut(&mut table));
        assert_eq!(page.text, "Hors tableau\nMaëlle\n74,52\nNoyers\n18,69");
        assert_eq!(
            table.cells.iter().map(|c| c.lines[0]).collect::<Vec<_>>(),
            [1, 2, 3, 4]
        );
        assert!(
            page.lines
                .iter()
                .all(|l| page.text.get(l.start..l.end) == Some(&l.text))
        );
    }

    #[test]
    fn an_ocr_box_can_overshoot_a_blank_margin_but_not_visible_content() {
        let (mut page, parts, mut ink) = fixture();
        // Keep a white margin beyond the audited table's right edge.
        for y in 0..200 {
            ink[y * 200 + 180..(y + 1) * 200].fill(255);
        }
        let row = page
            .lines
            .iter_mut()
            .find(|line| line.text.contains("inexact"))
            .unwrap();
        row.bounds[2] = 0.99;
        let evidence = ReadingEvidence {
            positioned: &parts,
            known_images: Some(&[]),
            allow_reflow: true,
            allow_verified_empty_rows: false,
        };
        assert!(
            project(
                &mut table(),
                &page.lines,
                &evidence,
                &[],
                &ink,
                [200, 200],
                &mut page.lines.len()
            )
            .is_some()
        );
        ink[55 * 200 + 190..55 * 200 + 195].fill(10);
        assert!(
            project(
                &mut table(),
                &page.lines,
                &evidence,
                &[],
                &ink,
                [200, 200],
                &mut page.lines.len()
            )
            .is_none()
        );
    }

    #[test]
    fn refuses_hidden_raster_fragments_and_incomplete_inventories() {
        let (page, parts, mut ink) = fixture();
        let try_with = |images, ink: &[u8]| {
            let evidence = ReadingEvidence {
                positioned: &parts,
                known_images: images,
                allow_reflow: true,
                allow_verified_empty_rows: false,
            };
            project(
                &mut table(),
                &page.lines,
                &evidence,
                &[],
                ink,
                [200, 200],
                &mut page.lines.len(),
            )
            .is_some()
        };
        assert!(!try_with(None, &ink));
        assert!(!try_with(Some(&[[0.12, 0.13, 0.18, 0.19]]), &ink));
        ink[35 * 200 + 31..35 * 200 + 40].fill(0);
        assert!(!try_with(Some(&[]), &ink));
    }
}
