//! Every document here is invented and assembled by the test itself.

use anonym_docx::{Block, Cell, Document, DocxError, NoteKind, Paragraph, WarningKind as W, read};
use craft_zip::{Compression, Writer};

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

fn namespaces() -> String {
    format!(
        r#"xmlns:w="{W_NS}" xmlns:r="{R_NS}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#
    )
}

#[derive(Default)]
struct Docx {
    body: String,
    /// (name, content type, content)
    parts: Vec<(String, String, String)>,
    /// (id, type, target, external)
    rels: Vec<(String, String, String, bool)>,
}

fn docx(body: impl Into<String>) -> Docx {
    Docx {
        body: body.into(),
        ..Docx::default()
    }
}

impl Docx {
    /// A WordprocessingML part under `word/`, related to the main part.
    fn word(mut self, id: &str, kind: &str, root: &str, inner: &str) -> Self {
        let name = format!("{id}.xml");
        self.rels
            .push((id.into(), kind.into(), name.clone(), false));
        let content = format!("<w:{root} {}>{inner}</w:{root}>", namespaces());
        self.parts.push((
            format!("word/{name}"),
            format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"),
            content,
        ));
        self
    }

    fn part(mut self, name: &str, content_type: &str, content: &str) -> Self {
        self.parts
            .push((name.into(), content_type.into(), content.into()));
        self
    }

    fn external(mut self, id: &str, target: &str) -> Self {
        self.rels
            .push((id.into(), "hyperlink".into(), target.into(), true));
        self
    }

    fn entries(&self) -> Vec<(String, String)> {
        let mut types = format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="{MAIN}"/>"#
        );
        for (name, content_type, _) in &self.parts {
            types.push_str(&format!(
                r#"<Override PartName="/{name}" ContentType="{content_type}"/>"#
            ));
        }
        types.push_str("</Types>");
        let relationships = |list: &[(String, String, String, bool)]| {
            let mut xml = String::from(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
            );
            for (id, kind, target, external) in list {
                let mode = if *external {
                    r#" TargetMode="External""#
                } else {
                    ""
                };
                xml.push_str(&format!(
                    r#"<Relationship Id="{id}" Type="{R_NS}/{kind}" Target="{target}"{mode}/>"#
                ));
            }
            xml + "</Relationships>"
        };
        let main = [(
            "rId1".into(),
            "officeDocument".into(),
            "word/document.xml".into(),
            false,
        )];
        let mut entries = vec![
            ("[Content_Types].xml".to_owned(), types),
            ("_rels/.rels".to_owned(), relationships(&main)),
            (
                "word/_rels/document.xml.rels".to_owned(),
                relationships(&self.rels),
            ),
            (
                "word/document.xml".to_owned(),
                format!(
                    "<w:document {}><w:body>{}</w:body></w:document>",
                    namespaces(),
                    self.body
                ),
            ),
        ];
        entries.extend(self.parts.iter().map(|(n, _, c)| (n.clone(), c.clone())));
        entries
    }

    fn zip(&self) -> Vec<u8> {
        zip(&self.entries())
    }

    fn read(&self) -> Result<Document, DocxError> {
        read(&self.zip())
    }

    fn ok(&self) -> Document {
        self.read().expect("readable document")
    }
}

fn zip(entries: &[(String, String)]) -> Vec<u8> {
    let mut writer = Writer::new();
    for (name, content) in entries {
        writer
            .add(name, content.as_bytes(), Compression::Deflated)
            .unwrap();
    }
    writer.finish().unwrap()
}

fn r(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn p(text: &str) -> String {
    format!("<w:p>{}</w:p>", r(text))
}

fn cell(properties: &str, inner: &str) -> String {
    format!("<w:tc><w:tcPr>{properties}</w:tcPr>{inner}</w:tc>")
}

/// All text of the blocks, one paragraph per line.
fn text(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Heading { content, .. }
            | Block::Paragraph(content)
            | Block::ListItem { content, .. } => out.push(content.text.clone()),
            Block::Table(t) => t
                .rows
                .iter()
                .flatten()
                .for_each(|c| out.extend(text(&c.blocks))),
            Block::TextBox(b) | Block::Header(b) | Block::Footer(b) => out.extend(text(b)),
            Block::Note { blocks, .. } => out.extend(text(blocks)),
        }
    }
    out
}

fn warned(document: &Document, kind: W) -> (u32, u64) {
    document
        .warnings
        .iter()
        .find(|w| w.kind == kind)
        .map_or((0, 0), |w| (w.occurrences, w.characters))
}

fn all_text(document: &Document) -> String {
    text(&document.blocks).join("|")
}

#[test]
fn formatting_pieces_of_a_name_are_joined() {
    let body = format!(
        r#"<w:p>{}<w:r><w:rPr><w:b/></w:rPr><w:t>Vaub</w:t></w:r><w:proofErr w:type="spellStart"/><w:ins w:id="1" w:author="X">{}</w:ins><w:hyperlink w:anchor="a">{}</w:hyperlink><w:bookmarkStart w:id="2" w:name="s"/><w:r><w:softHyphen/><w:t>er</w:t></w:r><w:r><w:t xml:space="preserve"> Jean</w:t><w:noBreakHyphen/><w:t>Lou</w:t><w:tab/><w:br/></w:r><w:smartTag>{}</w:smartTag></w:p>"#,
        r("Mme Zélie "),
        r("er"),
        r("ni"),
        r("fin"),
    );
    assert_eq!(
        all_text(&docx(body).ok()),
        "Mme Zélie Vaubernier Jean-Lou\t\nfin"
    );
}

#[test]
fn headings_and_lists_come_from_styles_and_numbering() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="Titre1"><w:name w:val="heading 1"/></w:style><w:style w:type="paragraph" w:styleId="Sous"><w:basedOn w:val="Titre1"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>"#;
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="Article %1"/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>"#;
    let item = |pr: &str, t: &str| format!("<w:p><w:pPr>{pr}</w:pPr>{}</w:p>", r(t));
    let numbered =
        |n: u8| format!(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{n}"/></w:numPr>"#);
    let body = item(r#"<w:pStyle w:val="Titre1"/>"#, "Un")
        + &item(r#"<w:pStyle w:val="Sous"/>"#, "Deux")
        + &item(&numbered(1), "Clause")
        + &item(&numbered(2), "Puce");
    let document = docx(body)
        .word("s", "styles", "styles", styles)
        .word("n", "numbering", "numbering", numbering)
        .ok();
    assert!(matches!(
        &document.blocks[..],
        [
            Block::Heading { level: 1, .. },
            Block::Heading { level: 2, .. },
            Block::ListItem { ordered: true, .. },
            Block::ListItem { ordered: false, .. },
        ]
    ));
    // The numbering has no start: the label is not guessed.
    assert_eq!(warned(&document, W::ListNumbering), (1, 0));
}

#[test]
fn table_cells_keep_their_grid_position() {
    let row = |pr: &str, cells: &str| format!("<w:tr><w:trPr>{pr}</w:trPr>{cells}</w:tr>");
    let nested = format!(
        "<w:tbl><w:tr>{}</w:tr></w:tbl><w:p/>",
        cell("", &p("dedans"))
    );
    let body = [
        "<w:tbl><w:tblPr/><w:tblGrid/>".to_owned(),
        row(
            "",
            &(cell(r#"<w:gridSpan w:val="2"/>"#, &p("fusion")) + &cell("", &p("Montant"))),
        ),
        row(
            "",
            &(cell(r#"<w:vMerge w:val="restart"/>"#, &p("haut"))
                + &cell("", "<w:p/>")
                + &cell("", &p("1 234,56"))),
        ),
        row(
            "",
            &(cell("<w:vMerge/>", &p("caché")) + &cell("", &nested) + &cell("", &p("-78,00"))),
        ),
        row(r#"<w:gridBefore w:val="2"/>"#, &cell("", &p("décalé"))),
        "</w:tbl>".to_owned(),
    ]
    .concat();
    let document = docx(body).ok();
    let [Block::Table(table)] = &document.blocks[..] else {
        panic!("one table");
    };
    let shape: Vec<Vec<(u32, u32, u32, String)>> = table
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|c: &Cell| {
                    (
                        c.column,
                        c.column_span,
                        c.row_span,
                        text(&c.blocks).join("+"),
                    )
                })
                .collect()
        })
        .collect();
    let at = |column, width, height, t: &str| (column, width, height, t.to_owned());
    assert_eq!(
        shape,
        vec![
            vec![at(0, 2, 1, "fusion"), at(2, 1, 1, "Montant")],
            vec![
                at(0, 1, 2, "haut"),
                at(1, 1, 1, ""),
                at(2, 1, 1, "1 234,56")
            ],
            vec![at(1, 1, 1, "dedans"), at(2, 1, 1, "-78,00")],
            vec![at(2, 1, 1, "décalé")],
        ]
    );
    assert_eq!(warned(&document, W::MergedCellContent), (1, 5));
}

#[test]
fn tracked_changes_give_the_final_text() {
    let deleted =
        r#"<w:del w:id="1" w:author="X"><w:r><w:delText>SUPPRIME</w:delText></w:r></w:del>"#;
    let body = format!(
        r#"<w:p>{}<w:ins w:id="2">{}</w:ins>{deleted}<w:moveFrom w:id="3">{}</w:moveFrom><w:moveTo w:id="4">{}</w:moveTo></w:p><w:p><w:pPr><w:rPr><w:del w:id="5"/></w:rPr></w:pPr>{}</w:p>{}<w:tbl><w:tr>{}</w:tr><w:tr><w:trPr><w:del w:id="6"/></w:trPr>{}</w:tr></w:tbl>"#,
        r("gardé "),
        r("inséré "),
        r("ancienne place"),
        r("déplacé"),
        r("Mme Vau"),
        p("bernier"),
        cell("", &p("case")),
        cell("", &p("LIGNE")),
    );
    let document = docx(body).ok();
    // A deleted paragraph mark joins the two halves of the name.
    assert_eq!(
        all_text(&document),
        "gardé inséré déplacé|Mme Vaubernier|case"
    );
    assert_eq!(warned(&document, W::DeletedText).0, 3);
}

#[test]
fn hidden_text_is_left_out_whatever_hides_it() {
    let styles = r#"<w:style w:type="character" w:styleId="Cache"><w:rPr><w:vanish/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Fantome"><w:rPr><w:vanish/></w:rPr></w:style>"#;
    let run = |pr: &str, t: &str| format!("<w:r><w:rPr>{pr}</w:rPr><w:t>{t}</w:t></w:r>");
    let body = format!(
        r#"<w:p>{}{}{}{}</w:p><w:p><w:pPr><w:pStyle w:val="Fantome"/></w:pPr>{}{}</w:p>"#,
        r("visible"),
        run("<w:vanish/>", "direct"),
        run(r#"<w:rStyle w:val="Cache"/>"#, "parStyle"),
        run(r#"<w:color w:val="FFFFFF"/>"#, "blanc"),
        run("", "paragraphe"),
        run(r#"<w:vanish w:val="0"/>"#, "rétabli"),
    );
    let document = docx(body).word("s", "styles", "styles", styles).ok();
    assert_eq!(all_text(&document), "visibleblanc|rétabli");
    assert_eq!(warned(&document, W::HiddenText), (3, 24));
}

#[test]
fn notes_headers_and_footers_are_read_once() {
    let note =
        |root: &str, id: u8, t: &str| format!(r#"<w:{root} w:id="{id}">{}</w:{root}>"#, p(t));
    let reference = |kind: &str| format!(r#"<w:r><w:{kind}Reference w:id="1"/></w:r>"#);
    let body = format!(
        r#"<w:p>{}{}{}</w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:headerReference w:type="first" r:id="h2"/></w:sectPr></w:pPr></w:p><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:footerReference w:type="default" r:id="f1"/></w:sectPr>"#,
        r("Dupont"),
        reference("footnote"),
        reference("endnote"),
    );
    let document = docx(body)
        .word(
            "fn",
            "footnotes",
            "footnotes",
            &(note("footnote", 1, "bas") + &note("footnote", 2, "orpheline")),
        )
        .word("en", "endnotes", "endnotes", &note("endnote", 1, "fin"))
        .word("h1", "header", "hdr", &p("Cabinet inventé"))
        .word("h2", "header", "hdr", &p("Cabinet inventé"))
        .word("h3", "header", "hdr", &p("inutilisé"))
        .word("f1", "footer", "ftr", &p("pied"))
        .ok();
    assert_eq!(all_text(&document), "Cabinet inventé|Dupont|bas|fin|pied");
    let Block::Paragraph(Paragraph { notes, .. }) = &document.blocks[1] else {
        panic!("paragraph after the header");
    };
    assert_eq!(
        notes
            .iter()
            .map(|n| (n.kind, n.number, n.at))
            .collect::<Vec<_>>(),
        [(NoteKind::Foot, 1, 6), (NoteKind::End, 1, 6)]
    );
    assert_eq!(warned(&document, W::OrphanNote), (1, 9));
    assert_eq!(warned(&document, W::UnusedHeaderFooter), (1, 9));
}

#[test]
fn comments_fields_links_and_metadata_are_counted() {
    let fld = |t: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{t}"/></w:r>"#);
    let body = format!(
        r#"<w:p><w:commentRangeStart w:id="0"/>{}<w:r><w:commentReference w:id="0"/></w:r></w:p><w:p>{}<w:r><w:instrText> MERGEFIELD secret </w:instrText></w:r>{}{}{}</w:p><w:p><w:fldSimple w:instr=" AUTHOR ">{}</w:fldSimple><w:hyperlink r:id="l" w:tooltip="bulle">{}</w:hyperlink></w:p><w:p>{}{}</w:p>"#,
        r("ancre"),
        fld("begin"),
        fld("separate"),
        r("résultat"),
        fld("end"),
        r("auteur"),
        r("lien"),
        fld("begin"),
        fld("end"),
    );
    let document = docx(body)
        .external("l", "mailto:x@example.invalid")
        .word(
            "c",
            "comments",
            "comments",
            &format!(
                r#"<w:comment w:id="0" w:author="Y">{}</w:comment>"#,
                p("remarque")
            ),
        )
        .part(
            "docProps/core.xml",
            "application/vnd.openxmlformats-package.core-properties+xml",
            "<p><creator>Nom Inventé</creator></p>",
        )
        .part("customXml/item1.xml", "application/xml", "<x>donnée</x>")
        .ok();
    assert_eq!(all_text(&document), "ancre|résultat|auteurlien");
    assert_eq!(warned(&document, W::Comment), (1, 8));
    assert_eq!(warned(&document, W::FieldInstruction), (3, 16));
    assert_eq!(warned(&document, W::FieldWithoutResult), (1, 0));
    assert_eq!(warned(&document, W::ExternalLink), (2, 0));
    assert_eq!(warned(&document, W::Metadata), (1, 10));
    assert_eq!(warned(&document, W::CustomXml), (1, 6));
}

#[test]
fn text_boxes_are_read_once_and_images_never() {
    let boxed = |t: &str| format!("<w:txbxContent>{}</w:txbxContent>", p(t));
    let shape = |t: &str| {
        format!(
            r#"<w:drawing><wp:anchor><wp:positionH><wp:posOffset>1200</wp:posOffset></wp:positionH><wp:docPr id="1" name="n" descr="portrait"/><a:graphic><a:graphicData><wps:wsp><wps:txbx>{}</wps:txbx></wps:wsp></a:graphicData></a:graphic><a:blip r:embed="i"/></wp:anchor></w:drawing>"#,
            boxed(t)
        )
    };
    let alternate = |choice: &str, fallback: &str| {
        format!(
            r#"<w:r><mc:AlternateContent><mc:Choice Requires="wps">{}</mc:Choice><mc:Fallback><w:pict><v:shape><v:textbox>{}</v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"#,
            shape(choice),
            boxed(fallback)
        )
    };
    let same = docx(format!(
        "<w:p>{}{}</w:p>",
        r("avant"),
        alternate("zone", "zone")
    ))
    .ok();
    assert_eq!(all_text(&same), "avant|zone");
    assert_eq!(warned(&same, W::Image), (1, 0));
    assert_eq!(warned(&same, W::AlternativeText), (1, 0));
    assert_eq!(warned(&same, W::AlternateContentDiffers), (0, 0));
    let differs = docx(format!("<w:p>{}</w:p>", alternate("zone", "autre"))).ok();
    assert_eq!(warned(&differs, W::AlternateContentDiffers), (1, 5));
}

#[test]
fn unknown_markup_is_warned_and_stray_text_fails() {
    let document = docx(format!(
        "<w:p>{}<inconnu>{}</inconnu></w:p>",
        r("lu"),
        r("perdu")
    ))
    .ok();
    assert_eq!(all_text(&document), "lu");
    assert_eq!(warned(&document, W::UnrecognizedContent), (1, 5));
    // A look-alike namespace under the `w` prefix is not Word text.
    let forged = format!(
        r#"<w:p><w:r xmlns:w="urn:autre"><w:t>faux</w:t></w:r></w:p>{}"#,
        p("vrai")
    );
    let document = docx(forged).ok();
    assert_eq!(all_text(&document), "vrai");
    assert_eq!(warned(&document, W::UnrecognizedContent), (1, 4));
    // Character data where no element is expected cannot be attributed.
    for body in [
        "<w:p>égaré</w:p>",
        "égaré",
        "<w:p><w:r><w:t>a<w:b>b</w:b></w:t></w:r></w:p>",
    ] {
        assert_eq!(docx(body).read(), Err(DocxError::Uncovered), "{body}");
    }
}

#[test]
fn refusals_are_typed() {
    let body = p("texte");
    let vba = docx(body.clone()).part(
        "word/vbaProject.bin",
        "application/vnd.ms-office.vbaProject",
        "x",
    );
    assert_eq!(vba.read(), Err(DocxError::Macros));

    let chunk = docx(r#"<w:altChunk r:id="k"/>"#);
    assert_eq!(chunk.read(), Err(DocxError::ExternalContent));

    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.resize(1024, 0);
    assert_eq!(read(&ole), Err(DocxError::LegacyFormat));
    ole.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(read(&ole), Err(DocxError::Encrypted));
    assert_eq!(read(b"texte simple"), Err(DocxError::NotDocx));
    assert_eq!(
        read(&zip(&[("a.txt".into(), "a".into())])),
        Err(DocxError::NotDocx)
    );

    let whole = docx(body).zip();
    assert_eq!(read(&whole[..whole.len() / 2]), Err(DocxError::Damaged));

    for broken in [
        "<w:p><w:r><w:t>coupé".to_owned(),
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r></w:p>"#.to_owned() + &p("avalé"),
        r#"<w:p><w:r><w:footnoteReference w:id="7"/></w:r></w:p>"#.to_owned(),
        r#"<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="900"/></w:tcPr></w:tc></w:tr></w:tbl>"#
            .to_owned(),
    ] {
        assert_eq!(
            docx(broken.clone()).read(),
            Err(DocxError::Malformed),
            "{broken}"
        );
    }

    let mut entries = docx(p("a")).entries();
    entries[3].1 = format!("<!DOCTYPE d [<!ENTITY e \"x\">]>{}", entries[3].1);
    assert_eq!(read(&zip(&entries)), Err(DocxError::Malformed));
}

#[test]
fn ambiguous_archives_are_refused() {
    let mut entries = docx(p("un")).entries();
    let other = entries[3].1.clone();
    entries.push(("word/DOCUMENT.xml".into(), other.clone()));
    assert_eq!(read(&zip(&entries)), Err(DocxError::Damaged));

    // Two entries of exactly the same name, made by renaming one in place.
    entries.pop();
    entries.push(("word/documenu.xml".into(), other));
    let mut bytes = zip(&entries);
    let (from, to) = (b"word/documenu.xml", b"word/document.xml");
    for at in 0..bytes.len() - from.len() {
        if &bytes[at..at + from.len()] == from {
            bytes[at..at + to.len()].copy_from_slice(to);
        }
    }
    assert_eq!(read(&bytes), Err(DocxError::Damaged));
}

#[test]
fn every_size_is_bounded() {
    let huge = docx(p(&"A".repeat(17 << 20)));
    assert_eq!(huge.read(), Err(DocxError::TooLarge));
    let long = docx(p(&"A".repeat(600_000)).repeat(2));
    assert_eq!(long.read(), Err(DocxError::TooLarge));
    let nested = |depth: usize| {
        "<w:tbl><w:tr><w:tc>".repeat(depth) + &p("fond") + &"</w:tc></w:tr></w:tbl>".repeat(depth)
    };
    assert!(docx(nested(8)).read().is_ok());
    assert_eq!(docx(nested(9)).read(), Err(DocxError::TooLarge));
    assert_eq!(docx(nested(60)).read(), Err(DocxError::TooLarge));
    let rows = docx(format!("<w:tbl>{}</w:tbl>", "<w:tr/>".repeat(50_001)));
    assert_eq!(rows.read(), Err(DocxError::TooLarge));
    let many: Vec<_> = (0..1001)
        .map(|i| (format!("e{i}"), String::new()))
        .collect();
    assert_eq!(read(&zip(&many)), Err(DocxError::TooLarge));
    assert_eq!(read(&vec![b'P'; (20 << 20) + 1]), Err(DocxError::TooLarge));
    // Attributes are counted over all parts together.
    let attributes: String = (0..1000).map(|i| format!(r#" a{i}="""#)).collect();
    let part = format!("<x>{}</x>", format!("<a{attributes}/>").repeat(600));
    let split = docx(p("a"))
        .part("customXml/item1.xml", "application/xml", &part)
        .part("customXml/item2.xml", "application/xml", &part);
    assert_eq!(split.read(), Err(DocxError::TooLarge));
}

#[test]
fn a_field_may_cross_a_table_and_its_data_is_instruction() {
    let fld = |t: &str, inner: &str| {
        format!(r#"<w:r><w:fldChar w:fldCharType="{t}">{inner}</w:fldChar></w:r>"#)
    };
    let body = format!(
        "<w:p>{}{}{}</w:p><w:tbl><w:tr>{}</w:tr></w:tbl>",
        fld("begin", "<w:fldData>AAAA</w:fldData>"),
        fld("separate", ""),
        r("début"),
        cell("", &format!("<w:p>{}{}</w:p>", r("suite"), fld("end", ""))),
    );
    let document = docx(body).ok();
    assert_eq!(all_text(&document), "début|suite");
    assert_eq!(warned(&document, W::FieldInstruction), (1, 4));
}

/// Truncations and single-byte changes of a rich document never panic.
#[test]
fn damaged_bytes_never_panic() {
    let bytes = docx(format!(
        "<w:p>{}</w:p><w:tbl><w:tr>{}</w:tr></w:tbl>",
        r("nom inventé"),
        cell("<w:vMerge/>", &p("x"))
    ))
    .zip();
    for at in 0..bytes.len() {
        let mut changed = bytes.clone();
        changed[at] ^= 0x41;
        let _ = read(&changed);
        let _ = read(&bytes[..at]);
    }
}

/// `(level, format, pattern, extra)` of one abstract list.
fn abstract_list(id: u8, levels: &[(u8, &str, &str, &str)]) -> String {
    let levels: String = levels
        .iter()
        .map(|(level, format, pattern, extra)| {
            format!(r#"<w:lvl w:ilvl="{level}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{pattern}"/>{extra}</w:lvl>"#)
        })
        .collect();
    format!(r#"<w:abstractNum w:abstractNumId="{id}">{levels}</w:abstractNum>"#)
}

fn num(id: u8, abstract_id: u8, overrides: &str) -> String {
    format!(r#"<w:num w:numId="{id}"><w:abstractNumId w:val="{abstract_id}"/>{overrides}</w:num>"#)
}

fn item(num: u8, level: u8, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr></w:pPr>{}</w:p>"#,
        r(text)
    )
}

/// `label text` for every paragraph, `- text` without a label.
fn labelled(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Heading { content, .. }
            | Block::Paragraph(content)
            | Block::ListItem { content, .. } => out.push(format!(
                "{} {}",
                content.label.as_deref().unwrap_or("-"),
                content.text
            )),
            Block::Table(t) => t
                .rows
                .iter()
                .flatten()
                .for_each(|c| out.extend(labelled(&c.blocks))),
            _ => {}
        }
    }
    out
}

fn numbered(body: String, numbering: &str) -> Document {
    docx(body)
        .word("n", "numbering", "numbering", numbering)
        .ok()
}

#[test]
fn a_contract_is_numbered_like_word_and_its_cross_references_match() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="Art"><w:name w:val="heading 1"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Alinea"><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>"#;
    let numbering = abstract_list(
        0,
        &[
            (0, "decimal", "Article %1", r#"<w:pStyle w:val="Art"/>"#),
            (1, "decimal", "%1.%2", r#"<w:pStyle w:val="Alinea"/>"#),
            (2, "lowerLetter", "%3)", ""),
        ],
    ) + &num(1, 0, "");
    let styled = |style: &str, t: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr>{}</w:p>"#,
            r(t)
        )
    };
    let body = styled("Art", "Objet")
        + &styled("Alinea", "Vente")
        + &styled("Alinea", "Prix")
        + &item(1, 2, "comptant")
        + &item(1, 2, "à terme")
        + &styled("Art", "Durée")
        + &styled("Alinea", "Terme")
        + &item(1, 2, "voir article 1.2, b)")
        // An empty numbered paragraph still takes a number in Word.
        + r#"<w:p><w:pPr><w:pStyle w:val="Art"/></w:pPr></w:p>"#
        + &styled("Art", "Litiges : voir article 2");
    let document = docx(body)
        .word("s", "styles", "styles", styles)
        .word("n", "numbering", "numbering", &numbering)
        .ok();
    assert_eq!(
        labelled(&document.blocks),
        [
            "Article 1 Objet",
            "1.1 Vente",
            "1.2 Prix",
            "a) comptant",
            "b) à terme",
            "Article 2 Durée",
            "2.1 Terme",
            "a) voir article 1.2, b)",
            "Article 3 ",
            "Article 4 Litiges : voir article 2",
        ]
    );
    assert_eq!(warned(&document, W::ListNumbering), (0, 0));
}

#[test]
fn starts_restarts_overrides_and_formats() {
    let numbering = abstract_list(
        0,
        &[
            (0, "upperRoman", "%1.", ""),
            (1, "upperLetter", "%2.", r#"<w:lvlRestart w:val="0"/>"#),
            (2, "decimal", "%1.%2.%3", "<w:isLgl/>"),
            (3, "decimalZero", "%4", ""),
        ],
    ) + &num(1, 0, "")
        + &num(2, 0, "")
        + &num(
            3,
            0,
            r#"<w:lvlOverride w:ilvl="0"><w:startOverride w:val="4"/></w:lvlOverride>"#,
        )
        + &num(
            4,
            0,
            r#"<w:lvlOverride w:ilvl="0"><w:startOverride w:val="31"/><w:lvl w:ilvl="0"><w:start w:val="27"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="(%1)"/></w:lvl></w:lvlOverride>"#,
        );
    let body = item(1, 0, "un")
        + &item(1, 1, "a")
        + &item(1, 2, "légal")
        + &item(1, 3, "zéro")
        // Another number on the same list continues it.
        + &item(2, 0, "suite")
        // Level 1 never restarts.
        + &item(1, 1, "b")
        + &item(3, 0, "reprise à 4")
        + &item(3, 0, "puis 5")
        + &item(1, 0, "six")
        + &item(4, 0, "remplacé");
    assert_eq!(
        labelled(&numbered(body, &numbering).blocks),
        [
            "I. un",
            "A. a",
            "1.1.1 légal",
            "01 zéro",
            "II. suite",
            "B. b",
            "IV. reprise à 4",
            "V. puis 5",
            "VI. six",
            "(ee) remplacé",
        ]
    );
}

#[test]
fn a_number_that_is_not_certain_is_reported_not_guessed() {
    let numbering = abstract_list(0, &[(0, "ordinalText", "%1", "")])
        + &num(1, 0, "")
        + &abstract_list(1, &[(0, "decimal", "%1.", ""), (1, "decimal", "%1.%2", "")])
        + &num(2, 1, "")
        + &abstract_list(2, &[(0, "bullet", "o", ""), (1, "decimal", "%2)", "")])
        + &num(3, 2, "")
        + r#"<w:abstractNum w:abstractNumId="3"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1"/></w:lvl></w:abstractNum>"#
        + &num(4, 3, "");
    // A locale-dependent format, and a list without a start.
    let document = numbered(
        item(1, 0, "premier") + &item(4, 0, "sans départ"),
        &numbering,
    );
    assert_eq!(labelled(&document.blocks), ["- premier", "- sans départ"]);
    assert_eq!(warned(&document, W::ListNumbering), (2, 0));
    // A sublevel before its parent is shown; the parent's next number is then uncertain.
    let document = numbered(item(2, 1, "orphelin") + &item(2, 0, "parent"), &numbering);
    assert_eq!(labelled(&document.blocks), ["1.1 orphelin", "- parent"]);
    // A bullet has no label and restarts what is below it.
    let body = item(3, 0, "puce") + &item(3, 1, "x") + &item(3, 0, "puce") + &item(3, 1, "y");
    let document = numbered(body, &numbering);
    assert_eq!(
        labelled(&document.blocks),
        ["- puce", "1) x", "- puce", "1) y"]
    );
    assert_eq!(warned(&document, W::ListNumbering), (0, 0));
    // Outside the body the place in a list is unknown.
    let document = docx(p("corps"))
        .word("n", "numbering", "numbering", &numbering)
        .word("h", "header", "hdr", &item(2, 0, "tête"))
        .ok();
    assert_eq!(all_text(&document), "corps");
    assert_eq!(warned(&document, W::UnusedHeaderFooter).0, 1);
}

#[test]
fn markdown_keeps_structure_tables_and_positions() {
    let numbering = abstract_list(
        0,
        &[
            (0, "decimal", "Article %1", ""),
            (1, "decimal", "%1.%2.", ""),
        ],
    ) + &num(1, 0, "");
    let row = |pr: &str, cells: &str| format!("<w:tr><w:trPr>{pr}</w:trPr>{cells}</w:tr>");
    let nested = format!(
        "<w:tbl><w:tr>{}{}</w:tr></w:tbl><w:p/>",
        cell("", &p("Durand")),
        cell("", "<w:p/>")
    );
    let body = item(1, 0, "Objet")
        + &item(1, 1, "Mme Zélie Vaubernier")
        + "<w:tbl>"
        + &row(
            "",
            &(cell(r#"<w:gridSpan w:val="2"/>"#, &p("Vaubernier")) + &cell("", &p("Montant"))),
        )
        + &row(
            "",
            &(cell(r#"<w:vMerge w:val="restart"/>"#, &p("Lot"))
                + &cell("", "<w:p/>")
                + &cell("", &p("1 234,56 €"))),
        )
        + &row(
            "",
            &(cell("<w:vMerge/>", "<w:p/>") + &cell("", &nested) + &cell("", &p("-78,00 €"))),
        )
        + &row(r#"<w:gridBefore w:val="2"/>"#, &cell("", &p("total")))
        + "</w:tbl>";
    let document = numbered(body, &numbering);
    let plain = anonym_docx::render(&document, &[]).unwrap();
    assert_eq!(
        plain.text,
        "Article 1\n\nObjet\n\n1.1.\n\nMme Zélie Vaubernier\n\nVaubernier\n\nMontant\n\nLot\n\n1 234,56 €\n\nDurand\n\n-78,00 €\n\ntotal"
    );
    let replacements: Vec<_> = plain
        .text
        .match_indices("Vaubernier")
        .map(|(at, name)| anonym_docx::Replacement {
            range: at..at + name.len(),
            with: "[PERSONNE_1]",
        })
        .chain(
            plain
                .text
                .match_indices("Durand")
                .map(|(at, name)| anonym_docx::Replacement {
                    range: at..at + name.len(),
                    with: "<Autre>",
                }),
        )
        .collect();
    let rendered = anonym_docx::render(&document, &replacements).unwrap();
    assert_eq!(rendered.text, plain.text);
    assert_eq!(
        rendered.markdown,
        "# Document pseudonymisé\n\n\
- Article 1 Objet\n\
\x20\x20- 1.1. Mme Zélie `[PERSONNE_1]`\n\n\
<table>\n\
<tr><td rowspan=\"1\" colspan=\"2\">[PERSONNE_1]</td><td rowspan=\"1\" colspan=\"1\">Montant</td></tr>\n\
<tr><td rowspan=\"2\" colspan=\"1\">Lot</td><td rowspan=\"1\" colspan=\"1\"></td><td rowspan=\"1\" colspan=\"1\">1 234,56 €</td></tr>\n\
<tr><td rowspan=\"1\" colspan=\"1\"><table> <tr><td rowspan=\"1\" colspan=\"1\">&lt;Autre&gt;</td><td rowspan=\"1\" colspan=\"1\"></td></tr> </table></td><td rowspan=\"1\" colspan=\"1\">-78,00 €</td></tr>\n\
<tr><td colspan=\"2\"></td><td rowspan=\"1\" colspan=\"1\">total</td></tr>\n\
</table>\n\n"
    );
    for (replacement, place) in replacements.iter().zip(&rendered.replacements) {
        let written = &rendered.markdown[place.clone()];
        let expected = replacement.with.replace('<', "&lt;").replace('>', "&gt;");
        // Code in a paragraph, entities in a table.
        assert!(
            written == replacement.with || written == expected,
            "{written}"
        );
    }
    for passage in &rendered.passages {
        assert!(rendered.markdown.get(passage.markdown.clone()).is_some());
    }

    let across = plain.text.find("Montant").unwrap();
    for bad in [across - 4..across + 3, 3..3, 0..100_000] {
        let replacement = anonym_docx::Replacement {
            range: bad,
            with: "x",
        };
        assert!(anonym_docx::render(&document, &[replacement]).is_err());
    }
}

#[test]
fn document_text_never_becomes_markup() {
    let hostile = [
        "# titre",
        "## titre ##",
        "- puce",
        "+ puce",
        "1. numéro",
        "12) numéro",
        "> citation",
        "===",
        "---",
        "~~~",
        "```",
        "<script>alert(1)</script>",
        "<http://a.example>",
        "[lien](http://a.example)",
        "![image](x.png)",
        "[ref]: http://a.example",
        "| a | b |",
        "**gras** _it_",
        "&amp; &#60;",
        "www.example.invalid/x",
        "jean.durand@example.invalid",
        "voir https://example.invalid ici",
        "a\\",
        "[^1]",
    ];
    let body: String = hostile
        .iter()
        .map(|t| {
            p(&t.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;"))
        })
        .collect();
    let document = docx(body).ok();
    let rendered = anonym_docx::render(&document, &[]).unwrap();
    let lines: Vec<&str> = rendered
        .markdown
        .split("\n\n")
        .skip(1)
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(
        lines,
        [
            r"\# titre",
            r"\#\# titre \#\#",
            r"\- puce",
            r"\+ puce",
            r"1\. numéro",
            r"12\) numéro",
            "&gt; citation",
            r"\===",
            r"\---",
            r"\~\~\~",
            r"\`\`\`",
            "&lt;script&gt;alert(1)&lt;/script&gt;",
            "`<http://a.example>`",
            "`[lien](http://a.example)`",
            r"!\[image\](x.png)",
            r"\[ref\]: `http://a.example`",
            r"\| a \| b \|",
            r"\*\*gras\*\* \_it\_",
            "&amp;amp; &amp;\\#60;",
            "`www.example.invalid/x`",
            "`jean.durand@example.invalid`",
            "voir `https://example.invalid` ici",
            r"a\\",
            r"\[^1\]",
        ]
    );
}

#[test]
fn a_restriction_without_encryption_is_read_and_warned() {
    for settings in [
        r#"<w:documentProtection w:edit="readOnly" w:enforcement="1"/>"#,
        r#"<w:writeProtection w:hash="x"/>"#,
    ] {
        let document = docx(p("texte"))
            .word("s", "settings", "settings", settings)
            .ok();
        assert_eq!(all_text(&document), "texte");
        assert_eq!(warned(&document, W::EditingProtection), (1, 0));
    }
}

#[test]
fn symbols_are_not_turned_into_letters_and_checkboxes_stay() {
    let sym =
        |font: &str, code: &str| format!(r#"<w:r><w:sym w:font="{font}" w:char="{code}"/></w:r>"#);
    let body = format!(
        "<w:p>{}{}{}{}</w:p>",
        sym("Symbol", "00DA"),
        sym("Wingdings", "F0FE"),
        sym("Arial", "0041"),
        r("\u{f028}"),
    );
    let document = docx(body).ok();
    assert_eq!(all_text(&document), "\u{fffd}\u{fffd}A\u{f028}");
    assert_eq!(warned(&document, W::Symbol).0, 3);

    let numbering = abstract_list(0, &[(0, "bullet", "☒", "")])
        + &num(1, 0, "")
        + &abstract_list(1, &[(0, "bullet", "•", "")])
        + &num(2, 1, "");
    let document = numbered(item(1, 0, "coché") + &item(2, 0, "puce"), &numbering);
    assert_eq!(labelled(&document.blocks), ["☒ coché", "- puce"]);
}

/// Every passage read back from the Markdown is the source passage with its replacements, and a
/// replacement outside a table keeps its bytes unless it holds a line break.
#[test]
fn random_replacements_survive_escaping() {
    use anonym_docx::{Context, Replacement, Table, passage_text, render};

    const PIECES: &[&str] = &[
        "a",
        "é",
        " ",
        "  ",
        "\t",
        "\n",
        "\r",
        ".",
        ")",
        "1",
        "24. ",
        "- ",
        "+",
        "=",
        ":",
        "#",
        "##",
        "&",
        "&amp;",
        "<",
        ">",
        "<br>",
        "<sup>[1]</sup>",
        "\"",
        "'",
        "\\",
        "`",
        "``",
        "```",
        "*",
        "_",
        "[",
        "]",
        "(",
        "!",
        "|",
        "~",
        "$",
        "@",
        "www.",
        "http://",
        "x.fr",
        "&#32;",
        "\u{a0}",
        "\u{200b}",
    ];
    // Identifiers, a two-line address, references.
    const FORMS: &[&str] = &[
        "ref_ab_12",
        "24. rue des Lilas",
        "24 rue des Lilas\n75000 Paris",
        "Dupont & Fils",
        "dossier #12",
        "R&D #4 ~ 100 $",
        "[PERSONNE_1]",
        "DONNEE-PROTEGEE-7F3A",
        "RG 23/01234",
        "jean.dupont@example.invalid",
        "- tiret",
        " bords ",
        "`code`",
        "a\\_b",
    ];
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut exact = 0;
    for round in 0..20_000 {
        let text = |random: &mut dyn FnMut(usize) -> usize| -> String {
            (0..1 + random(8))
                .map(|_| {
                    if random(5) == 0 {
                        FORMS[random(FORMS.len())]
                    } else {
                        PIECES[random(PIECES.len())]
                    }
                })
                .collect()
        };
        let blocks: Vec<Block> = (0..1 + random(4))
            .map(|_| {
                let written = text(&mut random);
                let notes = written
                    .char_indices()
                    .map(|(at, _)| at)
                    .chain([written.len()])
                    .filter(|_| random(12) == 0)
                    .map(|at| anonym_docx::NoteRef {
                        at,
                        kind: NoteKind::Foot,
                        number: 1,
                    })
                    .collect();
                let content = Paragraph {
                    label: (random(4) == 0).then(|| "1.".to_owned()),
                    text: written,
                    notes,
                };
                match random(4) {
                    0 => Block::Heading { level: 1, content },
                    1 => Block::ListItem {
                        level: 0,
                        ordered: false,
                        content,
                    },
                    2 => Block::Table(Table {
                        rows: vec![vec![Cell {
                            column: 0,
                            column_span: 1,
                            row_span: 1,
                            blocks: vec![Block::Paragraph(content)],
                        }]],
                    }),
                    _ => Block::Paragraph(content),
                }
            })
            .collect();
        let document = Document {
            blocks,
            warnings: Vec::new(),
        };
        let plain = render(&document, &[]).unwrap();

        let mut chosen = Vec::new();
        for passage in &plain.passages {
            let source = &plain.text[passage.text.clone()];
            let cuts: Vec<usize> = source
                .char_indices()
                .map(|(i, _)| i)
                .chain([source.len()])
                .collect();
            let mut from = 0;
            while from + 1 < cuts.len() {
                if random(3) == 0 {
                    let to = from + 1 + random((cuts.len() - from - 1).min(6));
                    let with = if random(2) == 0 {
                        FORMS[random(FORMS.len())].to_owned()
                    } else {
                        text(&mut random)
                    };
                    let range = passage.text.start + cuts[from]..passage.text.start + cuts[to];
                    chosen.push((range, with));
                    from = to;
                } else {
                    from += 1;
                }
            }
        }
        let replacements: Vec<Replacement> = chosen
            .iter()
            .map(|(range, with)| Replacement {
                range: range.clone(),
                with,
            })
            .collect();
        let rendered = render(&document, &replacements).unwrap();
        let fail = |what: &str| format!("round {round}: {what}\n{:?}", rendered.markdown);

        assert_eq!(rendered.text, plain.text);
        let mut next = 0;
        for passage in &rendered.passages {
            let mut wanted = String::new();
            let mut copied = passage.text.start;
            while let Some((range, with)) = chosen.get(next)
                && range.start < passage.text.end
            {
                wanted.push_str(&plain.text[copied..range.start]);
                wanted.push_str(with);
                copied = range.end;

                let place = &rendered.markdown[rendered.replacements[next].clone()];
                if passage.context == Context::Cell {
                    assert_eq!(
                        &passage_text(place, Context::Cell),
                        with,
                        "{}",
                        fail("cell")
                    );
                } else if !with.contains(['\n', '\r']) {
                    assert_eq!(place, with, "{}", fail("bytes"));
                    exact += 1;
                }
                next += 1;
            }
            wanted.push_str(&plain.text[copied..passage.text.end]);
            let written = &rendered.markdown[passage.markdown.clone()];
            // A list item with nothing to show is not written.
            if !written.is_empty() {
                assert_eq!(
                    passage_text(written, passage.context),
                    wanted,
                    "{}",
                    fail("text")
                );
            } else {
                assert_eq!(wanted, "", "{}", fail("empty"));
            }
        }
        assert_eq!(next, chosen.len());
    }
    assert!(exact > 10_000);
}

#[test]
fn leading_byte_order_marks_are_removed() {
    let body = format!("{}{}", p("\u{feff}\u{feff}Titre"), p("a\u{feff}b"));
    let document = docx(body).read().unwrap();
    assert_eq!(
        anonym_docx::render(&document, &[]).unwrap().text,
        "Titre\n\na\u{feff}b"
    );
}

/// Word writes one space between the mark of a note and its text.
#[test]
fn the_space_after_the_mark_of_a_note_is_removed() {
    let mark = "<w:r><w:footnoteRef/></w:r>";
    let notes = [
        format!("<w:p>{mark}{}</w:p>", r(" Une.")),
        format!("<w:p>{mark}{}{}</w:p>", r(" "), r("Deux.")),
        format!(
            "<w:p>{mark}{}</w:p><w:p>{}</w:p>",
            r("  Trois."),
            r(" Quatre.")
        ),
        format!("<w:p>{mark}<w:r><w:tab/></w:r>{}</w:p>", r(" Cinq.")),
        format!("<w:p>{}</w:p>", r(" Six.")),
    ];
    let body: String = (1..=notes.len())
        .map(|i| {
            format!(
                r#"<w:p>{}<w:r><w:footnoteReference w:id="{i}"/></w:r></w:p>"#,
                r(" a")
            )
        })
        .collect();
    let footnotes: String = notes
        .iter()
        .enumerate()
        .map(|(i, p)| format!(r#"<w:footnote w:id="{}">{p}</w:footnote>"#, i + 1))
        .collect();
    let document = docx(body)
        .word("rId7", "footnotes", "footnotes", &footnotes)
        .ok();
    let text = anonym_docx::render(&document, &[]).unwrap().text;
    let notes: Vec<&str> = text.split("\n\n").skip(notes.len()).collect();
    assert_eq!(
        notes,
        ["Une.", "Deux.", " Trois.", " Quatre.", "\t Cinq.", " Six."]
    );
}
