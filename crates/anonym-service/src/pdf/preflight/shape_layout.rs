//! Reconcile independently verified simple TrueType text runs with PDFCraft geometry.
//! Infer bounded table cells only when paint order and independent glyph geometry agree.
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
        let mut runs: Vec<_> = self.runs.into_iter().enumerate().collect();
        runs.sort_by(|(_, a), (_, b)| {
            let (a, b) = (a.anchor.unwrap_or_default(), b.anchor.unwrap_or_default());
            a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0]))
        });

        let mut verified = Vec::with_capacity(runs.len());
        let mut iter = runs.into_iter().peekable();
        while let Some((id, first)) = iter.next() {
            let y = first.anchor.ok_or(refusal)?[1];
            let mut matching: Vec<_> = indexes
                .extract_if(.., |i| (baseline(*i) - y).abs() <= EPS)
                .collect();
            matching.sort_by(|&a, &b| text.glyphs[a].rect[0].total_cmp(&text.glyphs[b].rect[0]));
            let mut matching = matching.into_iter();
            let mut same_y = vec![(id, first)];
            while iter
                .peek()
                .is_some_and(|(_, next)| (next.anchor.unwrap_or_default()[1] - y).abs() <= EPS)
            {
                same_y.push(iter.next().ok_or(refusal)?);
            }
            same_y.sort_by(|(_, a), (_, b)| {
                a.anchor.unwrap_or_default()[0].total_cmp(&b.anchor.unwrap_or_default()[0])
            });
            let mut previous_right = f32::NEG_INFINITY;
            for (id, run) in same_y {
                let [x, y] = run.anchor.ok_or(refusal)?;
                if previous_right > x + EPS {
                    return Err(refusal);
                }
                let mut top = f32::INFINITY;
                let mut bottom = f32::NEG_INFINITY;
                let mut sequence = Vec::with_capacity(run.glyphs.len());
                for (offset, expected) in run.glyphs.iter().enumerate() {
                    if expected == " " {
                        sequence.push(None);
                        continue;
                    }
                    let i = matching.next().ok_or(refusal)?;
                    let glyph = &text.glyphs[i];
                    if glyph.text != *expected || (offset == 0 && (glyph.rect[0] - x).abs() > EPS) {
                        return Err(refusal);
                    }
                    let [_, glyph_top, right, glyph_bottom] = glyph.rect;
                    top = top.min(glyph_top);
                    bottom = bottom.max(glyph_bottom);
                    previous_right = previous_right.max(right);
                    sequence.push(Some(i));
                }
                verified.push(LaidRun {
                    id,
                    x,
                    y,
                    top,
                    bottom,
                    right: previous_right,
                    glyphs: sequence,
                    source: run.glyphs.concat(),
                });
            }
            if matching.next().is_some() {
                return Err(refusal);
            }
        }
        if !indexes.is_empty() {
            return Err(refusal);
        }
        // Use source order only after checking every run against the independently rendered page.
        // On this profile a table is painted left-to-right, cell-by-cell.
        verified.sort_by_key(|r| r.id);
        let rows = logical_rows(&verified).ok_or(refusal)?;
        let mut saw_table = false;
        let mut saw_wrap = false;
        for (row_index, row) in rows.iter().enumerate() {
            if row_index > 0 {
                result.push("\n", page, Origin::LineBreak)?;
            }
            saw_table |= row.len() > 1;
            for (col, cell) in row.iter().enumerate() {
                if col > 0 {
                    result.push("\t", page, Origin::CellBreak)?;
                }
                for (line, run) in cell.iter().enumerate() {
                    if line > 0 {
                        saw_wrap = true;
                        result.push(" ", page, Origin::WordBreak)?;
                    }
                    for glyph in &run.glyphs {
                        if let Some(i) = *glyph {
                            let glyph = &text.glyphs[i];
                            result.push(&glyph.text, page, Origin::Glyph { quad: glyph.quad })?;
                        } else {
                            result.push(" ", page, Origin::WordBreak)?;
                        }
                    }
                }
            }
        }
        if saw_table {
            result.warnings.push(Warning::InferredTable { page });
        }
        if saw_wrap {
            result.warnings.push(Warning::InferredCellWrap { page });
        }
        Ok(())
    }
}

struct LaidRun {
    id: usize,
    x: f32,
    y: f32,
    top: f32,
    bottom: f32,
    right: f32,
    glyphs: Vec<Option<usize>>,
    source: String,
}

type LogicalRow<'a> = Vec<&'a [LaidRun]>;
const MAX_CELL_LINES: usize = 4;
const MAX_COLUMNS: usize = 16;

fn logical_rows(runs: &[LaidRun]) -> Option<Vec<LogicalRow<'_>>> {
    let aligned = |x: f32, start: f32| (x - start).abs() <= COLUMN_EPS;
    let mut result = Vec::new();
    let mut start = 0;
    let mut prior_bottom = f32::NEG_INFINITY;
    while let Some(first) = runs.get(start) {
        let header_end = start
            + runs[start..]
                .iter()
                .take_while(|r| (r.y - first.y).abs() <= EPS)
                .count();
        let header = &runs[start..header_end];
        if header.len() == 1 {
            prior_bottom = append_row(&mut result, vec![header], prior_bottom)?;
            start = header_end;
            continue;
        }
        if !(3..=MAX_COLUMNS).contains(&header.len())
            || !header
                .windows(2)
                .all(|pair| pair[1].x - pair[0].x >= 12.0 && pair[0].right <= pair[1].x + EPS)
        {
            return None;
        }
        prior_bottom = append_row(
            &mut result,
            header.iter().map(std::slice::from_ref).collect(),
            prior_bottom,
        )?;
        let mut next = header_end;
        let mut bodies = 0;
        while runs.get(next).is_some_and(|r| aligned(r.x, first.x)) {
            let mut row = Vec::with_capacity(header.len());
            for (col, head) in header.iter().enumerate() {
                let begin = next;
                while let Some(run) = runs.get(next) {
                    if !aligned(run.x, head.x) {
                        break;
                    }
                    if next - begin >= MAX_CELL_LINES
                        || header
                            .get(col + 1)
                            .is_some_and(|neighbor| run.right > neighbor.x + EPS)
                    {
                        return None;
                    }
                    if next > begin {
                        let prev = &runs[next - 1];
                        let step = run.y - prev.y;
                        let em = (prev.bottom - prev.top).max(run.bottom - run.top);
                        if run.top < prev.bottom - EPS
                            || !(em - EPS..=em * 1.65).contains(&step)
                            || !ordinary_word_wrap(&prev.source, &run.source)
                        {
                            return None;
                        }
                    }
                    next += 1;
                }
                if next == begin {
                    return None;
                }
                row.push(&runs[begin..next]);
            }
            // All cells must intersect a common horizontal band. This catches a left- or
            // right-aligned block from another row and unrelated columns of prose.
            let common_top = row
                .iter()
                .map(|r| r[0].top)
                .fold(f32::NEG_INFINITY, f32::max);
            let common_bottom = row
                .iter()
                .map(|r| r.last().unwrap().bottom)
                .fold(f32::INFINITY, f32::min);
            if common_bottom - common_top < 1.0 {
                return None;
            }
            prior_bottom = append_row(&mut result, row, prior_bottom)?;
            bodies += 1;
        }
        if bodies == 0
            || runs
                .get(next)
                .is_some_and(|r| header.iter().any(|head| aligned(r.x, head.x)))
        {
            return None;
        }
        start = next;
    }
    Some(result)
}

fn append_row<'a>(
    rows: &mut Vec<LogicalRow<'a>>,
    row: LogicalRow<'a>,
    prior_bottom: f32,
) -> Option<f32> {
    let top = row
        .iter()
        .flat_map(|cell| cell.iter())
        .map(|r| r.top)
        .fold(f32::INFINITY, f32::min);
    let bottom = row
        .iter()
        .flat_map(|cell| cell.iter())
        .map(|r| r.bottom)
        .fold(f32::NEG_INFINITY, f32::max);
    if top < prior_bottom - EPS {
        return None;
    }
    rows.push(row);
    Some(bottom)
}

fn ordinary_word_wrap(previous: &str, next: &str) -> bool {
    let word = |s: &str| {
        s.chars().count() >= 2
            && s.chars().all(char::is_alphabetic)
            && s.chars().any(char::is_lowercase)
    };
    // Without an explicit source space this is only an ordinary-word wrap.
    // In particular, do not insert separators into apparent URLs, email
    // addresses, account numbers, or hyphenated identifiers.
    previous.split_whitespace().next_back().is_some_and(word)
        && next.split_whitespace().next().is_some_and(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(x: f32, y: f32, source: &str) -> LaidRun {
        LaidRun {
            id: 0,
            x,
            y,
            top: y - 9.6,
            bottom: y + 2.4,
            right: x + 24.0,
            glyphs: vec![],
            source: source.to_owned(),
        }
    }

    fn table(upper: &str, lower: &str) -> Vec<LaidRun> {
        vec![
            run(30.0, 60.0, "Pièce"),
            run(100.0, 60.0, "Objet"),
            run(190.0, 60.0, "Montant"),
            run(30.0, 97.0, "1"),
            run(100.0, 90.0, upper),
            run(100.0, 104.0, lower),
            run(190.0, 97.0, "250 €"),
        ]
    }

    #[test]
    fn aligns_wrapped_cells_without_swallowing_adjacent_columns_or_rows() {
        let mut runs = table("Affiche", "créée");
        runs.extend([
            run(30.0, 130.0, "2"),
            run(100.0, 130.0, "Contrat"),
            run(190.0, 130.0, "100 €"),
            run(24.0, 155.0, "Fin du contrat"),
        ]);
        let rows = logical_rows(&runs).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[1][1]
                .iter()
                .map(|r| r.source.as_str())
                .collect::<Vec<_>>(),
            ["Affiche", "créée"]
        );
        assert_eq!(rows[2][1][0].source, "Contrat");
        assert_eq!(rows[3][0][0].source, "Fin du contrat");
    }

    #[test]
    fn refuses_split_identifiers_and_ambiguous_geometry() {
        for (first, last) in [
            ("contact@exa", "mple.fr"),
            ("RÉF-", "303"),
            ("1250", "7893"),
        ] {
            assert!(logical_rows(&table(first, last)).is_none());
        }
        let mut shifted = table("Affiche", "créée");
        shifted[5].x += 4.0;
        assert!(logical_rows(&shifted).is_none());
        let mut reorder = table("Affiche", "créée");
        reorder.swap(3, 5);
        assert!(logical_rows(&reorder).is_none());
        let mut overlap = table("Affiche", "créée");
        overlap[4].right = 200.0;
        assert!(logical_rows(&overlap).is_none());
        assert!(logical_rows(&table("Affiche", "créée")[..6]).is_none());
    }
}
