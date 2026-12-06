//! Independent raster and text checks for proposed Table Transformer cells.
use std::collections::BTreeMap;

use super::{Bounds, LocatedTable, area, owner, shared, valid};
use crate::ocr_preview::structure::{PageStructure, Source, StructuredLine};
use crate::ocr_preview::table_review::Text;

type Rail = (f32, Vec<[f32; 2]>);
pub(super) type Splits = BTreeMap<usize, Vec<(usize, StructuredLine)>>;

fn dark_rail(axis: usize, pos: u32, [lo, hi]: [f32; 2], pixels: &[u8], [w, h]: [u32; 2]) -> bool {
    let along = if axis == 0 { h } else { w };
    let length = (hi - lo) * along as f32;
    length >= 12.
        && (0..20)
            .filter(|&j| {
                let q = (lo * along as f32 + length * (j as f32 + 0.5) / 20.) as u32;
                let (x, y) = if axis == 0 { (pos, q) } else { (q, pos) };
                x < w && y < h && pixels[(y * w + x) as usize] < 110
            })
            .count()
            >= 18
}

fn rails(table: &LocatedTable, axis: usize) -> Vec<Rail> {
    let mut keys = table
        .cells
        .iter()
        .flat_map(|c| [c.bounds[axis], c.bounds[axis + 2]])
        .collect::<Vec<_>>();
    keys.sort_by(f32::total_cmp);
    keys.dedup();
    let other = 1 - axis;
    keys.into_iter()
        .map(|pos| {
            let segments = table
                .cells
                .iter()
                .filter(|c| c.bounds[axis] == pos || c.bounds[axis + 2] == pos)
                .map(|c| [c.bounds[other], c.bounds[other + 2]])
                .collect();
            (pos, segments)
        })
        .collect()
}

// Only move a separator to a single continuous cluster of dark pixels within
// a small, dimension- and grid-bounded distance. Two lines are not a vote.
fn snap_axis(table: &mut LocatedTable, axis: usize, pixels: &[u8], dims: [u32; 2]) -> Option<()> {
    let rails = rails(table, axis);
    let extent = dims[axis] as f32;
    let mut fixes = Vec::new();
    for (i, (center, segments)) in rails.iter().enumerate() {
        let left = i.checked_sub(1).map_or(1., |j| center - rails[j].0);
        let right = rails.get(i + 1).map_or(1., |r| r.0 - center);
        let width = ((0.22 * left.min(right) * extent)
            .min(0.008 * extent)
            .min(12.))
        .floor() as i32;
        let center_px = (*center * extent).round() as i32;
        let lo = (center_px - width).max(0);
        let hi = (center_px + width).min(dims[axis] as i32 - 1);
        let samples = (lo..=hi)
            .filter(|&pos| {
                segments
                    .iter()
                    .all(|&s| dark_rail(axis, pos as u32, s, pixels, dims))
            })
            .collect::<Vec<_>>();
        let first = *samples.first()?;
        let last = *samples.last()?;
        if samples.len() != (last - first + 1) as usize || last - first >= 7 {
            return None;
        }
        fixes.push((*center, ((first + last) / 2) as f32 / extent));
    }
    let apply = |bounds: &mut Bounds| {
        for j in [axis, axis + 2] {
            if let Some((_, new)) = fixes.iter().find(|(old, _)| *old == bounds[j]) {
                bounds[j] = *new;
            }
        }
    };
    apply(&mut table.bounds);
    for cell in &mut table.cells {
        apply(&mut cell.bounds);
    }
    Some(())
}

pub(super) fn snap(table: &LocatedTable, pixels: &[u8], dims: [u32; 2]) -> Option<LocatedTable> {
    let mut snapped = table.clone();
    snap_axis(&mut snapped, 0, pixels, dims)?;
    snap_axis(&mut snapped, 1, pixels, dims)?;
    // Re-check the actual final edges after both axes move.
    (valid(snapped.bounds)
        && snapped.cells.iter().all(|c| valid(c.bounds))
        && (0..2).all(|axis| {
            rails(&snapped, axis).into_iter().all(|(p, segments)| {
                segments.into_iter().all(|s| {
                    dark_rail(
                        axis,
                        (p * dims[axis] as f32).round() as u32,
                        s,
                        pixels,
                        dims,
                    )
                })
            })
        }))
    .then_some(snapped)
}

pub(super) fn split(
    table: &LocatedTable,
    line: &StructuredLine,
    native: &[Text],
    raster_text: &mut impl FnMut(Bounds) -> Option<String>,
) -> Option<Vec<(usize, StructuredLine)>> {
    if line.source != Source::Ocr || shared(table.bounds, line.bounds) < 0.95 * area(line.bounds) {
        return None;
    }
    let [l, t, r, b] = line.bounds;
    let mut regions = table
        .cells
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let [cl, ct, cr, cb] = c.bounds;
            let rect = [l.max(cl), t.max(ct), r.min(cr), b.min(cb)];
            (valid(rect) && rect[3] - rect[1] >= 0.8 * (b - t)).then_some((i, rect))
        })
        .collect::<Vec<_>>();
    regions.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    let (first, _) = regions.first()?;
    if regions.len() < 2
        || regions.len() > 8
        || regions
            .iter()
            .any(|(i, _)| table.cells[*i].row != table.cells[*first].row || table.cells[*i].rs != 1)
        || regions.windows(2).any(|p| p[0].1[2] > p[1].1[0])
    {
        return None;
    }
    // Locate the exact start/end keys of every non-whitespace token once,
    // preserving accents, case, punctuation, and the original repeated words.
    let mut starts = Vec::new();
    let mut beginning = true;
    for (i, ch) in line.text.char_indices() {
        if beginning && !ch.is_whitespace() {
            starts.push(i);
        }
        beginning = ch.is_whitespace();
    }
    starts.push(line.text.len());
    let mut at = 0;
    let mut out = Vec::new();
    for (i, bounds) in regions {
        let mut positioned = native.iter().filter(|n| {
            valid(n.bounds)
                && owner(table, n.bounds) == Some(i)
                && shared(n.bounds, bounds) >= 0.85 * area(n.bounds)
        });
        let candidate = positioned.next();
        if positioned.next().is_some() {
            return None;
        }
        let unique = candidate;
        let (reading, supplied_bounds) = match unique {
            Some(n) => (n.text.clone(), n.bounds),
            None => (raster_text(bounds)?, bounds),
        };
        let tokens = reading.split_whitespace().count();
        if tokens == 0 {
            return None;
        }
        let next = at + tokens;
        let literal = line
            .text
            .get(*starts.get(at)?..*starts.get(next)?)?
            .trim_end();
        if !reading.split_whitespace().eq(literal.split_whitespace()) {
            return None;
        }
        out.push((
            i,
            StructuredLine {
                text: literal.to_owned(),
                bounds: supplied_bounds,
                source: if unique.is_some() {
                    Source::Native
                } else {
                    Source::Ocr
                },
                start: 0,
                end: 0,
            },
        ));
        at = next;
    }
    (at + 1 == starts.len()).then_some(out)
}

/// Rebuild the projection only after a fully corroborated table has been
/// retained. Everything outside the split keeps its old bytes and order.
pub(super) fn apply(page: &mut PageStructure, splits: Splits, tables: &mut [LocatedTable]) {
    if splits.is_empty() {
        return;
    }
    let old = std::mem::take(&mut page.lines);
    let mut mapping = vec![0; old.len()];
    let mut splits = splits;
    page.text.clear();
    let mut emit = |id, mut line: StructuredLine| {
        if !page.lines.is_empty() {
            page.text.push('\n');
        }
        line.start = page.text.len();
        page.text.push_str(&line.text);
        line.end = page.text.len();
        if id >= mapping.len() {
            mapping.resize(id + 1, 0);
        }
        mapping[id] = page.lines.len();
        page.lines.push(line);
    };
    for (i, line) in old.into_iter().enumerate() {
        if let Some(parts) = splits.remove(&i) {
            for (id, part) in parts {
                emit(id, part);
            }
        } else {
            emit(i, line);
        }
    }
    for table in tables {
        for cell in &mut table.cells {
            for id in &mut cell.lines {
                *id = mapping[*id];
            }
        }
    }
    page.table_candidate = None; // It held indices into the old lines.
}
