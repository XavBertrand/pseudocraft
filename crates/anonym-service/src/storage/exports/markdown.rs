//! Markdown uses only approved output ranges. No OCR preview text enters it.
use crate::document_geometry::{
    CellContent, Document, Origin, Shape, Table, map_replacements, native_table::shared_lines,
};
use anonym_core::txt::ReplacementSpan;
use std::{fmt::Write as _, ops::Range};

mod columns;

pub(super) const VERSION: u8 = 1;

pub(super) fn render(
    document: Option<&Document>,
    source: &str,
    approved: &str,
    edits: &[ReplacementSpan],
) -> String {
    let mut output = String::from("# Document pseudonymisé\n\n");
    let tables = document
        .and_then(|document| {
            map_replacements(document, source, approved, edits).ok()?;
            let mut offsets = std::collections::BTreeMap::new();
            for edit in edits {
                offsets.insert(edit.source.start, edit.output.start);
                offsets.insert(edit.source.end, edit.output.end);
            }
            // A replacement goes whole to the first element it starts in: a
            // position inside the replaced value is past what replaced it.
            let map_edge = |offset: usize| {
                let inside = edits.partition_point(|edit| edit.source.end <= offset);
                if let Some(edit) = edits.get(inside)
                    && edit.source.start < offset
                {
                    return Some(edit.output.end);
                }
                let (&previous, &rewritten) =
                    offsets.range(..=offset).next_back().unwrap_or((&0, &0));
                rewritten.checked_add(offset - previous)
            };
            let mut ranges = Vec::new();
            let mut end = 0;
            let mut output_end = 0;
            for element in document.elements() {
                let begin = map_edge(element.bytes.start)?;
                let finish = map_edge(element.bytes.end)?;
                if element.bytes.start != end
                    || begin != output_end
                    || approved.get(begin..finish).is_none()
                {
                    return None;
                }
                ranges.push(begin..finish);
                end = element.bytes.end;
                output_end = finish;
            }
            if output_end != approved.len() {
                return None;
            }
            // The elements which each replaced value is written with.
            let replaced: Vec<Vec<usize>> = edits
                .iter()
                .map(|edit| {
                    let elements = document.elements();
                    let first = elements.partition_point(|e| e.bytes.end <= edit.source.start);
                    (first..elements.len())
                        .take_while(|&i| elements[i].bytes.start < edit.source.end)
                        .filter(|&i| {
                            let bytes = elements[i].bytes;
                            source
                                .get(bytes.start..bytes.end)
                                .is_some_and(|text| !text.trim().is_empty())
                        })
                        .collect()
                })
                .collect();
            let mut verified = Vec::new();
            for (page_index, page) in document.pages().iter().enumerate() {
                for table in &page.tables {
                    if !cuts_a_value(table, &replaced)
                        && let Some(value) =
                            render_table(page_index, table, document, &ranges, approved)
                    {
                        verified.push(value);
                    }
                }
            }
            verified.sort_by_key(|(range, _)| range.start);
            if verified.windows(2).any(|p| p[0].0.end > p[1].0.start) {
                return None;
            }
            Some(verified)
        })
        .unwrap_or_default();
    if document.is_some_and(|d| {
        d.pages().iter().any(|page| {
            page.anomalies
                .contains(&crate::document_geometry::Anomaly::ConflictingSources)
        })
    }) {
        output.push_str("> Le texte du PDF et l’OCR ne concordent pas partout. Cet export reprend la lecture approuvée.\n\n");
    }
    let candidates: usize =
        document.map_or(0, |d| d.pages().iter().map(|page| page.tables.len()).sum());
    if tables.is_empty() {
        output.push_str("> Aucune structure de tableau vérifiée. Le texte approuvé est conservé sans attribuer les cellules.\n\n");
    } else if tables.len() < candidates {
        output.push_str("> Certains tableaux n’ont pas pu être structurés. Leur texte approuvé est conservé sans attribuer les cellules.\n\n");
    }
    // Outside the proven tables, columns are written line by line.
    let atoms = document
        .filter(|document| map_replacements(document, source, approved, edits).is_ok())
        .and_then(|document| columns::atoms(document, approved, edits))
        .unwrap_or_default();
    let mut body = String::new();
    let (mut columned, mut doubtful) = (false, false);
    let mut cursor = 0;
    let end = (approved.len()..approved.len(), String::new());
    for (range, table) in tables.into_iter().chain([end]) {
        match columns::lay(&atoms, approved, cursor..range.start) {
            columns::Layout::Rows(rows) => {
                columned = true;
                literal(&mut body, &rows);
            }
            found => {
                doubtful |= found == columns::Layout::Doubtful;
                literal(&mut body, &approved[cursor..range.start]);
            }
        }
        body.push_str(&table);
        cursor = range.end;
    }
    if columned {
        output.push_str("> Zone en colonnes écrite ligne par ligne, colonnes séparées par « | ». À vérifier sur le document.\n\n");
    }
    if doubtful {
        output.push_str("> Des colonnes n’ont pas pu être alignées : vérifiez quels montants vont avec quels libellés.\n\n");
    }
    output.push_str(&body);
    output
}

/// Whether a replaced value is not wholly in one cell of the table, and in none
/// of the others.
fn cuts_a_value(table: &Table, replaced: &[Vec<usize>]) -> bool {
    let cell_of: std::collections::BTreeMap<usize, usize> = table
        .cells
        .iter()
        .enumerate()
        .flat_map(|(cell, c)| {
            match &c.content {
                CellContent::Elements(ids) => ids.as_slice(),
                _ => &[],
            }
            .iter()
            .map(move |&id| (id, cell))
        })
        .collect();
    replaced.iter().any(|ids| {
        let first = ids.first().and_then(|id| cell_of.get(id));
        ids.iter().any(|id| cell_of.get(id) != first)
    })
}

fn literal(out: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    // Choose the shorter safe fence. The approved text cannot terminate it,
    // launch a link, or introduce active HTML in a Markdown viewer.
    let (marker, n) = [b'~', b'`']
        .into_iter()
        .map(|marker| {
            let n = 3.max(
                1 + text
                    .as_bytes()
                    .split(|&b| b != marker)
                    .map(<[u8]>::len)
                    .max()
                    .unwrap_or(0),
            );
            (marker, n)
        })
        .min_by_key(|&(_, n)| n)
        .expect("two fence variants");
    let fence = char::from(marker).to_string().repeat(n);
    out.push_str(&fence);
    out.push('\n');
    out.push_str(text);
    if !text.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&fence);
    out.push_str("\n\n");
}

fn render_table(
    page: usize,
    table: &Table,
    document: &Document,
    ranges: &[Range<usize>],
    approved: &str,
) -> Option<(Range<usize>, String)> {
    if !(2..=32).contains(&table.rows) || !(2..=16).contains(&table.columns) {
        return None;
    }
    let mut slots = [[false; 16]; 32];
    let mut members = std::collections::BTreeSet::new();
    let mut cells = table.cells.iter().collect::<Vec<_>>();
    cells.sort_by_key(|cell| (cell.row, cell.column));
    let mut rows = vec![String::new(); table.rows as usize];
    // Whatever route proposed the table: cells of one row written on the same
    // two lines hold rows which nothing separates.
    let mut written: Vec<(u32, Vec<[f32; 2]>)> = Vec::new();
    for cell in cells {
        let bottom = cell.row.checked_add(cell.row_span)?;
        let right = cell.column.checked_add(cell.column_span)?;
        if cell.row_span == 0
            || cell.column_span == 0
            || bottom > table.rows
            || right > table.columns
        {
            return None;
        }
        for row in &mut slots[cell.row as usize..bottom as usize] {
            for slot in &mut row[cell.column as usize..right as usize] {
                if std::mem::replace(slot, true) {
                    return None;
                }
            }
        }
        let out = &mut rows[cell.row as usize];
        write!(
            out,
            "<td rowspan=\"{}\" colspan=\"{}\">",
            cell.row_span, cell.column_span
        )
        .ok()?;
        match &cell.content {
            CellContent::Uncertain => return None,
            CellContent::Empty => (),
            CellContent::Elements(ids) => {
                let lines: Vec<_> = ids
                    .iter()
                    .filter_map(|&id| match document.elements().get(id)?.shape? {
                        Shape::NativeQuad(quad) => {
                            let y = quad.map(|[_, y]| y);
                            Some([
                                y.into_iter().reduce(f32::min)?,
                                y.into_iter().reduce(f32::max)?,
                            ])
                        }
                        Shape::Line { displayed, .. } => Some([displayed[1], displayed[3]]),
                    })
                    .collect();
                if written
                    .iter()
                    .any(|(row, other)| *row == cell.row && shared_lines(other, &lines) >= 2)
                {
                    return None;
                }
                written.push((cell.row, lines));
                if ids.is_empty() || ids.windows(2).any(|p| p[0] >= p[1]) {
                    return None;
                }
                let mut previous = None;
                for &id in ids {
                    let element = document.elements().get(id)?;
                    if element.page != page
                        || !members.insert(id)
                        || !matches!(
                            element.origin,
                            Origin::NativeGlyph
                                | Origin::NativeLine
                                | Origin::OcrLine
                                | Origin::Separator(_)
                        )
                    {
                        return None;
                    }
                    let range = ranges.get(id)?.clone();
                    if let Some(end) = previous {
                        let gap = approved.get(end..range.start)?;
                        if gap.chars().any(|c| !c.is_whitespace()) {
                            // An intervening unrelated source fragment is not
                            // copied into either cell; only use a safe break.
                            out.push_str("<br>");
                        } else {
                            escape(out, gap);
                        }
                    }
                    escape(out, approved.get(range.clone())?);
                    previous = Some(range.end);
                }
            }
        }
        out.push_str("</td>");
    }
    if slots
        .iter()
        .take(table.rows as usize)
        .any(|r| r[..table.columns as usize].contains(&false))
    {
        return None;
    }
    let (&first, &last) = (members.first()?, members.last()?);
    for (id, range) in ranges.iter().enumerate().take(last + 1).skip(first) {
        if !members.contains(&id)
            && approved
                .get(range.clone())?
                .chars()
                .any(|c| !c.is_whitespace())
        {
            return None;
        }
    }
    let mut html = String::from("<table>\n");
    for row in rows {
        writeln!(html, "<tr>{row}</tr>").ok()?;
    }
    html.push_str("</table>\n\n");
    Some((ranges.get(first)?.start..ranges.get(last)?.end, html))
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("<br>"),
            '\r' => (),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_geometry::{Cell, Element, Page};
    use anonym_core::txt::ByteSpan;

    #[test]
    fn structured_markup_uses_approved_utf8_and_falls_back_when_a_fragment_is_missing() {
        let source = "Ève\n20\nAutre\n17";
        let approved = "Alias <a>\n20\nAutre\n17";
        let edits = [ReplacementSpan {
            source: ByteSpan { start: 0, end: 4 },
            output: ByteSpan { start: 0, end: 9 },
        }];
        let cells = (0..4)
            .map(|index| Cell {
                bounds: [0.0; 4],
                row: index / 2,
                column: index % 2,
                row_span: 1,
                column_span: 1,
                content: CellContent::Elements(vec![(index * 2) as usize]),
            })
            .collect();
        let mut page = Page {
            tables: vec![Table {
                bounds: [0.0; 4],
                rows: 2,
                columns: 2,
                cells,
            }],
            ..Page::default()
        };
        let elements: Vec<_> = (0..)
            .zip(
                [0, 4, 5, 7, 8, 13, 14]
                    .into_iter()
                    .zip([4, 5, 7, 8, 13, 14, 16]),
            )
            .map(|(i, (start, end))| Element {
                bytes: ByteSpan { start, end },
                page: 0,
                origin: if i % 2 == 0 {
                    Origin::OcrLine
                } else {
                    Origin::Unassociated
                },
                shape: None,
            })
            .collect();
        let doc = Document::new(source, vec![page.clone()], elements.clone())
            .ok()
            .unwrap();
        let result = render(Some(&doc), source, approved, &edits);
        assert!(result.contains("<table>"));
        assert!(result.contains("Alias &lt;a&gt;</td><td rowspan=\"1\" colspan=\"1\">20"));
        assert!(result.contains("Autre</td><td rowspan=\"1\" colspan=\"1\">17"));
        assert!(!result.contains("Ève"));
        page.tables[0].cells[1].content = CellContent::Empty;
        let doc = Document::new(source, vec![page], elements).ok().unwrap();
        let result = render(Some(&doc), source, approved, &edits);
        assert!(!result.contains("<table>"));
        assert!(result.contains(approved));
    }

    /// Invented payslips with no table: the copy reads line by line, whether or
    /// not the text was read column by column.
    #[test]
    fn a_copy_without_a_table_writes_columns_line_by_line() {
        let copy = |bytes: &[u8]| {
            let found = crate::pdf::extract(bytes.to_vec()).unwrap();
            let doc = Document::from_pdfcraft(&found).ok().unwrap();
            render(Some(&doc), &found.text, &found.text, &[])
        };
        for text in [
            copy(include_bytes!(
                "../../../tests/fixtures/payslips/no-rules.pdf"
            )),
            copy(include_bytes!(
                "../../../tests/fixtures/payslips/browser-no-rules.pdf"
            )),
        ] {
            for row in [
                "Rubrique | Base | Taux | Retenue | Gain | Patronal\n",
                "Salaire de base | 151,67 | 14,8300 |  | 2 249,27 |\n",
                "Complémentaire santé |  |  | 24,50 |  | 36,75\n",
                "Total des retenues |  |  | 288,57 |  | 285,19\n",
            ] {
                assert!(text.contains(row), "{row}{text}");
            }
            assert!(text.contains("> Zone en colonnes"));
        }
        let text = copy(include_bytes!(
            "../../../tests/fixtures/payslips/empty-columns.pdf"
        ));
        for row in [
            "Rubrique | Base | Taux | Rappel | Retenue | Gain | Patronal | Ajust.\n",
            "Complémentaire santé |  |  |  | 24,50 |  | 36,75 |\n",
        ] {
            assert!(text.contains(row), "{row}{text}");
        }
        let text = copy(include_bytes!("../../../tests/fixtures/legal.pdf"));
        let table = "Pièce | Objet | Montant\n1 | Affiche créée | 250 €";
        assert!(text.contains(table), "{text}");
    }

    #[test]
    fn a_replaced_value_stays_whole_in_its_cell() {
        let found = crate::pdf::extract(
            include_bytes!("../../../tests/fixtures/payslips/no-rules.pdf").to_vec(),
        )
        .unwrap();
        let doc = Document::from_pdfcraft(&found).ok().unwrap();
        let start = found.text.find("Complémentaire santé").unwrap();
        for alias in ["Mutuelle", "Couverture santé complémentaire"] {
            let mut approved = found.text.clone();
            approved.replace_range(start..start + "Complémentaire santé".len(), alias);
            let edits = [ReplacementSpan {
                source: ByteSpan {
                    start,
                    end: start + "Complémentaire santé".len(),
                },
                output: ByteSpan {
                    start,
                    end: start + alias.len(),
                },
            }];
            let text = render(Some(&doc), &found.text, &approved, &edits);
            let row = format!("{alias} |  |  | 24,50 |  | 36,75\n");
            assert!(text.contains(&row), "{text}");
        }
    }

    /// Row, column, and the lines of a cell as `(text, row of the page)`.
    type Read<'a> = (u32, u32, &'a [(&'a str, u32)]);

    /// Cells of text read line by line by OCR, one element per line, in one
    /// table. Each cell is a list of `(text, row of the page)`.
    fn read_table(cells: &[Read], columns: u32, rows: u32) -> String {
        let mut text = String::new();
        let mut elements = Vec::new();
        let mut found = Vec::new();
        for &(row, column, lines) in cells {
            let mut ids = Vec::new();
            for &(line, at) in lines {
                if !text.is_empty() {
                    elements.push(Element {
                        bytes: ByteSpan {
                            start: text.len(),
                            end: text.len() + 1,
                        },
                        page: 0,
                        origin: Origin::Separator(crate::document_geometry::Separator::Line),
                        shape: None,
                    });
                    text.push('\n');
                }
                let start = text.len();
                text.push_str(line);
                let (x, y) = (0.05 + 0.15 * column as f32, 0.2 + 0.02 * at as f32);
                ids.push(elements.len());
                elements.push(Element {
                    bytes: ByteSpan {
                        start,
                        end: text.len(),
                    },
                    page: 0,
                    origin: Origin::OcrLine,
                    shape: Some(crate::document_geometry::Shape::Line {
                        displayed: [x, y, x + 0.01 * line.len().min(12) as f32, y + 0.012],
                        pdf: None,
                    }),
                });
            }
            found.push(Cell {
                bounds: [0.0; 4],
                row,
                column,
                row_span: 1,
                column_span: 1,
                content: if ids.is_empty() {
                    CellContent::Empty
                } else {
                    CellContent::Elements(ids)
                },
            });
        }
        let page = Page {
            tables: vec![Table {
                bounds: [0.0; 4],
                rows,
                columns,
                cells: found,
            }],
            ..Page::default()
        };
        let doc = Document::new(&text, vec![page], elements).ok().unwrap();
        render(Some(&doc), &text, &text, &[])
    }

    /// Columns ruled and no rule between the rows, as OCR gives it: one row of
    /// the grid would put amounts beside the wrong labels.
    #[test]
    fn a_grid_row_holding_several_rows_is_no_table() {
        let text = read_table(
            &[
                (0, 0, &[("Rubrique", 0)]),
                (0, 1, &[("Base", 0)]),
                (0, 2, &[("Gain", 0)]),
                (1, 0, &[("Salaire", 1), ("Santé", 2), ("Total", 3)]),
                (1, 1, &[("151,67", 1), ("12,00", 3)]),
                (1, 2, &[("2 249,27", 1), ("36,75", 2)]),
            ],
            3,
            2,
        );
        assert!(!text.contains("<table>"), "{text}");
        for row in [
            "Rubrique | Base | Gain\n",
            "Salaire | 151,67 | 2 249,27\n",
            "Santé |  | 36,75\n",
            "Total | 12,00 |\n",
        ] {
            assert!(text.contains(row), "{row}{text}");
        }
        // A label on two lines beside single values is one row.
        let text = read_table(
            &[
                (0, 0, &[("Rubrique", 0)]),
                (0, 1, &[("Gain", 0)]),
                (1, 0, &[("Retraite", 1), ("complémentaire", 2)]),
                (1, 1, &[("148,43", 1)]),
            ],
            2,
            2,
        );
        assert!(text.contains("<table>"), "{text}");
    }

    /// Two tables of two cells by two, one element per glyph as the text of a
    /// PDF has them: `Zélie|20 / Autre|17`, then `Nora|5 / Paul|6`.
    fn two_tables(replaced: &str, alias: &str) -> String {
        let source = "Zélie Q\n20\nAutre\n17\nNora\n5\nPaul\n6";
        let elements: Vec<_> = source
            .char_indices()
            .map(|(start, c)| Element {
                bytes: ByteSpan {
                    start,
                    end: start + c.len_utf8(),
                },
                page: 0,
                origin: match c {
                    '\n' => Origin::Separator(crate::document_geometry::Separator::Cell),
                    ' ' => Origin::Separator(crate::document_geometry::Separator::Word),
                    _ => Origin::NativeGlyph,
                },
                shape: None,
            })
            .collect();
        let mut tables = Vec::new();
        let mut words = Vec::new();
        let mut id = 0;
        for word in source.split('\n') {
            let count = word.chars().count();
            words.push((id..id + count).collect::<Vec<_>>());
            id += count + 1;
        }
        for four in words.chunks(4) {
            let cells = four
                .iter()
                .zip(0..)
                .map(|(ids, index): (_, u32)| Cell {
                    bounds: [0.0; 4],
                    row: index / 2,
                    column: index % 2,
                    row_span: 1,
                    column_span: 1,
                    content: CellContent::Elements(ids.clone()),
                })
                .collect();
            tables.push(Table {
                bounds: [0.0; 4],
                rows: 2,
                columns: 2,
                cells,
            });
        }
        let page = Page {
            tables,
            ..Page::default()
        };
        let doc = Document::new(source, vec![page], elements).ok().unwrap();
        let start = source.find(replaced).unwrap();
        let mut approved = source.to_owned();
        approved.replace_range(start..start + replaced.len(), alias);
        let edits = [ReplacementSpan {
            source: ByteSpan {
                start,
                end: start + replaced.len(),
            },
            output: ByteSpan {
                start,
                end: start + alias.len(),
            },
        }];
        render(Some(&doc), source, &approved, &edits)
    }

    #[test]
    fn a_replacement_over_several_glyphs_of_one_cell_keeps_the_tables() {
        for alias in ["Ana", "Marie-Antoinette Berg"] {
            let text = two_tables("Zélie Q", alias);
            assert_eq!(text.matches("<table>").count(), 2, "{text}");
            assert!(text.contains(&format!(">{alias}</td>")), "{text}");
            assert!(
                text.contains(">20</td>") && !text.contains("Zélie"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_replacement_over_two_cells_gives_up_its_table_only() {
        let text = two_tables("Q\n20", "Ana");
        assert_eq!(text.matches("<table>").count(), 1, "{text}");
        assert!(text.contains("Certains tableaux"), "{text}");
        assert!(
            text.contains(">Nora</td>") && text.contains("Zélie Ana"),
            "{text}"
        );
    }
}
