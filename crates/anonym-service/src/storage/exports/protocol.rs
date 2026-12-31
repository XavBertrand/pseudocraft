use super::*;
use crate::pdf_output;
use anonym_core::DeanonymizeResult;
use std::collections::BTreeMap;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::Path,
};

mod platform;
use platform::{Directory, Stamp};

const PAYLOAD_VERSION: u32 = 1;
const ADAPTER_VERSION: u32 = 1;
/// Set on an export which replaced a file the user agreed to lose. It only
/// changes how an interrupted export is settled and how history reads it.
const REPLACED: &str = "replaced_existing";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    version: u32,
    document_id: String,
    revision_id: String,
    state: ExportState,
    pub(super) source: files::Identity,
    directory: Stamp,
    temporary: Option<Stamp>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DocumentPayload {
    version: u32,
    operation_id: String,
    revision_id: String,
    details: DocumentDetails,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    BeforeTransaction,
    InTransaction,
    Committed,
    Created,
    Writing,
    Written,
    Ready,
    BeforePublish,
    Published,
    BeforeSuccess,
    Recovering,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Txt,
    Pdf,
    Markdown,
}

impl Store {
    /// Apply a reviewed draft against the expected case head, and publish to a new local TXT.
    /// On error after the initial commit, use recovery and the case's export history.
    pub fn export_txt(
        &mut self,
        case_id: &str,
        expected: &str,
        draft: TxtDraft,
        destination: &Path,
    ) -> Result<ExportRecord, ExportError> {
        self.export_txt_at(case_id, expected, draft, destination, |_| {})
    }

    fn export_txt_at(
        &mut self,
        case_id: &str,
        expected: &str,
        draft: TxtDraft,
        destination: &Path,
        fault: impl Fn(Boundary),
    ) -> Result<ExportRecord, ExportError> {
        self.export_at(
            case_id,
            expected,
            draft,
            destination,
            OutputFormat::Txt,
            fault,
        )
    }

    /// Publish a fresh searchable PDF from the exact preview approved by the caller.
    pub fn export_pdf(
        &mut self,
        case_id: &str,
        expected: &str,
        draft: PdfDraft,
        destination: &Path,
    ) -> Result<ExportRecord, ExportError> {
        self.export_at(
            case_id,
            expected,
            draft.draft,
            destination,
            OutputFormat::Pdf,
            |_| {},
        )
    }

    /// Only an OCR review can use this desktop route. Exact approved text
    /// and the producing revision are still enforced by the existing journal.
    pub fn export_ocr_pdf(
        &mut self,
        case_id: &str,
        expected: &str,
        draft: TxtDraft,
        destination: &Path,
    ) -> Result<ExportRecord, ExportError> {
        if !draft.is_ocr() {
            return Err(TxtError::ReviewRequired.into());
        }
        self.export_at(
            case_id,
            expected,
            draft,
            destination,
            OutputFormat::Pdf,
            |_| {},
        )
    }

    /// Publish Markdown derived only from the exact approved projection of an
    /// OCR review, or of any PDF reviewed by name.
    pub fn export_ocr_markdown(
        &mut self,
        case_id: &str,
        expected: &str,
        draft: TxtDraft,
        destination: &Path,
    ) -> Result<ExportRecord, ExportError> {
        if !(draft.is_ocr()
            || draft.is_names() && (draft.is_pdf() || draft.is_word() || draft.is_audio()))
        {
            return Err(TxtError::ReviewRequired.into());
        }
        self.export_at(
            case_id,
            expected,
            draft,
            destination,
            OutputFormat::Markdown,
            |_| {},
        )
    }

    fn export_at(
        &mut self,
        case_id: &str,
        expected: &str,
        draft: TxtDraft,
        destination: &Path,
        format: OutputFormat,
        fault: impl Fn(Boundary),
    ) -> Result<ExportRecord, ExportError> {
        let dictionary = self.inspected_txt_dictionary(case_id, expected, &draft)?;
        // A typed message is copied, never written to a file.
        if draft.message {
            return Err(files::Error::UnsupportedFile.into());
        }
        // Never its plain text as a .txt: the Word copy has its own writer.
        if draft.is_word() && format != OutputFormat::Markdown {
            return Err(files::Error::UnsupportedFile.into());
        }
        // A transcript is reviewed by name, and copied as text or Markdown.
        if draft.is_audio() && (!draft.is_names() || format == OutputFormat::Pdf) {
            return Err(files::Error::UnsupportedFile.into());
        }
        if format != OutputFormat::Txt
            && (draft.pdf.is_none() && !draft.is_word() && !draft.is_audio()
                || draft.preview_digest.is_none())
        {
            return Err(TxtError::ReviewRequired.into());
        }
        // A PDF reviewed by name has one output for now, whoever asks.
        if draft.is_names() && draft.is_pdf() && format != OutputFormat::Markdown {
            return Err(files::Error::UnsupportedFile.into());
        }
        let (source, source_size) = draft.verify_source()?;
        let extension = match format {
            OutputFormat::Txt => "txt",
            OutputFormat::Pdf => "pdf",
            OutputFormat::Markdown => "md",
        };
        let destination = files::inspect_destination_with_extension(
            destination,
            std::iter::once(&source),
            extension,
        )?;
        let replacing = if destination.exists() {
            let confirmed = draft
                .replacing
                .as_deref()
                .ok_or(ExportError::DestinationOccupied)?;
            if *confirmed != destination {
                return Err(files::Error::DestinationChanged.into());
            }
            self.check_replaceable(&destination)?;
            Some(confirmed)
        } else {
            None
        };
        let (dictionary, output) = draft.rewrite_txt(dictionary)?;
        let preview_sha256 = Sha256::digest(&output.bytes).into();
        if draft
            .preview_digest
            .is_some_and(|digest| digest != preview_sha256)
        {
            return Err(TxtError::Integrity.into());
        }
        let approved_len = output
            .bytes
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(&output.bytes)
            .len();
        let needs_newer_review = output.needs_newer_review();
        let substitutions = draft
            .review_snapshot
            .as_ref()
            .map(|_| output.replacement_spans().to_vec());
        let mut markdown_snapshot = None;
        let bytes = match format {
            OutputFormat::Pdf => {
                verified_pdf_bytes(&output.bytes, &dictionary, output.substitution_count)?
            }
            OutputFormat::Markdown => {
                let approved =
                    std::str::from_utf8(&output.bytes).map_err(|_| TxtError::Integrity)?;
                if approved.len() > files::MAX_INPUT {
                    return Err(TxtError::InvalidEncoding.into());
                }
                let bytes = if draft.is_audio() {
                    transcript_markdown(approved)?
                } else if draft.is_word() {
                    let read = draft.reread_word()?;
                    let copy =
                        word_copy::markdown(&read.document, approved, output.replacement_spans())?
                            .into_bytes();
                    if copy.len() > files::MAX_INPUT {
                        return Err(ExportError::Word(anonym_docx::DocxError::TooLarge));
                    }
                    copy
                } else {
                    let copy = markdown::render(
                        draft.document_geometry(),
                        draft.text(),
                        approved,
                        output.replacement_spans(),
                    )
                    .into_bytes();
                    if copy.len() > files::MAX_INPUT {
                        return Err(TxtError::InvalidEncoding.into());
                    }
                    copy
                };
                markdown_snapshot = Some(MarkdownSnapshot {
                    version: markdown::VERSION,
                    transcript: approved.to_owned(),
                });
                bytes
            }
            OutputFormat::Txt => output.bytes,
        };
        let export_sha256 = Sha256::digest(&bytes).into();
        let mut statistics = std::collections::BTreeMap::from([(
            "substitutions".into(),
            output.substitution_count as u64,
        )]);
        if draft.is_names() {
            statistics.insert("names_review".into(), 1);
        }
        if replacing.is_some() {
            statistics.insert(REPLACED.into(), 1);
        }
        if draft.is_recording_lost() {
            statistics.insert(RECORDING_LOST.into(), 1);
        }
        #[cfg(feature = "audio")]
        if let Some(recorded) = &draft.audio {
            statistics.insert(AUDIO_MODELS.into(), recorded.models);
        }
        if let Some((reviewed, omitted)) = draft.pdf.as_ref().and_then(|pdf| pdf.ocr_pages) {
            statistics.insert("ocr_pages_reviewed".into(), reviewed as u64);
            statistics.insert("ocr_pages_omitted".into(), omitted as u64);
        }
        let document =
            DocumentDetails {
                format: if draft.is_audio() {
                    "audio"
                } else if draft.is_word() {
                    "docx"
                } else if draft.pdf.is_some() {
                    "pdf"
                } else {
                    "txt"
                }
                .into(),
                output_format: (format != OutputFormat::Txt).then(|| extension.into()),
                preview_sha256: (format != OutputFormat::Txt).then_some(preview_sha256),
                markdown_snapshot,
                source_name: file_name(&source.path)?,
                source_path: source.path.clone(),
                source_sha256: draft.digest,
                projection_sha256: draft.pdf.as_ref().map(|pdf| pdf.projection_sha256).or_else(
                    || {
                        (draft.is_word() || draft.is_audio())
                            .then(|| Sha256::digest(draft.input.as_slice()).into())
                    },
                ),
                source_size,
                destination_name: file_name(&destination.path)?,
                destination_path: destination.path,
                export_sha256,
                export_size: bytes.len() as u64,
                processed_at: now()?,
                adapter_version: ADAPTER_VERSION,
                engine_version: DICTIONARY_ENGINE_VERSION,
                detector: draft.report().detector().cloned(),
                statistics,
            };
        let _lock = export_lock(&self.export_lock)?;
        let directory = pin_destination(&document)?;
        // Held so that nothing changes it while the copy is written. A
        // correction without its recording has nothing to hold.
        let _source_guard = (!draft.is_recording_lost())
            .then(|| verified_source(&document, source.identity))
            .transpose()?;
        match replacing {
            Some(confirmed) => unchanged(confirmed)?,
            None => ensure_missing(&document.destination_path)?,
        }

        let operation_id = draft.operation_id;
        let document_id = random_id()?;
        let directory_stamp = directory.stamp().map_err(fs_error)?;
        fault(Boundary::BeforeTransaction);
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let revision_id =
            advance_dictionary(&tx, &*self.protector, case_id, expected, &dictionary)?;
        let mut intent = Intent {
            version: PAYLOAD_VERSION,
            document_id: document_id.clone(),
            revision_id: revision_id.clone(),
            state: ExportState::Pending,
            source: source.identity,
            directory: directory_stamp,
            temporary: None,
        };
        let payload = DocumentPayload {
            version: PAYLOAD_VERSION,
            operation_id: operation_id.clone(),
            revision_id: revision_id.clone(),
            details: document,
        };
        let metadata = seal(
            &*self.protector,
            "document",
            case_id,
            &document_id,
            &payload,
        )?;
        tx.execute(
            "INSERT INTO documents VALUES (?1, ?2, ?3, ?4)",
            params![document_id, case_id, revision_id, metadata],
        )?;
        let journal = seal(&*self.protector, "export", case_id, &operation_id, &intent)?;
        tx.execute(
            "INSERT INTO exports VALUES (?1, ?2, 'pending', ?3)",
            params![operation_id, document_id, journal],
        )?;
        if let Some(snapshot) = &draft.review_snapshot {
            review_snapshot::save(
                &tx,
                &*self.protector,
                review_snapshot::ExportBinding {
                    case: case_id,
                    operation: &operation_id,
                    revision: &revision_id,
                    document: &payload.details,
                    approved_digest: preview_sha256,
                    approved_len,
                    substitutions: substitutions.as_deref().ok_or(TxtError::Integrity)?,
                    needs_newer_review,
                },
                snapshot,
            )?;
        }
        fault(Boundary::InTransaction);
        tx.commit()?;
        fault(Boundary::Committed);

        let mut record = ExportRecord {
            id: operation_id,
            case_id: case_id.into(),
            document_id,
            revision_id,
            state: ExportState::Pending,
            document: payload.details,
        };
        let temporary = temporary_path(&record)?;
        let mut file = platform::open_stage(&temporary, true).map_err(fs_error)?;
        fault(Boundary::Created);
        intent.temporary = Some(platform::stamp(&file).map_err(fs_error)?);
        self.save_intent(&mut record, &mut intent, ExportState::Pending)?;

        let (first, rest) = bytes.split_at(bytes.len().div_ceil(2));
        file.write_all(first).map_err(fs_error)?;
        fault(Boundary::Writing);
        file.write_all(rest).map_err(fs_error)?;
        file.sync_all().map_err(fs_error)?;
        verify_stage(&temporary, &record.document, &intent)?;
        fault(Boundary::Written);
        self.save_intent(&mut record, &mut intent, ExportState::Ready)?;
        fault(Boundary::Ready);
        self.finish_export(
            &mut record,
            &mut intent,
            file,
            &temporary,
            &directory,
            replacing,
            &fault,
        )?;
        Ok(record)
    }

    /// Writing over `destination` must lose no original the application knows,
    /// under any name, and the file must be writable.
    fn check_replaceable(&self, destination: &files::Destination) -> Result<(), ExportError> {
        let identity = destination.identity().ok_or(ExportError::FileSystem)?;
        let mut query = self.connection.prepare("SELECT id FROM exports")?;
        let ids = query
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in ids {
            // A record which cannot be read refuses: its original is unknown.
            let (record, intent) = load_export(&self.connection, &*self.protector, &id)?;
            let original = &record.document.source_path;
            if intent.source == identity
                || files::same_path(original, &destination.path)
                || files::identity_of(original).is_ok_and(|found| found == identity)
            {
                return Err(files::Error::OriginalDestination.into());
            }
        }
        let metadata = fs::metadata(&destination.path).map_err(fs_error)?;
        if metadata.permissions().readonly() {
            return Err(ExportError::FileSystem);
        }
        // Another program holding the file would fail the rename later on.
        platform::check_replaceable(&destination.path).map_err(fs_error)
    }

    /// The published copies of a case which a later export wrote over, each
    /// with the copy of this case its file holds now, if it is one.
    pub fn replaced_exports(
        &self,
        case_id: &str,
    ) -> Result<BTreeMap<String, Option<String>>, ExportError> {
        let mut query = self.connection.prepare("SELECT id FROM exports")?;
        let ids = query
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let records: Vec<_> = ids
            .iter()
            .filter_map(|id| load_export(&self.connection, &*self.protector, id).ok())
            .map(|(record, _)| record)
            .filter(|record| record.state == ExportState::Published)
            .collect();
        Ok(records
            .iter()
            .filter(|old| old.case_id == case_id)
            .filter_map(|old| {
                let newer: Vec<_> = records
                    .iter()
                    .filter(|new| {
                        new.document.processed_at > old.document.processed_at
                            && files::same_path(
                                &new.document.destination_path,
                                &old.document.destination_path,
                            )
                    })
                    .collect();
                newer
                    .iter()
                    .any(|new| new.document.statistics.contains_key(REPLACED))
                    .then(|| {
                        let current = newer
                            .iter()
                            .filter(|new| new.case_id == case_id)
                            .max_by_key(|new| new.document.processed_at);
                        (old.id.clone(), current.map(|new| new.id.clone()))
                    })
            })
            .collect())
    }

    /// Reconcile interrupted operations. Code-only failures for individual records are returned
    /// alongside the successfully reconciled operations.
    pub fn recover_exports(&mut self) -> Result<Vec<RecoveryResult>, ExportError> {
        self.recover_exports_at(|_| {})
    }

    fn recover_exports_at(
        &mut self,
        fault: impl Fn(Boundary),
    ) -> Result<Vec<RecoveryResult>, ExportError> {
        let _lock = export_lock(&self.export_lock)?;
        // Read all IDs so a SQL state changed independently of the sealed record is detected.
        let ids = {
            let mut query = self
                .connection
                .prepare("SELECT id FROM exports ORDER BY id")?;
            query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut results = Vec::new();
        for operation_id in ids {
            let outcome = match load_export(&self.connection, &*self.protector, &operation_id) {
                Ok((mut record, mut intent)) => match record.state {
                    ExportState::Aborted | ExportState::Published => continue,
                    ExportState::Attention => Ok(record.state),
                    ExportState::Pending | ExportState::Ready => self
                        .recover_one(&mut record, &mut intent, &fault)
                        .map(|()| record.state),
                },
                Err(error) => Err(error),
            };
            results.push(RecoveryResult {
                operation_id,
                outcome,
            });
        }
        Ok(results)
    }

    pub fn export_record(&self, id: &str) -> Result<ExportRecord, ExportError> {
        load_export(&self.connection, &*self.protector, id).map(|(record, _)| record)
    }

    pub fn list_exports(&self, case_id: &str) -> Result<Vec<String>, ExportError> {
        read_case(&self.connection, &*self.protector, case_id)?;
        let mut query = self.connection.prepare(
            "SELECT e.id FROM exports e JOIN documents d ON e.document_id = d.id
             WHERE d.case_id = ?1 ORDER BY e.id",
        )?;
        Ok(query
            .query_map([case_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Presentation metadata only. The export remains in the restoration index.
    pub fn export_record_with_history(
        &self,
        id: &str,
    ) -> Result<(ExportRecord, bool), ExportError> {
        let record = self.export_record(id)?;
        let hidden = if record.state == ExportState::Published {
            read_history_visibility(&self.connection, &*self.protector, &record.case_id, id)?
        } else {
            false
        };
        Ok((record, hidden))
    }

    /// Does not inspect, modify, move or delete the export file or its revision.
    pub fn set_export_history_hidden(
        &mut self,
        case_id: &str,
        operation_id: &str,
        hidden: bool,
    ) -> Result<(), ExportError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM exports e JOIN documents d ON d.id = e.document_id
                           WHERE e.id = ?1 AND d.case_id = ?2)",
            params![operation_id, case_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(ExportError::OperationNotFound);
        }
        let (record, _) = load_export(&tx, &*self.protector, operation_id)?;
        if record.case_id != case_id || record.state != ExportState::Published {
            return Err(ExportError::OperationNotFound);
        }
        // Scope before opening the sealed record; do not expose another case's records.
        if read_history_visibility(&tx, &*self.protector, case_id, operation_id)? == hidden {
            return Ok(());
        }
        let visibility = seal(
            &*self.protector,
            "export-history",
            case_id,
            operation_id,
            hidden,
        )?;
        tx.execute(
            "INSERT INTO export_history_visibility (export_id, protected) VALUES (?1, ?2)
             ON CONFLICT(export_id) DO UPDATE SET protected = excluded.protected",
            params![operation_id, visibility],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Check a previously published record against the file as it exists now.
    pub fn verify_export(&self, id: &str) -> Result<(), ExportError> {
        self.use_verified_export(id, |_| Ok(()))
    }

    /// Keep a verified file open while the host starts a native action on its path.
    pub fn use_verified_export<T>(
        &self,
        id: &str,
        action: impl FnOnce(&Path) -> Result<T, ExportError>,
    ) -> Result<T, ExportError> {
        let (record, _directory, _file) = self.verified_export_file(id)?;
        action(&record.document.destination_path)
    }

    /// Read the logical text of a published PDF for restoration with its producing revision.
    pub fn read_pdf_export(&self, id: &str) -> Result<String, ExportError> {
        let (record, _directory, mut file) = self.verified_export_file(id)?;
        if record.document.output_format.as_deref() != Some("pdf") {
            return Err(files::Error::UnsupportedFile.into());
        }
        file.rewind().map_err(fs_error)?;
        let bytes = files::read_limited(&mut file, pdf_output::PDF_LIMIT).map_err(fs_error)?;
        if bytes.len() as u64 != record.document.export_size
            || <[u8; 32]>::from(Sha256::digest(&bytes)) != record.document.export_sha256
        {
            return Err(ExportError::ArtifactChanged);
        }
        pdf_output::extract_generated(&bytes).map_err(ExportError::PdfOutput)
    }

    /// The exact pasted file can restore the preserved transcript after restart.
    /// Ordinary pasted responses (including edited Markdown) are restored as text.
    pub fn original_markdown_projection(
        &self,
        record: &ExportRecord,
        text: &str,
    ) -> Result<Option<Zeroizing<String>>, ExportError> {
        if record.state != ExportState::Published
            || record.document.output_format.as_deref() != Some("md")
            || text.len() as u64 != record.document.export_size
            || <[u8; 32]>::from(Sha256::digest(text)) != record.document.export_sha256
        {
            return Ok(None);
        }
        let snapshot = record
            .document
            .markdown_snapshot
            .as_ref()
            .ok_or(StoreError::Integrity)?;
        Ok(Some(Zeroizing::new(snapshot.transcript.clone())))
    }

    /// Restores a pasted text with the dictionary which fits it, never asking.
    /// A published copy of this dossier, hidden or not, is restored by the
    /// revision which produced it; anything else by the dossier's current one.
    /// A screen may have normalized line endings or dropped a byte order mark.
    pub fn restore_pasted(
        &self,
        case_id: &str,
        text: &str,
    ) -> Result<DeanonymizeResult, ExportError> {
        const BOM: &str = "\u{feff}";
        let lines = text.strip_prefix(BOM).unwrap_or(text).replace("\r\n", "\n");
        let windows = lines.replace('\n', "\r\n");
        let written = [
            text.to_owned(),
            format!("{BOM}{lines}"),
            format!("{BOM}{windows}"),
            lines,
            windows,
        ]
        .map(Zeroizing::new);
        let digests: Vec<[u8; 32]> = written
            .iter()
            .map(|v| Sha256::digest(v.as_bytes()).into())
            .collect();
        let mut found: Option<(ExportRecord, &str)> = None;
        // Only a Word copy writes Markdown which an answer may rewrite.
        let mut word = false;
        for id in self.list_exports(case_id)? {
            // A record which cannot be read is reported by the history.
            let Ok(record) = self.export_record(&id) else {
                continue;
            };
            word |= record.case_id == case_id
                && record.state == ExportState::Published
                && matches!(record.document.format.as_str(), "docx" | "audio");
            let document = &record.document;
            let same = written.iter().zip(&digests).find(|(v, digest)| {
                v.len() as u64 == document.export_size && **digest == document.export_sha256
            });
            if record.case_id == case_id
                && record.state == ExportState::Published
                && let Some((same, _)) = same
                && found.as_ref().is_none_or(|(earlier, _)| {
                    earlier.document.processed_at < record.document.processed_at
                })
            {
                found = Some((record, same));
            }
        }
        let Some((record, same)) = found else {
            let head = self.case(case_id)?.active_revision;
            let dictionary = self.revision(case_id, &head)?.dictionary;
            return Ok(if word {
                dictionary.restore_markdown(text)
            } else {
                dictionary.restore_pasted(text)
            });
        };
        let projection = self.original_markdown_projection(&record, same)?;
        // A mark added to find the copy is not part of what was pasted.
        let pasted = match same.strip_prefix(BOM) {
            Some(rest) if !text.starts_with(BOM) => rest,
            _ => same,
        };
        let input = projection.as_ref().map_or(pasted, |p| p.as_str());
        Ok(self
            .revision(case_id, &record.revision_id)?
            .dictionary
            .restore(input))
    }

    fn verified_export_file(
        &self,
        id: &str,
    ) -> Result<(ExportRecord, Directory, File), ExportError> {
        let (record, intent) = load_export(&self.connection, &*self.protector, id)?;
        if record.state != ExportState::Published {
            return Err(ExportError::InterventionRequired);
        }
        self.revision(&record.case_id, &record.revision_id)?;
        let directory = pin_destination(&record.document)?;
        check_directory(&directory, &intent)?;
        let file = match hold_final(&record.document, &intent) {
            Ok(Some((file, _))) => file,
            Ok(None) => return Err(ExportError::ArtifactMissing),
            Err(ExportError::InterventionRequired) => return Err(ExportError::ArtifactChanged),
            Err(error) => return Err(error),
        };
        Ok((record, directory, file))
    }

    fn recover_one(
        &mut self,
        record: &mut ExportRecord,
        intent: &mut Intent,
        fault: &impl Fn(Boundary),
    ) -> Result<(), ExportError> {
        // A missing or unreadable dictionary blocks all filesystem changes for this record.
        self.revision(&record.case_id, &record.revision_id)?;
        fault(Boundary::Recovering);
        let result = self.reconcile_files(record, intent, fault);
        match result {
            Err(
                ExportError::InterventionRequired
                | ExportError::FileSystem
                | ExportError::SourceChanged,
            ) => self.save_intent(record, intent, ExportState::Attention),
            result => result,
        }
    }

    fn reconcile_files(
        &mut self,
        record: &mut ExportRecord,
        intent: &mut Intent,
        fault: &impl Fn(Boundary),
    ) -> Result<(), ExportError> {
        let directory = pin_destination(&record.document)?;
        check_directory(&directory, intent)?;
        let temporary = temporary_path(record)?;
        if record.document.statistics.contains_key(REPLACED) {
            // The consent was for a file as it was then: it is never used after
            // an interruption. Before the rename that file is untouched.
            if record.state == ExportState::Pending && missing(&temporary)? {
                return self.save_intent(record, intent, ExportState::Aborted);
            }
            if !missing(&temporary)? && intent.temporary.is_some() {
                return self.abandon(record, intent, &temporary);
            }
        }
        if let Some((_final_guard, final_stamp)) = hold_final(&record.document, intent)? {
            // A successful rename consumes the temporary name. Its presence makes this ambiguous.
            if record.state != ExportState::Ready || !missing(&temporary)? {
                return Err(ExportError::InterventionRequired);
            }
            intent.temporary = Some(final_stamp);
            fault(Boundary::BeforeSuccess);
            return self.save_intent(record, intent, ExportState::Published);
        }
        if missing(&temporary)? {
            return if record.state == ExportState::Pending {
                self.save_intent(record, intent, ExportState::Aborted)
            } else {
                Err(ExportError::InterventionRequired)
            };
        }
        if intent.temporary.is_none() {
            return Err(ExportError::InterventionRequired);
        }
        let file = platform::open_stage(&temporary, false).map_err(fs_error)?;
        if Some(platform::stamp(&file).map_err(fs_error)?) != intent.temporary {
            return Err(ExportError::InterventionRequired);
        }
        verify_stage(&temporary, &record.document, intent)?;
        let _source_guard = (!record.document.statistics.contains_key(RECORDING_LOST))
            .then(|| verified_source(&record.document, intent.source))
            .transpose()?;
        if record.state == ExportState::Pending {
            file.sync_all().map_err(fs_error)?;
            self.save_intent(record, intent, ExportState::Ready)?;
            fault(Boundary::Ready);
        }
        self.finish_export(record, intent, file, &temporary, &directory, None, fault)
    }

    /// Give up a replacement before its rename: only our temporary file goes.
    fn abandon(
        &mut self,
        record: &mut ExportRecord,
        intent: &mut Intent,
        temporary: &Path,
    ) -> Result<(), ExportError> {
        let file = platform::open_stage(temporary, false).map_err(fs_error)?;
        if Some(platform::stamp(&file).map_err(fs_error)?) != intent.temporary {
            return Err(ExportError::InterventionRequired);
        }
        drop(file);
        fs::remove_file(temporary).map_err(fs_error)?;
        self.save_intent(record, intent, ExportState::Aborted)
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_export(
        &mut self,
        record: &mut ExportRecord,
        intent: &mut Intent,
        file: File,
        temporary: &Path,
        directory: &Directory,
        replacing: Option<&files::Destination>,
        fault: &impl Fn(Boundary),
    ) -> Result<(), ExportError> {
        fault(Boundary::BeforePublish);
        let published = match replacing.map(unchanged).transpose() {
            Ok(replaced) => platform::publish(
                &file,
                temporary,
                &record.document.destination_path,
                directory,
                replaced.is_some(),
            )
            .map_err(fs_error),
            Err(error) => Err(error),
        };
        if let Err(error) = published {
            if replacing.is_some() {
                drop(file);
                self.abandon(record, intent, temporary)?;
            }
            return Err(error);
        }
        fault(Boundary::Published);
        drop(file);
        let (_final_guard, final_stamp) =
            hold_final(&record.document, intent)?.ok_or(ExportError::InterventionRequired)?;
        intent.temporary = Some(final_stamp);
        fault(Boundary::BeforeSuccess);
        self.save_intent(record, intent, ExportState::Published)
    }

    fn save_intent(
        &mut self,
        record: &mut ExportRecord,
        intent: &mut Intent,
        state: ExportState,
    ) -> Result<(), ExportError> {
        let previous = intent.state;
        // Only a replacement may be given up once its file is ready.
        let allowed = matches!(
            (previous, state),
            (
                ExportState::Pending,
                ExportState::Pending
                    | ExportState::Ready
                    | ExportState::Aborted
                    | ExportState::Attention
            ) | (
                ExportState::Ready,
                ExportState::Published | ExportState::Attention
            )
        );
        let given_up = previous == ExportState::Ready
            && state == ExportState::Aborted
            && record.document.statistics.contains_key(REPLACED);
        if !(allowed || given_up) {
            return Err(StoreError::Integrity.into());
        }
        intent.state = state;
        let block = seal(
            &*self.protector,
            "export",
            &record.case_id,
            &record.id,
            &*intent,
        )?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let updated = tx.execute(
            "UPDATE exports SET state = ?1, protected = ?2 WHERE id = ?3 AND state = ?4",
            params![state.sql(), block, record.id, previous.sql()],
        )?;
        if updated != 1 {
            return Err(StoreError::Conflict.into());
        }
        tx.commit()?;
        record.state = state;
        Ok(())
    }
}

fn verified_pdf_bytes(
    approved: &[u8],
    dictionary: &TxtSession,
    substitutions: usize,
) -> Result<Vec<u8>, ExportError> {
    let integrity = ExportError::PdfOutput(PdfOutputError::TextIntegrity);
    let approved = std::str::from_utf8(approved).map_err(|_| integrity)?;
    let expected_restoration = dictionary.restore(approved);
    let mut protected = Vec::new();
    let mut offset = 0;
    for segment in &expected_restoration.segments {
        if let Some(key) = &segment.original_pseudonym {
            protected.push(offset..offset + key.len());
            offset += key.len();
        } else {
            offset += segment.text.len();
        }
    }
    if offset != approved.len() || protected.len() != substitutions {
        return Err(integrity);
    }
    let bytes = pdf_output::generate(approved, &protected).map_err(ExportError::PdfOutput)?;
    let extracted = pdf_output::extract_generated(&bytes).map_err(ExportError::PdfOutput)?;
    if extracted != approved || dictionary.restore(&extracted) != expected_restoration {
        return Err(integrity);
    }
    Ok(bytes)
}

pub(super) fn guard_case_deletion(
    connection: &Connection,
    protector: &dyn Protector,
    case_id: &str,
) -> Result<(), StoreError> {
    let mut query = connection.prepare(
        "SELECT e.id FROM documents d JOIN exports e ON e.document_id = d.id WHERE d.case_id = ?1",
    )?;
    let ids = query.query_map([case_id], |row| row.get::<_, String>(0))?;
    for id in ids {
        let (record, _) =
            load_export(connection, protector, &id?).map_err(|error| match error {
                ExportError::Store(error) => error,
                _ => StoreError::Integrity,
            })?;
        if !matches!(record.state, ExportState::Aborted | ExportState::Published) {
            return Err(StoreError::ExportPending);
        }
    }
    Ok(())
}

fn read_history_visibility(
    connection: &Connection,
    protector: &dyn Protector,
    case_id: &str,
    id: &str,
) -> Result<bool, ExportError> {
    let sealed: Option<Vec<u8>> = connection
        .query_row(
            "SELECT v.protected FROM exports e JOIN documents d ON d.id = e.document_id
             LEFT JOIN export_history_visibility v ON v.export_id = e.id
             WHERE e.id = ?1 AND d.case_id = ?2",
            params![id, case_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(ExportError::OperationNotFound)?;
    sealed
        .map(|bytes| unseal(protector, "export-history", case_id, id, &bytes))
        .transpose()
        .map(|hidden| hidden.unwrap_or_default())
        .map_err(Into::into)
}

pub(super) fn load_export(
    connection: &Connection,
    protector: &dyn Protector,
    id: &str,
) -> Result<(ExportRecord, Intent), ExportError> {
    let row: (String, String, String, String, Vec<u8>, Vec<u8>) = connection
        .query_row(
            "SELECT e.document_id, d.case_id, d.revision_id, e.state, e.protected, d.protected
         FROM exports e LEFT JOIN documents d ON d.id = e.document_id WHERE e.id = ?1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?
        .ok_or(ExportError::OperationNotFound)?;
    let (document_id, case_id, revision_id, state, journal, metadata) = row;
    let intent: Intent = unseal(protector, "export", &case_id, id, &journal)?;
    let payload: DocumentPayload =
        unseal(protector, "document", &case_id, &document_id, &metadata)?;
    if intent.version != PAYLOAD_VERSION || payload.version != PAYLOAD_VERSION {
        return Err(StoreError::UnsupportedPayload.into());
    }
    if intent.document_id != document_id
        || intent.revision_id != revision_id
        || payload.operation_id != id
        || payload.revision_id != revision_id
        || intent.state.sql() != state
        || matches!(intent.state, ExportState::Ready | ExportState::Published)
            && intent.temporary.is_none()
    {
        return Err(StoreError::Integrity.into());
    }
    match (
        payload.details.output_format.as_deref(),
        &payload.details.markdown_snapshot,
    ) {
        (Some("md"), Some(snapshot))
            if snapshot.version == markdown::VERSION
                && snapshot.transcript.len() <= files::MAX_INPUT
                && payload.details.preview_sha256
                    == Some(Sha256::digest(&snapshot.transcript).into()) => {}
        (Some("md"), _) | (_, Some(_)) => return Err(StoreError::Integrity.into()),
        (_, None) => {}
    }
    Ok((
        ExportRecord {
            id: id.into(),
            case_id,
            document_id,
            revision_id,
            state: intent.state,
            document: payload.details,
        },
        intent,
    ))
}

fn fs_error(_: io::Error) -> ExportError {
    ExportError::FileSystem
}

fn file_name(path: &Path) -> Result<String, ExportError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or(files::Error::InvalidSelection.into())
}

fn export_lock(path: &Path) -> Result<platform::Lock, ExportError> {
    platform::acquire_lock(path).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock
            || cfg!(windows) && error.raw_os_error() == Some(32)
        {
            StoreError::Busy.into()
        } else {
            fs_error(error)
        }
    })
}

fn pin_destination(document: &DocumentDetails) -> Result<Directory, ExportError> {
    let parent = document
        .destination_path
        .parent()
        .ok_or(StoreError::Integrity)?;
    Directory::pin(parent).map_err(fs_error)
}

fn temporary_path(record: &ExportRecord) -> Result<PathBuf, ExportError> {
    if record.id.len() != 32 || !record.id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(StoreError::Integrity.into());
    }
    Ok(record
        .document
        .destination_path
        .with_file_name(format!(".pseudocraft-{}.tmp", record.id)))
}

fn check_directory(directory: &Directory, intent: &Intent) -> Result<(), ExportError> {
    if directory.stamp().map_err(fs_error)? != intent.directory {
        return Err(ExportError::InterventionRequired);
    }
    Ok(())
}

fn missing(path: &Path) -> Result<bool, ExportError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(fs_error(error)),
    }
}

/// The file is still the one the user agreed to replace.
fn unchanged(confirmed: &files::Destination) -> Result<(), ExportError> {
    if !confirmed.is_unchanged()? {
        return Err(files::Error::DestinationChanged.into());
    }
    Ok(())
}

fn ensure_missing(path: &Path) -> Result<(), ExportError> {
    if !missing(path)? {
        return Err(ExportError::DestinationOccupied);
    }
    Ok(())
}

fn verified_source(
    document: &DocumentDetails,
    identity: files::Identity,
) -> Result<File, ExportError> {
    files::validate_local(&document.source_path, false).map_err(|_| ExportError::SourceChanged)?;
    let mut file =
        files::open_read(&document.source_path).map_err(|_| ExportError::SourceChanged)?;
    if files::identity(&file).map_err(fs_error)? != identity {
        return Err(ExportError::SourceChanged);
    }
    verify_content(&mut file, document.source_size, &document.source_sha256)
        .map_err(|_| ExportError::SourceChanged)?;
    Ok(file)
}

fn hold_final(
    document: &DocumentDetails,
    intent: &Intent,
) -> Result<Option<(File, Stamp)>, ExportError> {
    let Some(mut file) = platform::open_final(&document.destination_path).map_err(fs_error)? else {
        return Ok(None);
    };
    let stamp = platform::stamp(&file).map_err(fs_error)?;
    let expected = intent.temporary.ok_or(ExportError::InterventionRequired)?;
    let matches = if intent.state == ExportState::Ready {
        expected.matches_after_rename(stamp)
    } else {
        expected == stamp
    };
    if !matches || !file.metadata().map_err(fs_error)?.is_file() {
        return Err(ExportError::InterventionRequired);
    }
    verify_content(&mut file, document.export_size, &document.export_sha256)?;
    Ok(Some((file, stamp)))
}

fn verify_stage(
    path: &Path,
    document: &DocumentDetails,
    intent: &Intent,
) -> Result<(), ExportError> {
    let mut reader = platform::open_stage_read(path).map_err(fs_error)?;
    check_file(&mut reader, document, intent)
}

fn check_file(
    file: &mut File,
    document: &DocumentDetails,
    intent: &Intent,
) -> Result<(), ExportError> {
    if !file.metadata().map_err(fs_error)?.is_file()
        || Some(platform::stamp(file).map_err(fs_error)?) != intent.temporary
    {
        return Err(ExportError::InterventionRequired);
    }
    verify_content(file, document.export_size, &document.export_sha256)
}

fn verify_content(file: &mut File, size: u64, digest: &[u8; 32]) -> Result<(), ExportError> {
    if file.metadata().map_err(fs_error)?.len() != size {
        return Err(ExportError::InterventionRequired);
    }
    file.rewind().map_err(fs_error)?;
    let mut reader = file.take(size.checked_add(1).ok_or(StoreError::Integrity)?);
    let mut hasher = Sha256::new();
    let mut buffer = Zeroizing::new([0u8; 8192]);
    loop {
        let count = reader.read(buffer.as_mut()).map_err(fs_error)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if <[u8; 32]>::from(hasher.finalize()) != *digest {
        return Err(ExportError::InterventionRequired);
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// The statistic of a correction published without its recording.
const RECORDING_LOST: &str = "recording_lost";
/// Which audio models wrote the transcript: `anonym_audio::models::SET`.
#[cfg(feature = "audio")]
const AUDIO_MODELS: &str = "audio_model_set";

#[cfg_attr(not(feature = "audio"), allow(unused_variables))]
fn transcript_markdown(approved: &str) -> Result<Vec<u8>, ExportError> {
    #[cfg(feature = "audio")]
    {
        let copy = anonym_audio::markdown(approved).ok_or(TxtError::Integrity)?;
        if copy.len() > files::MAX_INPUT {
            return Err(TxtError::InvalidEncoding.into());
        }
        Ok(copy.into_bytes())
    }
    #[cfg(not(feature = "audio"))]
    Err(TxtError::ReviewRequired.into())
}
