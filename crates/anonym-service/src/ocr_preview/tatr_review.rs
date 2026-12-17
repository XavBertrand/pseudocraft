//! Table Transformer forecasts shapes; only existing, positioned text enters
//! the review. Raster evidence can corroborate a forecast, never a document's
//! overall coverage. All coordinates in this module are display fractions.
#![cfg_attr(not(windows), allow(dead_code))]

mod cell_proof;
mod native_cells;
#[cfg(any(windows, all(test, feature = "pdf-compat-research")))]
pub(super) mod quantity;
mod rectangles;
#[cfg(test)]
pub(crate) fn raster_table_for_test(
    pixels: &[u8],
    dims: [u32; 2],
    core: Bounds,
) -> Option<LocatedTable> {
    rectangles::detect(pixels, dims, core).map(|result| result.table)
}

use super::table_review::Text;
use super::{
    RasterRegion,
    structure::StructuredLine,
    tatr_runtime::{Box as Object, Class},
};
#[cfg(any(windows, all(test, feature = "pdf-compat-research")))]
use super::{structure::PageStructure, table_review::Hint};

type Bounds = [f32; 4];
const MAX_TABLES: usize = 6;
const MAX_PREVIEW_OCR_CELLS: usize = 24;

#[derive(Clone, Debug)]
pub(crate) struct LocatedCell {
    pub bounds: Bounds,
    pub row: usize,
    pub col: usize,
    pub rs: usize,
    pub cs: usize,
    pub lines: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct LocatedTable {
    pub bounds: Bounds,
    pub rows: usize,
    pub cols: usize,
    pub cells: Vec<LocatedCell>,
}

#[derive(Clone, Copy)]
pub(super) struct ReadingEvidence<'a> {
    pub positioned: &'a [Text],
    pub known_images: Option<&'a [Bounds]>,
    pub allow_reflow: bool,
    pub allow_verified_empty_rows: bool,
}

#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub status: &'static str,
    pub detected: usize,
    pub proposals: usize,
    pub corroborated: usize,
    pub issues: Vec<&'static str>,
    pub preview_ocr_cells: usize,
    pub split_lines: usize,
    pub adjusted_grids: usize,
    pub contrast_grids: usize,
    pub rectangular_grids: usize,
    pub banded_grids: usize,
    pub native_grids: usize,
    pub quantity_rows: usize,
    pub quantity_expected: usize,
}

impl Report {
    fn issue(&mut self, reason: &'static str) {
        if !self.issues.contains(&reason) {
            self.issues.push(reason);
        }
    }
}

fn valid([l, t, r, b]: Bounds) -> bool {
    l >= 0. && t >= 0. && r <= 1. && b <= 1. && l < r && t < b
}

fn area(a: Bounds) -> f32 {
    (a[2] - a[0]) * (a[3] - a[1])
}

fn shared(a: Bounds, b: Bounds) -> f32 {
    (a[2].min(b[2]) - a[0].max(b[0])).max(0.) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.)
}

fn center(b: Bounds, axis: usize) -> f32 {
    (b[axis] + b[axis + 2]) * 0.5
}

fn suppress_duplicates(mut boxes: Vec<Object>) -> Vec<Object> {
    boxes.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Object> = Vec::new();
    for candidate in boxes {
        if kept.iter().any(|o| {
            let common = shared(candidate.bounds, o.bounds);
            common >= 0.68 * (area(candidate.bounds) + area(o.bounds) - common)
        }) {
            continue;
        }
        kept.push(candidate);
    }
    kept
}

fn axes(boxes: Vec<Object>, axis: usize, outer: Bounds, limit: usize) -> Option<Vec<f32>> {
    let mut boxes = suppress_duplicates(boxes);

    boxes.sort_by(|a, b| center(a.bounds, axis).total_cmp(&center(b.bounds, axis)));
    if !(2..=limit).contains(&boxes.len()) {
        return None;
    }
    let mut rails = vec![outer[axis].min(boxes.first()?.bounds[axis])];
    for pair in boxes.windows(2) {
        let [a, b] = [pair[0].bounds, pair[1].bounds];
        let narrow = (a[axis + 2] - a[axis]).min(b[axis + 2] - b[axis]);
        if a[axis + 2] - b[axis] > 0.25 * narrow || b[axis] - a[axis + 2] > 0.6 * narrow {
            return None;
        }
        rails.push((a[axis + 2] + b[axis]) * 0.5);
    }
    rails.push(outer[axis + 2].max(boxes.last()?.bounds[axis + 2]));
    rails
        .windows(2)
        .all(|p| p[1] - p[0] >= 0.006)
        .then_some(rails)
}

fn topology(objects: &[Object]) -> Option<LocatedTable> {
    let source = objects
        .iter()
        .filter(|o| o.score >= 0.5 && valid(o.bounds))
        .copied()
        .collect::<Vec<_>>();
    let tables = suppress_duplicates(
        source
            .iter()
            .copied()
            .filter(|o| o.class == Class::Table)
            .collect(),
    );
    let [table] = tables.as_slice() else {
        return None;
    };
    let inside = |o: &&Object| shared(o.bounds, table.bounds) >= 0.55 * area(o.bounds);
    let select = |class| {
        source
            .iter()
            .filter(inside)
            .filter(|o| o.class == class)
            .copied()
            .collect()
    };
    let xs = axes(select(Class::Column), 0, table.bounds, 16)?;
    let ys = axes(select(Class::Row), 1, table.bounds, 32)?;
    let rows = ys.len() - 1;
    let cols = xs.len() - 1;
    let mut spans = vec![None; rows * cols];
    let mut occupied = vec![false; spans.len()];
    let rectangle =
        |r: usize, c: usize, rs: usize, cs: usize| [xs[c], ys[r], xs[c + cs], ys[r + rs]];
    for merge in source
        .iter()
        .filter(inside)
        .filter(|o| matches!(o.class, Class::SpanningCell | Class::ProjectedHeader))
    {
        let slots = (0..rows)
            .flat_map(|r| (0..cols).map(move |c| (r, c)))
            .filter(|&(r, c)| {
                let b = rectangle(r, c, 1, 1);
                shared(b, merge.bounds) >= 0.55 * area(b)
            })
            .collect::<Vec<_>>();
        let r = slots.iter().map(|x| x.0).min()?;
        let c = slots.iter().map(|x| x.1).min()?;
        let rs = slots.iter().map(|x| x.0).max()? - r + 1;
        let cs = slots.iter().map(|x| x.1).max()? - c + 1;
        if slots.len() != rs * cs {
            return None;
        }
        if slots.len() == 1 {
            continue;
        }
        for (y, x) in slots {
            if std::mem::replace(&mut occupied[y * cols + x], true) {
                return None;
            }
        }
        spans[r * cols + c] = Some((rs, cs));
    }
    let mut cells = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let i = r * cols + c;
            let (rs, cs) = if let Some(span) = spans[i] {
                span
            } else if occupied[i] {
                continue;
            } else {
                (1, 1)
            };
            cells.push(LocatedCell {
                bounds: rectangle(r, c, rs, cs),
                row: r,
                col: c,
                rs,
                cs,
                lines: Vec::new(),
            });
        }
    }
    Some(LocatedTable {
        bounds: rectangle(0, 0, rows, cols),
        rows,
        cols,
        cells,
    })
}

fn owner(table: &LocatedTable, b: Bounds) -> Option<usize> {
    let mut matches = table
        .cells
        .iter()
        .enumerate()
        .filter(|(_, c)| shared(c.bounds, b) >= 0.2 * area(b));
    let (i, c) = matches.next()?;
    (matches.next().is_none() && shared(c.bounds, b) >= 0.7 * area(b)).then_some(i)
}

fn associate(table: &mut LocatedTable, lines: &[StructuredLine]) -> Result<(), &'static str> {
    let mut occupied = vec![false; table.rows];
    for (i, line) in lines.iter().enumerate() {
        if !valid(line.bounds) || shared(table.bounds, line.bounds) < 0.2 * area(line.bounds) {
            continue;
        }
        let Some(cell) = owner(table, line.bounds) else {
            return Err("textCrossesCells");
        };
        if line.text.trim().is_empty() {
            return Err("unreadableText");
        }
        let c = &mut table.cells[cell];
        occupied[c.row..c.row + c.rs].fill(true);
        c.lines.push(i);
    }
    let filled = table.cells.iter().filter(|c| !c.lines.is_empty()).count();
    if filled < table.rows || !occupied.into_iter().all(|x| x) {
        return Err("uncoveredRows");
    }
    Ok(())
}

// On failure the caller discards the entire scratch table and split plan.
fn associate_by_cells(
    table: &mut LocatedTable,
    lines: &[StructuredLine],
    native: &[Text],
    split_ids: &mut usize,
    mut read_cell: impl FnMut(Bounds) -> Option<String>,
) -> Option<cell_proof::Splits> {
    let mut splits = cell_proof::Splits::new();
    let mut occupied = vec![false; table.rows];
    for c in &mut table.cells {
        c.lines.clear();
    }
    for (i, line) in lines.iter().enumerate() {
        if !valid(line.bounds) || shared(table.bounds, line.bounds) == 0. {
            continue;
        }
        let overlap = shared(table.bounds, line.bounds) / area(line.bounds);
        if overlap < 0.95 || line.text.trim().is_empty() {
            return None;
        }
        if let Some(cell) = owner(table, line.bounds) {
            let c = &mut table.cells[cell];
            occupied[c.row..c.row + c.rs].fill(true);
            c.lines.push(i);
        } else {
            let parts = cell_proof::split(table, line, native, &mut read_cell)?;
            let mut selected = Vec::new();
            for (cell, part) in parts {
                let c = &mut table.cells[cell];
                occupied[c.row..c.row + c.rs].fill(true);
                let id = *split_ids;
                c.lines.push(id);
                selected.push((id, part));
                *split_ids += 1;
            }
            splits.insert(i, selected);
        }
    }
    (!splits.is_empty()
        && occupied.into_iter().all(|v| v)
        && table.cells.iter().filter(|c| !c.lines.is_empty()).count() >= table.rows)
        .then_some(splits)
}

fn affine(b: Bounds, within: Bounds) -> Bounds {
    let [l, t, r, bt] = within;
    [
        l + b[0] * (r - l),
        t + b[1] * (bt - t),
        l + b[2] * (r - l),
        t + b[3] * (bt - t),
    ]
}

fn crop([l, t, r, b]: Bounds, [w, h]: [u32; 2], margin: f32) -> Option<RasterRegion> {
    let dx = (r - l) * margin;
    let dy = (b - t) * margin;
    let region = RasterRegion {
        left: ((l - dx).max(0.) * w as f32).floor() as u32,
        top: ((t - dy).max(0.) * h as f32).floor() as u32,
        right: ((r + dx).min(1.) * w as f32).ceil() as u32,
        bottom: ((b + dy).min(1.) * h as f32).ceil() as u32,
    };
    (region.w() >= 32 && region.h() >= 32).then_some(region)
}

fn blank_cell(b: Bounds, pixels: &[u8], dims: [u32; 2]) -> bool {
    uniform_cell(b, pixels, dims, 242, 255)
}

fn uniform_cell(b: Bounds, pixels: &[u8], [w, h]: [u32; 2], floor: u8, variation: u8) -> bool {
    let [l, t, r, b] = b;
    let x0 = (l * w as f32).ceil() as u32 + 3;
    let x1 = ((r * w as f32).floor() as u32).saturating_sub(3);
    let y0 = (t * h as f32).ceil() as u32 + 3;
    let y1 = ((b * h as f32).floor() as u32).saturating_sub(3);
    if x0 >= x1 || y0 >= y1 || x1 > w || y1 > h {
        return false;
    }
    let reference = pixels[(y0 * w + x0) as usize];
    (y0..y1).all(|y| {
        pixels[(y * w + x0) as usize..(y * w + x1) as usize]
            .iter()
            .all(|&p| p >= floor && p.abs_diff(reference) <= variation)
    })
}

fn bordered(cell: Bounds, pixels: &[u8], [w, h]: [u32; 2]) -> bool {
    // One coherent pixel rail per edge, not separately cherry-picked dark
    // pixels at arbitrary depths. Intersections alone cannot pass.
    let [l, t, r, b] = cell;
    let edge = |vertical: bool, fixed: f32, lo: f32, hi: f32| {
        let (axis, along) = if vertical { (w, h) } else { (h, w) };
        let axis_pos = (fixed * axis as f32).round() as i32;
        let start = lo * along as f32;
        let len = (hi - lo) * along as f32;
        len >= 10.
            && (-3..=3).any(|d| {
                let p = axis_pos + d;
                if p < 0 || p >= axis as i32 {
                    return false;
                }
                (0..16)
                    .filter(|&j| {
                        let q = (start + len * (j as f32 + 0.5) / 16.).floor() as u32;
                        if q >= along {
                            return false;
                        }
                        let at = if vertical {
                            q * w + p as u32
                        } else {
                            p as u32 * w + q
                        };
                        pixels[at as usize] < 110
                    })
                    .count()
                    >= 14
            })
    };
    edge(true, l, t, b) && edge(true, r, t, b) && edge(false, t, l, r) && edge(false, b, l, r)
}

#[cfg(any(windows, all(test, feature = "pdf-compat-research")))]
pub(super) fn analyze(
    models: &mut super::tatr_runtime::Models,
    frame: &super::frame::Frame,
    page: &mut PageStructure,
    reading: ReadingEvidence<'_>,
    strokes: &[[[f32; 2]; 2]],
    mut read_cell: impl FnMut(Bounds) -> Option<String>,
) -> (Vec<Hint>, Vec<LocatedTable>, Report) {
    let native = reading.positioned;
    let allow_splits = reading.allow_reflow;
    let dims = frame.dimensions();
    let Some(boxes) = models.detect(frame.pixels(), dims) else {
        return (
            Vec::new(),
            Vec::new(),
            Report {
                status: "inferenceUnavailable",
                ..Default::default()
            },
        );
    };
    let candidates = suppress_duplicates(
        boxes
            .into_iter()
            .filter(|b| b.class == Class::Table && b.score >= 0.65 && valid(b.bounds))
            .collect(),
    );
    let mut info = Report {
        status: "reviewOnly",
        detected: candidates.len(),
        ..Default::default()
    };
    let mut hints = Vec::new();
    let mut verified = Vec::new();
    if candidates.len() > MAX_TABLES {
        info.status = "budget";
        return (hints, verified, info);
    }
    let mut preview_ocr_remaining = MAX_PREVIEW_OCR_CELLS;
    let mut guided_remaining = 36;
    let mut committed_splits = cell_proof::Splits::new();
    let mut next_id = page.lines.len();
    let mut claimed = std::collections::BTreeSet::new();
    for (i, candidate) in candidates.iter().enumerate() {
        if candidates
            .iter()
            .enumerate()
            .any(|(j, o)| i != j && shared(candidate.bounds, o.bounds) > 0.)
        {
            info.issue("overlappingRegions");
            continue;
        }
        let local = |margin| {
            crop(candidate.bounds, dims, margin)
                .and_then(|region| frame.crop(region).map(|raster| (region, raster)))
        };
        let direct = local(0.035).and_then(|(region, raster)| {
            let n = region.normalized(dims[0], dims[1]);
            let [l, t, r, b] = candidate.bounds;
            let core = [
                (l - n[0]) / (n[2] - n[0]),
                (t - n[1]) / (n[3] - n[1]),
                (r - n[0]) / (n[2] - n[0]),
                (b - n[1]) / (n[3] - n[1]),
            ];
            rectangles::detect(raster.pixels(), raster.dimensions(), core).map(|rec| (n, rec))
        });
        let (n, mut table, method, absent) = if let Some((n, rec)) = direct {
            (n, rec.table, Some(rec.method), rec.absent)
        } else {
            let Some((region, raster)) = local(0.015) else {
                info.issue("invalidCrop");
                continue;
            };
            let Some(raw) = models.structure(raster.pixels(), raster.dimensions()) else {
                info.issue("structureUnavailable");
                continue;
            };
            let Some(table) = topology(&raw) else {
                info.issue("invalidGrid");
                continue;
            };
            (region.normalized(dims[0], dims[1]), table, None, Vec::new())
        };
        table.cells.sort_by_key(|c| (c.row, c.col));
        table.bounds = affine(table.bounds, n);
        for c in &mut table.cells {
            c.bounds = affine(c.bounds, n);
        }
        if !valid(table.bounds) {
            info.issue("invalidGrid");
            continue;
        }
        let competing = |new: &LocatedTable| {
            candidates
                .iter()
                .enumerate()
                .any(|(j, o)| j != i && shared(new.bounds, o.bounds) > 0.)
        };
        if method.is_some() && competing(&table) {
            info.issue("overlappingRegions");
            continue;
        }
        let missing_border = method.is_none()
            && table
                .cells
                .iter()
                .any(|c| !bordered(c.bounds, frame.pixels(), dims));
        let mut contrasted = false;
        if missing_border {
            if let Some(new) =
                cell_proof::snap(&table, frame.pixels(), dims).filter(|n| !competing(n))
            {
                table = new;
                info.adjusted_grids += 1;
            } else if let Some(new) =
                cell_proof::snap_contrast(&table, frame.pixels(), dims, strokes)
                    .filter(|n| !competing(n) && cell_proof::text_support(n, native, &page.lines))
            {
                table = new;
                contrasted = true;
            }
        }
        let positioned_support =
            method.is_none() || cell_proof::text_support(&table, native, &page.lines);
        let mut association = associate(&mut table, &page.lines);
        let borders = table
            .cells
            .iter()
            .map(|c| method.is_some() || contrasted || bordered(c.bounds, frame.pixels(), dims))
            .collect::<Vec<_>>();
        let has_borders = borders.iter().all(|&b| b);
        let mut proposed_splits = cell_proof::Splits::new();
        let mut trial_next = next_id;
        let mut used_native = false;
        if allow_splits && method.is_some() && positioned_support && has_borders {
            let mut trial = table.clone();
            let mut proposed_next = next_id;
            if let Some(edits) = native_cells::project(
                &mut trial,
                &page.lines,
                &reading,
                &absent,
                frame.pixels(),
                dims,
                &mut proposed_next,
            ) {
                table = trial;
                proposed_splits = edits;
                trial_next = proposed_next;
                used_native = true;
                association = Ok(());
            }
        }
        if !used_native && allow_splits && has_borders && association == Err("textCrossesCells") {
            let mut trial = table.clone();
            if let Some(splits) =
                associate_by_cells(&mut trial, &page.lines, native, &mut trial_next, |bounds| {
                    if guided_remaining == 0 {
                        return None;
                    }
                    guided_remaining -= 1;
                    read_cell(bounds)
                })
            {
                table = trial;
                proposed_splits = splits;
                association = Ok(());
            }
        }
        if let Err(reason) = association {
            info.issue(reason);
        }
        if !has_borders {
            info.issue("unverifiedBorders");
        }
        let associated = association.is_ok();
        let proved_blank = |b| {
            if method.is_some() {
                uniform_cell(b, frame.pixels(), dims, 65, 5)
            } else if contrasted {
                uniform_cell(b, frame.pixels(), dims, 130, 5)
            } else {
                blank_cell(b, frame.pixels(), dims)
            }
        };
        let hidden_ink = associated
            && table.cells.iter().any(|c| {
                if absent.contains(&(c.row, c.col)) {
                    !c.lines.is_empty() || !blank_cell(c.bounds, frame.pixels(), dims)
                } else {
                    c.lines.is_empty() && !proved_blank(c.bounds)
                }
            });
        if hidden_ink {
            info.issue("unverifiedEmptyCell");
        }
        let own = table
            .cells
            .iter()
            .flat_map(|c| c.lines.iter().copied())
            .filter(|&id| id < page.lines.len())
            .chain(proposed_splits.keys().copied())
            .collect::<std::collections::BTreeSet<_>>();
        let competing_text = own.iter().any(|id| claimed.contains(id));
        if competing_text {
            info.issue("overlappingRegions");
        }
        if !positioned_support {
            info.issue("unverifiedPositionedText");
        }
        let trusted =
            associated && positioned_support && has_borders && !hidden_ink && !competing_text;
        let split_text = proposed_splits
            .values()
            .flatten()
            .map(|(id, line)| (*id, line.text.as_str()))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut cells = vec![Vec::new(); table.rows];
        let mut spans = vec![Vec::new(); table.rows];
        for (i, c) in table.cells.iter().enumerate() {
            let content = if associated {
                (!c.lines.is_empty()).then(|| {
                    c.lines
                        .iter()
                        .filter_map(|&j| {
                            page.lines
                                .get(j)
                                .map(|p| p.text.as_str())
                                .or_else(|| split_text.get(&j).copied())
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                })
            } else {
                // In the experimental preview only, show positioned native
                // candidates when full-page OCR straddles several cells.
                let mut lines = native
                    .iter()
                    .filter(|n| valid(n.bounds) && owner(&table, n.bounds) == Some(i))
                    .collect::<Vec<_>>();
                lines.sort_by(|a, b| {
                    a.bounds[1]
                        .total_cmp(&b.bounds[1])
                        .then(a.bounds[0].total_cmp(&b.bounds[0]))
                });
                if !lines.is_empty() {
                    Some(
                        lines
                            .iter()
                            .map(|n| n.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                } else if borders[i]
                    && preview_ocr_remaining > 0
                    && !absent.contains(&(c.row, c.col))
                    && !proved_blank(c.bounds)
                {
                    // This is a separate preview reading, never an offset
                    // or source for export, and never an inferred blank.
                    preview_ocr_remaining -= 1;
                    let content = read_cell(c.bounds);
                    info.preview_ocr_cells += usize::from(content.is_some());
                    content
                } else {
                    None
                }
            };
            cells[c.row].push(content);
            spans[c.row].push([c.rs, c.cs]);
        }
        if cells.iter().flatten().all(Option::is_none) {
            info.issue("noCellText");
            continue;
        }
        info.proposals += 1;
        info.rectangular_grids += usize::from(method == Some("rectangularFaces"));
        info.banded_grids += usize::from(method == Some("separatedBands"));
        if trusted {
            info.corroborated += 1;
            info.contrast_grids += usize::from(contrasted);
            info.native_grids += usize::from(used_native);
            info.split_lines += if used_native {
                0
            } else {
                proposed_splits.len()
            };
            claimed.extend(own);
            next_id = trial_next;
            committed_splits.extend(proposed_splits);
            verified.push(table);
        }
        hints.push(Hint {
            method: if trusted {
                "tatrVerified"
            } else {
                "tatrCandidate"
            },
            rows: Vec::new(),
            cells,
            spans,
        });
    }
    cell_proof::apply(page, committed_splits, &mut verified);
    if info.native_grids > 0
        && !page
            .notices
            .contains(&super::structure::Notice::ConflictingSources)
    {
        page.notices
            .push(super::structure::Notice::ConflictingSources);
    }
    (hints, verified, info)
}

// Used only for a proposed cell on already visible borders;
// shrink by the raster tolerance to exclude neighbouring cells and rails.
#[cfg(any(windows, all(test, feature = "pdf-compat-research")))]
pub(super) fn read_table_cell(
    engine: &mut super::recognizer::Reader,
    frame: &super::frame::Frame,
    [l, t, r, b]: [f32; 4],
) -> Option<String> {
    let [w, h] = frame.dimensions();
    let vertical_inset = if (b - t) * (h as f32) < 40. { 1 } else { 4 };
    let region = RasterRegion {
        left: (l * w as f32).ceil() as u32 + 4,
        top: (t * h as f32).ceil() as u32 + vertical_inset,
        right: ((r * w as f32).floor() as u32).saturating_sub(4),
        bottom: ((b * h as f32).floor() as u32).saturating_sub(vertical_inset),
    };
    if region.left >= region.right
        || region.top >= region.bottom
        || region.w() > 900
        || region.h() > 180
    {
        return None;
    }
    let cropped = frame.crop(region)?;
    let [w, h] = cropped.dimensions();
    let lines = engine.read_review_crop(cropped.pixels(), w, h).ok()?;
    if lines.is_empty() || lines.iter().any(|line| line.text.trim().is_empty()) {
        return None;
    }
    Some(
        lines
            .into_iter()
            .map(|line| line.text)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn object(class: Class, bounds: Bounds) -> Object {
        Object {
            class,
            bounds,
            score: 0.99,
        }
    }
    #[test]
    fn structure_never_claims_an_impossible_merge() {
        let base = [
            object(Class::Table, [0.1, 0.1, 0.9, 0.9]),
            object(Class::Row, [0.1, 0.1, 0.9, 0.5]),
            object(Class::Row, [0.1, 0.5, 0.9, 0.9]),
            object(Class::Column, [0.1, 0.1, 0.5, 0.9]),
            object(Class::Column, [0.5, 0.1, 0.9, 0.9]),
        ];
        let cells = topology(&base).unwrap().cells;
        assert_eq!(cells.len(), 4);
        let mut merged = base.to_vec();
        merged.push(object(Class::SpanningCell, [0.1, 0.1, 0.9, 0.5]));
        assert_eq!(topology(&merged).unwrap().cells[0].cs, 2);
        merged.push(object(Class::SpanningCell, [0.1, 0.1, 0.5, 0.9]));
        assert!(topology(&merged).is_none());
    }
    #[test]
    fn text_that_crosses_cell_borders_keeps_the_proposal_unverified() {
        let grid = [
            object(Class::Table, [0.1, 0.1, 0.9, 0.9]),
            object(Class::Row, [0.1, 0.1, 0.9, 0.5]),
            object(Class::Row, [0.1, 0.5, 0.9, 0.9]),
            object(Class::Column, [0.1, 0.1, 0.5, 0.9]),
            object(Class::Column, [0.5, 0.1, 0.9, 0.9]),
        ];
        let line = |bounds| StructuredLine {
            text: "77".to_owned(),
            bounds,
            source: super::super::structure::Source::Ocr,
            start: 0,
            end: 2,
        };
        let ambiguous = line([0.3, 0.2, 0.7, 0.3]);
        assert_eq!(
            associate(&mut topology(&grid).unwrap(), &[ambiguous]),
            Err("textCrossesCells")
        );
        let upper = line([0.2, 0.2, 0.4, 0.3]);
        assert_eq!(
            associate(&mut topology(&grid).unwrap(), &[upper]),
            Err("uncoveredRows")
        );
        let mut verified = topology(&grid).unwrap();
        assert_eq!(
            associate(
                &mut verified,
                &[line([0.2, 0.2, 0.4, 0.3]), line([0.55, 0.6, 0.7, 0.7])]
            ),
            Ok(())
        );
        assert_eq!(verified.cells[0].lines, vec![0]);
        assert_eq!(verified.cells[3].lines, vec![1]);
    }

    fn test_grid(delta: f32) -> LocatedTable {
        topology(&[
            object(Class::Table, [0.2 + delta, 0.2, 0.8, 0.8]),
            object(Class::Row, [0.2 + delta, 0.2, 0.8, 0.5]),
            object(Class::Row, [0.2 + delta, 0.5, 0.8, 0.8]),
            object(Class::Column, [0.2 + delta, 0.2, 0.5 + delta, 0.8]),
            object(Class::Column, [0.5 + delta, 0.2, 0.8, 0.8]),
        ])
        .unwrap()
    }

    #[test]
    fn snaps_displaced_rails_only_when_each_rail_has_one_visible_match() {
        let w = 800;
        let h = 600;
        let mut pixels = vec![255; w * h];
        for y in 120..=480 {
            for x in [160, 400, 640] {
                pixels[y * w + x] = 0;
            }
        }
        for y in [120, 300, 480] {
            for x in 160..=640 {
                pixels[y * w + x] = 0;
            }
        }
        let dims = [800, 600];
        let guessed = test_grid(0.005);
        assert!(
            guessed
                .cells
                .iter()
                .any(|c| !bordered(c.bounds, &pixels, dims))
        );
        let good = cell_proof::snap(&guessed, &pixels, dims).unwrap();
        assert_eq!(good.cells[0].bounds, [0.2, 0.2, 0.5, 0.5]);
        for y in 120..=480 {
            pixels[y * w + 407] = 0;
        }
        assert!(cell_proof::snap(&guessed, &pixels, dims).is_none());
    }

    #[test]
    fn coloured_rectangles_need_both_visible_transitions_and_text_alignment() {
        use super::super::structure::{PageKind, Source, SourceLine, analyze};
        let [w, h] = [800usize, 600];
        let mut pixels = vec![255; w * h];
        for y in 120..480 {
            for x in 160..640 {
                pixels[y * w + x] =
                    [[175, 215], [205, 155]][usize::from(y >= 300)][usize::from(x >= 400)];
            }
        }
        let guessed = test_grid(0.005);
        let dims = [800, 600];
        assert!(cell_proof::snap(&guessed, &pixels, dims).is_none());
        let visible = cell_proof::snap_contrast(&guessed, &pixels, dims, &[]).unwrap();
        let bounds = [
            [0.3, 0.3, 0.4, 0.35],
            [0.6, 0.3, 0.7, 0.35],
            [0.3, 0.6, 0.4, 0.65],
            [0.6, 0.6, 0.7, 0.65],
        ];
        let page = analyze(
            bounds
                .into_iter()
                .enumerate()
                .map(|(i, bounds)| SourceLine {
                    text: (11 + i).to_string(),
                    bounds,
                    source: Source::Ocr,
                })
                .collect(),
            PageKind::Scan,
        );
        assert!(cell_proof::text_support(&visible, &[], &page.lines));
        assert!(!cell_proof::text_support(&visible, &[], &page.lines[..2]));
        let crossed = [Text {
            text: "22".to_owned(),
            bounds: [0.40, 0.30, 0.60, 0.35],
        }];
        assert!(!cell_proof::text_support(&visible, &crossed, &page.lines));
        assert!(uniform_cell(visible.cells[0].bounds, &pixels, dims, 130, 5));
        pixels[200 * w + 240] = 100;
        assert!(!uniform_cell(
            visible.cells[0].bounds,
            &pixels,
            dims,
            130,
            5
        ));
        // A broad white gap with two separated transitions is not one rail.
        for y in 120..480 {
            for x in 390..410 {
                pixels[y * w + x] = 255;
            }
        }
        assert!(cell_proof::snap_contrast(&guessed, &pixels, dims, &[]).is_none());
    }

    #[test]
    fn split_uses_exact_fragments_and_updates_export_line_references() {
        use super::super::structure::{PageKind, Source, SourceLine, analyze};
        let line = |text: &str, bounds| SourceLine {
            text: text.to_owned(),
            bounds,
            source: Source::Ocr,
        };
        let mut page = analyze(
            vec![
                line("En-tête", [0.20, 0.07, 0.42, 0.10]),
                line("Épreuve   17,50", [0.30, 0.26, 0.65, 0.29]),
                line("Autre 17,50", [0.30, 0.55, 0.65, 0.59]),
            ],
            PageKind::Mixed,
        );
        let native = [Text {
            text: "Épreuve".to_owned(),
            bounds: [0.30, 0.26, 0.38, 0.29],
        }];
        let table = test_grid(0.);
        let mut guessed = table.clone();
        let mut next = page.lines.len();
        assert!(
            associate_by_cells(&mut guessed, &page.lines, &native, &mut next, |_| Some(
                "17,05".to_owned()
            ))
            .is_none()
        );
        let mut verified = table;
        let mut next = page.lines.len();
        let splits = associate_by_cells(&mut verified, &page.lines, &native, &mut next, |rect| {
            Some(if rect[0] < 0.5 { "Autre" } else { "17,50" }.to_owned())
        })
        .unwrap();
        assert_eq!(splits.len(), 2);
        cell_proof::apply(&mut page, splits, std::slice::from_mut(&mut verified));
        assert_eq!(page.text, "En-tête\nÉpreuve\n17,50\nAutre\n17,50");
        assert!(
            page.lines
                .iter()
                .all(|l| page.text.get(l.start..l.end) == Some(&l.text))
        );
        assert_eq!(
            verified
                .cells
                .iter()
                .map(|c| c.lines.clone())
                .collect::<Vec<_>>(),
            [vec![1], vec![2], vec![3], vec![4]]
        );
    }

    #[test]
    fn visible_rails_not_just_intersections_corroborate_a_border() {
        let mut img = vec![255; 100 * 100];
        for c in 20..81 {
            img[20 * 100 + c] = 0;
            img[80 * 100 + c] = 0;
            img[c * 100 + 20] = 0;
            img[c * 100 + 80] = 0;
        }
        let b = [0.2, 0.2, 0.8, 0.8];
        assert!(bordered(b, &img, [100, 100]));
        assert!(blank_cell(b, &img, [100, 100]));
        img[50 * 100 + 50] = 0;
        assert!(!blank_cell(b, &img, [100, 100]));
        for c in 25..77 {
            img[20 * 100 + c] = 255;
        }
        assert!(!bordered(b, &img, [100, 100]));
    }
    #[cfg(feature = "pdf-compat-research")]
    #[test]
    #[ignore = "requires provisioned OCR and layout models plus a local grayscale frame"]
    fn real_frame_reports_only_table_counts() {
        use crate::ocr_preview::{frame::Frame, recognizer::Reader};
        use std::{fs::File, io::BufReader, path::PathBuf};
        #[derive(serde::Deserialize)]
        struct Native {
            text: String,
            bounds: Bounds,
        }
        let env = |name| PathBuf::from(std::env::var_os(name).unwrap());
        let cache = env("PSEUDOCRAFT_TATR_TEST_DIR");
        let mut reader = Reader::load(&cache, &env("PSEUDOCRAFT_TATR_TEST_ORT")).unwrap();
        let mut models = super::super::tatr_runtime::Models::load(&cache).unwrap();
        let frame = Frame::read(BufReader::new(
            File::open(env("PSEUDOCRAFT_TATR_FRAME")).unwrap(),
        ))
        .unwrap();
        let mut page = reader.recognize_worker_frame(frame.clone(), None).unwrap();
        assert_eq!(
            page.orientation.applied,
            super::super::orientation::QuarterTurn::Deg0
        );
        let data: Vec<Native> =
            serde_json::from_slice(&std::fs::read(env("PSEUDOCRAFT_TATR_NATIVE")).unwrap())
                .unwrap();
        let native = data
            .into_iter()
            .map(|n| Text {
                text: n.text,
                bounds: n.bounds,
            })
            .collect::<Vec<_>>();
        let images = std::env::var_os("PSEUDOCRAFT_TATR_IMAGES").map(|path| {
            serde_json::from_slice::<Vec<Bounds>>(&std::fs::read(path).unwrap()).unwrap()
        });
        let (_, verified, report) = analyze(
            &mut models,
            &frame,
            &mut page.structure,
            ReadingEvidence {
                positioned: &native,
                known_images: images.as_deref(),
                allow_reflow: true,
                allow_verified_empty_rows: false,
            },
            &[],
            |bounds| read_table_cell(&mut reader, &frame, bounds),
        );
        println!("{}", serde_json::to_string(&report).unwrap());
        let lines = page
            .structure
            .lines
            .iter()
            .map(|line| super::super::Line {
                text: line.text.clone(),
                bounds: line.bounds,
                pdf_bounds: None,
            })
            .collect::<Vec<_>>();
        let text = lines
            .iter()
            .map(|l| {
                if l.text.trim().is_empty() {
                    "[PASSAGE ILLISIBLE NON TRANSCRIT]"
                } else {
                    l.text.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let preview = super::super::Page {
            page: 0,
            page_count: 1,
            page_kind: crate::pdf::OcrPageKind::Indeterminate,
            image: String::new(),
            lines,
            coverage: super::super::Coverage::NeedsReview,
            notices: Vec::new(),
            orientation: page.orientation,
            structure: page.structure,
            table_hints: Vec::new(),
            table_review: Default::default(),
            pdf_crop: [0.; 4],
            pdf_rotation: 0,
            #[cfg(windows)]
            tatr: None,
            evidence: super::super::PageEvidence {
                display_points: Some(frame.dimensions().map(|pixels| pixels as f32 * 72. / 200.)),
                tatr_tables: verified,
                ..Default::default()
            },
        };
        let generated =
            crate::document_geometry::GeneratedPage::from_preview(text.clone(), &preview);
        let d = crate::document_geometry::Document::new(
            &text,
            vec![generated.page],
            generated.elements,
        )
        .unwrap_or_else(|_| panic!("invalid geometry projection"));
        let (tables, rows) = crate::storage::exports::markdown_shape_for_research(&d, &text);
        println!("markdown_shape: tables={tables}, rows={rows}");
        assert_ne!(report.status, "inferenceUnavailable");
    }
}
