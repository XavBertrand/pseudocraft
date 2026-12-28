//! The real names put back into a Word document, with the current dictionary of
//! a dossier. Nothing of it is kept: no record, no copy, no temporary file but
//! the one of the atomic write, beside the destination.

use super::*;
use anonym_docx::{Doubt, Leftover, Untreated};
use std::{collections::BTreeMap, path::Path};

/// What restoring a document does, or did.
#[derive(Debug, Eq, PartialEq)]
pub struct WordRestoreReport {
    /// Each real value put back, with how many times.
    pub values: Vec<(String, u32)>,
    /// What only the user may apply, by its number, with the value chosen.
    pub doubts: Vec<Doubt>,
    pub untreated: Vec<(Untreated, u32)>,
    /// Replacements still written, listed in no doubt.
    pub remaining: Vec<Leftover>,
    /// Changes left out because two views of a tracked paragraph disagree.
    pub conflicts: u32,
}

/// A document which was read for one dossier at one revision.
#[cfg_attr(not(any(windows, all(test, target_os = "linux"))), allow(dead_code))]
pub struct WordRestoreDraft {
    case_id: String,
    revision: String,
    path: PathBuf,
    sha256: [u8; 32],
    pub report: WordRestoreReport,
}

impl WordRestoreDraft {
    /// The document which was read.
    pub fn source(&self) -> &Path {
        &self.path
    }
}

#[cfg(not(any(windows, all(test, target_os = "linux"))))]
impl Store {
    pub fn inspect_word_restore(
        &self,
        _: &str,
        _: &str,
        _: &Path,
    ) -> Result<WordRestoreDraft, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn write_word_restore(
        &self,
        _: &WordRestoreDraft,
        _: &str,
        _: &Path,
        _: &BTreeMap<usize, usize>,
        _: bool,
    ) -> Result<WordRestoreReport, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }

    pub fn holds_pseudonyms(&self, _: &str, _: &Path) -> Result<bool, ExportError> {
        Err(StoreError::ProtectionUnavailable.into())
    }
}

#[cfg(any(windows, all(test, target_os = "linux")))]
mod native {
    use super::*;
    use anonym_core::txt::Category;
    use anonym_docx::{RestoreError, Search};
    use std::{
        collections::BTreeSet,
        sync::{Arc, Mutex},
    };

    /// The kind and dictionary value of everything surely found.
    type Found = Arc<Mutex<BTreeSet<(Category, String)>>>;

    impl Store {
        /// Reads a document and says what restoring it would do. Writes nothing.
        pub fn inspect_word_restore(
            &self,
            case_id: &str,
            expected: &str,
            path: &Path,
        ) -> Result<WordRestoreDraft, ExportError> {
            let (source, bytes) = files::read_docx_source(path)?;
            let sha256 = Sha256::digest(&bytes).into();
            let (_, report) =
                self.restored(case_id, expected, bytes, BTreeMap::new(), &Found::default())?;
            Ok(WordRestoreDraft {
                case_id: case_id.into(),
                revision: expected.into(),
                path: source.path,
                sha256,
                report,
            })
        }

        /// Writes the restored document, with the doubts the user accepted.
        /// The dossier and its revision must be those of the reading, and the
        /// file unchanged. A destination which exists is replaced only when
        /// `replace` says the user agreed, and never the document itself.
        pub fn write_word_restore(
            &self,
            draft: &WordRestoreDraft,
            expected: &str,
            destination: &Path,
            accepted: &BTreeMap<usize, usize>,
            replace: bool,
        ) -> Result<WordRestoreReport, ExportError> {
            if draft.revision != expected {
                return Err(StoreError::Conflict.into());
            }
            let (source, bytes) = files::read_docx_source(&draft.path)?;
            if <[u8; 32]>::from(Sha256::digest(&bytes)) != draft.sha256 {
                return Err(ExportError::SourceChanged);
            }
            let destination = files::inspect_destination_with_extension(
                destination,
                std::iter::once(&source),
                "docx",
            )?;
            if destination.exists() && !replace {
                return Err(ExportError::DestinationOccupied);
            }
            let (bytes, report) = self.restored(
                &draft.case_id,
                expected,
                bytes,
                accepted.clone(),
                &Found::default(),
            )?;
            files::publish(destination, std::iter::once(&source), &bytes)?;
            Ok(report)
        }

        /// Whether a document holds replacements of this dossier, so that an
        /// import may ask what to do with it. Only a sure finding counts, and
        /// a date alone does not: an ordinary document may hold the same one.
        pub fn holds_pseudonyms(&self, case_id: &str, path: &Path) -> Result<bool, ExportError> {
            let (_, bytes) = files::read_docx_source(path)?;
            let head = self.case(case_id)?.active_revision;
            let found = Found::default();
            let (_, report) = self.restored(case_id, &head, bytes, BTreeMap::new(), &found)?;
            let found = found
                .lock()
                .map_err(|_| ExportError::File(files::Error::Integrity))?;
            Ok(!report.values.is_empty()
                && (found.iter().any(|(kind, _)| *kind != Category::Date) || found.len() > 1))
        }

        fn restored(
            &self,
            case_id: &str,
            expected: &str,
            bytes: Vec<u8>,
            accepted: BTreeMap<usize, usize>,
            found: &Found,
        ) -> Result<(Zeroizing<Vec<u8>>, WordRestoreReport), ExportError> {
            let dictionary = self.active_txt_revision(case_id, expected)?.dictionary;
            // Only a Word copy writes Markdown which an answer may rewrite.
            let mut markdown = false;
            for id in self.list_exports(case_id)? {
                markdown |= self.export_record(&id).is_ok_and(|record| {
                    record.case_id == case_id
                        && record.state == ExportState::Published
                        && record.document.format == "docx"
                });
            }
            let bytes = Zeroizing::new(bytes);
            let sure = Arc::clone(found);
            let restored = crate::word::bounded(crate::word::DEADLINE, move || {
                let search = dictionary.restore_search(markdown);
                let find = |text: &str| {
                    let found = search.find(text);
                    if let Ok(mut sure) = sure.lock() {
                        sure.extend(found.places.iter().map(|p| (p.category, p.source.clone())));
                    }
                    let place = |p: anonym_core::txt::RestorePlace| anonym_docx::Place {
                        range: p.range,
                        original: p.original,
                        others: p.others,
                        links: p.links,
                    };
                    Search {
                        places: found.places.into_iter().map(place).collect(),
                        removed: found.removed,
                        doubtful: found.doubtful.into_iter().map(place).collect(),
                    }
                };
                Ok(anonym_docx::restore(
                    &bytes,
                    &find,
                    &search.marks(),
                    &accepted,
                ))
            })
            .map_err(ExportError::Word)?
            .map_err(|error| match error {
                RestoreError::Document(error) => ExportError::Word(error),
                RestoreError::Check => ExportError::File(files::Error::Integrity),
            })?;
            Ok((
                Zeroizing::new(restored.bytes),
                WordRestoreReport {
                    values: restored.values,
                    doubts: restored.doubts,
                    untreated: restored.untreated,
                    remaining: restored.remaining,
                    conflicts: restored.conflicts,
                },
            ))
        }
    }
}
