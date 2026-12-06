//! Table Transformer forecasts shapes; only existing, positioned text enters
//! the review. Raster evidence can corroborate a forecast, never a document's
//! overall coverage. All coordinates in this module are display fractions.
#![cfg_attr(not(windows), allow(dead_code))]

use super::{
    RasterRegion,
    structure::StructuredLine,
    tatr_runtime::{Box as Object, Class},
};
#[cfg(any(windows, all(test, feature = "pdf-compat-research")))]
use super::{
    structure::PageStructure,
    table_review::{Hint, Text},
};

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

#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub status: &'static str,
    pub detected: usize,
    pub proposals: usize,
    pub corroborated: usize,
    pub issues: Vec<&'static str>,
    pub preview_ocr_cells: usize,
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

fn affine(b: Bounds, within: Bounds) -> Bounds {
    let [l, t, r, bt] = within;
    [
        l + b[0] * (r - l),
        t + b[1] * (bt - t),
        l + b[2] * (r - l),
        t + b[3] * (bt - t),
    ]
}

fn crop([l, t, r, b]: Bounds, [w, h]: [u32; 2]) -> Option<RasterRegion> {
    let dx = (r - l) * 0.015;
    let dy = (b - t) * 0.015;
    let region = RasterRegion {
        left: ((l - dx).max(0.) * w as f32).floor() as u32,
        top: ((t - dy).max(0.) * h as f32).floor() as u32,
        right: ((r + dx).min(1.) * w as f32).ceil() as u32,
        bottom: ((b + dy).min(1.) * h as f32).ceil() as u32,
    };
    (region.w() >= 32 && region.h() >= 32).then_some(region)
}

fn blank_cell(b: Bounds, pixels: &[u8], [w, h]: [u32; 2]) -> bool {
    let [l, t, r, b] = b;
    let x0 = (l * w as f32).ceil() as u32 + 3;
    let x1 = ((r * w as f32).floor() as u32).saturating_sub(3);
    let y0 = (t * h as f32).ceil() as u32 + 3;
    let y1 = ((b * h as f32).floor() as u32).saturating_sub(3);
    x0 < x1
        && y0 < y1
        && x1 <= w
        && y1 <= h
        && (y0..y1).all(|y| {
            pixels[(y * w + x0) as usize..(y * w + x1) as usize]
                .iter()
                .all(|&p| p >= 242)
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
    page: &PageStructure,
    native: &[Text],
    mut read_cell: impl FnMut(Bounds) -> Option<String>,
) -> (Vec<Hint>, Vec<LocatedTable>, Report) {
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
    for (i, candidate) in candidates.iter().enumerate() {
        if candidates
            .iter()
            .enumerate()
            .any(|(j, o)| i != j && shared(candidate.bounds, o.bounds) > 0.)
        {
            info.issue("overlappingRegions");
            continue;
        }
        let Some(raster) = crop(candidate.bounds, dims)
            .and_then(|region| frame.crop(region).map(|raster| (region, raster)))
        else {
            info.issue("invalidCrop");
            continue;
        };
        let (region, raster) = raster;
        let Some(raw) = models.structure(raster.pixels(), raster.dimensions()) else {
            info.issue("structureUnavailable");
            continue;
        };
        let Some(mut table) = topology(&raw) else {
            info.issue("invalidGrid");
            continue;
        };
        let n = region.normalized(dims[0], dims[1]);
        table.bounds = affine(table.bounds, n);
        for c in &mut table.cells {
            c.bounds = affine(c.bounds, n);
        }
        if !valid(table.bounds) {
            info.issue("invalidGrid");
            continue;
        }
        let association = associate(&mut table, &page.lines);
        if let Err(reason) = association {
            info.issue(reason);
        }
        let borders = table
            .cells
            .iter()
            .map(|c| bordered(c.bounds, frame.pixels(), dims))
            .collect::<Vec<_>>();
        let has_borders = borders.iter().all(|&b| b);
        if !has_borders {
            info.issue("unverifiedBorders");
        }
        let associated = association.is_ok();
        let hidden_ink = associated
            && table
                .cells
                .iter()
                .any(|c| c.lines.is_empty() && !blank_cell(c.bounds, frame.pixels(), dims));
        if hidden_ink {
            info.issue("unverifiedEmptyCell");
        }
        let trusted = associated && has_borders && !hidden_ink;
        let mut cells = vec![Vec::new(); table.rows];
        let mut spans = vec![Vec::new(); table.rows];
        for (i, c) in table.cells.iter().enumerate() {
            let content = if associated {
                (!c.lines.is_empty()).then(|| {
                    c.lines
                        .iter()
                        .map(|&j| page.lines[j].text.as_str())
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
                    && !blank_cell(c.bounds, frame.pixels(), dims)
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
        if trusted {
            info.corroborated += 1;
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
    (hints, verified, info)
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
        let page = reader.recognize_worker_frame(frame.clone(), None).unwrap();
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
        let (_, _, report) = analyze(&mut models, &frame, &page.structure, &native, |_| None);
        println!("{}", serde_json::to_string(&report).unwrap());
        assert_ne!(report.status, "inferenceUnavailable");
    }
}
