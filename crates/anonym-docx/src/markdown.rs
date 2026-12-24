//! Markdown with the conventions of the PDF export (HTML tables, nothing from the document
//! read as markup), and the plain text a name review reads.
//!
//! A replacement is applied to the plain text of one passage, before escaping, so it lands in
//! the right paragraph or cell by construction.

use std::ops::Range;

use crate::{Block, Cell, Document, NoteKind, Paragraph, Table, WarningKind};

/// Between two passages of the plain text.
const SEPARATOR: &str = "\n\n";

/// A change to the plain text, as a byte range of [`Rendered::text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement<'a> {
    pub range: Range<usize>,
    pub with: &'a str,
}

/// One list label or one paragraph. A name never spans two of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    /// In [`Rendered::text`].
    pub text: Range<usize>,
    /// In [`Rendered::markdown`].
    pub markdown: Range<usize>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub markdown: String,
    /// The text a name review reads. It does not depend on the replacements.
    pub text: String,
    pub passages: Vec<Passage>,
    /// Where each replacement was written in the Markdown, in the order given.
    pub replacements: Vec<Range<usize>>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum RenderError {
    /// Out of order, overlapping, off a character boundary or across two passages.
    Replacement,
    /// Cells that overlap.
    Table,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Replacement => "remplacement impossible à placer",
            Self::Table => "tableau impossible à reconstituer",
        })
    }
}

impl std::error::Error for RenderError {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// A paragraph or list item: line breaks are hard breaks.
    Flow,
    /// One Markdown line.
    Heading,
    /// Inside an HTML table, where Markdown is not read.
    Html,
}

struct Writer<'r> {
    out: Rendered,
    pending: &'r [Replacement<'r>],
}

/// `rendered` must cover the whole document; with no replacement it is the review text.
pub fn render(
    document: &Document,
    replacements: &[Replacement<'_>],
) -> Result<Rendered, RenderError> {
    if replacements.iter().any(|r| r.range.start >= r.range.end)
        || replacements
            .windows(2)
            .any(|p| matches!(p, [a, b] if a.range.end > b.range.start))
    {
        return Err(RenderError::Replacement);
    }
    let mut writer = Writer {
        out: Rendered::default(),
        pending: replacements,
    };
    writer.out.markdown.push_str("# Document pseudonymisé\n\n");
    for notice in notices(document) {
        writer.raw("> ");
        writer.raw(notice);
        writer.raw("\n>\n");
    }
    if writer.out.markdown.ends_with(">\n") {
        writer.out.markdown.truncate(writer.out.markdown.len() - 2);
        writer.raw("\n");
    }
    writer.blocks(&document.blocks)?;
    if !writer.pending.is_empty() {
        return Err(RenderError::Replacement);
    }
    Ok(writer.out)
}

/// Fixed sentences: no word of the document enters them.
fn notices(document: &Document) -> Vec<&'static str> {
    use WarningKind as W;
    let has = |kinds: &[WarningKind]| document.warnings.iter().any(|w| kinds.contains(&w.kind));
    [
        (
            has(&[W::DeletedText]),
            "Le texte supprimé en suivi des modifications n'est pas repris.",
        ),
        (has(&[W::HiddenText]), "Le texte masqué n'est pas repris."),
        (has(&[W::Comment]), "Les commentaires ne sont pas repris."),
        (
            has(&[W::Image, W::AlternativeText]),
            "Les images et leur texte de remplacement ne sont pas repris.",
        ),
        (
            has(&[
                W::Equation,
                W::Ruby,
                W::Chart,
                W::SmartArt,
                W::WordArt,
                W::DrawingText,
                W::EmbeddedObject,
                W::Symbol,
                W::UnrecognizedContent,
            ]),
            "Des objets ou des éléments particuliers (graphiques, formules, symboles…) ne sont pas repris.",
        ),
        (
            has(&[W::ListNumbering]),
            "Certains numéros de liste ou de titre ne sont pas reproduits.",
        ),
    ]
    .into_iter()
    .filter_map(|(present, sentence)| present.then_some(sentence))
    .collect()
}

fn note_mark(kind: NoteKind, number: u32) -> String {
    match kind {
        NoteKind::Foot => format!("<sup>[{number}]</sup>"),
        NoteKind::End => format!("<sup>[fin {number}]</sup>"),
    }
}

impl Writer<'_> {
    fn raw(&mut self, markup: &str) {
        self.out.markdown.push_str(markup);
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<(), RenderError> {
        // Depth of the previous list item: a deeper jump would read as a code block.
        let mut depth: Option<u8> = None;
        for block in blocks {
            if depth.is_some() && !matches!(block, Block::ListItem { .. }) {
                self.raw("\n");
                depth = None;
            }
            match block {
                Block::Heading { level, content } => {
                    let marks = "#".repeat(usize::from((*level).min(5)) + 1);
                    self.raw(&marks);
                    self.raw(" ");
                    self.paragraph(content, Mode::Heading)?;
                    self.raw("\n\n");
                }
                Block::Paragraph(content) => {
                    self.paragraph(content, Mode::Flow)?;
                    self.raw("\n\n");
                }
                Block::ListItem { level, content, .. } => {
                    let at = depth.map_or(0, |d| (*level).min(d + 1));
                    let line = self.out.markdown.len();
                    self.raw(&"  ".repeat(usize::from(at)));
                    self.raw("- ");
                    let empty = self.out.markdown.len();
                    self.paragraph(content, Mode::Flow)?;
                    if self.out.markdown.len() == empty {
                        // A bare marker would underline the line above into a title.
                        self.out.markdown.truncate(line);
                        if let Some(passage) = self.out.passages.last_mut() {
                            passage.markdown.start = passage.markdown.start.min(line);
                            passage.markdown.end = passage.markdown.end.min(line);
                        }
                    } else {
                        depth = Some(at);
                        self.raw("\n");
                    }
                }
                Block::Table(table) => {
                    self.table(table)?;
                    self.raw("\n\n");
                }
                Block::TextBox(inner) => self.section("Zone de texte", inner)?,
                Block::Header(inner) => self.section("En-tête", inner)?,
                Block::Footer(inner) => self.section("Pied de page", inner)?,
                Block::Note {
                    kind,
                    number,
                    blocks,
                } => {
                    let name = match kind {
                        NoteKind::Foot => format!("Note {number}"),
                        NoteKind::End => format!("Note de fin {number}"),
                    };
                    self.section(&name, blocks)?;
                }
            }
        }
        if depth.is_some() {
            self.raw("\n");
        }
        Ok(())
    }

    fn section(&mut self, name: &str, blocks: &[Block]) -> Result<(), RenderError> {
        self.raw("**");
        self.raw(name);
        self.raw("**\n\n");
        self.blocks(blocks)
    }

    /// The label and the text of a paragraph, with its note marks.
    fn paragraph(&mut self, paragraph: &Paragraph, mode: Mode) -> Result<(), RenderError> {
        if let Some(label) = &paragraph.label {
            self.passage(label, mode, true, &[])?;
            if !paragraph.text.is_empty() {
                self.raw(" ");
            }
        }
        if !paragraph.text.is_empty() || !paragraph.notes.is_empty() {
            let marks: Vec<(usize, String)> = paragraph
                .notes
                .iter()
                .map(|n| (n.at, note_mark(n.kind, n.number)))
                .collect();
            self.passage(&paragraph.text, mode, paragraph.label.is_none(), &marks)?;
        }
        Ok(())
    }

    fn passage(
        &mut self,
        source: &str,
        mode: Mode,
        line_start: bool,
        marks: &[(usize, String)],
    ) -> Result<(), RenderError> {
        if !self.out.passages.is_empty() {
            self.out.text.push_str(SEPARATOR);
        }
        let base = self.out.text.len();
        self.out.text.push_str(source);
        let end = self.out.text.len();

        let mut changed = String::new();
        let mut spans = Vec::new();
        let mut marks: Vec<(usize, &str)> = marks.iter().map(|(at, m)| (*at, m.as_str())).collect();
        let mut copied = 0;
        // How far positions after the last replacement have moved.
        let mut moved: isize = 0;
        let mut shifted = 0;
        while let Some(next) = self.pending.first() {
            if next.range.start >= end {
                break;
            }
            let (Some(from), Some(to)) = (
                next.range.start.checked_sub(base),
                next.range.end.checked_sub(base),
            ) else {
                return Err(RenderError::Replacement);
            };
            if source.get(from..to).is_none() {
                return Err(RenderError::Replacement);
            }
            changed.push_str(source.get(copied..from).ok_or(RenderError::Replacement)?);
            let at = changed.len();
            changed.push_str(next.with);
            spans.push(at..changed.len());
            // Marks before this replacement keep their place; one inside it goes after.
            for mark in marks.iter_mut().skip(shifted) {
                if mark.0 <= from {
                    mark.0 = mark.0.saturating_add_signed(moved);
                } else if mark.0 < to {
                    mark.0 = changed.len();
                } else {
                    break;
                }
                shifted += 1;
            }
            moved = isize::try_from(changed.len()).map_err(|_| RenderError::Replacement)?
                - isize::try_from(to).map_err(|_| RenderError::Replacement)?;
            copied = to;
            self.pending = self.pending.get(1..).unwrap_or_default();
        }
        changed.push_str(source.get(copied..).ok_or(RenderError::Replacement)?);
        for mark in marks.iter_mut().skip(shifted) {
            mark.0 = mark.0.saturating_add_signed(moved);
        }

        let start = self.out.markdown.len();
        let places = escape(&mut self.out.markdown, &changed, mode, line_start, &marks);
        for span in spans {
            let from = places.get(span.start).map_or(start, |p| p.0);
            let to = span
                .end
                .checked_sub(1)
                .and_then(|i| places.get(i))
                .map_or(from, |p| p.1);
            self.out.replacements.push(from..to.max(from));
        }
        self.out.passages.push(Passage {
            text: base..end,
            markdown: start..self.out.markdown.len(),
        });
        Ok(())
    }

    fn table(&mut self, table: &Table) -> Result<(), RenderError> {
        self.raw("<table>\n");
        // Grid column → first row that no earlier cell covers.
        let mut free: Vec<usize> = Vec::new();
        for (row, cells) in table.rows.iter().enumerate() {
            self.raw("<tr>");
            let mut column = 0;
            for cell in cells {
                let from = usize::try_from(cell.column).map_err(|_| RenderError::Table)?;
                let width = usize::try_from(cell.column_span).map_err(|_| RenderError::Table)?;
                let height = usize::try_from(cell.row_span).map_err(|_| RenderError::Table)?;
                if from < column {
                    return Err(RenderError::Table);
                }
                // A skipped column is filled so that later cells stay in theirs.
                let gap = (column..from)
                    .filter(|c| free.get(*c).is_none_or(|f| *f <= row))
                    .count();
                if gap > 0 {
                    self.raw(&format!("<td colspan=\"{gap}\"></td>"));
                }
                column = from + width;
                if free.len() < column {
                    free.resize(column, 0);
                }
                for slot in free.iter_mut().take(column).skip(from) {
                    if *slot > row {
                        return Err(RenderError::Table);
                    }
                    *slot = row + height;
                }
                self.cell(cell)?;
            }
            self.raw("</tr>\n");
        }
        self.raw("</table>");
        Ok(())
    }

    fn cell(&mut self, cell: &Cell) -> Result<(), RenderError> {
        self.raw(&format!(
            "<td rowspan=\"{}\" colspan=\"{}\">",
            cell.row_span, cell.column_span
        ));
        self.in_cell(&cell.blocks, &mut false)?;
        self.raw("</td>");
        Ok(())
    }

    /// Everything in a cell stays on its HTML line: a blank line would end the table.
    fn in_cell(&mut self, blocks: &[Block], written: &mut bool) -> Result<(), RenderError> {
        for block in blocks {
            match block {
                Block::Heading { content, .. }
                | Block::Paragraph(content)
                | Block::ListItem { content, .. } => {
                    if std::mem::replace(written, true) {
                        self.raw("<br>");
                    }
                    if matches!(block, Block::ListItem { .. }) && content.label.is_none() {
                        self.raw("• ");
                    }
                    self.paragraph(content, Mode::Html)?;
                }
                Block::Table(table) => {
                    *written = true;
                    let from = self.out.markdown.len();
                    self.table(table)?;
                    let flat = self.out.markdown.get(from..).unwrap_or_default();
                    // Line ends between rows become spaces, keeping every position.
                    let flat = flat.replace('\n', " ");
                    self.out.markdown.replace_range(from.., &flat);
                }
                Block::TextBox(inner)
                | Block::Header(inner)
                | Block::Footer(inner)
                | Block::Note { blocks: inner, .. } => self.in_cell(inner, written)?,
            }
        }
        Ok(())
    }
}

/// Text a Markdown viewer would turn into a link on its own.
fn linkable(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    word.len() > 1 && word.contains('@')
        || ["://", "www.", "mailto:", "xmpp:"]
            .iter()
            .any(|m| lower.contains(m))
}

/// Writes `text` so that none of it is read as markup. Returns, for each byte of `text`, the
/// range of the output that shows it.
fn escape(
    out: &mut String,
    text: &str,
    mode: Mode,
    mut line_start: bool,
    marks: &[(usize, &str)],
) -> Vec<(usize, usize)> {
    let mut places = vec![(out.len(), out.len()); text.len()];
    let mut marks = marks.iter().peekable();
    // Outer white space would read as indentation or a hard break.
    let first = text.len() - text.trim_start().len();
    let last = text.trim_end().len();
    let mut at = 0;
    // Position, after digits, of a character that would start a numbered list.
    let mut list_delimiter = None;
    while let Some(c) = text.get(at..).and_then(|t| t.chars().next()) {
        while let Some((position, mark)) = marks.peek()
            && *position <= at
        {
            out.push_str(mark);
            marks.next();
        }
        let start = out.len();
        let mut next = at + c.len_utf8();
        if mode != Mode::Html && (at < first || at >= last) {
        } else if c == '\n' {
            match mode {
                Mode::Flow => out.push_str("\\\n"),
                Mode::Heading | Mode::Html => out.push_str("<br>"),
            }
            line_start = mode == Mode::Flow;
        } else if line_start && c.is_whitespace() {
        } else {
            let word_start = at == 0
                || text
                    .get(..at)
                    .is_some_and(|t| t.ends_with(char::is_whitespace));
            let word = text
                .get(at..)
                .and_then(|t| t.split(char::is_whitespace).next())
                .unwrap_or_default();
            if mode != Mode::Html && word_start && linkable(word) {
                // A code span is never linked.
                let run = word
                    .split(|c| c != '`')
                    .map(str::len)
                    .max()
                    .unwrap_or_default();
                let fence = "`".repeat(run + 1);
                let pad = if run > 0 { " " } else { "" };
                if line_start && run >= 2 {
                    out.push_str("&#32;");
                }
                let inside = out.len() + fence.len() + pad.len();
                for (i, place) in places.iter_mut().skip(at).take(word.len()).enumerate() {
                    *place = (inside + i, inside + i + 1);
                }
                out.extend([&fence, pad, word, pad, &fence]);
                at += word.len();
                line_start = false;
                continue;
            }
            if line_start && mode == Mode::Flow && c.is_ascii_digit() {
                let digits = text
                    .get(at..)
                    .map_or(0, |t| t.bytes().take_while(u8::is_ascii_digit).count());
                let after = text.get(at + digits + 1..).and_then(|t| t.chars().next());
                if matches!(text.as_bytes().get(at + digits), Some(b'.' | b')'))
                    && after.is_none_or(char::is_whitespace)
                {
                    list_delimiter = Some(at + digits);
                }
            }
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' if mode == Mode::Html => out.push_str("&quot;"),
                '\r' => {}
                '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '|' | '~' | '$'
                    if mode != Mode::Html =>
                {
                    out.push('\\');
                    out.push(c);
                }
                '-' | '+' | '=' | ':' if mode == Mode::Flow && line_start => {
                    out.push('\\');
                    out.push(c);
                }
                '.' | ')' if list_delimiter == Some(at) => {
                    out.push('\\');
                    out.push(c);
                }
                _ => out.push(c),
            }
            line_start = false;
        }
        for place in places.iter_mut().take(next).skip(at) {
            *place = (start, out.len());
        }
        next = next.max(at + 1);
        at = next;
    }
    for (_, mark) in marks {
        out.push_str(mark);
    }
    places
}
