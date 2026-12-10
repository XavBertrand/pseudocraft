//! Review-only hybrid table reconstruction. Recognition and association
//! are separate; no model output is part of the canonical projection.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

use anonym_core::inference::{device::InferenceRole, ort_session::ModelSession};
use ort::{session::Session, value::Tensor};
use serde::Serialize;

mod guided;

#[cfg(windows)]
use super::frame::Frame;
use super::{
    Error, RasterRegion,
    cache::{SLANET_BYTES, SLANET_NAME, SLANET_SHA256},
    recognizer::asset,
    structure,
};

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

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Hint {
    pub method: &'static str,
    pub rows: Vec<Vec<usize>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Vec<Option<String>>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Vec<[usize; 2]>>,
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

#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    ImageUnavailable,
    RuntimeFailure,
    InvalidOutput,
    NoCellTokens,
    UnexpectedTableToken,
    TruncatedStructure,
    GridLimit,
    TableTooSmall,
    IncompleteRows,
    InvalidSpan,
    MissingMergedBox,
    MissingRowBox,
    MissingColumnBox,
    WeakTokens,
    InvalidCellBoxes,
    RowOrder,
    ColumnOrder,
    IndependentColumns,
    UnreadableRegion,
    MultipleOwners,
    ConflictingText,
    UnmatchedText,
    InsufficientSupport,
}

#[derive(Clone, Copy, Serialize, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub region: &'static str,
    pub source_pixels: [u32; 2],
    pub fitted_pixels: [u32; 2],
    pub padded_pixels: [usize; 2],
    pub predicted_cells: Option<usize>,
    pub predicted_spans: Option<usize>,
    pub usable_boxes: Option<usize>,
    pub reason: Option<Reason>,
    #[serde(skip)]
    predicted_extent: Option<[u32; 4]>,
}

#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RecropSkipped {
    NoReliableExtent,
    NotUsefulSize,
    AlreadyTried,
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
    pub cell_reads: usize,
    pub guided: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recrop_skipped: Option<RecropSkipped>,
    pub details: [Option<Attempt>; 5],
}

pub(super) struct Fallback {
    path: PathBuf,
    session: Option<ModelSession>,
    failure: Option<Status>,
}

impl Fallback {
    pub(super) fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(SLANET_NAME),
            session: None,
            failure: None,
        }
    }

    fn session(&mut self) -> Result<&mut ModelSession, Status> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        if self.session.is_none() {
            let result = asset(&self.path, SLANET_SHA256, SLANET_BYTES)
                .map_err(|error| match error {
                    Error::MissingAssets => Status::ModelMissing,
                    _ => Status::ModelInvalid,
                })
                .and_then(|bytes| load(bytes).ok_or(Status::ModelInvalid));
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
        mut read: impl FnMut([f32; 4], Option<&str>) -> Option<String>,
    ) -> (Option<Hint>, Report) {
        let dims = frame.dimensions();
        solve_guided(
            page,
            native,
            dims,
            |region, detail| {
                let session = self.session()?;
                let crop = frame.crop(region).ok_or_else(|| {
                    detail.reason = Some(Reason::ImageUnavailable);
                    Status::InferenceFailed
                })?;
                recognize(session, crop.pixels(), crop.dimensions(), detail)
            },
            &mut read,
        )
    }
}

fn load(bytes: Vec<u8>) -> Option<ModelSession> {
    let model = ModelSession::from_verified_bytes(InferenceRole::Slanet, bytes).ok()?;
    let s = model.session();
    (s.inputs.len() == 1
        && s.inputs[0].name == "x"
        && s.outputs.len() == 2
        && s.outputs[1].name == "fetch_name_1")
        .then_some(model)
}

const MAX_ROWS: usize = 32;
const MAX_COLS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Anchor {
    step: usize,
    row: usize,
    col: usize,
    row_span: usize,
    col_span: usize,
}

#[derive(Debug)]
struct Grid {
    rows: usize,
    cols: usize,
    anchors: Vec<Anchor>,
}

/// Decode only a closed rectangular tiling. Pinned vocabulary 10..=28
/// means colspan 2..20, and 29..=47 rowspan 2..20. Do not repair holes,
/// collisions, out-of-range spans, or rows that end before their merges.
fn topology(tokens: &[usize]) -> Result<Grid, Reason> {
    let mut t = tokens.iter().copied().enumerate().peekable();
    if t.peek().is_some_and(|&(_, x)| x == START) {
        t.next();
    }
    let mut rows = 0;
    let mut section = None;
    let mut anchors = Vec::new();
    let mut occupied = [[false; MAX_COLS]; MAX_ROWS];
    while let Some((_, tok)) = t.next() {
        match tok {
            1 | 3 if section.is_none() => section = Some(tok),
            2 | 4 if section == Some(tok - 1) => section = None,
            ROW_OPEN if rows < MAX_ROWS => {
                let mut col = 0;
                loop {
                    let (step, token) = t.next().ok_or(Reason::TruncatedStructure)?;
                    let (mut h, mut w) = (1, 1);
                    match token {
                        CELL => (),
                        7 => {
                            loop {
                                match t.next().ok_or(Reason::TruncatedStructure)?.1 {
                                    8 => break,
                                    c @ 10..=28 if w == 1 => w = c - 8,
                                    r @ 29..=47 if h == 1 => h = r - 27,
                                    _ => return Err(Reason::InvalidSpan),
                                }
                            }
                            if t.next().ok_or(Reason::TruncatedStructure)?.1 != 9 {
                                return Err(Reason::InvalidSpan);
                            }
                        }
                        ROW_CLOSE => break,
                        END => return Err(Reason::TruncatedStructure),
                        _ => return Err(Reason::UnexpectedTableToken),
                    }
                    while col < MAX_COLS && occupied[rows][col] {
                        col += 1;
                    }
                    if rows + h > MAX_ROWS || col + w > MAX_COLS {
                        return Err(Reason::GridLimit);
                    }
                    for row in &mut occupied[rows..rows + h] {
                        for slot in &mut row[col..col + w] {
                            if std::mem::replace(slot, true) {
                                return Err(Reason::InvalidSpan);
                            }
                        }
                    }
                    anchors.push(Anchor {
                        step,
                        row: rows,
                        col,
                        row_span: h,
                        col_span: w,
                    });
                    col += w;
                }
                rows += 1;
            }
            ROW_OPEN => return Err(Reason::GridLimit),
            END if section.is_none() && t.peek().is_none() => {
                let cols = occupied[..rows]
                    .iter()
                    .filter_map(|row| row.iter().rposition(|&x| x))
                    .max()
                    .map_or(0, |last| last + 1);
                if occupied[rows..].iter().flatten().any(|&x| x) {
                    return Err(Reason::InvalidSpan);
                }
                if rows < 3 || cols < 2 {
                    return Err(Reason::TableTooSmall);
                }
                if occupied[..rows]
                    .iter()
                    .any(|row| !row[..cols].iter().all(|&x| x))
                {
                    return Err(Reason::IncompleteRows);
                }
                return Ok(Grid {
                    rows,
                    cols,
                    anchors,
                });
            }
            END => return Err(Reason::TruncatedStructure),
            _ => return Err(Reason::UnexpectedTableToken),
        }
    }
    Err(Reason::TruncatedStructure)
}

#[derive(Debug)]
struct Prediction {
    grid: Grid,
    boxes: Vec<Option<[f32; 4]>>,
}

fn recognize(
    session: &mut ModelSession,
    pixels: &[u8],
    [w, h]: [u32; 2],
    detail: &mut Attempt,
) -> Result<Prediction, Status> {
    detail.reason = Some(Reason::RuntimeFailure);
    let original =
        image::GrayImage::from_raw(w, h, pixels.to_vec()).ok_or(Status::InferenceFailed)?;
    let scale = SIDE as f32 / w.max(h) as f32;
    let rw = ((w as f32 * scale).round() as u32).max(1);
    let rh = ((h as f32 * scale).round() as u32).max(1);
    detail.fitted_pixels = [rw, rh];
    detail.padded_pixels = [SIDE, SIDE];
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
    session.execute(Status::InferenceFailed, |active| {
        detail.reason = Some(Reason::RuntimeFailure);
        decode_model_output(active, &tensor, [w, h], [rw, rh], detail)
    })
}

fn decode_model_output(
    session: &Session,
    tensor: &Tensor<f32>,
    [w, h]: [u32; 2],
    [rw, rh]: [u32; 2],
    detail: &mut Attempt,
) -> Result<Prediction, Status> {
    let inputs = [ort::session::SessionInputValue::from(tensor.view())];
    let out = session.run(inputs).map_err(|_| Status::InferenceFailed)?;
    detail.reason = Some(Reason::InvalidOutput);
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
    let raw = tokens.iter().filter(|&&t| matches!(t, 7 | CELL)).count();
    detail.predicted_cells = Some(raw);
    detail.predicted_spans = Some(
        tokens
            .windows(2)
            .filter(|pair| pair[0] == 7 && (10..=47).contains(&pair[1]))
            .count(),
    );
    if raw == 0 {
        detail.usable_boxes = Some(0);
        detail.reason = Some(Reason::NoCellTokens);
        return Err(Status::NoTable);
    }
    let usable = |index: usize| decode_box(&boxes[8 * index..8 * index + 8], rw, rh);
    let mut count = 0;
    let extent = tokens
        .iter()
        .enumerate()
        .filter(|&(_, &t)| matches!(t, 7 | CELL))
        .filter_map(|(i, _)| usable(i))
        .inspect(|_| count += 1)
        .reduce(union);
    detail.usable_boxes = Some(count);
    // Geometry from a failed decode is a crop proposal only. The new
    // inference must pass the complete topology and text checks itself.
    if count >= 3 {
        detail.predicted_extent = extent.map(|[l, t, r, b]| {
            [
                (l * w as f32).floor() as u32,
                (t * h as f32).floor() as u32,
                (r * w as f32).ceil() as u32,
                (b * h as f32).ceil() as u32,
            ]
        });
    }
    let grid = topology(&tokens).map_err(|reason| {
        detail.reason = Some(reason);
        Status::NoTable
    })?;
    if minimum < 0.75 {
        detail.reason = Some(Reason::WeakTokens);
        return Err(Status::NoTable);
    }
    let boxes = grid.anchors.iter().map(|a| usable(a.step)).collect();
    detail.reason = None;
    Ok(Prediction { grid, boxes })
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
    dims: [f32; 2],
) -> Vec<Hint> {
    // Limit independent regions, never combine them or deduplicate by
    // text. A rejected neighbour does not poison a disjoint valid table.
    const MAX_TABLES: usize = 16;
    if evidence.tables.len() > MAX_TABLES {
        return Vec::new();
    }
    let candidates: Vec<_> = evidence
        .tables
        .iter()
        .filter_map(|table| {
            vector_table(page, evidence, table, bounds, dims).map(|hint| (table.bounds, hint))
        })
        .collect();
    let conflicts: Vec<_> =
        candidates
            .iter()
            .enumerate()
            .map(|(i, (frame, hint))| {
                candidates.iter().enumerate().any(|(j, (other, second))| {
                    i != j
                        && (overlap(*frame, *other) > 0.
                            || hint.rows.iter().flatten().any(|id| {
                                second.rows.iter().flatten().any(|other_id| id == other_id)
                            }))
                })
            })
            .collect();
    candidates
        .into_iter()
        .zip(conflicts)
        .filter_map(|((_, hint), conflict)| (!conflict).then_some(hint))
        .collect()
}

fn vector_table(
    page: &structure::PageStructure,
    evidence: &super::diagnostic::Page,
    table: &crate::document_geometry::Table,
    bounds: &[[f32; 4]],
    [w, h]: [f32; 2],
) -> Option<Hint> {
    use crate::document_geometry::CellContent;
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
        spans: Vec::new(),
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
    region([l, t, r, b], [w, h], [0.035, 0.018])
}

fn region([l, t, r, b]: [f32; 4], [w, h]: [u32; 2], [px, py]: [f32; 2]) -> Option<RasterRegion> {
    let candidate = RasterRegion {
        left: ((l - px).max(0.) * w as f32).floor() as u32,
        top: ((t - py).max(0.) * h as f32).floor() as u32,
        right: (((r + px).min(1.)) * w as f32).ceil() as u32,
        bottom: (((b + py).min(1.)) * h as f32).ceil() as u32,
    };
    (candidate.w() >= 32
        && candidate.h() >= 32
        && u64::from(candidate.w()) * u64::from(candidate.h())
            <= u64::from(w) * u64::from(h) * 9 / 10)
        .then_some(candidate)
}

fn text_extent(
    page: &structure::PageStructure,
    native: &[Text],
    dims: [u32; 2],
) -> Option<RasterRegion> {
    let bounds = page
        .lines
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .map(|l| l.bounds)
        .chain(native.iter().map(|l| l.bounds))
        .filter(|&b| valid(b))
        .reduce(union)?;
    region(bounds, dims, [0.035, 0.02])
}

// Keep one bounded retry with padding around all usable predictions.
// Reject near-identical crops; the full-page bounds are not evidence of
// table membership and never participate in assigning text.
fn prediction_crop<const N: usize>(
    [left, top, right, bottom]: [u32; 4],
    dims: [u32; 2],
    previous: [Option<RasterRegion>; N],
) -> Result<RasterRegion, RecropSkipped> {
    let [l, t, r, b] = RasterRegion {
        left,
        top,
        right,
        bottom,
    }
    .normalized(dims[0], dims[1]);
    let candidate = region(
        [l, t, r, b],
        dims,
        [
            ((r - l) * 0.08).clamp(0.02, 0.06),
            ((b - t) * 0.08).clamp(0.02, 0.06),
        ],
    )
    .ok_or(RecropSkipped::NotUsefulSize)?;
    let rect = candidate.normalized(dims[0], dims[1]);
    previous
        .into_iter()
        .flatten()
        .all(|p| {
            let other = p.normalized(dims[0], dims[1]);
            let shared = overlap(rect, other);
            shared < 0.95 * (area(rect) + area(other) - shared)
        })
        .then_some(candidate)
        .ok_or(RecropSkipped::AlreadyTried)
}

#[cfg(test)]
fn solve(
    page: &structure::PageStructure,
    native: &[Text],
    dims: [u32; 2],
    infer: impl FnMut(RasterRegion, &mut Attempt) -> Result<Prediction, Status>,
    recheck: &mut impl FnMut([f32; 4], &str) -> bool,
) -> (Option<Hint>, Report) {
    solve_guided(page, native, dims, infer, &mut |bounds, expected| {
        expected
            .filter(|text| recheck(bounds, text))
            .map(str::to_owned)
    })
}

fn solve_guided(
    page: &structure::PageStructure,
    native: &[Text],
    dims: [u32; 2],
    mut infer: impl FnMut(RasterRegion, &mut Attempt) -> Result<Prediction, Status>,
    read: &mut impl FnMut([f32; 4], Option<&str>) -> Option<String>,
) -> (Option<Hint>, Report) {
    let mut report = Report::default();
    let band = content_region(&page.lines, native, dims);
    let extent = text_extent(page, native, dims).filter(|e| {
        band.is_none_or(|b| {
            [e.left, e.top, e.right, e.bottom] != [b.left, b.top, b.right, b.bottom]
        })
    });
    let aligned = guided::candidate(page, native, dims).filter(|candidate| {
        let rect = candidate.normalized(dims[0], dims[1]);
        [band, extent].into_iter().flatten().all(|other| {
            let other = other.normalized(dims[0], dims[1]);
            let shared = overlap(rect, other);
            shared < 0.90 * (area(rect) + area(other) - shared)
        })
    });
    let mut candidates = [
        band.map(|r| ("contentBand", r)),
        extent.map(|r| ("textExtent", r)),
        aligned.map(|r| ("alignedRows", r)),
        Some(("fullPage", full(dims))),
        None,
    ];
    for slot in 0..candidates.len() {
        let Some((name, region)) = candidates[slot] else {
            continue;
        };
        let mut detail = Attempt {
            region: name,
            source_pixels: [region.w(), region.h()],
            ..Attempt::default()
        };
        let result = infer(region, &mut detail);
        if let Err(s @ (Status::ModelMissing | Status::ModelInvalid)) = result {
            report.status = s;
            break;
        }
        let index = report.attempts;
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
                let judged = associate(page, native, &boxes, &p.grid, &mut |bounds, text| {
                    if report.rechecks >= 6 {
                        return false;
                    }
                    report.rechecks += 1;
                    read(bounds, Some(text)).is_some()
                });
                let (judged, used_guidance) = match judged {
                    Err(Reason::MultipleOwners | Reason::UnmatchedText) => {
                        let outcome =
                            guided::associate(page, native, &boxes, &p.grid, &mut |bounds| {
                                if report.cell_reads >= 16 {
                                    return None;
                                }
                                report.cell_reads += 1;
                                read(bounds, None)
                            });
                        (outcome, true)
                    }
                    other => (other, false),
                };
                report.rows = p.grid.rows;
                report.columns = p.grid.cols;
                match judged {
                    Ok((cells, assigned, chosen)) => {
                        let mut spans = vec![vec![]; p.grid.rows];
                        for a in &p.grid.anchors {
                            spans[a.row].push([a.row_span, a.col_span]);
                        }
                        report.status = Status::Reconstructed;
                        report.assigned = assigned;
                        report.guided = used_guidance;
                        report.native = chosen;
                        report.details[index] = Some(detail);
                        return (
                            Some(Hint {
                                method: "slanet",
                                rows: Vec::new(),
                                cells,
                                spans,
                            }),
                            report,
                        );
                    }
                    Err(reason) => {
                        detail.reason = Some(reason);
                        report.status = Status::UnverifiedCells;
                    }
                }
            }
            Err(error) => {
                if report.status != Status::UnverifiedCells {
                    report.status = error;
                }
            }
        }
        if name == "fullPage" {
            match detail
                .predicted_extent
                .ok_or(RecropSkipped::NoReliableExtent)
                .and_then(|b| prediction_crop(b, dims, [band, extent, aligned]))
            {
                Ok(crop) => candidates[4] = Some(("predictedTable", crop)),
                Err(reason) => report.recrop_skipped = Some(reason),
            }
        }
        report.details[index] = Some(detail);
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

fn validate_geometry(
    page: &structure::PageStructure,
    boxes: &[Option<[f32; 4]>],
    grid: &Grid,
) -> Result<[f32; 4], Reason> {
    if boxes.len() != grid.anchors.len() || grid.cols == 0 || grid.rows == 0 {
        return Err(Reason::InvalidCellBoxes);
    }
    let mid = |b: [f32; 4], axis| (b[axis] + b[axis + 2]) * 0.5;
    let mut last_x = vec![0_f32; grid.rows];
    let mut min_y = vec![1_f32; grid.rows];
    let mut max_y = vec![0_f32; grid.rows];
    let mut min_x = vec![1_f32; grid.cols];
    let mut max_x = vec![0_f32; grid.cols];
    let mut extent = None;
    for (b, a) in boxes.iter().zip(&grid.anchors) {
        let Some(b) = *b else { continue };
        if !valid(b) {
            return Err(Reason::InvalidCellBoxes);
        }
        let cx = mid(b, 0);
        let cy = mid(b, 1);
        if cx <= last_x[a.row] {
            return Err(Reason::ColumnOrder);
        }
        last_x[a.row] = cx;
        if a.row_span == 1 {
            min_y[a.row] = min_y[a.row].min(cy);
            max_y[a.row] = max_y[a.row].max(cy);
        }
        if a.col_span == 1 {
            min_x[a.col] = min_x[a.col].min(cx);
            max_x[a.col] = max_x[a.col].max(cx);
        }
        extent = Some(extent.map_or(b, |e| union(e, b)));
    }
    if boxes
        .iter()
        .zip(&grid.anchors)
        .any(|(b, a)| b.is_none() && (a.row_span > 1 || a.col_span > 1))
    {
        return Err(Reason::MissingMergedBox);
    }
    if min_y.iter().zip(&max_y).any(|(l, r)| l > r) {
        return Err(Reason::MissingRowBox);
    }
    if max_y.iter().zip(min_y.iter().skip(1)).any(|(l, r)| l >= r) {
        return Err(Reason::RowOrder);
    }
    if min_x.iter().zip(&max_x).any(|(l, r)| l > r) {
        return Err(Reason::MissingColumnBox);
    }
    if max_x.iter().zip(min_x.iter().skip(1)).any(|(l, r)| l >= r) {
        return Err(Reason::ColumnOrder);
    }
    if page.layout == structure::Layout::Columns {
        return Err(Reason::IndependentColumns);
    }
    // A proposed merged cell cannot claim overlapping neighbors. Its
    // geometry must intersect each logical row/column centre that it spans.
    for (b, a) in boxes.iter().zip(&grid.anchors) {
        let Some(b) = *b else { continue };
        for row in a.row..a.row + a.row_span {
            let at = (min_y[row] + max_y[row]) * 0.5;
            if a.row_span > 1 && !(b[1] < at && at < b[3]) {
                return Err(Reason::RowOrder);
            }
        }
        for col in a.col..a.col + a.col_span {
            let at = (min_x[col] + max_x[col]) * 0.5;
            if a.col_span > 1 && !(b[0] < at && at < b[2]) {
                return Err(Reason::ColumnOrder);
            }
        }
    }
    extent.ok_or(Reason::InvalidCellBoxes)
}

fn associate(
    page: &structure::PageStructure,
    native: &[Text],
    boxes: &[Option<[f32; 4]>],
    grid: &Grid,
    recheck: &mut impl FnMut([f32; 4], &str) -> bool,
) -> Result<(Cells, usize, usize), Reason> {
    let extent = validate_geometry(page, boxes, grid)?;
    let mut cells = vec![None; boxes.len()];
    let mut chosen_native = 0;
    for line in page.lines.iter().filter(|line| valid(line.bounds)) {
        if overlap(line.bounds, extent) < 0.5 * area(line.bounds) {
            continue;
        }
        // Unread regions within predicted table may contain a number.
        if line.text.trim().is_empty() {
            return Err(Reason::UnreadableRegion);
        }
        if let Some(i) = owner(line.bounds, boxes) {
            if cells[i].is_some() {
                return Err(Reason::MultipleOwners);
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
                Some(_) => return Err(Reason::ConflictingText),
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
            .collect::<Option<Vec<_>>>()
            .ok_or(Reason::UnmatchedText)?;
        parts.sort_by(|a, b| a.1.bounds[0].total_cmp(&b.1.bounds[0]));
        if parts.len() < 2
            || parts.windows(2).any(|p| {
                p[0].0 >= p[1].0
                    || grid.anchors[p[0].0].row != grid.anchors[p[1].0].row
                    || overlap(p[0].1.bounds, p[1].1.bounds) > 0.
            })
            || !line
                .text
                .split_whitespace()
                .eq(parts.iter().flat_map(|(_, n)| n.text.split_whitespace()))
        {
            return Err(Reason::UnmatchedText);
        }
        for (i, n) in parts {
            if cells[i].replace(n.text.clone()).is_some() {
                return Err(Reason::MultipleOwners);
            }
            chosen_native += 1;
        }
    }
    matrix(cells, grid, chosen_native)
}

fn matrix(
    cells: Vec<Option<String>>,
    grid: &Grid,
    chosen_native: usize,
) -> Result<(Cells, usize, usize), Reason> {
    let assigned = cells.iter().flatten().count();
    let mut row_support = vec![false; grid.rows];
    let mut col_support = vec![false; grid.cols];
    let mut matrix = vec![vec![]; grid.rows];
    for (a, text) in grid.anchors.iter().zip(cells) {
        if text.is_some() {
            row_support[a.row..a.row + a.row_span].fill(true);
            col_support[a.col..a.col + a.col_span].fill(true);
        }
        matrix[a.row].push(text);
    }
    if assigned * 2 < grid.anchors.len()
        || !row_support.into_iter().all(|s| s)
        || !col_support.into_iter().all(|s| s)
    {
        return Err(Reason::InsufficientSupport);
    }
    Ok((matrix, assigned, chosen_native))
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure::{PageKind, Source, SourceLine};

    #[test]
    fn previews_disjoint_tables_without_reusing_or_deduplicating_occurrences() {
        use crate::document_geometry::{Cell, CellContent, Table};
        let mut fragments = Vec::new();
        let mut bounds = Vec::new();
        let mut source = Vec::new();
        let mut tables = Vec::new();
        for left in [0.05, 0.37, 0.69] {
            let mut cells = Vec::new();
            for r in 0..2 {
                for c in 0..2 {
                    let x = left + 0.10 * c as f32;
                    let y = 0.1 + 0.12 * r as f32;
                    let b = [x, y, x + 0.08, y + 0.08];
                    let id = fragments.len();
                    let text = if c == 0 { "Libellé" } else { "19,80" }.to_owned();
                    fragments.push(text.clone());
                    bounds.push(b);
                    source.push(SourceLine {
                        text,
                        bounds: b,
                        source: Source::Native,
                    });
                    cells.push(Cell {
                        bounds: b,
                        row: r,
                        column: c,
                        row_span: 1,
                        column_span: 1,
                        content: CellContent::Elements(vec![id]),
                    });
                }
            }
            tables.push(Table {
                bounds: [left, 0.1, left + 0.20, 0.34],
                rows: 2,
                columns: 2,
                cells,
            });
        }
        let page = structure::analyze(source, PageKind::Native);
        let mut proof = super::super::diagnostic::Page {
            kind: super::super::diagnostic::PageKind::Native,
            status: super::super::diagnostic::Status::Structured,
            text_unverified: true,
            skipped_fragments: 0,
            fragments,
            tables,
            literal: Vec::new(),
        };
        let hints = vector(&page, &proof, &bounds, [1., 1.]);
        assert_eq!(hints.len(), 3);
        assert_eq!(
            hints
                .iter()
                .flat_map(|h| h.rows.iter().flatten())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            12
        );
        // Rejecting one region must not suppress two disjoint good regions.
        proof.tables[1].cells[0].content = CellContent::Uncertain;
        assert_eq!(vector(&page, &proof, &bounds, [1., 1.]).len(), 2);
        // A duplicated claim competes with the first table, not the third.
        proof.tables.push(proof.tables[0].clone());
        let hints = vector(&page, &proof, &bounds, [1., 1.]);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].rows[0][0], 8);
    }

    #[test]
    fn topology_tracks_cell_tokens_without_flattening_spans() {
        let grid = [3, 5, 48, 48, 6, 5, 48, 48, 6, 5, 48, 48, 6, 4, 49];
        let p = topology(&grid).unwrap();
        assert_eq!((p.rows, p.cols), (3, 2));
        assert_eq!(
            p.anchors.iter().map(|a| a.step).collect::<Vec<_>>(),
            [2, 3, 6, 7, 10, 11]
        );
        assert!(topology(&grid[..grid.len() - 1]).is_err());
        let mut bad = grid;
        bad[3] = 10;
        assert!(topology(&bad).is_err());
    }

    fn regular() -> Grid {
        topology(&[5, 48, 48, 6, 5, 48, 48, 6, 5, 48, 48, 6, 49]).unwrap()
    }

    #[test]
    fn merged_headers_keep_spans_on_uneven_rows_with_an_unknown_cell() {
        let grid = topology(&[5, 7, 10, 8, 9, 6, 5, 48, 48, 6, 5, 48, 48, 6, 49]).unwrap();
        assert_eq!(grid.anchors[0].col_span, 2);
        let boxes = vec![
            Some([0.1, 0.1, 0.9, 0.24]),
            Some([0.1, 0.27, 0.48, 0.43]),
            Some([0.52, 0.27, 0.9, 0.43]),
            None,
            Some([0.52, 0.50, 0.9, 0.78]),
        ];
        let lines = boxes
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                let b = (*b)?;
                Some(SourceLine {
                    text: format!("F{i}"),
                    bounds: [b[0] + 0.01, b[1] + 0.01, b[2] - 0.01, b[3] - 0.01],
                    source: Source::Ocr,
                })
            })
            .collect();
        let mut page = structure::analyze(lines, PageKind::Unknown);
        page.layout = structure::Layout::Ambiguous;
        let (cells, count, _) = associate(&page, &[], &boxes, &grid, &mut |_, _| false).unwrap();
        assert_eq!(count, 4);
        assert_eq!(cells[0], [Some("F0".into())]);
        assert_eq!(cells[2], [None, Some("F4".into())]);

        let rowspan = topology(&[5, 7, 29, 8, 9, 48, 6, 5, 48, 6, 5, 48, 48, 6, 49]).unwrap();
        assert_eq!(rowspan.anchors[0].row_span, 2);
        assert_eq!(rowspan.anchors[2].col, 1);
        assert!(topology(&[5, 7, 29, 8, 9, 48, 6, 5, 48, 48, 6, 5, 48, 48, 6, 49]).is_err());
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
            |region, detail| {
                if region.w() != 1000 {
                    detail.predicted_cells = Some(8);
                    detail.reason = Some(Reason::IncompleteRows);
                    return Err(Status::NoTable);
                }
                detail.predicted_cells = Some(6);
                Ok(Prediction {
                    grid: regular(),
                    boxes: boxes.clone(),
                })
            },
            &mut |_, _| false,
        );
        assert_eq!(report.status, Status::Reconstructed);
        assert!(report.attempts >= 2);
        assert_eq!(
            report.details[0].unwrap().reason,
            Some(Reason::IncompleteRows)
        );
        assert_eq!(report.details[0].unwrap().predicted_cells, Some(8));
        assert_eq!(
            report.details[report.attempts - 1].unwrap().source_pixels,
            [1000, 1000]
        );
        assert_eq!(report.native, 6);
        assert_eq!(hint.unwrap().cells[1][1].as_deref(), Some("1,75"));
        assert_eq!(page.text, before);
        let (_, missing) = solve(
            &page,
            &[],
            [1000, 1000],
            |_, _| Err(Status::ModelMissing),
            &mut |_, _| false,
        );
        assert_eq!(
            (missing.status, missing.attempts),
            (Status::ModelMissing, 0)
        );
    }

    #[test]
    fn retries_a_rejected_full_page_on_its_predicted_region() {
        let (_, native, boxes) = scenario();
        let mut lines = native
            .iter()
            .map(|n| SourceLine {
                text: n.text.clone(),
                bounds: n.bounds,
                source: Source::Ocr,
            })
            .collect::<Vec<_>>();
        lines.extend([
            SourceLine {
                text: "En-tête hors tableau".into(),
                bounds: [0., 0., 1., 0.02],
                source: Source::Ocr,
            },
            SourceLine {
                text: "Pied hors tableau".into(),
                bounds: [0., 0.98, 1., 1.],
                source: Source::Ocr,
            },
        ]);
        let mut page = structure::analyze(lines, PageKind::Unknown);
        page.layout = structure::Layout::Ambiguous;
        let before = page.text.clone();
        let (hint, report) = solve(
            &page,
            &[],
            [1000, 1000],
            |region, detail| {
                if detail.region == "fullPage" {
                    detail.predicted_extent = Some([120, 100, 680, 560]);
                    detail.reason = Some(Reason::IncompleteRows);
                    return Err(Status::NoTable);
                }
                if detail.region == "alignedRows" {
                    return Err(Status::NoTable);
                }
                assert_eq!(detail.region, "predictedTable");
                let [l, t, r, b] = region.normalized(1000, 1000);
                assert!(l < 0.12 && t < 0.1 && r > 0.68 && b > 0.56);
                assert!(t > 0.02 && b < 0.98);
                Ok(Prediction {
                    grid: regular(),
                    boxes: boxes
                        .iter()
                        .map(|bb| {
                            bb.map(|[x, y, x1, y1]| {
                                [
                                    (x - l) / (r - l),
                                    (y - t) / (b - t),
                                    (x1 - l) / (r - l),
                                    (y1 - t) / (b - t),
                                ]
                            })
                        })
                        .collect(),
                })
            },
            &mut |_, _| false,
        );
        assert_eq!(report.status, Status::Reconstructed);
        assert!(report.details.iter().flatten().any(|attempt| {
            attempt.region == "fullPage" && attempt.reason == Some(Reason::IncompleteRows)
        }));
        assert_eq!(report.assigned, 6);
        assert_eq!(hint.unwrap().cells[1][1].as_deref(), Some("1,75"));
        assert_eq!(page.text, before);
        assert!(
            !serde_json::to_string(&report)
                .unwrap()
                .contains("predictedExtent")
        );
    }

    #[test]
    fn does_not_repeat_an_equivalent_crop_or_retry_an_entire_page() {
        let dims = [1000, 1000];
        let bounds = [120, 100, 680, 560];
        let crop = prediction_crop(bounds, dims, [None; 2]).unwrap();
        assert_eq!(
            prediction_crop(bounds, dims, [None, Some(crop)]).err(),
            Some(RecropSkipped::AlreadyTried)
        );
        assert_eq!(
            prediction_crop([20, 20, 980, 980], dims, [None; 2]).err(),
            Some(RecropSkipped::NotUsefulSize)
        );
    }

    #[test]
    fn diagnoses_rejected_topologies_without_repairing_them() {
        assert_eq!(
            topology(&[5, 48, 48, 6, 5, 48, 6, 5, 48, 48, 6, 49]).unwrap_err(),
            Reason::IncompleteRows
        );
        assert_eq!(
            topology(&[5, 7, 29, 29, 8, 9, 6, 49]).unwrap_err(),
            Reason::InvalidSpan
        );
        assert_eq!(
            topology(&[5, 7, 31, 8, 9, 48, 6, 5, 48, 6, 5, 48, 6, 49]).unwrap_err(),
            Reason::InvalidSpan
        );
        assert_eq!(
            topology(&[5, 48, 49]).unwrap_err(),
            Reason::TruncatedStructure
        );
        let mut wide = vec![ROW_OPEN];
        wide.extend([CELL; MAX_COLS + 1]);
        assert_eq!(topology(&wide).unwrap_err(), Reason::GridLimit);
        let grid = topology(&[5, 7, 10, 8, 9, 6, 5, 48, 48, 6, 5, 48, 48, 6, 49]).unwrap();
        let (page, _, _) = scenario();
        assert_eq!(
            associate(&page, &[], &[None; 5], &grid, &mut |_, _| false).unwrap_err(),
            Reason::MissingMergedBox
        );
        assert_eq!(
            associate(&page, &[], &[None; 6], &regular(), &mut |_, _| false).unwrap_err(),
            Reason::MissingRowBox
        );
    }

    #[test]
    fn leaves_values_unassigned_on_mismatch_overlap_or_column_reversal() {
        let (page, mut native, mut boxes) = scenario();
        assert!(associate(&page, &[], &boxes, &regular(), &mut |_, _| false).is_err());
        native[3].text = "9,99".into();
        assert!(associate(&page, &native, &boxes, &regular(), &mut |_, _| false).is_err());
        native[3].text = "1,75".into();
        boxes[3] = boxes[2];
        assert!(associate(&page, &native, &boxes, &regular(), &mut |_, _| false).is_err());
        boxes[3] = Some(native[3].bounds);
        boxes.swap(2, 3);
        assert!(associate(&page, &native, &boxes, &regular(), &mut |_, _| false).is_err());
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
        assert!(associate(&page, &native, &boxes, &regular(), &mut |_, _| false).is_err());
        let (cells, assigned, chosen) =
            associate(&page, &native, &boxes, &regular(), &mut |bounds, text| {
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
        let data = asset(Path::new(&get("M6D_MODEL")), SLANET_SHA256, SLANET_BYTES).unwrap();
        let im = image::open(get("M6D_CROP")).unwrap().into_luma8();
        let (w, h) = im.dimensions();
        let mut session = load(&data).unwrap();
        let grid = recognize(&mut session, im.as_raw(), [w, h], &mut Attempt::default()).unwrap();
        assert_eq!((grid.grid.rows, grid.grid.cols), (5, 4));
        assert!(grid.boxes.iter().flatten().count() >= 16);
    }
    #[test]
    #[ignore = "requires pinned model, runtime and three synthetic table crops"]
    fn real_model_feature_crops() {
        let get = |k| std::env::var(k).unwrap();
        anonym_core::inference::direct::initialize_pinned_runtime(Path::new(&get("M6D_ORT")))
            .unwrap();
        let data = asset(Path::new(&get("M6D_MODEL")), SLANET_SHA256, SLANET_BYTES).unwrap();
        let mut session = load(&data).unwrap();
        for (name, count, spans) in [
            ("native_salary_borderless", 20, 0), // two cells without printed text
            ("native_bank_multipage", 20, 0),    // uneven heights
            ("native_merged_multiline", 17, 3),  // colspan2 and two rowspan2
        ] {
            let path = Path::new(&get("M6D_FEATURES")).join(format!("{name}.png"));
            let image = image::open(path).unwrap().into_luma8();
            let (w, h) = image.dimensions();
            let mut detail = Attempt::default();
            let p = recognize(&mut session, image.as_raw(), [w, h], &mut detail)
                .unwrap_or_else(|_| panic!("synthetic case {name}: {detail:?}"));
            assert_eq!((p.grid.rows, p.grid.cols), (5, 4), "{name}");
            assert_eq!(detail.predicted_cells, Some(count), "{name}");
            assert_eq!(detail.predicted_spans, Some(spans), "{name}");
            if spans > 0 {
                let merged = p
                    .grid
                    .anchors
                    .iter()
                    .filter(|a| a.row_span > 1 || a.col_span > 1)
                    .map(|a| [a.row, a.col, a.row_span, a.col_span])
                    .collect::<Vec<_>>();
                assert_eq!(merged, [[0, 0, 2, 1], [0, 1, 1, 2], [0, 3, 2, 1]]);
            }
        }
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
        let data = asset(Path::new(&get("M6D_MODEL")), SLANET_SHA256, SLANET_BYTES).unwrap();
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
            |region, detail| {
                let crop =
                    image::imageops::crop_imm(&im, region.left, region.top, region.w(), region.h())
                        .to_image();
                recognize(
                    &mut session,
                    crop.as_raw(),
                    [crop.width(), crop.height()],
                    detail,
                )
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
