//! The ZIP container and its XML parts, all bounded.

use std::collections::{BTreeMap, BTreeSet};

use craft_xml::{Canonical, Doctype, El, Limits, Node, Options};
use craft_zip::{Archive, Limits as ZipLimits};

use crate::{
    DocxError, MAX_ENTRIES, MAX_EXPANDED_BYTES, MAX_FILE_BYTES, MAX_PART_BYTES, MAX_XML_ATTRIBUTES,
    MAX_XML_DEPTH, MAX_XML_NODES,
};

/// Prefixes by namespace, so that a document cannot choose what `w:t` means.
const NAMESPACES: &[(&str, &str)] = &[
    (
        "w",
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    ),
    ("w", "http://purl.oclc.org/ooxml/wordprocessingml/main"),
    (
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    ),
    (
        "r",
        "http://purl.oclc.org/ooxml/officeDocument/relationships",
    ),
    (
        "wp",
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    ),
    (
        "wp",
        "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing",
    ),
    ("a", "http://schemas.openxmlformats.org/drawingml/2006/main"),
    ("a", "http://purl.oclc.org/ooxml/drawingml/main"),
    (
        "pic",
        "http://schemas.openxmlformats.org/drawingml/2006/picture",
    ),
    ("pic", "http://purl.oclc.org/ooxml/drawingml/picture"),
    (
        "c",
        "http://schemas.openxmlformats.org/drawingml/2006/chart",
    ),
    (
        "dgm",
        "http://schemas.openxmlformats.org/drawingml/2006/diagram",
    ),
    (
        "m",
        "http://schemas.openxmlformats.org/officeDocument/2006/math",
    ),
    ("m", "http://purl.oclc.org/ooxml/officeDocument/math"),
    (
        "mc",
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
    ),
    (
        "wp14",
        "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
    ),
    ("v", "urn:schemas-microsoft-com:vml"),
    ("o", "urn:schemas-microsoft-com:office:office"),
    (
        "",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    ),
    (
        "",
        "http://schemas.openxmlformats.org/package/2006/content-types",
    ),
];

pub(crate) const CANONICAL: Canonical<'static> = Canonical::new(NAMESPACES);

pub(crate) struct Relationship {
    /// Last segment of the relationship type.
    pub kind: String,
    /// Part name for an internal target.
    pub target: String,
    pub external: bool,
    pub id: String,
}

pub(crate) struct Package {
    /// XML parts by name.
    pub xml: BTreeMap<String, El>,
    /// Other parts, never inflated.
    pub binary: Vec<String>,
    content_types: BTreeMap<String, String>,
    defaults: BTreeMap<String, String>,
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map_or_else(String::new, |(_, e)| e.to_ascii_lowercase())
}

impl Package {
    pub fn content_type(&self, name: &str) -> &str {
        self.content_types
            .get(name)
            .or_else(|| self.defaults.get(&extension(name)))
            .map_or("", String::as_str)
    }

    /// Relationships of `part`, or of the package for `""`.
    pub fn relationships(&self, part: &str) -> Result<Vec<Relationship>, DocxError> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let path = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let Some(root) = self.xml.get(&path) else {
            return Ok(Vec::new());
        };
        let mut ids = BTreeSet::new();
        root.elements()
            .map(|el| {
                let id = el.attr("Id").ok_or(DocxError::Malformed)?.to_owned();
                if !ids.insert(id.clone()) {
                    return Err(DocxError::Malformed);
                }
                let target = el.attr("Target").ok_or(DocxError::Malformed)?;
                let external = el.attr("TargetMode") == Some("External");
                let kind = el.attr("Type").unwrap_or_default();
                Ok(Relationship {
                    kind: kind.rsplit('/').next().unwrap_or_default().to_owned(),
                    target: if external {
                        String::new()
                    } else {
                        resolve(dir, target)?
                    },
                    external,
                    id,
                })
            })
            .collect()
    }
}

fn resolve(dir: &str, target: &str) -> Result<String, DocxError> {
    let mut segments: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => dir.split('/').filter(|s| !s.is_empty()).collect(),
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop().ok_or(DocxError::Malformed)?;
            }
            s => segments.push(s),
        }
    }
    Ok(segments.join("/"))
}

fn zip_error(e: craft_zip::Error) -> DocxError {
    if e.is_limit() {
        DocxError::TooLarge
    } else {
        DocxError::Damaged
    }
}

/// What the parts not yet read may still hold.
struct Budget {
    nodes: usize,
    attributes: usize,
}

fn parse(bytes: &[u8], budget: &mut Budget) -> Result<El, DocxError> {
    let limits = Limits {
        max_input: MAX_PART_BYTES as usize,
        max_depth: MAX_XML_DEPTH,
        max_nodes: budget.nodes,
        max_attrs_total: budget.attributes,
        ..Limits::DEFAULT
    };
    let mut options = Options::canonical(&CANONICAL).with_limits(limits).strict();
    options.doctype = Doctype::Reject;
    let root = options.parse(bytes).map_err(|e| {
        if e.is_limit() {
            DocxError::TooLarge
        } else {
            DocxError::Malformed
        }
    })?;
    budget.nodes = budget.nodes.saturating_sub(root.node_count());
    let attributes: usize =
        root.attrs.len() + root.descendants().map(|e| e.attrs.len()).sum::<usize>();
    budget.attributes = budget.attributes.saturating_sub(attributes);
    Ok(root)
}

pub(crate) fn open(bytes: &[u8]) -> Result<Package, DocxError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(DocxError::TooLarge);
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        // An encrypted OOXML file is an OLE file holding an `EncryptedPackage` stream.
        let marker: Vec<u8> = "EncryptedPackage"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        return Err(if bytes.windows(marker.len()).any(|w| w == marker) {
            DocxError::Encrypted
        } else {
            DocxError::LegacyFormat
        });
    }
    if !bytes.starts_with(b"PK") {
        return Err(DocxError::NotDocx);
    }
    let mut archive = Archive::open(
        bytes,
        ZipLimits {
            max_entries: MAX_ENTRIES,
            max_total_bytes: MAX_EXPANDED_BYTES,
        },
    )
    .map_err(zip_error)?;
    if archive.has_duplicate_names() || archive.has_overlapping_files().map_err(zip_error)? {
        return Err(DocxError::Damaged);
    }

    let mut entries = Vec::new();
    let mut folded = BTreeSet::new();
    let mut declared = 0u64;
    let mut index = 0;
    while let Some(name) = archive.entry_name(index).map_err(zip_error)? {
        let (size, _) = archive
            .entry_sizes(index)
            .map_err(zip_error)?
            .ok_or(DocxError::Damaged)?;
        declared = declared.saturating_add(size);
        if declared > MAX_EXPANDED_BYTES {
            return Err(DocxError::TooLarge);
        }
        if name.starts_with('/') || name.contains('\\') || name.split('/').any(|s| s == "..") {
            return Err(DocxError::Damaged);
        }
        // Part names are case-insensitive: two spellings would be one ambiguous part.
        if !folded.insert(name.to_ascii_lowercase()) {
            return Err(DocxError::Damaged);
        }
        if !name.ends_with('/') {
            entries.push((index, name));
        } else if size != 0 {
            return Err(DocxError::Damaged);
        }
        index += 1;
    }

    let mut package = Package {
        xml: BTreeMap::new(),
        binary: Vec::new(),
        content_types: BTreeMap::new(),
        defaults: BTreeMap::new(),
    };
    let types_index = entries
        .iter()
        .find(|(_, n)| n == "[Content_Types].xml")
        .map(|(i, _)| *i)
        .ok_or(DocxError::NotDocx)?;
    let types = archive
        .read_index(types_index, MAX_PART_BYTES)
        .map_err(zip_error)?
        .ok_or(DocxError::Damaged)?;
    let mut budget = Budget {
        nodes: MAX_XML_NODES,
        attributes: MAX_XML_ATTRIBUTES,
    };
    let types = parse(&types, &mut budget)?;
    for el in types.elements() {
        let content_type = el.attr("ContentType").unwrap_or_default().to_owned();
        if content_type.contains("macroEnabled") || content_type.contains("vbaProject") {
            return Err(DocxError::Macros);
        }
        match (el.name.as_str(), el.attr("PartName"), el.attr("Extension")) {
            ("Override", Some(part), _) => {
                package
                    .content_types
                    .insert(part.trim_start_matches('/').to_owned(), content_type);
            }
            ("Default", _, Some(ext)) => {
                package
                    .defaults
                    .insert(ext.to_ascii_lowercase(), content_type);
            }
            _ => {}
        }
    }

    package.xml.insert("[Content_Types].xml".to_owned(), types);
    for (index, name) in entries {
        if name == "[Content_Types].xml" {
            continue;
        }
        if name.to_ascii_lowercase().ends_with("vbaproject.bin") {
            return Err(DocxError::Macros);
        }
        let content_type = package.content_type(&name);
        let is_xml = content_type.ends_with("xml") && !content_type.starts_with("image/")
            || matches!(extension(&name).as_str(), "xml" | "rels" | "vml");
        if !is_xml {
            package.binary.push(name);
            continue;
        }
        let data = archive
            .read_index(index, MAX_PART_BYTES)
            .map_err(zip_error)?
            .ok_or(DocxError::Damaged)?;
        let root = parse(&data, &mut budget)?;
        package.xml.insert(name, root);
    }
    Ok(package)
}

/// Non-blank characters of one text node.
pub(crate) fn characters(text: &str) -> u64 {
    text.chars().filter(|c| !c.is_whitespace()).count() as u64
}

/// Every non-blank text node under `el`.
pub(crate) fn text_nodes(el: &El) -> Vec<&Node> {
    let mut found = Vec::new();
    let mut open = vec![el];
    while let Some(el) = open.pop() {
        for node in &el.children {
            match node {
                Node::El(child) => open.push(child),
                Node::Text(t) | Node::CData(t) if characters(t) > 0 => found.push(node),
                _ => {}
            }
        }
    }
    found
}
