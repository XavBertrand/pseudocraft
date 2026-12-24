//! Conservative rectangular grids over observed, visible native strokes.
use super::{Cell, CellContent, Table};

const EPS: f32 = 0.3;
const MAX_STROKES: usize = 128;
const MAX_AXES: usize = 33;
const MAX_CELLS: usize = 512;
const MAX_RUNS: usize = 8_000;
pub type Bounds = [f32; 4];

#[derive(Clone, Copy, PartialEq)]
pub struct Stroke {
    pub from: [f32; 2],
    pub to: [f32; 2],
}

pub struct Run {
    pub bounds: Bounds,
    pub elements: Vec<usize>,
    pub merge_witness: bool,
}

#[derive(Default)]
pub struct GridResult {
    pub tables: Vec<Table>,
    // True even when there is no usable geometry for a rejected region.
    pub abstained: bool,
}

#[derive(Clone, Copy)]
struct Edge {
    vertical: bool,
    at: f32,
    start: f32,
    end: f32,
}

impl Edge {
    fn new(
        Stroke {
            from: [x, y],
            to: [a, b],
        }: Stroke,
    ) -> Option<Self> {
        if [x, y, a, b]
            .into_iter()
            .any(|v| !v.is_finite() || v.abs() > 32768.)
        {
            return None;
        }
        let (vertical, at, lo, hi) = if (x - a).abs() <= 0.01 && (y - b).abs() > EPS {
            (true, x, y.min(b), y.max(b))
        } else if (y - b).abs() <= 0.01 && (x - a).abs() > EPS {
            (false, y, x.min(a), x.max(a))
        } else {
            return None;
        };
        Some(Self {
            vertical,
            at,
            start: lo,
            end: hi,
        })
    }

    fn meets(self, other: Self) -> bool {
        if self.vertical == other.vertical {
            (self.at - other.at).abs() <= EPS
                && self.start <= other.end + EPS
                && other.start <= self.end + EPS
        } else {
            self.start - EPS <= other.at
                && other.at <= self.end + EPS
                && other.start - EPS <= self.at
                && self.at <= other.end + EPS
        }
    }
}

struct Groups(Vec<usize>);
impl Groups {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn root(&self, mut i: usize) -> usize {
        while self.0[i] != i {
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Coverage {
    None,
    Full,
    Partial,
}

fn coverage(edges: &[Edge], vertical: bool, at: f32, from: f32, to: f32) -> Coverage {
    let mut group: Vec<_> = edges
        .iter()
        .filter(|e| {
            e.vertical == vertical
                && (e.at - at).abs() <= EPS
                && e.end.min(to) - e.start.max(from) > 0.01
        })
        .collect();
    if group.is_empty() {
        return Coverage::None;
    }
    group.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Allow measurement tolerance on endpoints, never bridge an interior gap.
    let mut end = from;
    for (i, e) in group.into_iter().enumerate() {
        let tolerance = if i == 0 { EPS } else { 0.01 };
        if e.start > end + tolerance {
            return Coverage::Partial;
        }
        end = end.max(e.end);
        if end >= to - EPS {
            return Coverage::Full;
        }
    }
    Coverage::Partial
}

fn rails(edges: &[Edge], vertical: bool) -> Vec<f32> {
    let mut axes: Vec<_> = edges
        .iter()
        .filter(|e| e.vertical == vertical)
        .map(|e| e.at)
        .collect();
    axes.sort_by(f32::total_cmp);
    axes.dedup_by(|a, b| *a - *b <= EPS);
    axes
}

fn overlaps(a: Bounds, b: Bounds) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn contains(outer: Bounds, inner: Bounds) -> bool {
    inner[0] > outer[0] + EPS
        && inner[1] > outer[1] + EPS
        && inner[2] < outer[2] - EPS
        && inner[3] < outer[3] - EPS
}

/// A grid either has a unique, positively evidenced allocation or no table
/// claim is emitted. This never changes the source projection or its spans.
pub fn reconstruct(strokes: &[Stroke], runs: &[Run], complete: bool) -> GridResult {
    let abstain = || GridResult {
        tables: Vec::new(),
        abstained: true,
    };
    if strokes.is_empty() {
        return GridResult::default();
    }
    if strokes.len() > MAX_STROKES || runs.len() > MAX_RUNS {
        return abstain();
    }
    let Some(edges): Option<Vec<_>> = strokes.iter().copied().map(Edge::new).collect() else {
        return abstain();
    };
    if runs.iter().any(|r| {
        let [l, t, a, b] = r.bounds;
        r.elements.is_empty() || ![l, t, a, b].into_iter().all(f32::is_finite) || l >= a || t >= b
    }) {
        return abstain();
    }
    let mut seen = std::collections::BTreeSet::new();
    if runs
        .iter()
        .flat_map(|r| &r.elements)
        .any(|&id| !seen.insert(id))
    {
        return abstain();
    }
    let mut components = Groups::new(edges.len());
    for (a, e) in edges.iter().enumerate() {
        for (i, other) in edges[..a].iter().enumerate() {
            if e.meets(*other) {
                components.join(a, i);
            }
        }
    }
    let mut by_component = vec![Vec::new(); edges.len()];
    for (i, e) in edges.into_iter().enumerate() {
        by_component[components.root(i)].push(e);
    }
    let mut result = GridResult::default();
    let mut accepted: Vec<(Bounds, Table)> = Vec::new();
    for component in by_component {
        let (xs, ys) = (rails(&component, true), rails(&component, false));
        // A rectangle alone or an isolated underline isn't structural proof.
        if xs.len() < 3 || ys.len() < 3 {
            continue;
        }
        let area = [xs[0], ys[0], xs[xs.len() - 1], ys[ys.len() - 1]];
        // An unconnected short rule inside an otherwise closed grid is
        // counterevidence (e.g. an interrupted divider or a boxed inset).
        if strokes.iter().any(|s| {
            contains(
                area,
                [
                    s.from[0].min(s.to[0]),
                    s.from[1].min(s.to[1]),
                    s.from[0].max(s.to[0]),
                    s.from[1].max(s.to[1]),
                ],
            ) && !component
                .iter()
                .any(|e| Edge::new(*s).is_some_and(|o| e.meets(o)))
        }) {
            result.abstained = true;
            continue;
        }
        match grid(&component, &xs, &ys, area, runs, complete) {
            Some(table) => accepted.push((area, table)),
            None => result.abstained = true,
        }
    }
    let conflicts: Vec<_> = accepted
        .iter()
        .enumerate()
        .map(|(i, (a, _))| {
            accepted
                .iter()
                .enumerate()
                .any(|(j, (b, _))| i != j && overlaps(*a, *b))
        })
        .collect();
    for ((_, table), conflict) in accepted.into_iter().zip(conflicts) {
        if conflict {
            result.abstained = true;
        } else {
            result.tables.push(table);
        }
    }
    result.tables.sort_by_key(|t| {
        t.cells
            .iter()
            .filter_map(|c| match &c.content {
                CellContent::Elements(ids) => ids.first(),
                _ => None,
            })
            .min()
            .copied()
            .unwrap_or(usize::MAX)
    });
    result
}

/// The lines of `first` which `second` writes at the same height.
pub(crate) fn shared_lines(first: &[[f32; 2]], second: &[[f32; 2]]) -> usize {
    let mut seen: Vec<f32> = Vec::new();
    for &[top, bottom] in first {
        let middle = (top + bottom) / 2.;
        let tolerance = (bottom - top) / 2.;
        if seen.iter().all(|&m| (m - middle).abs() > tolerance)
            && second
                .iter()
                .any(|&[t, b]| ((t + b) / 2. - middle).abs() <= tolerance)
        {
            seen.push(middle);
        }
    }
    seen.len()
}

fn grid(
    edges: &[Edge],
    xs: &[f32],
    ys: &[f32],
    area: Bounds,
    runs: &[Run],
    complete: bool,
) -> Option<Table> {
    let (cols, rows) = (xs.len() - 1, ys.len() - 1);
    let n = rows.checked_mul(cols)?;
    if xs.len() > MAX_AXES
        || ys.len() > MAX_AXES
        || n > MAX_CELLS
        || xs.windows(2).chain(ys.windows(2)).any(|a| a[1] - a[0] < 2.)
        || n.saturating_mul(runs.len()) > 1_000_000
    {
        return None;
    }
    let index = |y, x| y * cols + x;
    let mut groups = Groups::new(n);
    let mut absent = Vec::new();
    for row in 0..rows {
        for (col, &x) in xs.iter().enumerate() {
            match coverage(edges, true, x, ys[row], ys[row + 1]) {
                Coverage::Full => {}
                Coverage::None if col > 0 && col < cols => {
                    groups.join(index(row, col - 1), index(row, col));
                    absent.push((true, col, row));
                }
                _ => return None,
            }
        }
    }
    for col in 0..cols {
        for (row, &y) in ys.iter().enumerate() {
            match coverage(edges, false, y, xs[col], xs[col + 1]) {
                Coverage::Full => {}
                Coverage::None if row > 0 && row < rows => {
                    groups.join(index(row - 1, col), index(row, col));
                    absent.push((false, row, col));
                }
                _ => return None,
            }
        }
    }
    let mut regions = vec![[usize::MAX, usize::MAX, 0, 0]; n];
    let mut counts = vec![0; n];
    for row in 0..rows {
        for col in 0..cols {
            let root = groups.root(index(row, col));
            let region = &mut regions[root];
            region[0] = region[0].min(col);
            region[1] = region[1].min(row);
            region[2] = region[2].max(col + 1);
            region[3] = region[3].max(row + 1);
            counts[root] += 1;
        }
    }
    let mut cells = Vec::new();
    for ([l, t, r, b], count) in regions.into_iter().zip(counts) {
        if count == 0 {
            continue;
        }
        if (r - l) * (b - t) != count {
            return None;
        }
        // Reject holes, retained internal rules and L-shaped candidate merges.
        if (l + 1..r).any(|x| (t..b).any(|y| !absent.contains(&(true, x, y))))
            || (t + 1..b).any(|y| (l..r).any(|x| !absent.contains(&(false, y, x))))
        {
            return None;
        }
        cells.push(([l, t, r, b], [xs[l], ys[t], xs[r], ys[b]], Vec::new()));
    }
    let mut present_cols = std::collections::BTreeSet::new();
    let mut present_rows = std::collections::BTreeSet::new();
    let mut corroborated = vec![false; absent.len()];
    // The middle of each line written in each cell.
    let mut lines = vec![Vec::<[f32; 2]>::new(); cells.len()];
    for run in runs.iter().filter(|r| overlaps(area, r.bounds)) {
        let (at, cell) = cells
            .iter_mut()
            .enumerate()
            .find(|(_, (_, bounds, _))| contains(*bounds, run.bounds))?;
        lines[at].push([run.bounds[1], run.bounds[3]]);
        let [l, t, _, _] = cell.0;
        present_rows.insert(t);
        present_cols.insert(l);
        cell.2.extend_from_slice(&run.elements);
        for (i, &(vertical, at, offset)) in absent.iter().enumerate() {
            let [l, t, r, b] = run.bounds;
            let evidence = if vertical {
                l + EPS < xs[at] && xs[at] < r - EPS && t > ys[offset] && b < ys[offset + 1]
            } else {
                t + EPS < ys[at] && ys[at] < b - EPS && l > xs[offset] && r < xs[offset + 1]
            };
            corroborated[i] |= run.merge_witness && evidence;
        }
    }
    // Two cells of one row written on the same two lines hold two rows which
    // no rule separates.
    for (a, first) in cells.iter().enumerate() {
        for (b, second) in cells.iter().enumerate().skip(a + 1) {
            if first.0[1] == second.0[1] && shared_lines(&lines[a], &lines[b]) >= 2 {
                return None;
            }
        }
    }
    // A missing divider alone does not prove a merge.
    if corroborated.into_iter().any(|b| !b) || present_rows.len() < 2 || present_cols.len() < 2 {
        return None;
    }
    let mut cells: Vec<_> = cells
        .into_iter()
        .map(|([l, t, r, b], bounds, mut ids)| {
            ids.sort_unstable();
            Cell {
                bounds,
                row: t as u32,
                column: l as u32,
                row_span: (b - t) as u32,
                column_span: (r - l) as u32,
                content: if !ids.is_empty() {
                    CellContent::Elements(ids)
                } else if complete {
                    CellContent::Empty
                } else {
                    CellContent::Uncertain
                },
            }
        })
        .collect();
    cells.sort_by_key(|c| (c.row, c.column));
    Some(Table {
        bounds: area,
        rows: rows as u32,
        columns: cols as u32,
        cells,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_header_requires_positive_crossing_and_keeps_body_amounts_atomic() {
        let edges = |interruption: bool| {
            let mut s: Vec<_> = [0., 20., 40.]
                .into_iter()
                .flat_map(|y| {
                    [
                        Stroke {
                            from: [0., y],
                            to: [30., y],
                        },
                        Stroke {
                            from: [30., y],
                            to: [90., y],
                        },
                    ]
                })
                .collect();
            s.extend([0., 90.].map(|x| Stroke {
                from: [x, 0.],
                to: [x, 40.],
            }));
            s.push(Stroke {
                from: [30., if interruption { 19.85 } else { 20. }],
                to: [30., 40.],
            });
            s
        };
        let runs = |crosses: bool| {
            [
                [10., 4., if crosses { 42. } else { 27. }, 10.],
                [4., 25., 20., 34.],
                [35., 25., 70., 34.],
            ]
            .into_iter()
            .enumerate()
            .map(|(i, bounds)| Run {
                bounds,
                elements: vec![i],
                merge_witness: true,
            })
            .collect::<Vec<_>>()
        };
        let result = reconstruct(&edges(false), &runs(true), true);
        let [table] = result.tables.as_slice() else {
            panic!("no positively proved header");
        };
        assert_eq!((table.rows, table.columns), (2, 2));
        assert_eq!(
            (table.cells[0].row_span, table.cells[0].column_span),
            (1, 2)
        );
        assert!(table.cells[0].content == CellContent::Elements(vec![0]));
        assert!(table.cells[2].content == CellContent::Elements(vec![2]));
        for outcome in [
            reconstruct(&edges(false), &runs(false), true),
            reconstruct(&edges(true), &runs(true), true),
        ] {
            assert!(outcome.tables.is_empty() && outcome.abstained);
        }
    }

    #[test]
    fn cross_boundary_run_preserves_the_unstructured_fallback() {
        let strokes: Vec<_> = (0..=2)
            .flat_map(|i| {
                let a = 40. * i as f32;
                [
                    Stroke {
                        from: [a, 0.],
                        to: [a, 80.],
                    },
                    Stroke {
                        from: [0., a],
                        to: [80., a],
                    },
                ]
            })
            .collect();
        let runs = [
            Run {
                bounds: [25., 10., 60., 20.],
                elements: vec![0],
                merge_witness: true,
            },
            Run {
                bounds: [10., 45., 25., 55.],
                elements: vec![1],
                merge_witness: true,
            },
            Run {
                bounds: [50., 45., 65., 55.],
                elements: vec![2],
                merge_witness: true,
            },
        ];
        let result = reconstruct(&strokes, &runs, true);
        assert!(result.tables.is_empty() && result.abstained);
    }

    /// Columns ruled without rules between their rows: one grid row would hold
    /// several rows of the document, so nothing is claimed.
    #[test]
    fn lines_aligned_across_cells_of_one_row_are_not_one_row() {
        let line = |from: [f32; 2], to: [f32; 2]| Stroke { from, to };
        let mut strokes: Vec<_> = [0., 20., 80.]
            .into_iter()
            .map(|y| line([0., y], [90., y]))
            .collect();
        strokes.extend([0., 45., 90.].map(|x| line([x, 0.], [x, 80.])));
        let run = |id: usize, x: f32, y: f32| Run {
            bounds: [x, y, x + 20., y + 8.],
            elements: vec![id],
            merge_witness: true,
        };
        let header = [run(0, 5., 6.), run(1, 50., 6.)];
        let stacked: Vec<_> = header
            .into_iter()
            .chain([
                run(2, 5., 26.),
                run(3, 5., 40.),
                run(4, 50., 26.),
                run(5, 50., 40.),
            ])
            .collect();
        let result = reconstruct(&strokes, &stacked, true);
        assert!(result.tables.is_empty() && result.abstained);
        // A wrapped label beside single values is one row.
        let wrapped = [
            run(0, 5., 6.),
            run(1, 50., 6.),
            run(2, 5., 26.),
            run(3, 5., 40.),
            run(4, 50., 33.),
        ];
        assert_eq!(reconstruct(&strokes, &wrapped, true).tables.len(), 1);
    }
}
