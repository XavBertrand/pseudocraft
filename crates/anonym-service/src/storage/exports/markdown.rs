//! Markdown uses only approved output ranges. No OCR preview text enters it.
use crate::document_geometry::{CellContent, Document, Origin, Placement, Table, map_replacements};
use anonym_core::txt::ReplacementSpan;
use std::{fmt::Write as _, ops::Range};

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
            let placements = map_replacements(document, source, approved, edits).ok()?;
            let mut offsets = std::collections::BTreeMap::new();
            let mut end = 0;
            let mut output_end = 0;
            for (edit, place) in edits.iter().zip(placements) {
                let i = document
                    .elements()
                    .partition_point(|e| e.bytes.end <= edit.source.start);
                if place == Placement::Unassigned
                    && document
                        .elements()
                        .get(i)
                        .is_none_or(|e| e.bytes.end < edit.source.end)
                {
                    // A cross-element substitution is atomic. Do not split it
                    // among cells. A non-geometric edited page is fine.
                    return None;
                }
                offsets.insert(edit.source.start, edit.output.start);
                offsets.insert(edit.source.end, edit.output.end);
            }
            let map_edge = |offset: usize| {
                let (&previous, &rewritten) =
                    offsets.range(..=offset).next_back().unwrap_or((&0, &0));
                rewritten.checked_add(offset - previous)
            };
            let mut ranges = Vec::new();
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
            let mut verified = Vec::new();
            for (page_index, page) in document.pages().iter().enumerate() {
                for table in &page.tables {
                    if let Some(value) =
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
    let mut cursor = 0;
    for (range, table) in tables {
        literal(&mut output, &approved[cursor..range.start]);
        output.push_str(&table);
        cursor = range.end;
    }
    literal(&mut output, &approved[cursor..]);
    output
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
}
