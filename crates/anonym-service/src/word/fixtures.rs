//! Invented DOCX files assembled by the tests.
use craft_zip::{Compression, Writer};

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

pub(crate) fn paragraph(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

pub(crate) fn docx(body: &str) -> Vec<u8> {
    package(body, &[])
}

/// `extra` parts are (name, content type, relationship type, content). With no
/// content type the name is the target of an external relationship.
pub(crate) fn package(body: &str, extra: &[(&str, &str, &str, &str)]) -> Vec<u8> {
    const PKG: &str = "http://schemas.openxmlformats.org/package/2006";
    let mut types = format!(
        r#"<Types xmlns="{PKG}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{MAIN}"/>"#
    );
    let mut relations = format!(r#"<Relationships xmlns="{PKG}/relationships">"#);
    for (i, (name, content_type, kind, _)) in extra.iter().enumerate() {
        let mode = if content_type.is_empty() {
            r#" TargetMode="External""#
        } else {
            types.push_str(&format!(
                r#"<Override PartName="/word/{name}" ContentType="{content_type}"/>"#
            ));
            ""
        };
        relations.push_str(&format!(
            r#"<Relationship Id="x{i}" Type="{R_NS}/{kind}" Target="{name}"{mode}/>"#
        ));
    }
    types.push_str("</Types>");
    relations.push_str("</Relationships>");
    let root = format!(
        r#"<Relationships xmlns="{PKG}/relationships"><Relationship Id="rId1" Type="{R_NS}/officeDocument" Target="word/document.xml"/></Relationships>"#
    );
    let document = format!(
        r#"<w:document xmlns:w="{W_NS}" xmlns:r="{R_NS}"><w:body>{body}</w:body></w:document>"#
    );
    let mut writer = Writer::new();
    let mut add = |name: &str, content: &str| {
        writer
            .add(name, content.as_bytes(), Compression::Deflated)
            .unwrap();
    };
    add("[Content_Types].xml", &types);
    add("_rels/.rels", &root);
    add("word/_rels/document.xml.rels", &relations);
    add("word/document.xml", &document);
    for (name, content_type, _, content) in extra {
        if !content_type.is_empty() {
            add(&format!("word/{name}"), content);
        }
    }
    writer.finish().unwrap()
}
