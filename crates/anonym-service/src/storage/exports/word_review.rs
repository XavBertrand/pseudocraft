//! What only a Word review and its Markdown copy need.
use super::*;

impl TxtDraft {
    /// In a Word document, each of these ranges must stay within one paragraph
    /// or label. Returns the first one which does not. A draft whose source
    /// could not be read back has no passage, and every range is refused.
    pub(super) fn across_passages(
        &self,
        spans: impl IntoIterator<Item = ByteSpan>,
    ) -> Option<ByteSpan> {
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
