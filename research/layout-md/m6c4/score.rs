//! Ground-truth comparison in memory. Report only fixed labels and counts.
use anonym_service::document_geometry::{Cell, CellContent, Table};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

#[derive(Deserialize)]
struct TruthPage {
    tables: Vec<TruthTable>,
}
#[derive(Deserialize)]
struct TruthTable {
    bbox: [f32; 4],
    cells: Vec<TruthCell>,
}
#[derive(Deserialize)]
struct TruthCell {
    row: u32,
    col: u32,
    rowspan: u32,
    colspan: u32,
    text: String,
}

type Anchor = (u32, u32, u32, u32);
impl TruthCell {
    fn anchor(&self) -> Anchor {
        (self.row, self.col, self.rowspan, self.colspan)
    }
}
fn anchor(c: &Cell) -> Anchor {
    (c.row, c.column, c.row_span, c.column_span)
}

#[derive(Default, Debug, Serialize)]
struct Metrics {
    expected_tables: usize,
    emitted_tables: usize,
    matched_tables: usize,
    exact_grids: usize,
    missing_tables: usize,
    unmatched_emitted_tables: usize,
    expected_fragments: usize,
    preserved_exact_fragments: usize,
    expected_cells: usize,
    exact_cells: usize,
    expected_numeric_tokens: usize,
    correctly_associated_numeric_tokens: usize,
    incorrect_or_extra_numeric_tokens_in_cells: usize,
}

fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect()
}

fn count<S: Ord>(tokens: impl IntoIterator<Item = S>) -> BTreeMap<S, usize> {
    let mut result = BTreeMap::new();
    for token in tokens {
        *result.entry(token).or_default() += 1;
    }
    result
}
fn common<S: Ord>(a: &BTreeMap<S, usize>, b: &BTreeMap<S, usize>) -> usize {
    a.iter().map(|(k, c)| c.min(b.get(k).unwrap_or(&0))).sum()
}

// Canonicalize signed integer/decimal tokens and 3-digit space groups.
// Letters, ordinary whitespace, punctuation and dates do not join tokens.
fn numbers(s: &str) -> Vec<String> {
    let txt: Vec<char> = norm(s).replace('−', "-").chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < txt.len() {
        let start = i;
        if matches!(txt[i], '+' | '-') {
            i += 1;
        }
        let digits = i;
        while txt.get(i).is_some_and(char::is_ascii_digit) {
            i += 1;
        }
        if i == digits {
            i = start + 1;
            continue;
        }
        if i - digits <= 3 {
            while txt.get(i) == Some(&' ')
                && txt
                    .get(i + 1..i + 4)
                    .is_some_and(|v| v.iter().all(char::is_ascii_digit))
                && !txt.get(i + 4).is_some_and(char::is_ascii_digit)
            {
                i += 4;
            }
        }
        if txt.get(i).is_some_and(|c| matches!(c, '.' | ','))
            && txt.get(i + 1).is_some_and(char::is_ascii_digit)
        {
            i += 1;
            while txt.get(i).is_some_and(char::is_ascii_digit) {
                i += 1;
            }
        }
        let bound = |c: &char| c.is_alphanumeric() || matches!(c, '_' | '/' | '-' | '+');
        if (start == 0 || !bound(&txt[start - 1])) && !txt.get(i).is_some_and(bound) {
            out.push(txt[start..i].iter().filter(|&&c| c != ' ').collect());
        }
    }
    out
}

fn iou(a: [f32; 4], b: [f32; 4]) -> f32 {
    let inter =
        (a[2].min(b[2]) - a[0].max(b[0])).max(0.) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.);
    let area = |r: [f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    inter / (area(a) + area(b) - inter)
}

fn evaluate(truth: &TruthPage, fragments: &[String], actual: &[Table]) -> Option<Metrics> {
    let cells = truth.tables.iter().flat_map(|t| &t.cells);
    let expected_fragments = count(
        cells
            .clone()
            .flat_map(|c| c.text.lines())
            .map(norm)
            .filter(|s| !s.is_empty()),
    );
    let observed_fragments = count(fragments.iter().map(|s| norm(s)).filter(|s| !s.is_empty()));
    let mut m = Metrics {
        expected_tables: truth.tables.len(),
        emitted_tables: actual.len(),
        expected_cells: cells.clone().count(),
        expected_fragments: expected_fragments.values().sum(),
        preserved_exact_fragments: common(&expected_fragments, &observed_fragments),
        expected_numeric_tokens: cells.map(|c| numbers(&c.text).len()).sum(),
        ..Metrics::default()
    };
    let mut matched = BTreeSet::new();
    for a in actual {
        // Only accept one-to-one pairing with unambiguous geometric overlap.
        let mut candidates = truth
            .tables
            .iter()
            .enumerate()
            .filter(|(_, t)| iou(a.bounds, t.bbox) >= 0.5);
        let t = match (candidates.next(), candidates.next()) {
            (Some((i, t)), None) if matched.insert(i) => Some(t),
            _ => None,
        };
        let expected = t
            .map(|t| {
                t.cells
                    .iter()
                    .map(|c| (c.anchor(), c))
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
        if let Some(t) = t {
            let rows = t.cells.iter().map(|c| c.row + c.rowspan).max().unwrap_or(0);
            let columns = t.cells.iter().map(|c| c.col + c.colspan).max().unwrap_or(0);
            m.exact_grids += usize::from(
                a.rows == rows
                    && a.columns == columns
                    && a.cells.iter().map(anchor).collect::<BTreeSet<_>>()
                        == expected.keys().copied().collect(),
            );
        }
        for c in &a.cells {
            let pieces = match &c.content {
                CellContent::Elements(ids) => ids
                    .iter()
                    .map(|&i| fragments.get(i).map(String::as_str))
                    .collect::<Option<Vec<_>>>()?,
                _ => Vec::new(),
            };
            let text = pieces.join(" ");
            let e = expected.get(&anchor(c));
            let exact = match e {
                Some(e) if e.text.is_empty() => c.content == CellContent::Empty,
                Some(e) => {
                    matches!(c.content, CellContent::Elements(_)) && norm(&e.text) == norm(&text)
                }
                None => false,
            };
            m.exact_cells += usize::from(exact);
            let observed = count(numbers(&text));
            let expected = count(e.map_or_else(Vec::new, |c| numbers(&c.text)));
            let correct = common(&observed, &expected);
            m.correctly_associated_numeric_tokens += correct;
            m.incorrect_or_extra_numeric_tokens_in_cells +=
                observed.values().sum::<usize>() - correct;
        }
    }
    m.matched_tables = matched.len();
    m.missing_tables = m.expected_tables - m.matched_tables;
    m.unmatched_emitted_tables = m.emitted_tables - m.matched_tables;
    Some(m)
}

#[cfg(all(windows, feature = "ocr-preview"))]
pub(super) fn run() -> Option<serde_json::Value> {
    use anonym_service::{files, ocr_preview::diagnostic::diagnose_pdfium_geometry};
    use sha2::{Digest, Sha256};
    use std::{io::Read, path::PathBuf};
    #[derive(Deserialize)]
    struct Truth {
        sha256: String,
        pages: Vec<TruthPage>,
    }
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [source, assets] = args.as_slice() else {
        return None;
    };
    files::validate_local(source, false).ok()?;
    files::validate_local(assets, false).ok()?;
    let mut json = Vec::new();
    std::io::stdin()
        .take(1_048_577)
        .read_to_end(&mut json)
        .ok()?;
    if json.len() > 1_048_576 {
        return None;
    }
    let truth: Truth = serde_json::from_slice(&json).ok()?;
    let mut pdf = Vec::new();
    std::fs::File::open(source)
        .ok()?
        .take(16_777_217)
        .read_to_end(&mut pdf)
        .ok()?;
    if pdf.len() > 16_777_216 || format!("{:x}", Sha256::digest(&pdf)) != truth.sha256 {
        return None;
    }
    drop(pdf);
    let doc = diagnose_pdfium_geometry(source, assets).ok()?;
    if truth.pages.len() != doc.pages.len() {
        return None;
    }
    let scores = truth
        .pages
        .iter()
        .zip(&doc.pages)
        .map(|(t, a)| evaluate(t, &a.fragments, &a.tables))
        .collect::<Option<Vec<_>>>()?;
    Some(serde_json::json!({"status":"ok","pages":scores}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_retention_from_numeric_placement_and_abstention() {
        let bounds = [0., 0., 80., 30.];
        let truth = TruthPage {
            tables: vec![TruthTable {
                bbox: bounds,
                cells: vec![
                    TruthCell {
                        row: 0,
                        col: 0,
                        rowspan: 1,
                        colspan: 1,
                        text: "Origine".into(),
                    },
                    TruthCell {
                        row: 0,
                        col: 1,
                        rowspan: 1,
                        colspan: 1,
                        text: "−4 230,99".into(),
                    },
                ],
            }],
        };
        let pieces = vec!["Origine".into(), "−4 230,99".into()];
        let fallback = evaluate(&truth, &pieces, &[]).unwrap();
        assert_eq!(
            (
                fallback.preserved_exact_fragments,
                fallback.missing_tables,
                fallback.expected_numeric_tokens
            ),
            (2, 1, 1)
        );
        let table = |ids: [usize; 2]| Table {
            bounds,
            rows: 1,
            columns: 2,
            cells: ids
                .into_iter()
                .enumerate()
                .map(|(i, id)| Cell {
                    bounds,
                    column: i as u32,
                    row: 0,
                    row_span: 1,
                    column_span: 1,
                    content: CellContent::Elements(vec![id]),
                })
                .collect(),
        };
        let exact = evaluate(&truth, &pieces, &[table([0, 1])]).unwrap();
        assert_eq!(
            (
                exact.exact_grids,
                exact.exact_cells,
                exact.correctly_associated_numeric_tokens
            ),
            (1, 2, 1)
        );
        let swapped = evaluate(&truth, &pieces, &[table([1, 0])]).unwrap();
        assert_eq!(
            (
                swapped.exact_grids,
                swapped.preserved_exact_fragments,
                swapped.correctly_associated_numeric_tokens,
                swapped.incorrect_or_extra_numeric_tokens_in_cells
            ),
            (1, 2, 0, 1)
        );
    }
}
