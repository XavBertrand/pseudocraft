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
    // "Article 1" is computed by Word and is not in the blocks.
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
    let protected = |settings: &str| {
        docx(body.clone())
            .word("s", "settings", "settings", settings)
            .read()
    };
    assert_eq!(
        protected(r#"<w:documentProtection w:edit="readOnly" w:enforcement="1"/>"#),
        Err(DocxError::Protected)
    );
    assert_eq!(
        protected(r#"<w:writeProtection w:hash="x"/>"#),
        Err(DocxError::Protected)
    );
    assert!(protected(r#"<w:writeProtection w:recommended="1"/>"#).is_ok());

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
    let huge = docx(p(&"A".repeat(9 << 20)));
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
