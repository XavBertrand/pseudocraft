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

struct Visible<'a> {
    pixels: &'a [u8],
    dims: [u32; 2],
    strokes: &'a [[[f32; 2]; 2]],
}

impl Visible<'_> {
    fn has_stroke(&self, axis: usize, pos: u32, [lo, hi]: [f32; 2]) -> bool {
        let scale = self.dims[axis] as f32;
        let other = 1 - axis;
        self.strokes.iter().any(|[a, b]| {
            (a[axis] - b[axis]).abs() <= 0.00002
                && (a[axis] * scale - pos as f32).abs() <= 2.
                && hi.min(a[other].max(b[other])) - lo.max(a[other].min(b[other]))
                    >= 0.85 * (hi - lo)
        })
    }

    fn contrast(&self, axis: usize, pos: u32, [lo, hi]: [f32; 2]) -> bool {
        let along = self.dims[1 - axis];
        let length = (hi - lo) * along as f32;
        let side = self.dims[axis];
        if pos < 4 || pos + 4 >= side || length < 16. {
            return false;
        }
        let sample = |p, q| {
            let (x, y) = if axis == 0 { (p, q) } else { (q, p) };
            i16::from(self.pixels[(y * self.dims[0] + x) as usize])
        };
        let mut rising = 0;
        let mut falling = 0;
        for j in 0..20 {
            let q = (lo * along as f32 + length * (j as f32 + 0.5) / 20.) as u32;
            if q >= along {
                return false;
            }
            let left = [sample(pos - 4, q), sample(pos - 2, q)];
            let right = [sample(pos + 2, q), sample(pos + 4, q)];
            // Stable colour on both flanks, not just a stripe of ink.
            if (left[0] - left[1]).abs() > 10 || (right[0] - right[1]).abs() > 10 {
                continue;
            }
            let diff = (right[0] + right[1] - left[0] - left[1]) / 2;
            rising += usize::from(diff >= 14);
            falling += usize::from(diff <= -14);
        }
        let min = if self.has_stroke(axis, pos, [lo, hi]) {
            16
        } else {
            18
        };
        rising.max(falling) >= min
    }

    fn matches(&self, axis: usize, pos: u32, segment: [f32; 2]) -> bool {
        dark_rail(axis, pos, segment, self.pixels, self.dims) || self.contrast(axis, pos, segment)
    }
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
fn snap_axis(
    table: &mut LocatedTable,
    axis: usize,
    visible: &Visible<'_>,
    contrast: bool,
) -> Option<()> {
    let rails = rails(table, axis);
    let dims = visible.dims;
    let extent = dims[axis] as f32;
    let matches = |pos, segment| {
        if contrast {
            visible.matches(axis, pos, segment)
        } else {
            dark_rail(axis, pos, segment, visible.pixels, dims)
        }
    };
    let mut fixes = Vec::new();
    for (i, (center, segments)) in rails.iter().enumerate() {
        let left = i.checked_sub(1).map_or(1., |j| center - rails[j].0);
        let right = rails.get(i + 1).map_or(1., |r| r.0 - center);
        let (fraction, maximum) = if contrast { (0.014, 25.) } else { (0.008, 12.) };
        let width = ((0.22 * left.min(right) * extent)
            .min(fraction * extent)
            .min(maximum))
        .floor() as i32;
        let center_px = (*center * extent).round() as i32;
        // A competing edge just outside the displacement budget still
        // prevents disambiguation (for example opposite sides of a gutter).
        let guard = if contrast {
            ((0.35 * left.min(right) * extent) as i32)
                .min(width + 8)
                .max(width)
        } else {
            width
        };
        let lo = (center_px - guard).max(0);
        let hi = (center_px + guard).min(dims[axis] as i32 - 1);
        let samples = (lo..=hi)
            .filter(|&pos| segments.iter().all(|&s| matches(pos as u32, s)))
            .collect::<Vec<_>>();
        let first = *samples.first()?;
        let last = *samples.last()?;
        let chosen = (first + last) / 2;
        if samples.len() != (last - first + 1) as usize
            || last - first >= 7
            || (chosen - center_px).abs() > width
        {
            return None;
        }
        fixes.push((*center, chosen as f32 / extent));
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
    snap_with(
        table,
        &Visible {
            pixels,
            dims,
            strokes: &[],
        },
        false,
    )
}

pub(super) fn snap_contrast(
    table: &LocatedTable,
    pixels: &[u8],
    dims: [u32; 2],
    strokes: &[[[f32; 2]; 2]],
) -> Option<LocatedTable> {
    snap_with(
        table,
        &Visible {
            pixels,
            dims,
            strokes,
        },
        true,
    )
}

fn snap_with(table: &LocatedTable, visible: &Visible<'_>, contrast: bool) -> Option<LocatedTable> {
    let mut snapped = table.clone();
    snap_axis(&mut snapped, 0, visible, contrast)?;
    snap_axis(&mut snapped, 1, visible, contrast)?;
    (valid(snapped.bounds)
        && snapped.cells.iter().all(|c| valid(c.bounds))
        && (0..2).all(|axis| {
            rails(&snapped, axis).into_iter().all(|(p, segments)| {
                let pos = (p * visible.dims[axis] as f32).round() as u32;
                segments.into_iter().all(|s| {
                    if contrast {
                        visible.matches(axis, pos, s)
                    } else {
                        dark_rail(axis, pos, s, visible.pixels, visible.dims)
                    }
                })
            })
        }))
    .then_some(snapped)
}

/// Independent, positioned native fragments must not cross a proposed
/// boundary. An almost empty table or a single populated column is not
/// enough evidence to promote a colour transition to a grid.
pub(super) fn text_support(
    table: &LocatedTable,
    native: &[Text],
    lines: &[StructuredLine],
) -> bool {
    let mut rows = std::collections::BTreeSet::new();
    let mut cols = std::collections::BTreeSet::new();
    let mut cells = std::collections::BTreeSet::new();
    let boxes = if native.is_empty() {
        lines
            .iter()
            .filter(|l| !l.text.trim().is_empty())
            .map(|l| l.bounds)
            .collect()
    } else {
        native
            .iter()
            .filter(|l| !l.text.trim().is_empty())
            .map(|l| l.bounds)
            .collect::<Vec<_>>()
    };
    for b in boxes
        .into_iter()
        .filter(|b| valid(*b) && shared(table.bounds, *b) >= 0.2 * area(*b))
    {
        let Some(i) = owner(table, b) else {
            if !native.is_empty() {
                return false;
            }
            continue;
        };
        let c = &table.cells[i];
        if c.rs == 1 && c.cs == 1 {
            rows.insert(c.row);
            cols.insert(c.col);
            cells.insert(i);
        }
    }
    cells.len() >= 4 && rows.len() >= 2 && cols.len() >= 2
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
