//! Review-only table hints. A hint points to existing projection lines; it
//! cannot add, remove, reorder or rewrite text or enter the export pipeline.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

use ort::{session::Session, value::Tensor};
use serde::Serialize;

#[cfg(windows)]
use super::frame::Frame;
use super::{RasterRegion, recognizer::asset, structure};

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
}

pub(super) struct Fallback {
    path: PathBuf,
    session: Option<Session>,
    tried: bool,
}

impl Fallback {
    pub(super) fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(MODEL_NAME),
            session: None,
            tried: false,
        }
    }

    fn session(&mut self) -> Option<&mut Session> {
        if !self.tried {
            self.tried = true;
            self.session = asset(&self.path, SHA256, 7_782_138)
                .ok()
                .and_then(|b| load(&b));
        }
        self.session.as_mut()
    }

    #[cfg(windows)]
    pub(super) fn suggest(
        &mut self,
        frame: &Frame,
        page: &structure::PageStructure,
    ) -> Option<Hint> {
        let (rows, region) = aligned(page, frame.dimensions())?;
        let (w, h) = (region.w(), region.h());
        let crop = frame.crop(region)?;
        let (r, c) = recognize(self.session()?, crop.pixels(), w, h)?;
        (rows.len() == r && rows.first()?.len() == c).then_some(Hint {
            method: "slanet",
            rows,
        })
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
fn topology(tokens: &[usize]) -> Option<(usize, usize)> {
    let mut t = tokens.iter().copied().peekable();
    if t.peek() == Some(&START) {
        t.next();
    }
    let (mut rows, mut columns) = (0, 0);
    // Optional thead/tbody, but require every row and every cell to close.
    let mut section = None;
    while let Some(tok) = t.next() {
        match tok {
            1 | 3 if section.is_none() => section = Some(tok),
            2 | 4 if section == Some(tok - 1) => section = None,
            ROW_OPEN => {
                let mut n = 0;
                loop {
                    match t.next()? {
                        CELL => n += 1, // <td></td>
                        7 if t.next() == Some(8) && t.next() == Some(9) => n += 1,
                        7 => return None,
                        ROW_CLOSE => break, // </tr>
                        _ => return None,
                    }
                    if n > 8 {
                        return None;
                    }
                }
                if n < 3 || (columns != 0 && columns != n) {
                    return None;
                }
                columns = n;
                rows += 1;
                if rows > 32 {
                    return None;
                }
            }
            END if section.is_none() && rows >= 3 && t.peek().is_none() => {
                return Some((rows, columns));
            }
            _ => return None,
        }
    }
    None
}

fn recognize(session: &mut Session, pixels: &[u8], w: u32, h: u32) -> Option<(usize, usize)> {
    let original = image::GrayImage::from_raw(w, h, pixels.to_vec())?;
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
    let tensor = Tensor::from_array(([1usize, 3, SIDE, SIDE], data.into_boxed_slice())).ok()?;
    let out = session.run(ort::inputs![tensor].ok()?).ok()?;
    let (shape, scores) = out[1].try_extract_raw_tensor::<f32>().ok()?;
    let [1, steps, 50] = shape else { return None };
    if *steps <= 0 || *steps as usize > STEPS || scores.len() != *steps as usize * CLASSES {
        return None;
    }
    let mut tokens = Vec::new();
    for row in scores.chunks_exact(CLASSES) {
        if row
            .iter()
            .any(|p| !p.is_finite() || !(0. ..=1.).contains(p))
        {
            return None;
        }
        let (i, &best) = row.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        if best < 0.80 {
            return None;
        }
        tokens.push(i);
        if i == END {
            break;
        }
    }
    topology(&tokens)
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

fn aligned(
    page: &structure::PageStructure,
    [w, h]: [u32; 2],
) -> Option<(Vec<Vec<usize>>, RasterRegion)> {
    let derived;
    let candidate = if let Some(candidate) = page.table_candidate.as_ref() {
        candidate
    } else if page.coverage == structure::Coverage::VerifiedNative {
        // The native projection must keep its original order, but its
        // positioned lines can still supply an independent crop proposal.
        let (analysis, order) = structure::analyze_with_line_order(
            page.lines
                .iter()
                .map(|line| {
                    (
                        structure::SourceLine {
                            text: String::new(),
                            bounds: line.bounds,
                            source: line.source,
                        },
                        line.bounds,
                    )
                })
                .collect(),
            structure::PageKind::Mixed,
        );
        let mut table = analysis.table_candidate?;
        for cell in &mut table.cells {
            cell.line = *order.get(cell.line)?;
        }
        derived = table;
        &derived
    } else {
        return None;
    };
    let (r, c) = (candidate.rows, candidate.columns);
    if !(3..=32).contains(&r) || !(3..=8).contains(&c) || candidate.cells.len() != r * c {
        return None;
    }
    let mut rows = vec![vec![None; c]; r];
    let mut used = vec![false; page.lines.len()];
    let (mut l, mut t, mut right, mut b) = (1_f32, 1_f32, 0_f32, 0_f32);
    for cell in &candidate.cells {
        let row = rows.get_mut(cell.row)?.get_mut(cell.column)?;
        let line = page.lines.get(cell.line)?;
        let [x, y, x1, y1] = line.bounds;
        if row.is_some()
            || used[cell.line]
            || line.text.trim().is_empty()
            || !(0. <= x && x < x1 && x1 <= 1. && 0. <= y && y < y1 && y1 <= 1.)
        {
            return None;
        }
        *row = Some(cell.line);
        used[cell.line] = true;
        l = l.min(x);
        t = t.min(y);
        right = right.max(x1);
        b = b.max(y1);
    }
    // Padding bounded relative to the evidenced grid, not a whole-page guess.
    let px = ((right - l) * 0.04).min(0.025);
    let py = ((b - t) * 0.07).min(0.030);
    let region = RasterRegion {
        left: ((l - px).max(0.) * w as f32).floor() as u32,
        top: ((t - py).max(0.) * h as f32).floor() as u32,
        right: (((right + px).min(1.) * w as f32).ceil() as u32).min(w),
        bottom: (((b + py).min(1.) * h as f32).ceil() as u32).min(h),
    };
    let [l, t, right, b] = region.normalized(w, h);
    // Reject a crop crossing an unrelated line (header, footer, adjacent
    // column), rather than quietly forcing it into the predicted table.
    if page.lines.iter().zip(used).any(|(line, used)| {
        let [x, y, x1, y1] = line.bounds;
        !used && x < right && x1 > l && y < b && y1 > t
    }) {
        return None;
    }
    let rows = rows
        .into_iter()
        .map(|row| row.into_iter().collect())
        .collect::<Option<_>>()?;
    Some((rows, region))
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure::{PageKind, Source, SourceLine};

    #[test]
    fn topology_requires_closed_regular_rows_and_rejects_spans() {
        let grid = [
            3, 5, 48, 48, 48, 6, 5, 48, 48, 48, 6, 5, 48, 48, 48, 6, 4, 49,
        ];
        assert_eq!(topology(&grid), Some((3, 3)));
        assert_eq!(topology(&grid[..grid.len() - 1]), None);
        let mut bad = grid;
        bad[3] = 10; // colspan in the pinned model vocabulary
        assert_eq!(topology(&bad), None);
        bad[3] = 48;
        bad[15] = 48; // unclosed row
        assert_eq!(topology(&bad), None);
        assert_eq!(topology(&[5, 48, 48, 6, 49]), None);
    }

    fn aligned_page(spanning: bool) -> structure::PageStructure {
        let mut lines: Vec<_> = (0..3)
            .flat_map(|r| {
                (0..3).map(move |c| {
                    let x = 0.1 + c as f32 * 0.2;
                    let y = 0.2 + r as f32 * 0.06;
                    SourceLine {
                        text: "123,45".into(), // same value, distinct occurrence
                        bounds: [x, y, x + 0.08, y + 0.02],
                        source: Source::Ocr,
                    }
                })
            })
            .collect();
        if spanning {
            lines.push(SourceLine {
                text: "Outside line".into(),
                bounds: [0.09, 0.346, 0.69, 0.35],
                source: Source::Ocr,
            });
        }
        let mut page = structure::analyze(lines, PageKind::Scan);
        // Supply independent candidate IDs explicitly for the crop test.
        page.table_candidate = Some(structure::TableCandidate {
            kind: structure::TableKind::AlignedText,
            rows: 3,
            columns: 3,
            cells: (0..9)
                .map(|i| structure::CellCandidate {
                    row: i / 3,
                    column: i % 3,
                    line: i,
                    row_span: None,
                    column_span: None,
                })
                .collect(),
        });
        page
    }

    #[test]
    fn bounded_crop_preserves_distinct_equal_values_and_rejects_extra_text() {
        let page = aligned_page(false);
        let (rows, _) = aligned(&page, [1000, 1000]).unwrap();
        assert_eq!(rows, vec![vec![0, 1, 2], vec![3, 4, 5], vec![6, 7, 8]]);
        assert_eq!(page.text.matches("123,45").count(), 9);
        assert!(aligned(&aligned_page(true), [1000, 1000]).is_none());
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
        assert_eq!(recognize(&mut session, im.as_raw(), w, h), Some((5, 4)));
    }
}
