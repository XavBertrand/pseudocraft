//! Conservative, geometry-only interpretation of an OCR preview.
//!
//! The source-page bounds are never replaced with rectified coordinates. This
//! module does not claim that detected text regions cover all of the page.
use serde::Serialize;

const MAX_GEOMETRY_LINES: usize = 512;
const MIN_GUTTER: f32 = 0.045;
const MAX_CELL_COLUMNS: usize = 8;

type Bounds = [f32; 4];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Native,
    Ocr,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PageKind {
    Native,
    Scan,
    Mixed,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    Lines,
    Columns,
    TableCandidate,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Coverage {
    /// A caller-provided, independently verified native projection only.
    VerifiedNative,
    /// OCR geometry is not proof of completeness, even if all detected lines read cleanly.
    Unverified,
    /// There is a specific missing/ambiguous region in addition to unknown coverage.
    NeedsReview,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Notice {
    NoText,
    UnreadableRegion,
    InvalidGeometry,
    AmbiguousLayout,
    UnverifiedTable,
    AnalysisLimit,
    ConflictingSources,
    UnverifiedTextLayer,
    UnverifiedNativeCandidate,
    UncoveredRegion,
}

#[derive(Clone, Debug)]
pub struct SourceLine {
    pub text: String,
    /// Normalized bounds on the displayed source page (left, top, right, bottom).
    pub bounds: Bounds,
    pub source: Source,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredLine {
    pub text: String,
    pub bounds: Bounds,
    pub source: Source,
    /// Half-open UTF-8 byte offsets into the page text.
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TableKind {
    /// Aligned text geometry only: borders, empty cells and merges were not verified.
    AlignedText,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableCandidate {
    pub kind: TableKind,
    pub rows: usize,
    pub columns: usize,
    pub cells: Vec<CellCandidate>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellCandidate {
    /// Zero-based row/column and line index in the page projection.
    pub row: usize,
    pub column: usize,
    pub line: usize,
    /// No spans are asserted by the geometry-only rule.
    pub row_span: Option<usize>,
    pub column_span: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageStructure {
    pub kind: PageKind,
    pub lines: Vec<StructuredLine>,
    pub text: String,
    pub layout: Layout,
    pub coverage: Coverage,
    pub notices: Vec<Notice>,
    pub table_candidate: Option<TableCandidate>,
}

pub fn analyze(lines: Vec<SourceLine>, kind: PageKind) -> PageStructure {
    analyze_with_order_bounds(
        lines
            .into_iter()
            .map(|line| {
                let bounds = line.bounds;
                (line, bounds)
            })
            .collect(),
        kind,
    )
}

/// Each pair carries independent source and rectified geometry. Rectified
/// coordinates are used for ordering only; output remains on the original page.
pub fn analyze_with_order_bounds(
    lines: Vec<(SourceLine, Bounds)>,
    kind: PageKind,
) -> PageStructure {
    analyze_with_line_order(lines, kind).0
}

/// Returns the source line index for each emitted line. This is identity
/// evidence even when two lines have equal text and overlapping bounds.
pub(super) fn analyze_with_line_order(
    lines: Vec<(SourceLine, Bounds)>,
    kind: PageKind,
) -> (PageStructure, Vec<usize>) {
    let count = lines.len();
    let mut invalid = false;
    let mut unreadable = false;
    let mut any_ocr = false;
    let mut notices = Vec::new();
    let mut regions = Vec::with_capacity(count);
    let mut geometry = Vec::with_capacity(count.min(MAX_GEOMETRY_LINES));
    for (mut line, order_bounds) in lines {
        let good_source = valid(line.bounds);
        let good_order = valid(order_bounds);
        invalid |= !good_source || !good_order;
        if !good_source {
            // Preserve the text and report invalid geometry, without serializing
            // NaN or showing a bogus selectable region.
            line.bounds = [0.0; 4];
        }
        if count <= MAX_GEOMETRY_LINES {
            geometry.push(if good_order { order_bounds } else { [0.0; 4] });
        }
        unreadable |= line.text.trim().is_empty();
        any_ocr |= line.source == Source::Ocr;
        regions.push(Some(line));
    }
    if regions.is_empty()
        || regions
            .iter()
            .flatten()
            .all(|line| line.text.trim().is_empty())
    {
        notices.push(Notice::NoText);
    }
    if unreadable {
        notices.push(Notice::UnreadableRegion);
    }
    if invalid {
        notices.push(Notice::InvalidGeometry);
    }
    let mut order: Vec<_> = (0..count).collect();
    let mut table = None;
    let layout = if count > MAX_GEOMETRY_LINES {
        notices.push(Notice::AnalysisLimit);
        Layout::Ambiguous
    } else if invalid {
        Layout::Ambiguous
    } else if kind == PageKind::Native && !any_ocr {
        // PDFCraft has already validated and ordered this native projection.
        // Do not reorder it with OCR geometry heuristics.
        Layout::Lines
    } else {
        let rows = group_rows(&geometry);
        order = rows.iter().flatten().copied().collect();
        match infer_table(&geometry, &rows) {
            TableInference::Candidate(r, c, cells) => {
                table = Some((r, c, cells));
                notices.push(Notice::UnverifiedTable);
                Layout::TableCandidate
            }
            TableInference::Ambiguous => {
                notices.push(Notice::AmbiguousLayout);
                Layout::Ambiguous
            }
            TableInference::None => match column_order(&geometry, &rows) {
                ColumnOrder::Separate(indices) => {
                    order = indices;
                    Layout::Columns
                }
                ColumnOrder::Ambiguous => {
                    notices.push(Notice::AmbiguousLayout);
                    Layout::Ambiguous
                }
                ColumnOrder::None => Layout::Lines,
            },
        }
    };
    let mut text = String::new();
    let mut lines = Vec::with_capacity(count);
    let mut line_at = vec![0; count];
    for &index in &order {
        let line = regions[index].take().expect("each region is emitted once");
        if !lines.is_empty() {
            text.push('\n');
        }
        let start = text.len();
        text.push_str(&line.text);
        line_at[index] = lines.len();
        lines.push(StructuredLine {
            text: line.text,
            bounds: line.bounds,
            source: line.source,
            start,
            end: text.len(),
        });
    }
    let table_candidate = table.map(|(rows, columns, cells)| TableCandidate {
        kind: TableKind::AlignedText,
        rows,
        columns,
        cells: cells
            .into_iter()
            .map(|(row, column, index)| CellCandidate {
                row,
                column,
                line: line_at[index],
                row_span: None,
                column_span: None,
            })
            .collect(),
    });
    let coverage = if !notices.is_empty() {
        Coverage::NeedsReview
    } else if kind == PageKind::Native && !any_ocr {
        Coverage::VerifiedNative
    } else {
        Coverage::Unverified
    };
    (
        PageStructure {
            kind,
            lines,
            text,
            layout,
            coverage,
            notices,
            table_candidate,
        },
        order,
    )
}

fn valid([l, t, r, b]: Bounds) -> bool {
    l >= 0.0 && t >= 0.0 && r <= 1.0 && b <= 1.0 && l < r && t < b
}

fn center_y(b: Bounds) -> f32 {
    (b[1] + b[3]) * 0.5
}

fn row_match(a: Bounds, b: Bounds) -> bool {
    let tolerance = 0.45 * (a[3] - a[1]).min(b[3] - b[1]);
    (center_y(a) - center_y(b)).abs() <= tolerance
}

fn group_rows(bounds: &[Bounds]) -> Vec<Vec<usize>> {
    let mut indices: Vec<_> = (0..bounds.len()).collect();
    indices.sort_by(|&a, &b| center_y(bounds[a]).total_cmp(&center_y(bounds[b])));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for index in indices {
        if let Some(row) = rows.last_mut()
            && row_match(bounds[row[0]], bounds[index])
        {
            row.push(index);
        } else {
            rows.push(vec![index]);
        }
    }
    for row in &mut rows {
        row.sort_by(|&a, &b| bounds[a][0].total_cmp(&bounds[b][0]));
    }
    rows
}

type CellIndices = Vec<(usize, usize, usize)>;

enum TableInference {
    None,
    Ambiguous,
    Candidate(usize, usize, CellIndices),
}

fn compatible_row(bounds: &[Bounds], prototype: &[usize], row: &[usize]) -> bool {
    row.len() == prototype.len()
        && row
            .iter()
            .zip(prototype)
            .all(|(&i, &j)| (bounds[i][0] - bounds[j][0]).abs() <= 0.025)
        && row
            .windows(2)
            .all(|pair| bounds[pair[1]][0] - bounds[pair[0]][2] >= 0.012)
}

/// A repeated three-or-more column text grid is evidence of a candidate only.
/// Do not infer missing cells, spans, or glyph-level boxes. Multiple runs make
/// the page ambiguous and are not flattened into a fictitious single table.
fn infer_table(bounds: &[Bounds], rows: &[Vec<usize>]) -> TableInference {
    let mut found = None;
    let mut start = 0;
    while start < rows.len() {
        let prototype = &rows[start];
        if !(3..=MAX_CELL_COLUMNS).contains(&prototype.len())
            || !compatible_row(bounds, prototype, prototype)
        {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < rows.len()
            && center_y(bounds[rows[end][0]]) - center_y(bounds[rows[end - 1][0]]) <= 0.10
            && compatible_row(bounds, prototype, &rows[end])
        {
            end += 1;
        }
        if end - start >= 3 {
            if found.is_some() {
                return TableInference::Ambiguous;
            }
            let cells = rows[start..end]
                .iter()
                .enumerate()
                .flat_map(|(row, indices)| {
                    indices
                        .iter()
                        .enumerate()
                        .map(move |(col, &index)| (row, col, index))
                })
                .collect();
            found = Some(TableInference::Candidate(
                end - start,
                prototype.len(),
                cells,
            ));
        }
        start = end;
    }
    found.unwrap_or(TableInference::None)
}

enum ColumnOrder {
    None,
    Separate(Vec<usize>),
    Ambiguous,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Side {
    Left,
    Right,
    Spanning,
}

fn column_order(bounds: &[Bounds], rows: &[Vec<usize>]) -> ColumnOrder {
    if bounds.len() < 6 {
        return ColumnOrder::None;
    }
    let mut candidates: Vec<_> = bounds.iter().map(|b| b[2]).collect();
    candidates.sort_by(f32::total_cmp);
    candidates.dedup();
    let mut best: Option<(usize, Vec<Side>)> = None;
    let mut ambiguous = rows.iter().filter(|row| row.len() >= 2).count() >= 2;
    for start in candidates {
        if !(0.23..=0.70).contains(&start) {
            continue;
        }
        let mut side = Vec::with_capacity(bounds.len());
        let mut left = Vec::new();
        let mut right = Vec::new();
        let mut spanning = Vec::new();
        for (index, b) in bounds.iter().enumerate() {
            side.push(if b[2] <= start {
                left.push(index);
                Side::Left
            } else if b[0] >= start + MIN_GUTTER {
                right.push(index);
                Side::Right
            } else {
                spanning.push(index);
                Side::Spanning
            });
        }
        if left.len() < 3 || right.len() < 3 {
            continue;
        }
        let vertical_extent = |indices: &[usize]| {
            indices
                .iter()
                .fold((1.0_f32, 0.0_f32), |(top, bottom), &i| {
                    (top.min(bounds[i][1]), bottom.max(bounds[i][3]))
                })
        };
        let (lt, lb) = vertical_extent(&left);
        let (rt, rb) = vertical_extent(&right);
        if lb.min(rb) - lt.max(rt) < 0.06 {
            continue;
        }
        ambiguous = true;
        let left_indent = left
            .iter()
            .map(|&i| bounds[i][0])
            .min_by(f32::total_cmp)
            .unwrap();
        let right_indent = right
            .iter()
            .map(|&i| bounds[i][0])
            .min_by(f32::total_cmp)
            .unwrap();
        if right_indent - left_indent < 0.22
            || left
                .iter()
                .filter(|&&i| bounds[i][0] <= left_indent + 0.07)
                .count()
                < 3
            || right
                .iter()
                .filter(|&&i| bounds[i][0] <= right_indent + 0.07)
                .count()
                < 3
        {
            continue;
        }
        // Similar baselines with both columns present are indistinguishable
        // from key/value rows; don't reorder them based on the gutter alone.
        let paired = rows
            .iter()
            .filter(|row| {
                row.iter().any(|&i| side[i] == Side::Left)
                    && row.iter().any(|&i| side[i] == Side::Right)
            })
            .count();
        if paired >= 2 && 2 * paired >= left.len().min(right.len()) {
            continue;
        }
        // Only obvious full-width headings with no concurrent body line can
        // separate independently ordered column sections.
        if spanning.iter().any(|&i| {
            let b = bounds[i];
            b[0] > left_indent + 0.09
                || b[2] < right_indent + 0.08
                || left.iter().chain(&right).any(|&j| {
                    let other = bounds[j];
                    b[1] < other[3] && other[1] < b[3]
                })
        }) {
            continue;
        }
        let score = left.len() + right.len();
        if let Some((previous, category)) = &best {
            if score == *previous && side != *category {
                return ColumnOrder::Ambiguous;
            }
            if score <= *previous {
                continue;
            }
        }
        best = Some((score, side));
    }
    let Some((_, side)) = best else {
        return if ambiguous {
            ColumnOrder::Ambiguous
        } else {
            ColumnOrder::None
        };
    };
    let mut order = Vec::with_capacity(bounds.len());
    let mut left = Vec::new();
    let mut right = Vec::new();
    for &index in rows.iter().flatten() {
        match side[index] {
            Side::Left => left.push(index),
            Side::Right => right.push(index),
            Side::Spanning => {
                order.append(&mut left);
                order.append(&mut right);
                order.push(index);
            }
        }
    }
    order.append(&mut left);
    order.append(&mut right);
    ColumnOrder::Separate(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f32, y: f32, w: f32) -> SourceLine {
        SourceLine {
            text: text.into(),
            bounds: [x, y, x + w, y + 0.018],
            source: Source::Ocr,
        }
    }

    #[test]
    fn reordered_columns_use_rectified_geometry_but_keep_source_and_utf8_offsets() {
        let mut pairs = Vec::new();
        for (name, x, y, w) in [
            ("Titre", 0.1, 0.08, 0.8),
            ("Ère", 0.1, 0.20, 0.34),
            ("A2", 0.1, 0.30, 0.32),
            ("A3", 0.1, 0.40, 0.31),
            ("B1", 0.55, 0.23, 0.32),
            ("B2", 0.55, 0.33, 0.33),
            ("B3", 0.55, 0.43, 0.31),
        ] {
            let mut item = line(name, x, y, w);
            let order = item.bounds;
            let [l, t, r, b] = order;
            item.bounds = [1.0 - b, l, 1.0 - t, r];
            pairs.push((item, order));
        }
        pairs.reverse();
        let page = analyze_with_order_bounds(pairs, PageKind::Scan);
        assert_eq!(page.layout, Layout::Columns);
        assert_eq!(page.text, "Titre\nÈre\nA2\nA3\nB1\nB2\nB3");
        assert!(page.lines[1].bounds[0] > 0.7);
        assert_eq!(&page.text[page.lines[1].start..page.lines[1].end], "Ère");
        assert_eq!(page.coverage, Coverage::Unverified);
    }

    #[test]
    fn aligned_grid_suggests_unverified_cells_without_reordering_tables_into_columns() {
        let mut lines = vec![line("Titre", 0.1, 0.08, 0.8)];
        for row in 0..3 {
            for col in 0..3 {
                lines.push(line(
                    &format!("{row}:{col}"),
                    0.1 + 0.26 * col as f32,
                    0.2 + 0.04 * row as f32,
                    0.12,
                ));
            }
        }
        lines.reverse();
        let page = analyze(lines, PageKind::Mixed);
        assert_eq!(page.layout, Layout::TableCandidate);
        assert_eq!(page.coverage, Coverage::NeedsReview);
        let table = page.table_candidate.unwrap();
        assert_eq!((table.rows, table.columns), (3, 3));
        assert_eq!(table.cells.len(), 9);
        assert!(
            table
                .cells
                .iter()
                .all(|c| c.row_span.is_none() && c.column_span.is_none())
        );
        for cell in table.cells {
            assert_eq!(
                page.lines[cell.line].text,
                format!("{}:{}", cell.row, cell.column)
            );
        }
    }

    #[test]
    fn synchronized_two_column_baselines_are_not_asserted_to_be_prose_columns() {
        let mut lines = Vec::new();
        for row in 0..4 {
            for col in 0..2 {
                lines.push(line(
                    &format!("{row}:{col}"),
                    0.10 + 0.50 * col as f32,
                    0.18 + 0.06 * row as f32,
                    0.27,
                ));
            }
        }
        let page = analyze(lines, PageKind::Scan);
        assert_eq!(page.layout, Layout::Ambiguous);
        assert_eq!(page.coverage, Coverage::NeedsReview);
        assert_eq!(&page.lines[1].text, "0:1");
        assert!(page.table_candidate.is_none());
    }

    #[test]
    fn native_projection_is_not_reordered_by_ocr_heuristics() {
        let mut a = line("premier", 0.1, 0.5, 0.1);
        let mut b = line("second", 0.6, 0.1, 0.1);
        a.source = Source::Native;
        b.source = Source::Native;
        let page = analyze(vec![a, b], PageKind::Native);
        assert_eq!(page.text, "premier\nsecond");
        assert_eq!(page.coverage, Coverage::VerifiedNative);
    }

    #[test]
    fn preserves_text_and_reports_empty_and_broken_boxes() {
        let mut malformed = line("x", 0.1, 0.3, 0.1);
        malformed.bounds[1] = f32::NAN;
        let page = analyze(vec![line("", 0.1, 0.1, 0.1), malformed], PageKind::Unknown);
        assert_eq!(page.text, "\nx");
        assert!(page.notices.contains(&Notice::InvalidGeometry));
        assert!(page.notices.contains(&Notice::UnreadableRegion));
        assert_eq!(page.lines[1].bounds, [0.0; 4]);
        assert_eq!(page.coverage, Coverage::NeedsReview);
    }
}
