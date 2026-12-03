//! Reconcile independently verified simple TrueType text runs with PDFCraft geometry.
//! The first expansion admits plain lines and aligned, single-line table cells only.
use pdfcraft_render::PageText;

use super::super::{Origin, Projection, Refusal, Warning};

const EPS: f32 = 0.1;
const COLUMN_EPS: f32 = 0.2;

#[derive(Default)]
pub(in crate::pdf) struct Recorder {
    current: Run,
    runs: Vec<Run>,
}

#[derive(Default)]
struct Run {
    anchor: Option<[f32; 2]>,
    glyphs: Vec<String>,
}

impl Recorder {
    pub(super) fn begin(&mut self) {
        self.current = Run::default();
    }

    pub(super) fn position(&mut self, anchor: [f32; 2]) -> bool {
        self.current.anchor.replace(anchor).is_none()
    }

    pub(super) fn glyph(&mut self, text: &str) {
        self.current.glyphs.push(text.to_owned());
    }

    pub(super) fn finish(&mut self) -> bool {
        let run = std::mem::take(&mut self.current);
        if run.anchor.is_none()
            || self.runs.len() >= 512
            || run.glyphs.first().is_none_or(|g| g == " ")
            || run.glyphs.last().is_none_or(|g| g == " ")
        {
            return false;
        }
        self.runs.push(run);
        true
    }

    pub(in crate::pdf) fn append(
        self,
        result: &mut Projection,
        text: &PageText,
        page: usize,
    ) -> Result<(), Refusal> {
        let refusal = Refusal::IncompleteExtraction { page };
        let mut indexes: Vec<_> = (0..text.glyphs.len())
            .filter(|&i| text.glyphs[i].text != " ")
            .collect();
        // PDFCraft's em rectangle ends 0.2 em below the baseline for horizontal text.
        let baseline = |i: usize| {
            let rect = text.glyphs[i].rect;
            rect[3] - 0.2 * (rect[3] - rect[1])
        };
        let mut runs = self.runs;
        runs.sort_by(|a, b| {
            let (a, b) = (a.anchor.unwrap_or_default(), b.anchor.unwrap_or_default());
            a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0]))
        });
        let mut rows: Vec<Vec<Run>> = Vec::new();
        for run in runs {
            if let Some(row) = rows.last_mut()
                && (run.anchor.ok_or(refusal)?[1] - row[0].anchor.ok_or(refusal)?[1]).abs() <= EPS
            {
                row.push(run);
            } else {
                rows.push(vec![run]);
            }
        }
        let mut row_number = 0;
        let mut saw_table = false;
        while row_number < rows.len() {
            if rows[row_number].len() == 1 {
                row_number += 1;
                continue;
            }
            let start = row_number;
            let cols: Vec<_> = rows[start]
                .iter()
                .map(|r| r.anchor.unwrap_or_default()[0])
                .collect();
            if cols.len() < 3 || !cols.windows(2).all(|x| x[1] - x[0] >= 12.0) {
                return Err(refusal);
            }
            while row_number < rows.len()
                && rows[row_number].len() == cols.len()
                && rows[row_number]
                    .iter()
                    .zip(&cols)
                    .all(|(r, x)| (r.anchor.unwrap_or_default()[0] - x).abs() <= COLUMN_EPS)
            {
                row_number += 1;
            }
            if row_number - start < 2 {
                return Err(refusal);
            }
            saw_table = true;
        }

        for (row_index, row) in rows.iter_mut().enumerate() {
            let y = row[0].anchor.ok_or(refusal)?[1];
            let mut matching: Vec<_> = indexes
                .extract_if(.., |i| (baseline(*i) - y).abs() <= EPS)
                .collect();
            matching.sort_by(|&a, &b| text.glyphs[a].rect[0].total_cmp(&text.glyphs[b].rect[0]));
            let mut matching = matching.into_iter();
            row.sort_by(|a, b| {
                a.anchor.unwrap_or_default()[0].total_cmp(&b.anchor.unwrap_or_default()[0])
            });
            if row_index > 0 {
                result.push("\n", page, Origin::LineBreak)?;
            }
            let mut previous_right = f32::NEG_INFINITY;
            for (col, run) in row.iter().enumerate() {
                if col > 0 {
                    result.push("\t", page, Origin::CellBreak)?;
                }
                let x = run.anchor.ok_or(refusal)?[0];
                if previous_right > x + EPS {
                    return Err(refusal);
                }
                for (offset, expected) in run.glyphs.iter().enumerate() {
                    if expected == " " {
                        result.push(" ", page, Origin::WordBreak)?;
                        continue;
                    }
                    let glyph = &text.glyphs[matching.next().ok_or(refusal)?];
                    if glyph.text != *expected || (offset == 0 && (glyph.rect[0] - x).abs() > EPS) {
                        return Err(refusal);
                    }
                    result.push(&glyph.text, page, Origin::Glyph { quad: glyph.quad })?;
                    previous_right = glyph.rect[2];
                }
            }
            if matching.next().is_some() {
                return Err(refusal);
            }
        }
        if !indexes.is_empty() {
            return Err(refusal);
        }
        if saw_table {
            result.warnings.push(Warning::InferredTable { page });
        }
        Ok(())
    }
}
