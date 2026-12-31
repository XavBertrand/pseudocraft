//! What only a Word review and its Markdown copy need.
use super::*;
#[cfg(any(windows, all(test, target_os = "linux")))]
use crate::{files, word};

impl TxtDraft {
    /// Reads the source again: the same file, the same bytes and the very text
    /// which was reviewed, or nothing.
    #[cfg(any(windows, all(test, target_os = "linux")))]
    pub(super) fn reread_word(&self) -> Result<word::Read, ExportError> {
        let (source, bytes) =
            files::read_docx_source(&self.source.path).map_err(|_| ExportError::SourceChanged)?;
        verify_snapshot(&self.source, self.digest, (source, bytes.clone()))?;
        let read = word::read(bytes).map_err(|_| ExportError::ReimportRequired)?;
        if *read.text != **self.input {
            return Err(ExportError::ReimportRequired);
        }
        Ok(read)
    }

    /// In a Word document, each of these ranges must stay within one paragraph
    /// or label. Returns the first one which does not. A draft whose source
    /// could not be read back has no passage, and every range is refused.
    pub(super) fn across_passages(
        &self,
        spans: impl IntoIterator<Item = ByteSpan>,
    ) -> Option<ByteSpan> {
        #[cfg(feature = "audio")]
        if self.is_audio() {
            // Sealed with the review, so they hold for a correction too.
            let passages = self.report.passages();
            return spans.into_iter().find(|span| {
                let after = passages.partition_point(|p| p.end < span.end);
                passages
                    .get(after)
                    .is_none_or(|p| span.start < p.start || p.end < span.end)
            });
        }
        let word = self.word.as_ref()?;
        spans.into_iter().find(|span| {
            // Passages are in text order.
            let after = word.passages.partition_point(|p| p.end < span.end);
            word.passages
                .get(after)
                .is_none_or(|p| span.start < p.start || p.end < span.end)
        })
    }
}
