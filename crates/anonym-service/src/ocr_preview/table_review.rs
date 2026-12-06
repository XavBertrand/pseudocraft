//! Review-only hybrid table reconstruction. Recognition and association
//! are separate; no model output is part of the canonical projection.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

use ort::{session::Session, value::Tensor};
use serde::Serialize;

#[cfg(windows)]
use super::frame::Frame;
use super::{Error, RasterRegion, recognizer::asset, structure};

const SIDE: usize = 488;
const CLASSES: usize = 50;
// PaddlePaddle SLANet_plus_onnx @ 7dbe640: inference.yml alphabet with
// <td> removed, prefixed with sos, and followed by <td></td> and eos.
const START: usize = 0;
const ROW_OPEN: usize = 5;
const ROW_CLOSE: usize = 6;
const CELL: usize = 48;
const END: usize = 49;
const STEPS: usize = 500;
const SHA256: &str = "7790c0c13ce064782c9d22ebeb16b4da8216f83d3ba576da962c106ef58386da";
pub const MODEL_NAME: &str = "slanet-plus.onnx";

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Hint {
    pub method: &'static str,
    pub rows: Vec<Vec<usize>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Vec<Option<String>>>,
}

#[derive(Clone, Copy, Serialize, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    NotNeeded,
    Geometry,
    UnsupportedOrientation,
    ModelMissing,
    ModelInvalid,
    NoTable,
    InferenceFailed,
    UnverifiedCells,
    Reconstructed,
}

#[derive(Clone, Copy, Serialize, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub status: Status,
    pub attempts: usize,
    pub rows: usize,
    pub columns: usize,
    pub assigned: usize,
    pub native: usize,
    pub rechecks: usize,
}

pub(super) struct Fallback {
    path: PathBuf,
    session: Option<Session>,
    failure: Option<Status>,
}

impl Fallback {
    pub(super) fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(MODEL_NAME),
            session: None,
            failure: None,
        }
    }

    fn session(&mut self) -> Result<&mut Session, Status> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        if self.session.is_none() {
            let result = asset(&self.path, SHA256, 7_782_138)
                .map_err(|error| match error {
                    Error::MissingAssets => Status::ModelMissing,
                    _ => Status::ModelInvalid,
                })
                .and_then(|bytes| load(&bytes).ok_or(Status::ModelInvalid));
            match result {
                Ok(session) => self.session = Some(session),
                Err(error) => {
                    self.failure = Some(error);
                    return Err(error);
                }
            }
        }
        self.session.as_mut().ok_or(Status::ModelInvalid)
    }

    #[cfg(windows)]
    pub(super) fn suggest(
        &mut self,
        frame: &Frame,
        page: &structure::PageStructure,
        native: &[Text],
        mut recheck: impl FnMut([f32; 4], &str) -> bool,
    ) -> (Option<Hint>, Report) {
        let dims = frame.dimensions();
        solve(
            page,
            native,
            dims,
            |region| {
                let session = self.session()?;
                let crop = frame.crop(region).ok_or(Status::InferenceFailed)?;
                recognize(session, crop.pixels(), crop.dimensions())
            },
            &mut recheck,
        )
    }
}

fn load(bytes: &[u8]) -> Option<Session> {
    let s = Session::builder()
        .and_then(|b| b.with_intra_threads(1))
        .and_then(|b| b.with_inter_threads(1))
        .and_then(|b| b.commit_from_memory(bytes))
        .ok()?;
    (s.inputs.len() == 1
        && s.inputs[0].name == "x"
        && s.outputs.len() == 2
        && s.outputs[1].name == "fetch_name_1")
        .then_some(s)
}

// We accept the regular subset of the pinned vocabulary. Spans, missing
// tags, weak tokens, ragged and one-dimensional output all mean abstention;
// model-predicted shapes alone never authorize a numeric association.
/// A regular closed grid is supported, including unknown cells. Explicit
/// spans remain unsupported: flattening a spanning value is unsafe.
fn topology(tokens: &[usize]) -> Option<(usize, usize, Vec<usize>)> {
    let mut t = tokens.iter().copied().enumerate().peekable();
    if t.peek().is_some_and(|&(_, x)| x == START) {
        t.next();
    }
    let (mut rows, mut columns) = (0, 0);
    let mut section = None;
    let mut cells = Vec::new();
    while let Some((_, tok)) = t.next() {
        match tok {
            1 | 3 if section.is_none() => section = Some(tok),
            2 | 4 if section == Some(tok - 1) => section = None,
            ROW_OPEN => {
                let mut n = 0;
                loop {
                    let (step, token) = t.next()?;
                    match token {
                        CELL => (),
                        7 if t.next()?.1 == 8 && t.next()?.1 == 9 => (),
                        ROW_CLOSE => break,
                        _ => return None,
                    }
                    cells.push(step);
                    n += 1;
                    if n > 12 {
                        return None;
                    }
                }
                if n < 2 || (columns != 0 && columns != n) {
                    return None;
                }
                columns = n;
                rows += 1;
                if rows > 32 {
                    return None;
                }
            }
            END if section.is_none() && rows >= 3 && t.peek().is_none() => {
                return Some((rows, columns, cells));
            }
            _ => return None,
        }
    }
    None
}

#[derive(Debug)]
struct Prediction {
    rows: usize,
    cols: usize,
    boxes: Vec<Option<[f32; 4]>>,
}

fn recognize(session: &mut Session, pixels: &[u8], [w, h]: [u32; 2]) -> Result<Prediction, Status> {
    let original =
        image::GrayImage::from_raw(w, h, pixels.to_vec()).ok_or(Status::InferenceFailed)?;
    let scale = SIDE as f32 / w.max(h) as f32;
    let rw = ((w as f32 * scale).round() as u32).max(1);
    let rh = ((h as f32 * scale).round() as u32).max(1);
    let scaled = image::imageops::resize(&original, rw, rh, image::imageops::FilterType::Triangle);
    let mut data = vec![0.0; 3 * SIDE * SIDE];
    for (ch, (mean, sd)) in [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)]
        .into_iter()
        .enumerate()
    {
        for (x, y, p) in scaled.enumerate_pixels() {
            data[(ch * SIDE + y as usize) * SIDE + x as usize] =
                (f32::from(p[0]) / 255. - mean) / sd;
        }
    }
    let tensor = Tensor::from_array(([1usize, 3, SIDE, SIDE], data.into_boxed_slice()))
        .map_err(|_| Status::InferenceFailed)?;
    let inputs = ort::inputs![tensor].map_err(|_| Status::InferenceFailed)?;
    let out = session.run(inputs).map_err(|_| Status::InferenceFailed)?;
    let (shape, scores) = out[1]
        .try_extract_raw_tensor::<f32>()
        .map_err(|_| Status::InferenceFailed)?;
    let (box_shape, boxes) = out[0]
        .try_extract_raw_tensor::<f32>()
        .map_err(|_| Status::InferenceFailed)?;
    let [1, steps, 50] = shape else {
        return Err(Status::InferenceFailed);
    };
    if *steps <= 0
        || *steps as usize > STEPS
        || scores.len() != *steps as usize * CLASSES
        || box_shape != [1, *steps, 8]
        || boxes.len() != *steps as usize * 8
    {
        return Err(Status::InferenceFailed);
    }
    let mut tokens = Vec::new();
    let mut minimum = 1.0_f32;
    for row in scores.chunks_exact(CLASSES) {
        if row
            .iter()
            .any(|p| !p.is_finite() || !(0. ..=1.).contains(p))
        {
            return Err(Status::InferenceFailed);
        }
        let (i, &best) = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .ok_or(Status::InferenceFailed)?;
        if matches!(i, CELL | ROW_OPEN | ROW_CLOSE | 7) {
            minimum = minimum.min(best);
        }
        tokens.push(i);
        if i == END {
            break;
        }
    }
    let (rows, cols, ids) = topology(&tokens).ok_or(Status::NoTable)?;
    if minimum < 0.75 {
        return Err(Status::NoTable);
    }
    Ok(Prediction {
        rows,
        cols,
        boxes: ids
            .into_iter()
            .map(|i| decode_box(&boxes[8 * i..8 * i + 8], rw, rh))
            .collect(),
    })
}

fn decode_box(quad: &[f32], w: u32, h: u32) -> Option<[f32; 4]> {
    // Official TableLabelDecode: model coordinates refer to the padded
    // input, so fractions of the unpadded crop are scaled by SIDE / resized dimension.
    let mut b = [1_f32, 1., 0., 0.];
    for xy in quad.chunks_exact(2) {
        let (x, y) = (
            xy[0] * SIDE as f32 / w as f32,
            xy[1] * SIDE as f32 / h as f32,
        );
        if !(0. ..=1.).contains(&x) || !(0. ..=1.).contains(&y) {
            return None;
        }
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    valid(b).then_some(b)
}

// Require the original positioned text and matching display geometry,
// never infer from a text match elsewhere on the page.
pub(super) fn vector(
    page: &structure::PageStructure,
    evidence: &super::diagnostic::Page,
    bounds: &[[f32; 4]],
    [w, h]: [f32; 2],
) -> Option<Hint> {
    use crate::document_geometry::CellContent;
    let [table] = evidence.tables.as_slice() else {
        return None;
    };
    if !(2..=32).contains(&table.rows) || !(2..=8).contains(&table.columns) {
        return None;
    }
    let mut rows = vec![vec![None; table.columns as usize]; table.rows as usize];
    let mut used = vec![false; page.lines.len()];
    for c in &table.cells {
        let CellContent::Elements(ids) = &c.content else {
            return None;
        };
        let [id] = ids.as_slice() else { return None };
        if c.row_span != 1 || c.column_span != 1 {
            return None;
        }
        let text = evidence.fragments.get(*id)?;
        let &[l, t, r, b] = bounds.get(*id)?;
        let a = [l / w, t / h, r / w, b / h];
        let mut matches = page
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.text == *text && same_location(a, line.bounds));
        let (i, _) = matches.next()?;
        if matches.next().is_some() || used[i] {
            return None;
        }
        used[i] = true;
        let slot = rows.get_mut(c.row as usize)?.get_mut(c.column as usize)?;
        slot.replace(i).is_none().then_some(())?;
    }
    Some(Hint {
        method: "vector",
        cells: Vec::new(),
        rows: rows
            .into_iter()
            .map(|row| row.into_iter().collect())
            .collect::<Option<_>>()?,
    })
}

fn same_location(a: [f32; 4], b: [f32; 4]) -> bool {
    let area = |p: [f32; 4]| (p[2] - p[0]).max(0.) * (p[3] - p[1]).max(0.);
    let intersection = area([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]);
    intersection > 0. && intersection >= 0.55 * (area(a) + area(b) - intersection)
}

#[derive(Clone)]
pub(super) struct Text {
    pub text: String,
    pub bounds: [f32; 4],
}

fn valid([l, t, r, b]: [f32; 4]) -> bool {
    0. <= l && l < r && r <= 1. && 0. <= t && t < b && b <= 1.
}

fn area([l, t, r, b]: [f32; 4]) -> f32 {
    (r - l).max(0.) * (b - t).max(0.)
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    area([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ])
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn full([w, h]: [u32; 2]) -> RasterRegion {
    RasterRegion {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    }
}

fn content_region(
    lines: &[structure::StructuredLine],
    native: &[Text],
    [w, h]: [u32; 2],
) -> Option<RasterRegion> {
    let mut boxes = lines
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .map(|line| line.bounds)
        .chain(native.iter().map(|line| line.bounds))
        .filter(|&b| valid(b))
        .collect::<Vec<_>>();
    boxes.sort_by(|a, b| a[1].total_cmp(&b[1]));
    // Find a dense vertical band, ignoring header/footer whitespace. This
    // uses no table hypothesis; even one merged OCR line per row can seed it.
    let mut groups: Vec<([f32; 4], usize)> = Vec::new();
    for b in boxes {
        if let Some((last, count)) = groups.last_mut()
            && b[1] - (*last)[3] <= 0.036
        {
            *last = union(*last, b);
            *count += 1;
        } else {
            groups.push((b, 1_usize));
        }
    }
    let ([l, t, r, b], _) = groups
        .into_iter()
        .filter(|(b, n)| *n >= 3 && b[2] - b[0] >= 0.18)
        .max_by_key(|(_, n)| *n)?;
    let region = RasterRegion {
        left: ((l - 0.035).max(0.) * w as f32).floor() as u32,
        top: ((t - 0.018).max(0.) * h as f32).floor() as u32,
        right: (((r + 0.035).min(1.)) * w as f32).ceil() as u32,
        bottom: (((b + 0.018).min(1.)) * h as f32).ceil() as u32,
    };
    (region.w() >= 32
        && region.h() >= 32
        && (region.w() as u64) * (region.h() as u64) <= u64::from(w) * u64::from(h) * 9 / 10)
        .then_some(region)
}

fn solve(
    page: &structure::PageStructure,
    native: &[Text],
    dims: [u32; 2],
    mut infer: impl FnMut(RasterRegion) -> Result<Prediction, Status>,
    recheck: &mut impl FnMut([f32; 4], &str) -> bool,
) -> (Option<Hint>, Report) {
    let mut report = Report::default();
    // OCR boxes may help trim margins, but no geometric table is required.
    // Never use an annotated crop or crop away the page without a full-frame fallback.
    for region in content_region(&page.lines, native, dims)
        .into_iter()
        .chain([full(dims)])
    {
        match infer(region) {
            Err(s @ (Status::ModelMissing | Status::ModelInvalid)) => {
                report.status = s;
                break;
            }
            result => {
                report.attempts += 1;
                match result {
                    Ok(p) => {
                        let [l, t, r, b] = region.normalized(dims[0], dims[1]);
                        let boxes = p
                            .boxes
                            .iter()
                            .map(|b0| {
                                b0.map(|[x, y, x1, y1]| {
                                    [
                                        l + x * (r - l),
                                        t + y * (b - t),
                                        l + x1 * (r - l),
                                        t + y1 * (b - t),
                                    ]
                                })
                            })
                            .collect::<Vec<_>>();
                        let aligned =
                            associate(page, native, &boxes, p.cols, &mut |bounds, text| {
                                if report.rechecks >= 6 {
                                    return false;
                                }
                                report.rechecks += 1;
                                recheck(bounds, text)
                            });
                        report.rows = p.rows;
                        report.columns = p.cols;
                        if let Some((cells, assigned, chosen)) = aligned {
                            report.status = Status::Reconstructed;
                            report.assigned = assigned;
                            report.native = chosen;
                            return (
                                Some(Hint {
                                    method: "slanet",
                                    rows: Vec::new(),
                                    cells,
                                }),
                                report,
                            );
                        }
                        report.status = Status::UnverifiedCells;
                    }
                    Err(error) => {
                        if report.status != Status::UnverifiedCells {
                            report.status = error;
                        }
                    }
                }
            }
        }
    }
    (None, report)
}

fn owner(bounds: [f32; 4], boxes: &[Option<[f32; 4]>]) -> Option<usize> {
    if !valid(bounds) {
        return None;
    }
    let size = area(bounds);
    let mut owner = None;
    for (index, cell) in boxes.iter().enumerate() {
        let Some(cell) = cell else { continue };
        let intersection = overlap(bounds, *cell);
        if intersection >= size * 0.65 {
            if owner.replace(index).is_some() {
                return None;
            }
        } else if intersection >= size * 0.2 {
            return None;
        }
    }
    owner
}

fn equivalent(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

type Cells = Vec<Vec<Option<String>>>;

fn associate(
    page: &structure::PageStructure,
    native: &[Text],
    boxes: &[Option<[f32; 4]>],
    cols: usize,
    recheck: &mut impl FnMut([f32; 4], &str) -> bool,
) -> Option<(Cells, usize, usize)> {
    if cols == 0 || boxes.is_empty() || !boxes.len().is_multiple_of(cols) {
        return None;
    }
    // Reject a grid whose reading order conflicts with its own cell locations.
    let mid = |b: [f32; 4], axis| (b[axis] + b[axis + 2]) * 0.5;
    let mut prev_bottom = 0.;
    let mut extent = None;
    let mut min_x = vec![1_f32; cols];
    let mut max_x = vec![0_f32; cols];
    for row in boxes.chunks_exact(cols) {
        let mut last_x = 0.;
        let mut lo_y = 1_f32;
        let mut hi_y = 0_f32;
        for (col, b) in row.iter().enumerate().filter_map(|(i, b)| Some((i, (*b)?))) {
            if !valid(b) || mid(b, 0) <= last_x || mid(b, 1) <= prev_bottom {
                return None;
            }
            last_x = mid(b, 0);
            min_x[col] = min_x[col].min(last_x);
            max_x[col] = max_x[col].max(last_x);
            lo_y = lo_y.min(mid(b, 1));
            hi_y = hi_y.max(mid(b, 1));
            extent = Some(extent.map_or(b, |a| union(a, b)));
        }
        if hi_y < lo_y {
            return None;
        }
        prev_bottom = hi_y;
    }
    if max_x.iter().zip(min_x.iter().skip(1)).any(|(l, r)| l >= r)
        || page.layout == structure::Layout::Columns
    {
        return None;
    }
    let extent = extent?;
    let mut cells = vec![None; boxes.len()];
    let mut chosen_native = 0;
    for line in page.lines.iter().filter(|line| valid(line.bounds)) {
        if overlap(line.bounds, extent) < 0.5 * area(line.bounds) {
            continue;
        }
        // Unread regions within predicted table may contain a number.
        if line.text.trim().is_empty() {
            return None;
        }
        if let Some(i) = owner(line.bounds, boxes) {
            if cells[i].is_some() {
                return None;
            }
            let mut candidates = native.iter().filter(|n| {
                owner(n.bounds, boxes) == Some(i)
                    && overlap(n.bounds, line.bounds) >= 0.6 * area(n.bounds)
            });
            let (text, is_native) = match candidates.next() {
                Some(n)
                    if candidates.next().is_none()
                        && (equivalent(&n.text, &line.text)
                            || (same_location(n.bounds, line.bounds)
                                && recheck(n.bounds, &n.text))) =>
                {
                    (&n.text, true)
                }
                // Two competing renderings in the same position are not resolved silently.
                Some(_) => return None,
                _ => (&line.text, line.source == structure::Source::Native),
            };
            cells[i] = Some(text.clone());
            chosen_native += usize::from(is_native);
            continue;
        }
        // Existing OCR may read several cells as a single line. Use the
        // positioned native fragments only when together they account for
        // the ENTIRE OCR line, in left-to-right order, with no duplicate boxes.
        let mut parts = native
            .iter()
            .filter(|n| valid(n.bounds) && overlap(n.bounds, line.bounds) >= 0.65 * area(n.bounds))
            .map(|n| Some((owner(n.bounds, boxes)?, n)))
            .collect::<Option<Vec<_>>>()?;
        parts.sort_by(|a, b| a.1.bounds[0].total_cmp(&b.1.bounds[0]));
        if parts.len() < 2
            || parts.windows(2).any(|p| {
                p[0].0 >= p[1].0
                    || p[0].0 / cols != p[1].0 / cols
                    || overlap(p[0].1.bounds, p[1].1.bounds) > 0.
            })
            || !line
                .text
                .split_whitespace()
                .eq(parts.iter().flat_map(|(_, n)| n.text.split_whitespace()))
        {
            return None;
        }
        for (i, n) in parts {
            if cells[i].replace(n.text.clone()).is_some() {
                return None;
            }
            chosen_native += 1;
        }
    }
    let assigned = cells.iter().flatten().count();
    // There must be independent text in every row and column; unknown cells
    // are visibly marked, not interpolated or labelled empty.
    if assigned * 2 < cells.len()
        || cells
            .chunks_exact(cols)
            .any(|row| row.iter().all(Option::is_none))
        || (0..cols).any(|col| cells.iter().skip(col).step_by(cols).all(Option::is_none))
    {
        return None;
    }
    Some((
        cells.chunks_exact(cols).map(|row| row.to_vec()).collect(),
        assigned,
        chosen_native,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure::{PageKind, Source, SourceLine};

    #[test]
    fn topology_tracks_cell_tokens_without_flattening_spans() {
        let grid = [3, 5, 48, 48, 6, 5, 48, 48, 6, 5, 48, 48, 6, 4, 49];
        assert_eq!(topology(&grid), Some((3, 2, vec![2, 3, 6, 7, 10, 11])));
        assert!(topology(&grid[..grid.len() - 1]).is_none());
        let mut bad = grid;
        bad[3] = 10;
        assert!(topology(&bad).is_none());
    }

    fn scenario() -> (structure::PageStructure, Vec<Text>, Vec<Option<[f32; 4]>>) {
        let mut positioned = Vec::new();
        let mut whole_rows = Vec::new();
        for r in 0..3 {
            let y = 0.1 + r as f32 * 0.2;
            let name = format!("Matière {r}");
            let grade = format!("{r},75");
            positioned.extend([
                Text {
                    text: name.clone(),
                    bounds: [0.12, y, 0.26, y + 0.06],
                },
                Text {
                    text: grade.clone(),
                    bounds: [0.55, y, 0.68, y + 0.06],
                },
            ]);
            whole_rows.push(SourceLine {
                text: format!("{name} {grade}"),
                bounds: [0.12, y, 0.68, y + 0.06],
                source: Source::Ocr,
            });
        }
        let boxes = positioned.iter().map(|t| Some(t.bounds)).collect();
        (
            structure::analyze(whole_rows, PageKind::Unknown),
            positioned,
            boxes,
        )
    }

    #[test]
    fn fallback_does_not_need_a_precomputed_table_and_logs_the_attempt() {
        let (mut page, native, boxes) = scenario();
        page.layout = structure::Layout::Ambiguous;
        assert!(page.table_candidate.is_none());
        let before = page.text.clone();
        let (hint, report) = solve(
            &page,
            &native,
            [1000, 1000],
            |region| {
                if region.w() != 1000 {
                    return Err(Status::NoTable);
                }
                Ok(Prediction {
                    rows: 3,
                    cols: 2,
                    boxes: boxes.clone(),
                })
            },
            &mut |_, _| false,
        );
        assert_eq!(report.status, Status::Reconstructed);
        assert!(report.attempts >= 1);
        assert_eq!(report.native, 6);
        assert_eq!(hint.unwrap().cells[1][1].as_deref(), Some("1,75"));
        assert_eq!(page.text, before);
        let (_, missing) = solve(
            &page,
            &[],
            [1000, 1000],
            |_| Err(Status::ModelMissing),
            &mut |_, _| false,
        );
        assert_eq!(
            (missing.status, missing.attempts),
            (Status::ModelMissing, 0)
        );
    }

    #[test]
    fn leaves_values_unassigned_on_mismatch_overlap_or_column_reversal() {
        let (page, mut native, mut boxes) = scenario();
        assert!(associate(&page, &[], &boxes, 2, &mut |_, _| false).is_none());
        native[3].text = "9,99".into();
        assert!(associate(&page, &native, &boxes, 2, &mut |_, _| false).is_none());
        native[3].text = "1,75".into();
        boxes[3] = boxes[2];
        assert!(associate(&page, &native, &boxes, 2, &mut |_, _| false).is_none());
        boxes[3] = Some(native[3].bounds);
        boxes.swap(2, 3);
        assert!(associate(&page, &native, &boxes, 2, &mut |_, _| false).is_none());
    }

    #[test]
    fn keeps_native_text_for_a_conflict_only_after_targeted_confirmation() {
        let (_, native, boxes) = scenario();
        let lines = native
            .iter()
            .enumerate()
            .map(|(i, n)| SourceLine {
                text: if i == 3 {
                    "1,15".into()
                } else {
                    n.text.clone()
                },
                bounds: n.bounds,
                source: Source::Ocr,
            })
            .collect();
        let mut page = structure::analyze(lines, PageKind::Unknown);
        page.layout = structure::Layout::Ambiguous;
        assert!(associate(&page, &native, &boxes, 2, &mut |_, _| false).is_none());
        let (cells, assigned, chosen) =
            associate(&page, &native, &boxes, 2, &mut |bounds, text| {
                bounds == native[3].bounds && text == "1,75"
            })
            .unwrap();
        assert_eq!((assigned, chosen), (6, 6));
        assert_eq!(cells[1][1].as_deref(), Some("1,75"));
        assert!(page.text.contains("1,15"));
    }

    #[test]
    #[ignore = "requires pinned model, ONNX Runtime and a synthetic 5x4 crop"]
    fn real_model_smoke() {
        let get = |k| std::env::var(k).unwrap();
        anonym_core::inference::direct::initialize_pinned_runtime(Path::new(&get("M6D_ORT")))
            .unwrap();
        let data = asset(Path::new(&get("M6D_MODEL")), SHA256, 7_782_138).unwrap();
        let im = image::open(get("M6D_CROP")).unwrap().into_luma8();
        let (w, h) = im.dimensions();
        let mut session = load(&data).unwrap();
        let grid = recognize(&mut session, im.as_raw(), [w, h]).unwrap();
        assert_eq!((grid.rows, grid.cols), (5, 4));
        assert!(grid.boxes.iter().flatten().count() >= 16);
    }
    #[test]
    #[ignore = "requires pinned model, ONNX Runtime and a generated synthetic page"]
    fn real_model_full_page() {
        #[derive(serde::Deserialize)]
        struct Sample {
            text: String,
            bounds: [f32; 4],
            row: usize,
            col: usize,
        }
        let get = |k| std::env::var(k).unwrap();
        anonym_core::inference::direct::initialize_pinned_runtime(Path::new(&get("M6D_ORT")))
            .unwrap();
        let data = asset(Path::new(&get("M6D_MODEL")), SHA256, 7_782_138).unwrap();
        let im = image::open(get("M6D_PAGE")).unwrap().into_luma8();
        let (w, h) = im.dimensions();
        let samples: Vec<Sample> =
            serde_json::from_slice(&std::fs::read(get("M6D_LINES")).unwrap()).unwrap();
        let mut lines = Vec::new();
        for row in 0..5 {
            let group = samples.iter().filter(|s| s.row == row).collect::<Vec<_>>();
            lines.push(SourceLine {
                text: group
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                bounds: group.iter().map(|s| s.bounds).reduce(union).unwrap(),
                source: Source::Ocr,
            });
        }
        let mut page = structure::analyze(lines, PageKind::Unknown);
        page.layout = structure::Layout::Ambiguous;
        assert!(page.table_candidate.is_none());
        let native = samples
            .iter()
            .map(|s| Text {
                text: s.text.clone(),
                bounds: s.bounds,
            })
            .collect::<Vec<_>>();
        let mut session = load(&data).unwrap();
        let (hint, report) = solve(
            &page,
            &native,
            [w, h],
            |region| {
                let crop =
                    image::imageops::crop_imm(&im, region.left, region.top, region.w(), region.h())
                        .to_image();
                recognize(&mut session, crop.as_raw(), [crop.width(), crop.height()])
            },
            &mut |_, _| false,
        );
        assert_eq!(report.status, Status::Reconstructed, "{report:?}");
        let matrix = hint.unwrap().cells;
        assert_eq!((report.assigned, report.native), (18, 18));
        for sample in samples {
            assert_eq!(
                matrix[sample.row][sample.col].as_deref(),
                Some(sample.text.as_str())
            );
        }
        assert_eq!(matrix[4][1], None);
    }
}
