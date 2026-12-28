//! Walks the parts and accounts for every text node.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use craft_xml::{El, Node};

use crate::numbering::{Counters, Lists};
use crate::package::{Package, Relationship, characters, text_nodes};
use crate::styles::{Styles, hides, on_off};
use crate::{
    Block, Cell, Document, DocxError, MAX_BLOCKS, MAX_TABLE_DEPTH, MAX_TEXT_BYTES, NoteKind,
    NoteRef, Paragraph, Table, Warning, WarningKind,
};

use WarningKind as W;

/// Word's own limit of grid columns.
const MAX_COLUMNS: u32 = 63;

const MAIN_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

/// Fonts whose characters are pictures or mathematical signs, not the letters of their code.
fn symbol_font(name: Option<&str>) -> bool {
    let name = name.unwrap_or_default().to_ascii_lowercase();
    [
        "symbol",
        "wingdings",
        "webdings",
        "mt extra",
        "zapf dingbats",
    ]
    .iter()
    .any(|f| name.starts_with(f))
}

fn private_use(c: char) -> bool {
    ('\u{e000}'..='\u{f8ff}').contains(&c)
}

/// What a run element is read as between two texts, for the reader and for a
/// restoration alike.
pub(crate) fn run_separator(name: &str) -> Option<&'static str> {
    match name {
        "w:tab" | "w:ptab" | "a:tab" => Some("\t"),
        "w:br" | "w:cr" | "a:br" => Some("\n"),
        "w:noBreakHyphen" => Some("-"),
        _ => None,
    }
}

/// Elements of a run which show nothing in the line: the words on both sides
/// of one touch. Any other element of a run parts them.
pub(crate) fn unseen(name: &str) -> bool {
    matches!(
        name,
        "w:rPr"
            | "w:t"
            | "w:delText"
            | "w:instrText"
            | "w:delInstrText"
            | "w:fldChar"
            | "w:softHyphen"
            | "w:lastRenderedPageBreak"
            | "w:commentReference"
            | "w:annotationRef"
    )
}

/// Elements that only wrap the content Word displays.
fn transparent(name: &str) -> bool {
    matches!(
        name,
        "w:ins" | "w:moveTo" | "w:smartTag" | "w:customXml" | "w:sdtContent" | "w:dir" | "w:bdo"
    )
}

/// Everything collected over the parts.
#[derive(Default)]
struct Ledger {
    seen: HashSet<*const Node>,
    warnings: BTreeMap<WarningKind, (u32, u64)>,
    text_bytes: usize,
    blocks: usize,
}

impl Ledger {
    fn warn(&mut self, kind: WarningKind, occurrences: u32, characters: u64) {
        let entry = self.warnings.entry(kind).or_default();
        entry.0 = entry.0.saturating_add(occurrences);
        entry.1 = entry.1.saturating_add(characters);
    }

    /// Marks one text node as handled; a second time means the walk is wrong.
    fn take(&mut self, node: &Node) -> Result<(), DocxError> {
        if self.seen.insert(std::ptr::from_ref(node)) {
            Ok(())
        } else {
            Err(DocxError::Uncovered)
        }
    }

    /// Leaves `el` out, counting its text. Returns the number of characters.
    fn drop_text(&mut self, el: &El) -> Result<u64, DocxError> {
        let mut total = 0;
        for node in text_nodes(el) {
            self.take(node)?;
            if let Node::Text(t) | Node::CData(t) = node {
                total += characters(t);
            }
        }
        Ok(total)
    }

    fn exclude(&mut self, el: &El, kind: WarningKind) -> Result<(), DocxError> {
        let count = self.drop_text(el)?;
        self.warn(kind, 1, count);
        Ok(())
    }

    /// The instruction of a field, counted once per field where the field starts.
    fn exclude_instruction(&mut self, el: &El) -> Result<(), DocxError> {
        let count = self.drop_text(el)?;
        self.warn(W::FieldInstruction, 0, count);
        Ok(())
    }

    /// Markup that should carry no text: warns only if it does.
    fn ignore(&mut self, el: &El) -> Result<(), DocxError> {
        let count = self.drop_text(el)?;
        if count > 0 {
            self.warn(W::UnrecognizedContent, 1, count);
        }
        Ok(())
    }

    fn count_block(&mut self) -> Result<(), DocxError> {
        self.blocks += 1;
        if self.blocks > MAX_BLOCKS {
            Err(DocxError::TooLarge)
        } else {
            Ok(())
        }
    }

    fn append(&mut self, to: &mut String, text: &str) -> Result<(), DocxError> {
        // A leading byte order mark would shift every position counted from the start.
        let text = if to.is_empty() {
            text.trim_start_matches('\u{feff}')
        } else {
            text
        };
        self.text_bytes = self.text_bytes.saturating_add(text.len());
        if self.text_bytes > MAX_TEXT_BYTES {
            return Err(DocxError::TooLarge);
        }
        to.push_str(text);
        Ok(())
    }
}

/// Note numbers in order of first reference.
#[derive(Default)]
struct Notes {
    order: Vec<(NoteKind, String)>,
    counts: BTreeMap<NoteKind, u32>,
    numbers: BTreeMap<(NoteKind, String), u32>,
}

impl Notes {
    fn number(&mut self, kind: NoteKind, id: &str) -> u32 {
        let key = (kind, id.to_owned());
        if let Some(n) = self.numbers.get(&key) {
            return *n;
        }
        let count = self.counts.entry(kind).or_default();
        *count += 1;
        let n = *count;
        self.order.push(key.clone());
        self.numbers.insert(key, n);
        n
    }
}

/// A paragraph being assembled.
#[derive(Default)]
struct Open<'a> {
    content: Paragraph,
    style: Option<&'a str>,
    boxes: Vec<Block>,
}

struct Walk<'a, 'l> {
    styles: &'l Styles<'a>,
    lists: &'l Lists<'a>,
    /// Present in the main story only: elsewhere the place in a list is unknown.
    counters: Option<Counters<'a>>,
    ledger: &'l mut Ledger,
    notes: &'l mut Notes,
    /// One entry per open complex field: whether its result has started, and has text.
    fields: Vec<(bool, bool)>,
    /// Header references met in the body.
    sections: BTreeSet<String>,
    table_depth: usize,
    table_style: Option<&'a str>,
    /// The mark of a note was just met: Word writes one space after it.
    after_mark: bool,
}

impl<'a, 'l> Walk<'a, 'l> {
    fn new(
        styles: &'l Styles<'a>,
        lists: &'l Lists<'a>,
        ledger: &'l mut Ledger,
        notes: &'l mut Notes,
    ) -> Self {
        Walk {
            styles,
            lists,
            counters: None,
            ledger,
            notes,
            fields: Vec::new(),
            sections: BTreeSet::new(),
            table_depth: 0,
            table_style: None,
            after_mark: false,
        }
    }

    /// The blocks of one story (body, header, note) or of one cell or text box.
    fn story(&mut self, el: &'a El) -> Result<Vec<Block>, DocxError> {
        let outer = std::mem::take(&mut self.fields);
        let mut out = Vec::new();
        let mut carried = None;
        self.blocks(el, &mut out, &mut carried)?;
        if let Some(open) = carried {
            self.close(open, &mut out)?;
        }
        // An unbalanced field would have swallowed the following text as instructions.
        let balanced = self.fields.iter().all(|f| f.0);
        self.fields = outer;
        if balanced {
            Ok(out)
        } else {
            Err(DocxError::Malformed)
        }
    }

    fn blocks(
        &mut self,
        el: &'a El,
        out: &mut Vec<Block>,
        carried: &mut Option<Open<'a>>,
    ) -> Result<(), DocxError> {
        for child in el.elements() {
            self.block(child, out, carried)?;
        }
        Ok(())
    }

    fn block(
        &mut self,
        el: &'a El,
        out: &mut Vec<Block>,
        carried: &mut Option<Open<'a>>,
    ) -> Result<(), DocxError> {
        match el.name.as_str() {
            "w:p" => self.paragraph(el, out, carried),
            "w:tbl" => {
                if let Some(open) = carried.take() {
                    self.close(open, out)?;
                }
                self.table(el, out)
            }
            "w:sdt" => self.blocks(el, out, carried),
            "w:sectPr" => self.section(el),
            "w:del" | "w:moveFrom" => self.ledger.exclude(el, W::DeletedText),
            "mc:AlternateContent" => {
                if let Some(branch) = self.alternate(el)? {
                    self.blocks(branch, out, carried)?;
                }
                Ok(())
            }
            "w:altChunk" | "w:subDoc" => Err(DocxError::ExternalContent),
            "m:oMathPara" | "m:oMath" => self.ledger.exclude(el, W::Equation),
            name if transparent(name) => self.blocks(el, out, carried),
            _ => self.ledger.ignore(el),
        }
    }

    fn section(&mut self, el: &'a El) -> Result<(), DocxError> {
        for reference in el.elements() {
            if matches!(
                reference.name.as_str(),
                "w:headerReference" | "w:footerReference"
            ) && let Some(id) = reference.attr("r:id")
            {
                self.sections.insert(id.to_owned());
            }
        }
        self.ledger.ignore(el)
    }

    fn close(&mut self, open: Open<'a>, out: &mut Vec<Block>) -> Result<(), DocxError> {
        self.emit(open, None, out)
    }

    fn emit(
        &mut self,
        open: Open<'a>,
        properties: Option<&'a El>,
        out: &mut Vec<Block>,
    ) -> Result<(), DocxError> {
        let Open {
            content,
            style,
            boxes,
        } = open;
        let mut content = content;
        let empty = content.text.trim().is_empty() && content.notes.is_empty();
        // Word neither shows nor counts an empty paragraph whose mark is hidden.
        let skipped =
            empty && properties.and_then(|p| p.child("w:rPr")).and_then(hides) == Some(true);
        let numbered = self
            .styles
            .list(self.lists, properties, style)
            .filter(|_| !skipped)
            .and_then(|(num, level)| {
                let numbered = self.lists.advance(self.counters.as_mut(), num, level)?;
                Some((level, numbered))
            });
        let mut list = None;
        if let Some((level, numbered)) = numbered {
            if numbered.unsupported {
                self.ledger.warn(W::ListNumbering, 1, 0);
            }
            if let Some(label) = numbered.label {
                let mut stored = String::new();
                self.ledger.append(&mut stored, &label)?;
                content.label = Some(stored);
            }
            list = Some((level, numbered.ordered));
        }
        if !empty || content.label.is_some() {
            self.ledger.count_block()?;
            out.push(match (self.styles.heading(properties, style), list) {
                (Some(level), _) => Block::Heading { level, content },
                (None, Some((level, ordered))) => Block::ListItem {
                    level,
                    ordered,
                    content,
                },
                (None, None) => Block::Paragraph(content),
            });
        }
        if !boxes.is_empty() {
            out.push(Block::TextBox(boxes));
        }
        Ok(())
    }

    fn paragraph(
        &mut self,
        el: &'a El,
        out: &mut Vec<Block>,
        carried: &mut Option<Open<'a>>,
    ) -> Result<(), DocxError> {
        // A mark without text must not reach into the next paragraph.
        self.after_mark = false;
        let properties = el.child("w:pPr");
        let mut open = carried.take().unwrap_or_default();
        open.style = properties.and_then(|p| p.child_attr("w:pStyle", "w:val"));
        for child in el.elements() {
            if child.name == "w:pPr" {
                if let Some(section) = child.child("w:sectPr") {
                    self.section(section)?;
                }
                for other in child.elements().filter(|e| e.name != "w:sectPr") {
                    self.ledger.ignore(other)?;
                }
            } else {
                self.inline(child, &mut open)?;
            }
        }
        let mark = properties.and_then(|p| p.child("w:rPr"));
        if mark.is_some_and(|m| m.child("w:del").is_some() || m.child("w:moveFrom").is_some()) {
            // The paragraph mark is deleted: in the final text it joins the next paragraph.
            *carried = Some(open);
            return Ok(());
        }
        self.emit(open, properties, out)
    }

    fn inline(&mut self, el: &'a El, open: &mut Open<'a>) -> Result<(), DocxError> {
        match el.name.as_str() {
            "w:r" => self.run(el, open),
            "w:hyperlink" => {
                if el.attr("w:tooltip").is_some() {
                    self.ledger.warn(W::ExternalLink, 1, 0);
                }
                self.inlines(el, open)
            }
            "w:fldSimple" => {
                self.ledger.warn(W::FieldInstruction, 1, 0);
                let before = open.content.text.len();
                self.inlines(el, open)?;
                if open.content.text.len() == before {
                    self.ledger.warn(W::FieldWithoutResult, 1, 0);
                }
                Ok(())
            }
            "w:sdt" => self.inlines(el, open),
            "w:fldData" => self.ledger.exclude_instruction(el),
            "w:del" | "w:moveFrom" => self.ledger.exclude(el, W::DeletedText),
            "mc:AlternateContent" => {
                if let Some(branch) = self.alternate(el)? {
                    self.inlines(branch, open)?;
                }
                Ok(())
            }
            "m:oMathPara" | "m:oMath" => self.ledger.exclude(el, W::Equation),
            "w:subDoc" => Err(DocxError::ExternalContent),
            name if transparent(name) => self.inlines(el, open),
            _ => self.ledger.ignore(el),
        }
    }

    fn inlines(&mut self, el: &'a El, open: &mut Open<'a>) -> Result<(), DocxError> {
        for child in el.elements() {
            self.inline(child, open)?;
        }
        Ok(())
    }

    fn in_instruction(&self) -> bool {
        self.fields.iter().any(|f| !f.0)
    }

    fn push(&mut self, open: &mut Open<'a>, text: &str) -> Result<(), DocxError> {
        if let Some(field) = self.fields.last_mut() {
            field.1 = true;
        }
        let text = match std::mem::take(&mut self.after_mark) {
            true => text.strip_prefix(' ').unwrap_or(text),
            false => text,
        };
        self.ledger.append(&mut open.content.text, text)
    }

    fn run(&mut self, el: &'a El, open: &mut Open<'a>) -> Result<(), DocxError> {
        let hidden = self
            .styles
            .run_hidden(el.child("w:rPr"), open.style, self.table_style);
        for child in el.elements() {
            self.run_child(child, open, hidden)?;
        }
        Ok(())
    }

    fn run_child(
        &mut self,
        el: &'a El,
        open: &mut Open<'a>,
        hidden: bool,
    ) -> Result<(), DocxError> {
        let shown = !hidden && !self.in_instruction();
        match el.name.as_str() {
            "w:t" => {
                if self.in_instruction() {
                    return self.ledger.exclude_instruction(el);
                }
                if hidden {
                    return self.ledger.exclude(el, W::HiddenText);
                }
                let preserve = el.attr("xml:space") == Some("preserve");
                for node in &el.children {
                    if let Node::Text(t) | Node::CData(t) = node {
                        if characters(t) > 0 {
                            self.ledger.take(node)?;
                        }
                        let text = t.replace(['\r', '\n', '\t'], " ").replace('\u{ad}', "");
                        let text = if preserve { text.as_str() } else { text.trim() };
                        if text.contains(private_use) {
                            // Kept as written; its appearance depends on a font.
                            self.ledger.warn(W::Symbol, 1, 0);
                        }
                        self.push(open, text)?;
                    }
                }
                // Anything nested inside a text element stays unaccounted and fails the read.
                Ok(())
            }
            "w:delText" | "w:delInstrText" => self.ledger.exclude(el, W::DeletedText),
            "w:instrText" => self.ledger.exclude_instruction(el),
            name if shown && run_separator(name).is_some() => {
                self.push(open, run_separator(name).unwrap_or_default())
            }
            "w:sym" if shown => {
                // Symbol fonts use a private range whose meaning depends on the font.
                let symbol = el
                    .attr("w:char")
                    .and_then(|v| u32::from_str_radix(v, 16).ok())
                    .and_then(char::from_u32)
                    .filter(|c| !c.is_control() && !private_use(*c))
                    .filter(|_| !symbol_font(el.attr("w:font")));
                match symbol {
                    Some(c) => self.push(open, c.encode_utf8(&mut [0; 4])),
                    None => {
                        self.ledger.warn(W::Symbol, 1, 0);
                        self.push(open, "\u{fffd}")
                    }
                }
            }
            "w:fldChar" => {
                match el.attr("w:fldCharType") {
                    Some("begin") => {
                        self.ledger.warn(W::FieldInstruction, 1, 0);
                        self.fields.push((false, false));
                    }
                    Some("separate") => {
                        let field = self.fields.last_mut().ok_or(DocxError::Malformed)?;
                        field.0 = true;
                    }
                    Some("end") => {
                        let (_, result) = self.fields.pop().ok_or(DocxError::Malformed)?;
                        if !result {
                            self.ledger.warn(W::FieldWithoutResult, 1, 0);
                        } else if let Some(outer) = self.fields.last_mut() {
                            outer.1 = true;
                        }
                    }
                    _ => return Err(DocxError::Malformed),
                }
                self.ledger.exclude_instruction(el)
            }
            "w:footnoteRef" | "w:endnoteRef" => {
                self.after_mark = true;
                self.ledger.ignore(el)
            }
            "w:footnoteReference" | "w:endnoteReference" if shown => {
                let kind = if el.name == "w:footnoteReference" {
                    NoteKind::Foot
                } else {
                    NoteKind::End
                };
                let id = el.attr("w:id").ok_or(DocxError::Malformed)?;
                let number = self.notes.number(kind, id);
                open.content.notes.push(NoteRef {
                    at: open.content.text.len(),
                    kind,
                    number,
                });
                self.ledger.ignore(el)
            }
            "w:drawing" | "w:pict" | "w:object" => {
                if hidden {
                    return self.ledger.exclude(el, W::HiddenText);
                }
                if el.name == "w:object" {
                    self.ledger.warn(W::EmbeddedObject, 1, 0);
                }
                self.drawing(el, &mut open.boxes)
            }
            "w:ruby" => {
                for part in el.elements() {
                    match part.name.as_str() {
                        "w:rubyBase" => self.inlines(part, open)?,
                        "w:rt" => self.ledger.exclude(part, W::Ruby)?,
                        _ => self.ledger.ignore(part)?,
                    }
                }
                Ok(())
            }
            "mc:AlternateContent" => {
                if let Some(branch) = self.alternate(el)? {
                    for child in branch.elements() {
                        self.run_child(child, open, hidden)?;
                    }
                }
                Ok(())
            }
            _ => self.ledger.ignore(el),
        }
    }

    /// The branch of an `mc:AlternateContent` to read; the others are accounted for here.
    fn alternate(&mut self, el: &'a El) -> Result<Option<&'a El>, DocxError> {
        fn words(el: &El) -> String {
            el.find_all("w:t").map(El::text).collect()
        }
        let chosen = el.child("mc:Choice").or_else(|| el.child("mc:Fallback"));
        for other in el.elements() {
            if chosen.is_some_and(|c| std::ptr::eq(c, other)) {
                continue;
            }
            let same =
                other.name == "mc:Fallback" && chosen.is_some_and(|c| words(c) == words(other));
            let count = self.ledger.drop_text(other)?;
            if !same && count > 0 {
                self.ledger.warn(W::AlternateContentDiffers, 1, count);
            }
        }
        Ok(chosen)
    }

    /// Drawings and VML: only their text boxes are read.
    fn drawing(&mut self, el: &'a El, boxes: &mut Vec<Block>) -> Result<(), DocxError> {
        let properties = el.child("wp:docPr");
        let invisible = properties.is_some_and(|p| matches!(p.attr("hidden"), Some("1" | "true")))
            || el
                .attr("style")
                .is_some_and(|s| s.replace(' ', "").contains("visibility:hidden"));
        if invisible {
            return self.ledger.exclude(el, W::HiddenText);
        }
        match el.name.as_str() {
            "w:txbxContent" => {
                let outer = self.table_style.take();
                let counters = self.counters.take();
                boxes.extend(self.story(el)?);
                self.counters = counters;
                self.table_style = outer;
                return Ok(());
            }
            "mc:AlternateContent" => {
                if let Some(branch) = self.alternate(el)? {
                    self.drawing(branch, boxes)?;
                }
                return Ok(());
            }
            "wp:docPr" | "pic:cNvPr"
                if ["descr", "title"]
                    .iter()
                    .any(|a| el.attr(a).is_some_and(|v| !v.trim().is_empty())) =>
            {
                self.ledger.warn(W::AlternativeText, 1, 0)
            }
            "a:blip" | "v:imagedata" => self.ledger.warn(W::Image, 1, 0),
            "c:chart" => self.ledger.warn(W::Chart, 1, 0),
            "dgm:relIds" => self.ledger.warn(W::SmartArt, 1, 0),
            "o:OLEObject" => self.ledger.warn(W::EmbeddedObject, 1, 0),
            "v:textpath" if el.attr("string").is_some() => self.ledger.warn(W::WordArt, 1, 0),
            _ => {}
        }
        if el.name.starts_with("v:") && el.attr("alt").is_some_and(|v| !v.trim().is_empty()) {
            self.ledger.warn(W::AlternativeText, 1, 0);
        }
        // Positions and sizes are written as element text.
        let layout = matches!(
            el.name.as_str(),
            "wp:posOffset"
                | "wp:align"
                | "wp14:pctWidth"
                | "wp14:pctHeight"
                | "wp14:pctPosHOffset"
                | "wp14:pctPosVOffset"
        );
        let mut unread = 0;
        for node in &el.children {
            match node {
                Node::El(child) => self.drawing(child, boxes)?,
                Node::Text(t) | Node::CData(t) if characters(t) > 0 => {
                    self.ledger.take(node)?;
                    if !layout {
                        unread += characters(t);
                    }
                }
                _ => {}
            }
        }
        if unread > 0 {
            self.ledger.warn(W::DrawingText, 1, unread);
        }
        Ok(())
    }

    /// Rows or cells, looking through the wrappers around them.
    fn gather(&mut self, el: &'a El, wanted: &str, out: &mut Vec<&'a El>) -> Result<(), DocxError> {
        for child in el.elements() {
            match child.name.as_str() {
                name if name == wanted => out.push(child),
                "w:sdt" => self.gather(child, wanted, out)?,
                "w:del" | "w:moveFrom" => self.ledger.exclude(child, W::DeletedText)?,
                "mc:AlternateContent" => {
                    if let Some(branch) = self.alternate(child)? {
                        self.gather(branch, wanted, out)?;
                    }
                }
                name if transparent(name) => self.gather(child, wanted, out)?,
                _ => self.ledger.ignore(child)?,
            }
        }
        Ok(())
    }

    fn table(&mut self, el: &'a El, out: &mut Vec<Block>) -> Result<(), DocxError> {
        self.table_depth += 1;
        if self.table_depth > MAX_TABLE_DEPTH {
            return Err(DocxError::TooLarge);
        }
        let outer = self.table_style;
        self.table_style = el
            .child("w:tblPr")
            .and_then(|p| p.child_attr("w:tblStyle", "w:val"))
            .or(outer);
        let mut rows = Vec::new();
        self.gather(el, "w:tr", &mut rows)?;
        let mut table: Vec<Vec<Cell>> = Vec::new();
        // Grid column → position of the cell that a vertical merge continues.
        let mut merges: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
        for row in rows {
            let properties = row.child("w:trPr");
            if let Some(p) = properties {
                if p.child("w:del").is_some() {
                    self.ledger.exclude(row, W::DeletedText)?;
                    continue;
                }
                if on_off(p, "w:hidden") == Some(true) {
                    self.ledger.exclude(row, W::HiddenText)?;
                    continue;
                }
            }
            self.ledger.count_block()?;
            let mut column = match properties.and_then(|p| p.child_attr("w:gridBefore", "w:val")) {
                Some(v) => span(v, 0)?,
                None => 0,
            };
            let mut cells = Vec::new();
            let mut found = Vec::new();
            // `gather` sees the row's property elements as ignorable markup.
            self.gather(row, "w:tc", &mut found)?;
            let mut continued = BTreeMap::new();
            for cell in found {
                self.ledger.count_block()?;
                let properties = cell.child("w:tcPr");
                if properties.is_some_and(|p| p.child("w:hMerge").is_some()) {
                    return Err(DocxError::Unsupported);
                }
                let width = match properties.and_then(|p| p.child_attr("w:gridSpan", "w:val")) {
                    Some(v) => span(v, 1)?,
                    None => 1,
                };
                let merge = properties.and_then(|p| p.child("w:vMerge"));
                let continues = merge.is_some_and(|m| m.attr("w:val") != Some("restart"));
                let origin = merges.get(&column).copied().filter(|_| continues);
                if properties.is_some_and(|p| p.child("w:cellDel").is_some()) {
                    self.ledger.exclude(cell, W::DeletedText)?;
                } else if let Some((r, c)) = origin {
                    let origin_cell = table
                        .get_mut(r)
                        .and_then(|row| row.get_mut(c))
                        .ok_or(DocxError::Malformed)?;
                    if origin_cell.column_span != width {
                        return Err(DocxError::Malformed);
                    }
                    origin_cell.row_span += 1;
                    // Word does not display what a merged-away cell still holds.
                    let count = self.ledger.drop_text(cell)?;
                    if count > 0 {
                        self.ledger.warn(W::MergedCellContent, 1, count);
                    }
                    continued.insert(column, (r, c));
                } else {
                    let mut blocks = Vec::new();
                    let mut carried = None;
                    for child in cell.elements() {
                        if child.name == "w:tcPr" {
                            self.ledger.ignore(child)?;
                        } else {
                            self.block(child, &mut blocks, &mut carried)?;
                        }
                    }
                    if let Some(open) = carried {
                        self.close(open, &mut blocks)?;
                    }
                    if merge.is_some() {
                        continued.insert(column, (table.len(), cells.len()));
                    }
                    cells.push(Cell {
                        column,
                        column_span: width,
                        row_span: 1,
                        blocks,
                    });
                }
                column = column.saturating_add(width);
                if column > MAX_COLUMNS {
                    return Err(DocxError::Malformed);
                }
            }
            merges = continued;
            table.push(cells);
        }
        self.table_style = outer;
        self.table_depth -= 1;
        if !table.is_empty() {
            out.push(Block::Table(Table { rows: table }));
        }
        Ok(())
    }
}

fn span(value: &str, minimum: u32) -> Result<u32, DocxError> {
    value
        .parse::<u32>()
        .ok()
        .filter(|v| (minimum..=MAX_COLUMNS).contains(v))
        .ok_or(DocxError::Malformed)
}

/// Editing restrictions without encryption: the file stays readable.
fn protected(settings: &El) -> bool {
    let enforced = settings
        .children("w:documentProtection")
        .any(|p| matches!(p.attr("w:enforcement"), Some("1" | "true" | "on")));
    let locked = settings.children("w:writeProtection").any(|p| {
        ["w:hash", "w:password", "w:hashValue"]
            .iter()
            .any(|a| p.attr(a).is_some())
    });
    enforced || locked
}

/// The warning for a part that is never read as a story.
fn part_kind(content_type: &str, name: &str) -> WarningKind {
    let has = |s| content_type.contains(s);
    if name.starts_with("docProps/") {
        W::Metadata
    } else if name.starts_with("customXml/") {
        W::CustomXml
    } else if name.starts_with("word/glossary/") {
        W::Glossary
    } else if has("drawingml.chart") || name.starts_with("word/charts/") {
        W::Chart
    } else if has("drawingml.diagram") || name.starts_with("word/diagrams/") {
        W::SmartArt
    } else if has(".header+xml") || has(".footer+xml") {
        W::UnusedHeaderFooter
    } else {
        W::UnreadPart
    }
}

fn single<'p>(rels: &'p [Relationship], kind: &str) -> Result<Option<&'p str>, DocxError> {
    let mut found = rels.iter().filter(|r| r.kind == kind && !r.external);
    let first = found.next();
    if found.next().is_some() {
        return Err(DocxError::Malformed);
    }
    Ok(first.map(|r| r.target.as_str()))
}

pub(crate) fn read(package: Package) -> Result<Document, DocxError> {
    let root_rels = package.relationships("")?;
    let main = single(&root_rels, "officeDocument")?.ok_or(DocxError::NotDocx)?;
    if package.content_type(main) != MAIN_TYPE {
        return Err(DocxError::NotDocx);
    }
    let rels = package.relationships(main)?;
    if rels
        .iter()
        .any(|r| r.kind == "aFChunk" || r.kind == "subDocument")
    {
        return Err(DocxError::ExternalContent);
    }
    let part = |name: &str| package.xml.get(name).ok_or(DocxError::Malformed);
    let related = |kind: &str| -> Result<Option<(&str, &El)>, DocxError> {
        single(&rels, kind)?
            .map(|name| {
                package
                    .xml
                    .get_key_value(name)
                    .map(|(k, v)| (k.as_str(), v))
                    .ok_or(DocxError::Malformed)
            })
            .transpose()
    };
    let settings = related("settings")?;
    let style_part = related("styles")?;
    let numbering_part = related("numbering")?;
    let styles = Styles::new(style_part.map(|p| p.1));
    let lists = Lists::new(numbering_part.map(|p| p.1), style_part.map(|p| p.1));

    let mut ledger = Ledger::default();
    if settings.is_some_and(|p| protected(p.1)) {
        ledger.warn(W::EditingProtection, 1, 0);
    }
    let mut notes = Notes::default();
    let mut read_parts = BTreeSet::new();

    let document = part(main)?;
    read_parts.insert(main.to_owned());
    let (body, sections) = {
        let mut walk = Walk::new(&styles, &lists, &mut ledger, &mut notes);
        walk.counters = Some(Counters::default());
        let mut body = Vec::new();
        for child in document.elements() {
            if child.name == "w:body" {
                body.extend(walk.story(child)?);
            } else {
                walk.ledger.ignore(child)?;
            }
        }
        (body, std::mem::take(&mut walk.sections))
    };

    let by_id: BTreeMap<&str, &Relationship> = rels.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut headers = Vec::new();
    let mut footers = Vec::new();
    for id in &sections {
        let rel = by_id
            .get(id.as_str())
            .filter(|r| !r.external)
            .ok_or(DocxError::Malformed)?;
        if !read_parts.insert(rel.target.clone()) {
            continue;
        }
        let blocks =
            Walk::new(&styles, &lists, &mut ledger, &mut notes).story(part(&rel.target)?)?;
        let list = match rel.kind.as_str() {
            "header" => &mut headers,
            "footer" => &mut footers,
            _ => return Err(DocxError::Malformed),
        };
        // First-page, even and per-section copies of the same text are returned once.
        if !blocks.is_empty() && !list.contains(&blocks) {
            list.push(blocks);
        }
    }

    let mut note_stories = BTreeMap::new();
    for (kind, relation, element) in [
        (NoteKind::Foot, "footnotes", "w:footnote"),
        (NoteKind::End, "endnotes", "w:endnote"),
    ] {
        let Some((name, root)) = related(relation)? else {
            continue;
        };
        read_parts.insert(name.to_owned());
        for note in root.elements() {
            let normal = note.attr("w:type").is_none_or(|t| t == "normal");
            match note.attr("w:id") {
                Some(id) if note.name == element && normal => {
                    if note_stories.insert((kind, id.to_owned()), note).is_some() {
                        return Err(DocxError::Malformed);
                    }
                }
                _ => ledger.ignore(note)?,
            }
        }
    }
    let mut note_blocks = Vec::new();
    let order = notes.order.clone();
    for key in &order {
        let note = note_stories.remove(key).ok_or(DocxError::Malformed)?;
        let number = notes.number(key.0, &key.1);
        let blocks = Walk::new(&styles, &lists, &mut ledger, &mut notes).story(note)?;
        note_blocks.push(Block::Note {
            kind: key.0,
            number,
            blocks,
        });
    }
    if notes.order.len() != order.len() {
        // A note that refers to another note.
        return Err(DocxError::Unsupported);
    }
    for note in note_stories.into_values() {
        ledger.exclude(note, W::OrphanNote)?;
    }

    if let Some((name, root)) = related("comments")? {
        read_parts.insert(name.to_owned());
        let count = root.children("w:comment").count() as u32;
        let characters = ledger.drop_text(root)?;
        if count > 0 || characters > 0 {
            ledger.warn(W::Comment, count, characters);
        }
    }

    // Parts that hold no story: their text, if any, is counted.
    let structural: BTreeSet<&str> = [
        style_part,
        numbering_part,
        settings,
        related("fontTable")?,
        related("webSettings")?,
        related("theme")?,
    ]
    .into_iter()
    .flatten()
    .map(|p| p.0)
    .collect();
    for (name, root) in &package.xml {
        if read_parts.contains(name) {
            continue;
        }
        if structural.contains(name.as_str())
            || name == "[Content_Types].xml"
            || name.ends_with(".rels")
        {
            ledger.ignore(root)?;
        } else {
            let characters = ledger.drop_text(root)?;
            if characters > 0 {
                ledger.warn(part_kind(package.content_type(name), name), 1, characters);
            }
        }
        if name.ends_with(".rels") {
            let external = root
                .elements()
                .filter(|e| e.attr("TargetMode") == Some("External"))
                .count() as u32;
            if external > 0 {
                ledger.warn(W::ExternalLink, external, 0);
            }
        }
    }
    for name in &package.binary {
        if name.starts_with("word/embeddings/") {
            ledger.warn(W::EmbeddedObject, 1, 0);
        } else if !package.content_type(name).starts_with("image/")
            && !name.starts_with("word/fonts/")
            && !name.starts_with("word/printerSettings/")
        {
            ledger.warn(W::UnreadPart, 1, 0);
        }
    }

    // The control: nothing may be left that was neither read nor counted.
    for root in package.xml.values() {
        if text_nodes(root)
            .into_iter()
            .any(|n| !ledger.seen.contains(&std::ptr::from_ref(n)))
        {
            return Err(DocxError::Uncovered);
        }
    }

    let blocks = headers
        .into_iter()
        .map(Block::Header)
        .chain(body)
        .chain(note_blocks)
        .chain(footers.into_iter().map(Block::Footer))
        .collect();
    let warnings = ledger
        .warnings
        .into_iter()
        .map(|(kind, (occurrences, characters))| Warning {
            kind,
            occurrences,
            characters,
        })
        .collect();
    Ok(Document { blocks, warnings })
}
