//! A copy with no proven table: a zone read column by column is written line by
//! line, each label with its amounts. Only the alignment of what is on the
//! page decides, for the text of a PDF and for OCR alike. In doubt, the
//! approved text stays as it is.

use crate::document_geometry::{Document, Origin, Separator, Shape};
use anonym_core::txt::{CHECK_NUMBER_NOTE, ReplacementSpan, UNREAD_NUMBER_NOTE};
use std::ops::Range;

/// The space, in glyph heights, beyond which two glyphs of a line are written
/// in two places. Words and thousands are well under it.
const MAX_GAP: f32 = 0.8;

/// A piece of the page written in one place: a phrase of the PDF's text, or a
/// line read by OCR.
pub(super) struct Atom {
    pub page: usize,
    /// Left, top, right, bottom, downwards. Only proportions matter.
    pub bounds: [f32; 4],
    pub range: Range<usize>,
    /// Joined only to keep a replaced value whole: it is not written in one
    /// place, so no cell can hold it.
    pub broken: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum Layout {
    /// The text stays: no columns of amounts in it.
    Unchanged,
    /// Columns are there but no line could be formed safely.
    Doubtful,
    Rows(String),
}

/// Longer than a label or an amount: running text.
const MAX_PHRASE: usize = 40;

/// The atoms of one height on a page, left to right.
struct Row {
    atoms: Vec<usize>,
    top: f32,
    bottom: f32,
}

impl Row {
    fn middle(&self) -> f32 {
        (self.top + self.bottom) / 2.
    }

    fn height(&self) -> f32 {
        self.bottom - self.top
    }
}

/// The pieces of the page, their place in the approved text. None if that text
/// cannot be placed.
pub(super) fn atoms(
    document: &Document,
    approved: &str,
    edits: &[ReplacementSpan],
) -> Option<Vec<Atom>> {
    let mut atoms: Vec<Atom> = Vec::new();
    // The bounds of the last glyph, or of the line read, while it goes on.
    let mut last: Option<([f32; 4], bool)> = None;
    for element in document.elements() {
        match element.origin {
            Origin::Separator(Separator::Word) => continue,
            Origin::NativeGlyph | Origin::NativeLine | Origin::OcrLine => (),
            _ => {
                last = None;
                continue;
            }
        }
        let (bounds, glyph) = match element.shape {
            Some(Shape::NativeQuad(quad)) => {
                let edge = |axis: usize, pick: fn(f32, f32) -> f32| {
                    quad.iter().map(|point| point[axis]).reduce(pick)
                };
                (
                    [
                        edge(0, f32::min)?,
                        edge(1, f32::min)?,
                        edge(0, f32::max)?,
                        edge(1, f32::max)?,
                    ],
                    true,
                )
            }
            Some(Shape::Line { displayed, .. }) => (displayed, false),
            None => {
                last = None;
                continue;
            }
        };
        let (start, end) = (element.bytes.start, element.bytes.end);
        // A replaced value is never cut.
        let replaced = atoms.last().is_some_and(|atom| {
            edits
                .iter()
                .any(|edit| start < edit.source.end && edit.source.start < atom.range.end)
        });
        let continued = atoms.last().is_some_and(|atom| {
            atom.page == element.page
                && last.is_some_and(|(before, was_glyph)| {
                    let height = bounds[3] - bounds[1];
                    if glyph && was_glyph {
                        let gap = bounds[0] - before[2];
                        (bounds[1] + bounds[3] - before[1] - before[3]).abs() <= 0.7 * height
                            && gap <= MAX_GAP * height
                            && gap >= -height
                    } else {
                        !glyph && !was_glyph && before == bounds
                    }
                })
        });
        match atoms.last_mut() {
            Some(atom) if continued || replaced => {
                atom.broken |= !continued;
                atom.range.end = end;
                atom.bounds = [
                    atom.bounds[0].min(bounds[0]),
                    atom.bounds[1].min(bounds[1]),
                    atom.bounds[2].max(bounds[2]),
                    atom.bounds[3].max(bounds[3]),
                ];
            }
            _ => atoms.push(Atom {
                page: element.page,
                bounds,
                range: start..end,
                broken: false,
            }),
        }
        last = Some((bounds, glyph));
    }
    // From the source to the approved text. An edge inside a replaced value is
    // carried to the end of what replaced it.
    let place = |offset: usize, closing: bool| {
        let before = edits.partition_point(|edit| edit.source.end <= offset);
        if let Some(edit) = edits.get(before)
            && edit.source.start < offset
        {
            return Some(if closing {
                edit.output.end
            } else {
                edit.output.start
            });
        }
        match before.checked_sub(1).map(|i| edits[i]) {
            Some(edit) => (offset - edit.source.end).checked_add(edit.output.end),
            None => Some(offset),
        }
    };
    for atom in &mut atoms {
        atom.range = place(atom.range.start, false)?..place(atom.range.end, true)?;
        approved.get(atom.range.clone())?;
    }
    Some(atoms)
}

fn amount(text: &str) -> bool {
    let text = text
        .replace(CHECK_NUMBER_NOTE, "")
        .replace(UNREAD_NUMBER_NOTE, "");
    text.chars().any(|c| c.is_ascii_digit()) && !text.chars().any(char::is_alphabetic)
}

pub(super) fn lay(atoms: &[Atom], approved: &str, segment: Range<usize>) -> Layout {
    let inside: Vec<usize> = (0..atoms.len())
        .filter(|&i| atoms[i].range.start >= segment.start && atoms[i].range.end <= segment.end)
        .collect();
    let written = |i: usize| approved[atoms[i].range.clone()].trim();
    let mut zones: Vec<(Range<usize>, String)> = Vec::new();
    let mut pages: Vec<usize> = inside.iter().map(|&i| atoms[i].page).collect();
    pages.dedup();
    for page in pages {
        let rows = rows(
            atoms,
            inside.iter().copied().filter(|&i| atoms[i].page == page),
        );
        // Runs of rows close to each other; a zone goes from the first to the
        // last row of a run which holds amounts beside something.
        let mut start = 0;
        while start < rows.len() {
            let mut end = start + 1;
            while end < rows.len()
                && rows[end].middle() - rows[end - 1].middle() <= 3. * rows[end].height()
            {
                end += 1;
            }
            let run = &rows[start..end];
            start = end;
            let has_amount = |row: &Row| row.atoms.iter().any(|&i| amount(written(i)));
            // Rows too close to be two lines, too far to be one: no line can
            // be formed of them. Glyph boxes of close lines do overlap.
            if run.windows(2).any(|pair| {
                pair[1].middle() - pair[0].middle() < 0.7 * pair[0].height().min(pair[1].height())
                    && (has_amount(&pair[0]) || has_amount(&pair[1]))
            }) {
                return Layout::Doubtful;
            }
            let short = |row: &Row| {
                row.atoms
                    .iter()
                    .all(|&i| written(i).chars().count() <= MAX_PHRASE)
            };
            let columned = |row: &Row| {
                row.atoms.len() >= 2
                    && short(row)
                    && (row.atoms.len() >= 4 || row.atoms[1..].iter().any(|&i| amount(written(i))))
            };
            let (Some(mut first), Some(last)) = (
                run.iter().position(columned),
                run.iter().rposition(columned),
            ) else {
                continue;
            };
            // The header of three columns holds no amount.
            if first > 0 && run[first - 1].atoms.len() >= 3 && short(&run[first - 1]) {
                first -= 1;
            }
            match zone(atoms, approved, &inside, &run[first..=last]) {
                Some(found) => zones.push(found),
                None => return Layout::Doubtful,
            }
        }
    }
    if zones.is_empty() {
        return Layout::Unchanged;
    }
    zones.sort_by_key(|(range, _)| range.start);
    let mut out = String::new();
    let mut at = segment.start;
    for (range, rows) in zones {
        if range.start < at {
            return Layout::Doubtful;
        }
        out.push_str(&approved[at..range.start]);
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&rows);
        at = range.end;
        if !approved[at..segment.end].starts_with(['\n', '\r']) {
            out.push('\n');
        }
    }
    out.push_str(&approved[at..segment.end]);
    Layout::Rows(out)
}

fn rows(atoms: &[Atom], page: impl Iterator<Item = usize>) -> Vec<Row> {
    let mut order: Vec<usize> = page.collect();
    let middle = |i: usize| (atoms[i].bounds[1] + atoms[i].bounds[3]) / 2.;
    order.sort_by(|&a, &b| middle(a).total_cmp(&middle(b)));
    let mut rows: Vec<Row> = Vec::new();
    for i in order {
        let [_, top, _, bottom] = atoms[i].bounds;
        match rows.last_mut() {
            Some(row)
                if (middle(i) - row.middle()).abs() <= 0.35 * row.height().min(bottom - top) =>
            {
                row.atoms.push(i);
                row.top = row.top.min(top);
                row.bottom = row.bottom.max(bottom);
            }
            _ => rows.push(Row {
                atoms: vec![i],
                top,
                bottom,
            }),
        }
    }
    for row in &mut rows {
        row.atoms
            .sort_by(|&a, &b| atoms[a].bounds[0].total_cmp(&atoms[b].bounds[0]));
    }
    rows
}

/// The rows of a zone written cell by cell, and the text they stand for. None
/// unless that text is exactly the atoms of the zone, one per cell.
fn zone(
    atoms: &[Atom],
    approved: &str,
    inside: &[usize],
    rows: &[Row],
) -> Option<(Range<usize>, String)> {
    let members: Vec<usize> = rows.iter().flat_map(|row| row.atoms.clone()).collect();
    // Columns are what the pieces cover, from left to right.
    let mut by_left = members.clone();
    by_left.sort_by(|&a, &b| atoms[a].bounds[0].total_cmp(&atoms[b].bounds[0]));
    let mut columns: Vec<[f32; 2]> = Vec::new();
    for &i in &by_left {
        let [left, _, right, _] = atoms[i].bounds;
        match columns.last_mut() {
            Some(column) if left <= column[1] => column[1] = column[1].max(right),
            _ => columns.push([left, right]),
        }
    }
    let within = |i: usize, column: &[f32; 2]| {
        atoms[i].bounds[0] >= column[0] && atoms[i].bounds[2] <= column[1]
    };
    // A header standing beside the values under it, and not above them, is
    // their column's.
    let mut at = 0;
    while at + 1 < columns.len() {
        let first = &rows[0].atoms;
        let header_only = members
            .iter()
            .filter(|&&i| within(i, &columns[at]))
            .all(|i| first.contains(i));
        let headless = !first.iter().any(|&i| within(i, &columns[at + 1]));
        if header_only && headless {
            columns[at][1] = columns[at + 1][1];
            columns.remove(at + 1);
        }
        at += 1;
    }
    if columns.len() < 2 {
        return None;
    }
    let mut lines = Vec::with_capacity(rows.len());
    for row in rows {
        let mut cells = vec![""; columns.len()];
        for &i in &row.atoms {
            if atoms[i].broken {
                return None;
            }
            let at = columns.iter().position(|column| within(i, column))?;
            let text = approved[atoms[i].range.clone()].trim();
            if !cells[at].is_empty() || text.contains(['\n', '\r', '\t']) {
                return None;
            }
            cells[at] = text;
        }
        lines.push(cells.join(" | ").trim_end().to_owned());
    }
    let from = members.iter().map(|&i| atoms[i].range.start).min()?;
    let to = members.iter().map(|&i| atoms[i].range.end).max()?;
    // Every word of that text is one of these pieces, and no other piece lies
    // there.
    if inside
        .iter()
        .any(|i| !members.contains(i) && atoms[*i].range.start < to && from < atoms[*i].range.end)
    {
        return None;
    }
    let mut pieces: Vec<&Range<usize>> = members.iter().map(|&i| &atoms[i].range).collect();
    pieces.sort_by_key(|range| range.start);
    let mut covered = from;
    for range in pieces {
        if range.start < covered || !approved[covered..range.start].trim().is_empty() {
            return None;
        }
        covered = range.end;
    }
    Some((from..to, lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Atoms of `(text, left, top, width)` in reading order, one per line of
    /// the text.
    fn page(words: &[(&str, f32, f32, f32)]) -> (String, Vec<Atom>) {
        let mut text = String::new();
        let mut atoms = Vec::new();
        for &(word, x, y, width) in words {
            let start = text.len();
            text.push_str(word);
            atoms.push(Atom {
                page: 0,
                bounds: [x, y, x + width, y + 10.],
                range: start..text.len(),
                broken: false,
            });
            text.push('\n');
        }
        (text, atoms)
    }

    fn laid(words: &[(&str, f32, f32, f32)]) -> Layout {
        let (text, atoms) = page(words);
        lay(&atoms, &text, 0..text.len())
    }

    #[test]
    fn columns_are_written_line_by_line_and_an_empty_one_stays_visible() {
        // Read by column, amounts right aligned under left aligned headers, and
        // one column with its header only.
        let found = laid(&[
            ("Bulletin de paie", 40., 0., 90.),
            ("Rubrique", 40., 40., 50.),
            ("Salaire", 40., 58., 40.),
            ("Santé", 40., 76., 35.),
            ("Base", 150., 40., 20.),
            ("151,67", 180., 58., 30.),
            ("Rappel", 230., 40., 30.),
            ("Gain", 300., 40., 20.),
            ("2 249,27", 330., 58., 40.),
            ("24,50", 340., 76., 30.),
            ("Fait à Lyon.", 40., 140., 70.),
        ]);
        let Layout::Rows(text) = found else {
            panic!("{found:?}")
        };
        assert_eq!(
            text,
            "Bulletin de paie\n\
             Rubrique | Base | Rappel | Gain\n\
             Salaire | 151,67 |  | 2 249,27\n\
             Santé |  |  | 24,50\n\
             Fait à Lyon.\n"
        );
    }

    #[test]
    fn a_letter_on_two_columns_does_not_change() {
        let found = laid(&[
            ("Nous accusons réception de", 40., 0., 160.),
            ("votre demande du mois de", 40., 14., 150.),
            ("Le service compétent reste", 260., 0., 160.),
            ("à votre disposition.", 260., 14., 120.),
        ]);
        assert_eq!(found, Layout::Unchanged);
    }

    #[test]
    fn lines_which_do_not_align_clearly_keep_the_text() {
        let found = laid(&[
            ("Salaire", 40., 0., 40.),
            ("Santé", 40., 14., 35.),
            ("151,67", 180., 5., 30.),
            ("24,50", 180., 19., 30.),
        ]);
        assert_eq!(found, Layout::Doubtful);
    }

    #[test]
    fn a_zone_holding_other_text_keeps_it_as_it_is() {
        let (text, mut atoms) = page(&[
            ("Salaire", 40., 0., 40.),
            ("Une note", 40., 200., 40.),
            ("151,67", 180., 0., 30.),
        ]);
        assert_eq!(lay(&atoms, &text, 0..text.len()), Layout::Doubtful);
        // Text of the zone which no atom places.
        atoms.remove(1);
        assert_eq!(lay(&atoms, &text, 0..text.len()), Layout::Doubtful);
    }
}
