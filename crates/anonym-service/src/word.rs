//! Word intake: the bounded reader of `anonym-docx`, run off the calling thread
//! with a deadline. Its plain text then follows the text route. No refusal
//! carries document content.

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;

use anonym_docx::{DocxError, WarningKind};
use std::{ops::Range, sync::mpsc, time::Duration};
use zeroize::Zeroizing;

/// Far above what the reader limits allow; it only ends a stalled read.
pub(crate) const DEADLINE: Duration = Duration::from_secs(30);

/// Something the reader left out which the user may have seen in the document.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WordWarning {
    pub kind: &'static str,
    pub occurrences: u32,
}

/// What a Word review knows besides its text.
#[derive(Debug, Default)]
pub(crate) struct Layout {
    /// The paragraphs and labels of the text. No replacement may cross two.
    pub passages: Vec<Range<usize>>,
    pub warnings: Vec<WordWarning>,
}

pub(crate) struct Read {
    /// Only the durable export renders it again.
    #[cfg_attr(not(any(windows, all(test, target_os = "linux"))), allow(dead_code))]
    pub document: anonym_docx::Document,
    pub text: Zeroizing<Vec<u8>>,
    pub layout: Layout,
}

pub(crate) fn read(bytes: Vec<u8>) -> Result<Read, DocxError> {
    let bytes = Zeroizing::new(bytes);
    bounded(DEADLINE, move || parse(&bytes))
}

/// A panic or a missed deadline is a refusal. A stalled thread is left behind,
/// still held by the limits of the reader.
pub(crate) fn bounded<T: Send + 'static>(
    deadline: Duration,
    work: impl FnOnce() -> Result<T, DocxError> + Send + 'static,
) -> Result<T, DocxError> {
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("word-reader".into())
        .spawn(move || {
            let _ = send.send(work());
        })
        .map_err(|_| DocxError::TooLarge)?;
    match receive.recv_timeout(deadline) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(DocxError::Damaged),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(DocxError::TooLarge),
    }
}

fn parse(bytes: &[u8]) -> Result<Read, DocxError> {
    let document = anonym_docx::read(bytes)?;
    let rendered = anonym_docx::render(&document, &[]).map_err(|_| DocxError::Unsupported)?;
    if rendered.text.len() > crate::files::MAX_INPUT {
        return Err(DocxError::TooLarge);
    }
    // The text route strips a leading byte order mark: positions would move.
    if rendered.text.starts_with('\u{feff}') {
        return Err(DocxError::Unsupported);
    }
    let layout = Layout {
        passages: rendered.passages.into_iter().map(|p| p.text).collect(),
        warnings: document
            .warnings
            .iter()
            .filter(|warning| warning.kind.concerns_reader())
            .map(|warning| WordWarning {
                kind: code(warning.kind),
                occurrences: warning.occurrences,
            })
            .collect(),
    };
    Ok(Read {
        document,
        text: Zeroizing::new(rendered.text.into_bytes()),
        layout,
    })
}

fn code(kind: WarningKind) -> &'static str {
    use WarningKind as W;
    match kind {
        W::DeletedText => "deleted_text",
        W::HiddenText => "hidden_text",
        W::Comment => "comment",
        W::Image => "image",
        W::AlternativeText => "alternative_text",
        W::ListNumbering => "list_numbering",
        W::Symbol => "symbol",
        W::Equation => "equation",
        W::Ruby => "ruby",
        W::Chart => "chart",
        W::SmartArt => "smart_art",
        W::WordArt => "word_art",
        W::DrawingText => "drawing_text",
        W::EmbeddedObject => "embedded_object",
        // Only the kinds which concern the reader are listed one by one.
        _ => "unrecognized_content",
    }
}
