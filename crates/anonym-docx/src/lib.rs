//! Bounded, fail-closed DOCX reader: bytes in, ordered text blocks and typed warnings out.
//!
//! Every non-blank XML text node of the package is either part of a block or counted in a
//! warning, exactly once. A read that cannot prove it fails with [`DocxError::Uncovered`].
//! No file, network, database or UI access. See the crate README for the exact rules.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod markdown;
mod numbering;
mod package;
mod reader;
mod restore;
mod styles;

pub use markdown::{Context, Passage, RenderError, Rendered, Replacement, passage_text, render};
pub use restore::{Doubt, Leftover, Place, Restoration, RestoreError, Search, Untreated, restore};

/// Largest accepted file.
pub const MAX_FILE_BYTES: usize = 20 << 20;
/// Most entries in the archive.
pub const MAX_ENTRIES: u64 = 1_000;
/// Largest XML part, once inflated.
pub const MAX_PART_BYTES: u64 = 16 << 20;
/// Most bytes all entries may declare together, media included.
pub const MAX_EXPANDED_BYTES: u64 = 64 << 20;
/// Deepest XML nesting.
pub const MAX_XML_DEPTH: usize = 100;
/// Most XML nodes over all parts.
pub const MAX_XML_NODES: usize = 1_000_000;
/// Most XML attributes over all parts.
pub const MAX_XML_ATTRIBUTES: usize = 1_000_000;
/// Deepest table inside table.
pub const MAX_TABLE_DEPTH: usize = 8;
/// Most paragraphs, rows and cells together.
pub const MAX_BLOCKS: usize = 50_000;
/// Most bytes of text returned: the limit of the TXT workflow.
pub const MAX_TEXT_BYTES: usize = 1 << 20;

#[derive(Debug, PartialEq, Eq)]
pub struct Document {
    /// Headers, then body, then notes in reference order, then footers.
    pub blocks: Vec<Block>,
    /// Sorted by kind, at most one per kind.
    pub warnings: Vec<Warning>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        content: Paragraph,
    },
    Paragraph(Paragraph),
    ListItem {
        level: u8,
        ordered: bool,
        content: Paragraph,
    },
    Table(Table),
    /// Text boxes anchored in the preceding paragraph.
    TextBox(Vec<Block>),
    Note {
        kind: NoteKind,
        number: u32,
        blocks: Vec<Block>,
    },
    Header(Vec<Block>),
    Footer(Vec<Block>),
}

#[derive(Debug, PartialEq, Eq, Default)]
pub struct Paragraph {
    /// The list or heading number Word computes ("Article 3", "a)"), apart from the text.
    pub label: Option<String>,
    /// All formatting runs of the paragraph, joined.
    pub text: String,
    /// Note marks, kept out of `text` so that they never cut a name.
    pub notes: Vec<NoteRef>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct NoteRef {
    /// Byte offset in [`Paragraph::text`].
    pub at: usize,
    pub kind: NoteKind,
    pub number: u32,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, PartialOrd, Ord, Hash)]
pub enum NoteKind {
    Foot,
    End,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Table {
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cell {
    /// Zero-based grid column: merged and skipped columns do not shift the following ones.
    pub column: u32,
    pub column_span: u32,
    pub row_span: u32,
    pub blocks: Vec<Block>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Warning {
    pub kind: WarningKind,
    pub occurrences: u32,
    /// Non-blank characters of the file's text left out of the blocks for this reason.
    pub characters: u64,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, PartialOrd, Ord)]
pub enum WarningKind {
    DeletedText,
    HiddenText,
    Comment,
    Image,
    AlternativeText,
    FieldInstruction,
    FieldWithoutResult,
    ExternalLink,
    /// A number Word shows that is not computed here.
    ListNumbering,
    EditingProtection,
    Symbol,
    Equation,
    Ruby,
    Chart,
    SmartArt,
    WordArt,
    DrawingText,
    EmbeddedObject,
    MergedCellContent,
    AlternateContentDiffers,
    OrphanNote,
    UnusedHeaderFooter,
    Metadata,
    CustomXml,
    Glossary,
    UnrecognizedContent,
    UnreadPart,
}

impl WarningKind {
    /// Whether the user may be missing something they saw in the document. The other kinds
    /// concern metadata, field codes and parts Word does not display.
    pub fn concerns_reader(self) -> bool {
        matches!(
            self,
            Self::DeletedText
                | Self::HiddenText
                | Self::Comment
                | Self::Image
                | Self::AlternativeText
                | Self::ListNumbering
                | Self::Symbol
                | Self::Equation
                | Self::Ruby
                | Self::Chart
                | Self::SmartArt
                | Self::WordArt
                | Self::DrawingText
                | Self::EmbeddedObject
                | Self::UnrecognizedContent
        )
    }
}

/// Refusals carry no file content, part name or path.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum DocxError {
    NotDocx,
    /// Binary `.doc` and other OLE files.
    LegacyFormat,
    Encrypted,
    Macros,
    Damaged,
    TooLarge,
    /// Content stored outside the main text that Word would display (`altChunk`, sub-documents).
    ExternalContent,
    Unsupported,
    Malformed,
    /// Some text of the file could not be accounted for.
    Uncovered,
}

impl std::fmt::Display for DocxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotDocx => "ce fichier n'est pas un document Word DOCX",
            Self::LegacyFormat => "ancien format .doc non pris en charge",
            Self::Encrypted => "document chiffré ou protégé par mot de passe",
            Self::Macros => "document contenant des macros",
            Self::Damaged => "document abîmé",
            Self::TooLarge => "document trop volumineux",
            Self::ExternalContent => "document important du contenu externe non lu",
            Self::Unsupported => "structure Word non prise en charge",
            Self::Malformed => "structure du document invalide",
            Self::Uncovered => "une partie du texte n'a pas pu être vérifiée",
        })
    }
}

impl std::error::Error for DocxError {}

/// Reads a DOCX file.
pub fn read(bytes: &[u8]) -> Result<Document, DocxError> {
    reader::read(package::open(bytes)?)
}
