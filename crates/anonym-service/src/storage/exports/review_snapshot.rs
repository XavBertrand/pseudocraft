//! An export can reference a separate, lazily decrypted review snapshot.
#[cfg(feature = "audio")]
use super::audio;
use super::*;
use anonym_core::txt::{ReplacementSpan, ReviewBasis};

const VERSION: u8 = 1;
/// A names review: its basis is the sealed inspection, its edits carry the
/// name decisions. A build which only knows the classic review refuses it.
const NAMES_VERSION: u8 = 2;
/// A names review with a choice version 2 refuses: a build which only knows
/// that one says it cannot read it.
const EXTENDED_NAMES_VERSION: u8 = 3;
const MAX_PAYLOAD: usize = 63 * 1024 * 1024;
const MAX_SEALED: usize = 64 * 1024 * 1024;
const MAX_EDITS: usize = 2 * 1024 * 1024;

pub(super) struct ReviewSnapshot {
    basis: ReviewBasis,
    inspection_revision: String,
    edits: Zeroizing<String>,
    input: Arc<Zeroizing<Vec<u8>>>,
    pdf: Option<Arc<PdfEvidence>>,
    names: bool,
}

#[derive(Clone, Copy, Serialize)]
struct PayloadRef<'a> {
    version: u8,
    engine_version: u32,
    inspection_revision: &'a str,
    revision: &'a str,
    source_digest: [u8; 32],
    projection_digest: [u8; 32],
    output_digest: [u8; 32],
    approved_digest: [u8; 32],
    approved_len: usize,
    substitutions: &'a [ReplacementSpan],
    basis: &'a ReviewBasis,
    text: &'a str,
    edits: &'a str,
    pdf: Option<&'a PdfEvidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    version: u8,
    engine_version: u32,
    inspection_revision: String,
    revision: String,
    source_digest: [u8; 32],
    projection_digest: [u8; 32],
    output_digest: [u8; 32],
    approved_digest: [u8; 32],
    approved_len: usize,
    substitutions: Vec<ReplacementSpan>,
    basis: ReviewBasis,
    text: String,
    edits: String,
    pdf: Option<PdfEvidence>,
}

impl Drop for Payload {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.text.zeroize();
        self.edits.zeroize();
    }
}

#[cfg(feature = "nominal-dictionary")]
fn is_names(version: u8) -> bool {
    matches!(version, NAMES_VERSION | EXTENDED_NAMES_VERSION)
}

impl TxtDraft {
    /// Capture the Rust-approved edit metadata with the original detection
    /// basis. This does not bypass the preview or publish integrity guards.
    pub fn record_review(
        &mut self,
        basis: ReviewBasis,
        edits: Zeroizing<String>,
    ) -> Result<(), ExportError> {
        if self.input.len() > files::MAX_INPUT {
            return Err(StoreError::Integrity.into());
        }
        #[cfg(feature = "c11-review-evidence")]
        let basis = {
            let mut basis = basis;
            if self.c11_review_evidence.is_some() {
                basis.record_c11_diagnostic_omission();
            }
            basis
        };
        self.review_snapshot = Some(Arc::new(ReviewSnapshot {
            basis,
            inspection_revision: self.revision_id.clone(),
            edits,
            input: Arc::clone(&self.input),
            pdf: self.pdf.clone(),
            names: self.is_names(),
        }));
        Ok(())
    }
}

pub(super) struct ExportBinding<'a> {
    pub case: &'a str,
    pub operation: &'a str,
    pub revision: &'a str,
    pub document: &'a DocumentDetails,
    pub approved_digest: [u8; 32],
    pub approved_len: usize,
    pub substitutions: &'a [ReplacementSpan],
    pub needs_newer_review: bool,
}

pub(super) fn save(
    tx: &Connection,
    protector: &dyn Protector,
    binding: ExportBinding<'_>,
    snapshot: &ReviewSnapshot,
) -> Result<(), ExportError> {
    let insert = |protected: Option<&[u8]>| -> Result<(), ExportError> {
        tx.execute(
            "INSERT INTO review_snapshots VALUES (?1, ?2)",
            params![binding.operation, protected],
        )?;
        Ok(())
    };
    if snapshot.edits.len() > MAX_EDITS {
        return insert(None);
    }
    let payload = PayloadRef {
        version: match (snapshot.names, binding.needs_newer_review) {
            (false, _) => VERSION,
            (true, false) => NAMES_VERSION,
            (true, true) => EXTENDED_NAMES_VERSION,
        },
        engine_version: DICTIONARY_ENGINE_VERSION,
        inspection_revision: &snapshot.inspection_revision,
        revision: binding.revision,
        source_digest: binding.document.source_sha256,
        projection_digest: Sha256::digest(snapshot.input.as_slice()).into(),
        output_digest: binding.document.export_sha256,
        approved_digest: binding.approved_digest,
        approved_len: binding.approved_len,
        substitutions: binding.substitutions,
        basis: &snapshot.basis,
        text: std::str::from_utf8(snapshot.input.as_slice()).map_err(|_| TxtError::Integrity)?,
        edits: &snapshot.edits,
        pdf: snapshot.pdf.as_deref(),
    };
    let seal = |basis: &ReviewBasis| {
        let envelope = Envelope {
            version: ENVELOPE_VERSION,
            kind: "review_snapshot".into(),
            case_id: binding.case.into(),
            subject: binding.operation.into(),
            payload: PayloadRef { basis, ..payload },
        };
        seal_review(protector, &envelope)
    };
    // A names review needs every model row: only the diagnostic ledger may go.
    let protected = if snapshot.names {
        match seal(&snapshot.basis)? {
            None => match snapshot.basis.without_large_nemo_evidence(true) {
                Some(smaller) => seal(&smaller)?,
                None => None,
            },
            sealed => sealed,
        }
    } else {
        seal_with_evidence_fallback(&snapshot.basis, seal)?
    };
    insert(protected.as_deref())
}

fn seal_with_evidence_fallback(
    basis: &ReviewBasis,
    mut seal: impl FnMut(&ReviewBasis) -> Result<Option<Vec<u8>>, ExportError>,
) -> Result<Option<Vec<u8>>, ExportError> {
    if let Some(protected) = seal(basis)? {
        return Ok(Some(protected));
    }
    // Prefer exact product rows used by reopening over diagnostic ledgers.
    // The exported document must not lose all historical mapping support
    // because new optional metadata no longer fits the original limits.
    let mut smallest = None;
    let fallbacks: [fn(&ReviewBasis) -> Option<ReviewBasis>; 4] = [
        |b: &ReviewBasis| b.without_large_nemo_evidence(true),
        ReviewBasis::without_large_functional_nominal_evidence,
        ReviewBasis::without_large_functional_evidence,
        ReviewBasis::without_review_evidence_metadata,
    ];
    for drop in fallbacks {
        if let Some(smaller) = drop(smallest.as_ref().unwrap_or(basis)) {
            if let Some(protected) = seal(&smaller)? {
                return Ok(Some(protected));
            }
            smallest = Some(smaller);
        }
    }
    Ok(None)
}

fn seal_review(
    protector: &dyn Protector,
    envelope: &Envelope<PayloadRef<'_>>,
) -> Result<Option<Vec<u8>>, ExportError> {
    let mut bytes = Zeroizing::new(Vec::new());
    let mut too_large = false;
    let mut write = |chunk: &[u8]| {
        if chunk.len() > MAX_PAYLOAD - bytes.len() {
            too_large = true;
            return Err(std::io::Error::other("review snapshot exceeds limit"));
        }
        bytes.extend_from_slice(chunk);
        Ok(chunk.len())
    };
    struct BoundedWriter<F>(F);
    impl<F: FnMut(&[u8]) -> std::io::Result<usize>> std::io::Write for BoundedWriter<F> {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            (self.0)(data)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let result = serde_json::to_writer(BoundedWriter(&mut write), envelope);
    if too_large {
        return Ok(None);
    }
    result.map_err(|_| StoreError::Integrity)?;
    let protected = protector.protect(&bytes)?;
    Ok((protected.len() <= MAX_SEALED).then_some(protected))
}

impl Store {
    pub fn has_review_snapshot(&self, id: &str) -> Result<bool, ExportError> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM review_snapshots WHERE export_id = ?1 AND protected IS NOT NULL)",
            [id],
            |row| row.get(0),
        )?)
    }

    pub fn review_snapshot_too_large(&self, id: &str) -> Result<bool, ExportError> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM review_snapshots WHERE export_id = ?1 AND protected IS NULL)",
            [id],
            |row| row.get(0),
        )?)
    }

    /// The sealed review of a published export, checked against its record.
    fn saved_review(
        &self,
        case_id: &str,
        id: &str,
    ) -> Result<(ExportRecord, protocol::Intent, Payload), ExportError> {
        let (record, intent) = protocol::load_export(&self.connection, &*self.protector, id)?;
        if record.case_id != case_id || record.state != ExportState::Published {
            return Err(ExportError::OperationNotFound);
        }
        let sealed: Option<Vec<u8>> = self.connection.query_row(
            "SELECT protected FROM review_snapshots WHERE export_id = ?1 AND length(protected) <= ?2",
            params![id, MAX_SEALED as i64],
            |r| r.get(0),
        ).optional()?;
        let sealed = sealed.ok_or(ExportError::OperationNotFound)?;
        let plaintext = self.protector.unprotect(&sealed)?;
        if plaintext.len() > MAX_PAYLOAD {
            return Err(StoreError::UnsupportedPayload.into());
        }
        let envelope: Envelope<Payload> =
            serde_json::from_slice(&plaintext).map_err(|_| StoreError::Integrity)?;
        if envelope.version != ENVELOPE_VERSION
            || !(envelope.payload.version == VERSION
                || cfg!(feature = "nominal-dictionary")
                    && matches!(
                        envelope.payload.version,
                        NAMES_VERSION | EXTENDED_NAMES_VERSION
                    ))
            || envelope.payload.engine_version != DICTIONARY_ENGINE_VERSION
        {
            return Err(StoreError::UnsupportedPayload.into());
        }
        let payload = envelope.payload;
        let document = &record.document;
        if envelope.kind != "review_snapshot"
            || envelope.case_id != case_id
            || envelope.subject != id
            || payload.revision != record.revision_id
            || payload.source_digest != document.source_sha256
            || payload.output_digest != document.export_sha256
            || payload.approved_digest != document.preview_sha256.unwrap_or(document.export_sha256)
            || payload.projection_digest
                != document.projection_sha256.unwrap_or(document.source_sha256)
            || payload.projection_digest
                != <[u8; 32]>::from(Sha256::digest(payload.text.as_bytes()))
            || payload.text.len() > files::MAX_INPUT
            || payload.edits.len() > MAX_EDITS
            || payload.pdf.is_some() != (document.format == "pdf")
        {
            return Err(StoreError::Integrity.into());
        }
        let source_body = payload
            .text
            .strip_prefix('\u{feff}')
            .unwrap_or(&payload.text);
        let mut last_source_end = 0;
        let mut last_output_end = 0;
        if payload.substitutions.len() as u64
            != document
                .statistics
                .get("substitutions")
                .copied()
                .unwrap_or_default()
            || !payload.substitutions.iter().all(|edit| {
                let valid = edit.source.start >= last_source_end
                    && edit.output.start >= last_output_end
                    && edit.source.start - last_source_end == edit.output.start - last_output_end
                    && edit.source.start < edit.source.end
                    && edit.output.start < edit.output.end
                    && source_body
                        .get(edit.source.start..edit.source.end)
                        .is_some()
                    && edit.output.end <= payload.approved_len;
                last_source_end = edit.source.end;
                last_output_end = edit.output.end;
                valid
            })
            || source_body.len() - last_source_end != payload.approved_len - last_output_end
        {
            return Err(StoreError::Integrity.into());
        }
        if let Some(pdf) = &payload.pdf {
            let text = &payload.text;
            if pdf.projection_sha256 != payload.projection_digest
                || pdf
                    .spans
                    .iter()
                    .any(|span| span.start >= span.end || text.get(span.start..span.end).is_none())
                || pdf
                    .geometry
                    .as_ref()
                    .is_some_and(|geometry| !geometry.valid_snapshot(text))
            {
                return Err(StoreError::Integrity.into());
            }
        }
        Ok((record, intent, payload))
    }

    /// The words the case hid after this copy was made which it still shows.
    /// A published file never changes: only correcting the copy hides them.
    #[cfg(feature = "nominal-dictionary")]
    pub fn readable_since(&self, case_id: &str, id: &str) -> Result<Vec<String>, ExportError> {
        let case = self.case(case_id)?;
        let (record, _) = protocol::load_export(&self.connection, &*self.protector, id)?;
        if record.case_id != case_id || record.revision_id == case.active_revision {
            return Ok(Vec::new());
        }
        let (record, _, payload) = self.saved_review(case_id, id)?;
        let current = self.revision(case_id, &case.active_revision)?;
        let then = read_revision(
            &self.connection,
            &*self.protector,
            case_id,
            &record.revision_id,
        )?;
        // What the export left as it was written.
        let body = payload
            .text
            .strip_prefix('\u{feff}')
            .unwrap_or(&payload.text);
        let mut visible = Vec::with_capacity(payload.substitutions.len() + 1);
        let mut end = 0;
        for edit in &payload.substitutions {
            visible.push(&body[end..edit.source.start]);
            end = edit.source.end;
        }
        visible.push(&body[end..]);
        Ok(current.dictionary.learned_since(&then.dictionary, &visible))
    }

    /// Build a NEW draft from the historical review without invoking a PDF
    /// parser, renderer or detector. Source proof is still required by preview
    /// and publication; lookup/case ownership is always checked natively.
    pub fn reopen_review(
        &self,
        case_id: &str,
        expected: &str,
        id: &str,
    ) -> Result<(TxtDraft, ReviewBasis, Zeroizing<String>), ExportError> {
        let current = self.active_txt_revision(case_id, expected)?;
        let (record, intent, mut payload) = self.saved_review(case_id, id)?;
        let document = &record.document;
        let producing = read_revision(
            &self.connection,
            &*self.protector,
            case_id,
            &record.revision_id,
        )?;
        if payload.inspection_revision != producing.id
            && producing.previous.as_deref() != Some(&payload.inspection_revision)
        {
            return Err(StoreError::Integrity.into());
        }
        let historical = read_revision(
            &self.connection,
            &*self.protector,
            case_id,
            &payload.inspection_revision,
        )?;
        #[cfg(feature = "nominal-dictionary")]
        let names = is_names(payload.version);
        #[cfg(feature = "nominal-dictionary")]
        let restore = if names {
            ReviewBasis::restore_names
        } else {
            ReviewBasis::restore
        };
        #[cfg(not(feature = "nominal-dictionary"))]
        let restore = ReviewBasis::restore;
        let report = restore(
            &payload.basis,
            payload.text.as_bytes(),
            &historical.dictionary,
            &current.dictionary,
        )
        // No freshly selected span is involved. A malformed persisted span
        // belongs to the protected record, not to the manual selection UI.
        .map_err(|error| match error {
            TxtError::InvalidSpan => ExportError::Store(StoreError::Integrity),
            _ => error.into(),
        })?;
        let mut draft = TxtDraft {
            source: files::Source {
                path: document.source_path.clone(),
                identity: intent.source,
            },
            pdf: payload.pdf.take().map(Arc::new),
            word: None,
            #[cfg(feature = "audio")]
            audio: None,
            case_id: case_id.to_owned(),
            revision_id: expected.to_owned(),
            operation_id: random_id()?,
            digest: payload.source_digest,
            input: Arc::new(Zeroizing::new(
                std::mem::take(&mut payload.text).into_bytes(),
            )),
            report,
            #[cfg(feature = "nominal-dictionary")]
            names,
            #[cfg(feature = "nominal-dictionary")]
            analysis: Default::default(),
            preview_digest: None,
            #[cfg(feature = "c11-review-evidence")]
            c11_review_evidence: None,
            review_snapshot: None,
            message: false,
            replacing: None,
            corrects: Some(document.destination_path.clone()),
        };
        #[cfg(feature = "audio")]
        if document.format == "audio" {
            // A correction keeps the models which wrote the transcript.
            let models = document.statistics.get("audio_model_set").copied();
            draft.audio = Some(audio::Recorded::reopened(
                &draft,
                document.source_size,
                models.unwrap_or(anonym_audio::models::SET),
            ));
        }
        if document.format == "docx" {
            // Without its source a Word review has no passage and no warning;
            // whatever is asked of it then fails on the source.
            draft.word = Some(Arc::default());
            match draft.reread_word() {
                Ok(read) => draft.word = Some(Arc::new(read.layout)),
                Err(ExportError::SourceChanged) => {}
                Err(error) => return Err(error),
            }
        }
        Ok((
            draft,
            payload.basis.clone(),
            Zeroizing::new(std::mem::take(&mut payload.edits)),
        ))
    }

    /// Recompute staging and mandatory review without reopening original PDF
    /// bytes. Export and preview still independently verify the original.
    pub fn prepare_reopened_review(
        &self,
        case: &str,
        expected: &str,
        draft: &mut TxtDraft,
    ) -> Result<ReviewPlan, ExportError> {
        let dictionary = self.inspected_txt_dictionary(case, expected, draft)?;
        dictionary
            .prepare_review(&draft.input, &mut draft.report)
            .map_err(|error| match error {
                TxtError::InvalidSpan => ExportError::Store(StoreError::Integrity),
                _ => error.into(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anonym_core::{
        inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput},
        txt::TxtSession,
    };

    #[test]
    fn oversized_native_ledger_does_not_displace_functional_product_rows() {
        struct NoModel;
        impl InferenceEngine for NoModel {
            fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
                Ok(vec![])
            }
        }
        let session = TxtSession::new().unwrap();
        let report = session
            .detect(b"Contact: test@example.invalid", &mut NoModel)
            .unwrap();
        let basis = ReviewBasis::capture(&report).unwrap();
        let mut wire = serde_json::to_value(&basis).unwrap();
        wire["nemo_native_evidence"] =
            serde_json::json!({"availability":"complete","observations":[]});
        wire["functional_review_evidence"] = serde_json::json!({
            "availability":"complete","data":{"product":[],"family_attributions":[]}
        });
        let basis: ReviewBasis = serde_json::from_value(wire).unwrap();
        let protected = seal_with_evidence_fallback(&basis, |candidate| {
            let value = serde_json::to_value(candidate).unwrap();
            Ok((value["nemo_native_evidence"]["availability"] == "omitted")
                .then(|| serde_json::to_vec(&value).unwrap()))
        })
        .unwrap()
        .unwrap();
        let retained: ReviewBasis = serde_json::from_slice(&protected).unwrap();
        assert_eq!(
            retained.persisted_functional_availability(),
            anonym_core::txt::ReviewEvidenceAvailability::Complete,
        );
    }

    #[test]
    fn optional_ledger_and_even_omission_marker_never_displace_a_valid_snapshot() {
        struct NoModel;
        impl InferenceEngine for NoModel {
            fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
                Ok(vec![])
            }
        }
        let session = TxtSession::new().unwrap();
        let report = session
            .detect(b"Contact: test@example.invalid", &mut NoModel)
            .unwrap();
        let old_basis = ReviewBasis::capture(&report).unwrap();
        let old_len = serde_json::to_vec(&old_basis).unwrap().len();
        let mut with = serde_json::to_value(&old_basis).unwrap();
        with["nemo_native_evidence"] =
            serde_json::json!({"availability":"complete","observations":[]});
        let with: ReviewBasis = serde_json::from_value(with).unwrap();
        let fits = |basis: &ReviewBasis| {
            let bytes = serde_json::to_vec(basis).unwrap();
            Ok((bytes.len() <= old_len).then_some(bytes))
        };
        assert_eq!(
            seal_with_evidence_fallback(&with, fits).unwrap().unwrap(),
            serde_json::to_vec(&old_basis).unwrap()
        );
        let mut calls = 0;
        assert!(
            seal_with_evidence_fallback(&old_basis, |_| {
                calls += 1;
                Ok(None)
            })
            .unwrap()
            .is_none()
        );
        assert_eq!(calls, 1);
    }
}
