//! Reconstruct rectangular faces from the worker's existing display raster.
//! The detector supplies a search region, never the number of rows or columns.
use super::{Bounds, LocatedCell, LocatedTable, area, shared};

const MAX_PIXELS: usize = 6_000_000;
const MAX_CELLS: usize = 256;
const JOIN: u32 = 4;
const MIN_RUN: usize = 19;

#[derive(Clone, Copy)]
struct Face([u32; 4]);

/// Build only long, narrow dark rails. The flanks prevent a coloured fill
/// from being read as a solid set of parallel borders. Allow short pixel gaps
/// within a rail but do not attempt to bridge spaces between rows.
fn barriers(pixels: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut mask = vec![0; pixels.len()];
    for vertical in [false, true] {
        let (along, across, step, stride) = if vertical { (h, w, w, 1) } else { (w, h, 1, w) };
        for rail in 3..across.saturating_sub(3) {
            let at = |i| rail * stride + i * step;
            let mut start = None;
            let mut last = 0;
            let mut flush = |first, last| {
                if last + 1 - first >= MIN_RUN {
                    for pos in first..=last {
                        mask[at(pos)] = 1;
                    }
                }
            };
            for i in 0..along {
                let k = at(i);
                let px = pixels[k];
                if px >= 225
                    || pixels[k - 3 * stride].saturating_sub(px) <= 10
                    || pixels[k + 3 * stride].saturating_sub(px) <= 10
                {
                    continue;
                }
                if let Some(first) = start
                    && i - last > 5
                {
                    flush(first, last);
                    start = None;
                }
                start.get_or_insert(i);
                last = i;
            }
            if let Some(first) = start {
                flush(first, last);
            }
        }
    }
    mask
}

fn faces(pixels: &[u8], [w, h]: [u32; 2]) -> Option<Vec<Face>> {
    let w = w as usize;
    let h = h as usize;
    let size = w.checked_mul(h)?;
    if size != pixels.len() || size > MAX_PIXELS || w < 32 || h < 32 {
        return None;
    }
    let mut seen = barriers(pixels, w, h);
    let mut stack = Vec::new();
    let mut found = Vec::new();
    for seed in 0..size {
        if seen[seed] != 0 {
            continue;
        }
        seen[seed] = 1;
        stack.push(seed);
        let (mut l, mut r, mut t, mut b) = (seed % w, seed % w, seed / w, seed / w);
        let mut count = 0usize;
        while let Some(i) = stack.pop() {
            let x = i % w;
            let y = i / w;
            count += 1;
            l = l.min(x);
            r = r.max(x);
            t = t.min(y);
            b = b.max(y);
            let mut add = |j| {
                if seen[j] == 0 {
                    seen[j] = 1;
                    stack.push(j);
                }
            };
            if x > 0 {
                add(i - 1);
            }
            if x + 1 < w {
                add(i + 1);
            }
            if y > 0 {
                add(i - w);
            }
            if y + 1 < h {
                add(i + w);
            }
        }
        let (width, height) = (r + 1 - l, b + 1 - t);
        if l == 0
            || t == 0
            || r + 1 == w
            || b + 1 == h
            || width < 14
            || height < 10
            || count * 10 < width * height * 9
        {
            continue;
        }
        found.push(Face([l as u32, t as u32, (r + 1) as u32, (b + 1) as u32]));
        if found.len() > MAX_CELLS {
            return None;
        }
    }
    Some(found)
}

fn axes(mut v: Vec<u32>) -> Vec<u32> {
    v.sort_unstable();
    let mut out = Vec::new();
    let mut start = 0;
    while start < v.len() {
        let end = start + v[start..].partition_point(|&x| x - v[start] <= JOIN);
        out.push((v[start] + v[end - 1]) / 2);
        start = end;
    }
    out
}

fn nearest(v: &[u32], x: u32) -> Option<usize> {
    v.iter()
        .enumerate()
        .min_by_key(|(_, p)| p.abs_diff(x))
        .filter(|(_, p)| p.abs_diff(x) <= JOIN)
        .map(|(i, _)| i)
}
fn adjoining(Face(a): Face, Face(b): Face) -> bool {
    (0..2).any(|axis| {
        let o = 1 - axis;
        a[axis]
            .abs_diff(b[axis + 2])
            .min(a[axis + 2].abs_diff(b[axis]))
            <= JOIN
            && a[o + 2].min(b[o + 2]).saturating_sub(a[o].max(b[o])) >= 6
    })
}

fn joint(c: &[Face]) -> Option<LocatedTable> {
    if c.len() < 4 {
        return None;
    }
    let xs = axes(c.iter().flat_map(|f| [f.0[0], f.0[2]]).collect());
    let ys = axes(c.iter().flat_map(|f| [f.0[1], f.0[3]]).collect());
    let (cols, rows) = (xs.len() - 1, ys.len() - 1);
    if !(2..=16).contains(&cols) || !(2..=32).contains(&rows) {
        return None;
    }
    let mut covered = vec![false; cols * rows];
    let mut cells = Vec::new();
    for &Face([l, t, r, b]) in c {
        let (x, y, x2, y2) = (
            nearest(&xs, l)?,
            nearest(&ys, t)?,
            nearest(&xs, r)?,
            nearest(&ys, b)?,
        );
        if x >= x2 || y >= y2 {
            return None;
        }
        for yy in y..y2 {
            for xx in x..x2 {
                if std::mem::replace(&mut covered[yy * cols + xx], true) {
                    return None;
                }
            }
        }
        cells.push(LocatedCell {
            bounds: [xs[x] as f32, ys[y] as f32, xs[x2] as f32, ys[y2] as f32],
            row: y,
            col: x,
            rs: y2 - y,
            cs: x2 - x,
            lines: Vec::new(),
        });
    }
    // A few absent slots at the outer edge (often above a row label)
    // can remain empty only after the caller verifies the raster and text.
    let mut holes = 0;
    for y in 0..rows {
        for x in 0..cols {
            if covered[y * cols + x] {
                continue;
            }
            if x != 0 && x + 1 != cols && y != 0 && y + 1 != rows {
                return None;
            }
            holes += 1;
            cells.push(LocatedCell {
                bounds: [
                    xs[x] as f32,
                    ys[y] as f32,
                    xs[x + 1] as f32,
                    ys[y + 1] as f32,
                ],
                row: y,
                col: x,
                rs: 1,
                cs: 1,
                lines: Vec::new(),
            });
        }
    }
    if holes > 3 || holes * 12 > covered.len() {
        return None;
    }
    Some(LocatedTable {
        bounds: [
            *xs.first()? as f32,
            *ys.first()? as f32,
            *xs.last()? as f32,
            *ys.last()? as f32,
        ],
        rows,
        cols,
        cells,
    })
}

/// Repeated bands are independent physical rectangles sharing a column
/// partition. Gaps are not cells and remain outside the text ownership map.
fn bands(mut faces: Vec<Face>) -> Option<LocatedTable> {
    faces.sort_by_key(|r| (r.0[1], r.0[0]));
    let mut rows: Vec<Vec<Face>> = Vec::new();
    for f in faces {
        if let Some(row) = rows.last_mut()
            && row[0].0[1].abs_diff(f.0[1]) <= JOIN
            && row[0].0[3].abs_diff(f.0[3]) <= JOIN
        {
            row.push(f);
        } else {
            rows.push(vec![f]);
        }
    }
    if !(3..=32).contains(&rows.len()) {
        return None;
    }
    for row in &mut rows {
        row.sort_by_key(|r| r.0[0]);
    }
    let cols = rows[0].len();
    if !(2..=16).contains(&cols) {
        return None;
    }
    let basis = &rows[0];
    let mut previous: Option<[u32; 4]> = None;
    let mut cells = Vec::new();
    for (row, f) in rows.iter().enumerate() {
        if f.len() != cols || f.windows(2).any(|a| a[0].0[2].abs_diff(a[1].0[0]) > JOIN) {
            return None;
        }
        if let Some(p) = previous {
            let gap = f[0].0[1].checked_sub(p[3])?;
            let height = (p[3] - p[1]).min(f[0].0[3] - f[0].0[1]);
            if gap <= JOIN || gap * 2 > height + 4 {
                return None;
            }
        }
        previous = Some(f[0].0);
        for (col, &Face(r)) in f.iter().enumerate() {
            if r[0].abs_diff(basis[col].0[0]) > JOIN || r[2].abs_diff(basis[col].0[2]) > JOIN {
                return None;
            }
            cells.push(LocatedCell {
                bounds: r.map(|v| v as f32),
                row,
                col,
                rs: 1,
                cs: 1,
                lines: Vec::new(),
            });
        }
    }
    Some(LocatedTable {
        bounds: [
            basis.first()?.0[0] as f32,
            basis.first()?.0[1] as f32,
            basis.last()?.0[2] as f32,
            previous?[3] as f32,
        ],
        rows: rows.len(),
        cols,
        cells,
    })
}

pub(super) struct Reconstruction {
    pub table: LocatedTable,
    pub method: &'static str,
    pub absent: Vec<(usize, usize)>,
}

pub(super) fn candidates(
    pixels: &[u8],
    dims: [u32; 2],
    core: Bounds,
) -> Option<Vec<Reconstruction>> {
    let faces = faces(pixels, dims)?;
    let norm = |b: Bounds| {
        [
            b[0] / dims[0] as f32,
            b[1] / dims[1] as f32,
            b[2] / dims[0] as f32,
            b[3] / dims[1] as f32,
        ]
    };
    let normalize = |mut t: LocatedTable| {
        t.bounds = norm(t.bounds);
        for c in &mut t.cells {
            c.bounds = norm(c.bounds);
        }
        t
    };
    // A padded region may include a frame outside the proposal. Require
    // nearly all of the group to overlap the original detected region.
    let admissible = |t: &LocatedTable| {
        shared(t.bounds, core) >= 0.87 * area(t.bounds)
            && t.cells.iter().all(|c| shared(c.bounds, core) > 0.)
    };
    if let Some(table) = bands(faces.clone()).map(normalize).filter(admissible) {
        return Some(vec![Reconstruction {
            table,
            method: "separatedBands",
            absent: Vec::new(),
        }]);
    }
    let mut left = (0..faces.len()).collect::<std::collections::BTreeSet<_>>();
    let mut hypotheses = Vec::new();
    while let Some(i) = left.pop_first() {
        let mut component = vec![faces[i]];
        let mut at = 0;
        while at < component.len() {
            let found = left
                .iter()
                .copied()
                .filter(|&j| adjoining(component[at], faces[j]))
                .collect::<Vec<_>>();
            for j in found {
                left.remove(&j);
                component.push(faces[j]);
            }
            at += 1;
        }
        if let Some(t) = joint(&component) {
            let absent = t
                .cells
                .iter()
                .filter(|c| {
                    !component.iter().any(|f| {
                        f.0.iter()
                            .zip(c.bounds)
                            .all(|(&a, b)| (a as f32 - b).abs() <= JOIN as f32)
                    })
                })
                .map(|c| (c.row, c.col))
                .collect();
            let table = normalize(t);
            if admissible(&table) {
                hypotheses.push(Reconstruction {
                    table,
                    method: "rectangularFaces",
                    absent,
                });
            }
        }
    }
    Some(hypotheses)
}

pub(super) fn detect(pixels: &[u8], dims: [u32; 2], core: Bounds) -> Option<Reconstruction> {
    let [one] = candidates(pixels, dims, core)?.try_into().ok()?;
    Some(one)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(pixels: &mut [u8], w: usize, [l, t, r, b]: [usize; 4]) {
        for y in t..b {
            for x in l..r {
                pixels[y * w + x] = if x == l || x + 1 == r || y == t || y + 1 == b {
                    0
                } else {
                    200
                };
            }
        }
    }

    #[test]
    fn raster_faces_reconstruct_merges_without_model_rows() {
        let w = 360;
        let mut p = vec![255; w * 250];
        for b in [
            [20, 20, 180, 60],
            [179, 20, 320, 60],
            [20, 59, 100, 110],
            [99, 59, 180, 110],
            [179, 59, 320, 110],
            [20, 109, 100, 180],
            [99, 109, 180, 180],
            [179, 109, 320, 180],
        ] {
            outline(&mut p, w, b);
        }
        let r = detect(&p, [360, 250], [0.06, 0.07, 0.9, 0.73]).unwrap();
        assert_eq!(r.method, "rectangularFaces");
        assert_eq!((r.table.rows, r.table.cols, r.table.cells.len()), (3, 3, 8));
        assert!(
            r.table
                .cells
                .iter()
                .any(|c| c.row == 0 && c.col == 0 && c.cs == 2)
        );
        assert!(r.absent.is_empty());
    }

    #[test]
    fn bands_need_real_separators_and_can_keep_a_partially_detected_row() {
        let w = 360;
        let mut p = vec![255; w * 245];
        for y in [20, 75, 130, 185] {
            outline(&mut p, w, [25, y, 310, y + 43]);
            for i in y..y + 43 {
                p[i * w + 105] = 0;
            }
        }
        let core = [0.06, 0.07, 0.89, 0.89];
        let r = detect(&p, [360, 245], core).unwrap();
        assert_eq!(r.method, "separatedBands");
        assert_eq!((r.table.rows, r.table.cols, r.table.cells.len()), (4, 2, 8));
        // Identical boxes alone are not a table, even when neatly aligned.
        for y in [20, 75, 130, 185] {
            outline(&mut p, w, [25, y, 310, y + 43]);
        }
        assert!(detect(&p, [360, 245], core).is_none());
    }
}
