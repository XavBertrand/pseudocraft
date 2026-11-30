use super::{
    Error,
    files::{Destination, Exported, MAX_INPUT, Source, inspect_destination, publish, read_source},
};
use anonym_core::{
    DeanonymizeResult, FileKind, SessionSummary,
    inference::InferenceEngine,
    txt::{
        ByteSpan, Category, Detection, DetectionReport, DetectionSource, ProcessingResult,
        TxtSession, detect,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

pub struct Draft {
    filename: String,
    source: Source,
    bytes: Vec<u8>,
    report: DetectionReport,
}

impl Draft {
    pub fn detect(path: &Path, model: &mut dyn InferenceEngine) -> Result<Self, Error> {
        let (source, bytes) = read_source(path)?;
        let report = detect(&bytes, model)?;
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Error::InvalidSelection)?
            .to_owned();
        Ok(Self {
            filename,
            source,
            bytes,
            report,
        })
    }

    fn text(&self) -> &str {
        let body = self
            .bytes
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(&self.bytes);
        std::str::from_utf8(body).expect("detector checked the input")
    }
}

#[derive(Serialize)]
pub struct Review {
    token: String,
    filename: String,
    text: String,
    entities: Vec<ReviewEntity>,
}

#[derive(Serialize)]
struct ReviewEntity {
    index: usize,
    start: usize,
    end: usize,
    category: Category,
    source: DetectionSource,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Default))]
pub struct ReviewEdits {
    excluded: Vec<usize>,
    added: Vec<ManualSpan>,
}

#[cfg(test)]
impl ReviewEdits {
    pub(super) fn unmodified(report: &Review) -> Self {
        assert!(
            report
                .entities
                .iter()
                .any(|entity| entity.source == DetectionSource::Model)
        );
        Self {
            excluded: vec![],
            added: vec![],
        }
    }
}

#[derive(Deserialize)]
struct ManualSpan {
    start: usize,
    end: usize,
    category: Category,
}

struct Session {
    summary: SessionSummary,
    source: Source,
    // ProcessingResult owns the dictionary revision used to generate these exact bytes.
    artifact: ProcessingResult,
    exported: Option<Exported>,
}

#[derive(Serialize)]
pub struct SessionView {
    #[serde(flatten)]
    summary: SessionSummary,
    exported: bool,
}

#[derive(Default)]
pub struct Workspace {
    sequence: u32,
    selection: u32,
    active: Option<String>,
    pending: Option<(String, Draft)>,
    sessions: BTreeMap<String, Session>,
}

impl Workspace {
    pub fn begin(&mut self, draft: Draft) -> Result<String, Error> {
        self.ensure_available()?;
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(Error::ProcessingFailed)?;
        let token = format!("txt-{:08x}", self.sequence);
        self.pending = Some((token.clone(), draft));
        Ok(token)
    }

    pub fn ensure_available(&self) -> Result<(), Error> {
        if self.pending.is_some() {
            Err(Error::ReviewPending)
        } else {
            Ok(())
        }
    }

    pub fn review(&self, token: Option<&str>) -> Result<Option<Review>, Error> {
        let Some((key, draft)) = self.pending.as_ref() else {
            return if token.is_some() {
                Err(Error::ReviewExpired)
            } else {
                Ok(None)
            };
        };
        if token.is_some_and(|token| token != key) {
            return Err(Error::ReviewExpired);
        }
        Ok(Some(Review {
            token: key.clone(),
            filename: draft.filename.clone(),
            text: draft.text().to_owned(),
            entities: draft
                .report
                .entities
                .iter()
                .enumerate()
                .map(|(index, entity)| {
                    let ByteSpan { start, end } = entity.span();
                    ReviewEntity {
                        index,
                        start,
                        end,
                        category: entity.category(),
                        source: entity.source(),
                    }
                })
                .collect(),
        }))
    }

    pub fn cancel(&mut self, token: &str) -> Result<(), Error> {
        self.require_review(token)?;
        self.pending = None;
        Ok(())
    }

    pub fn approve(&mut self, token: &str, edits: ReviewEdits) -> Result<SessionView, Error> {
        self.require_review(token)?;
        let (_, draft) = self.pending.as_ref().expect("checked review");
        let report = apply_edits(draft, edits)?;
        let result = TxtSession::new()?.rewrite(&draft.bytes, report)?;
        // A successful rewrite with zero edits must never export the original.
        if result.substitution_count == 0 || result.bytes == draft.bytes {
            return Err(Error::NoSubstitutions);
        }
        let (id, draft) = self.pending.take().expect("checked review");
        let (stem, _) = draft.filename.rsplit_once('.').expect("validated TXT name");
        let anonymized_filename = format!("{stem}.anon.txt");
        let summary = SessionSummary {
            id: id.clone(),
            original_filename: draft.filename,
            anonymized_filename,
            created_at: OffsetDateTime::now_utc(),
            masked_count: result.substitution_count,
            file_kind: FileKind::Txt,
        };
        let session = Session {
            summary,
            source: draft.source,
            artifact: result,
            exported: None,
        };
        let view = session.view();
        self.sessions.insert(id, session);
        Ok(view)
    }

    fn require_review(&self, token: &str) -> Result<(), Error> {
        if self.pending.as_ref().is_some_and(|(key, _)| token == key) {
            Ok(())
        } else {
            Err(Error::ReviewExpired)
        }
    }

    pub fn sessions(&self) -> Vec<SessionView> {
        self.sessions.values().rev().map(Session::view).collect()
    }

    pub fn select(&mut self, id: Option<String>) -> Result<u32, Error> {
        if id
            .as_ref()
            .is_some_and(|id| !self.sessions.contains_key(id))
        {
            return Err(Error::SessionNotFound);
        }
        self.selection = self
            .selection
            .checked_add(1)
            .ok_or(Error::ProcessingFailed)?;
        self.active = id;
        Ok(self.selection)
    }

    pub fn delete(&mut self, id: &str) -> Result<(), Error> {
        if self.sessions.remove(id).is_none() {
            return Err(Error::SessionNotFound);
        }
        if self.active.as_deref() == Some(id) {
            self.active = None;
        }
        Ok(())
    }

    pub fn needs_close_confirmation(&self) -> bool {
        self.pending.is_some() || !self.sessions.is_empty()
    }

    pub fn restore(
        &self,
        id: &str,
        selection: u32,
        text: &str,
    ) -> Result<DeanonymizeResult, Error> {
        if text.len() > MAX_INPUT {
            return Err(Error::TextTooLarge);
        }
        Ok(self.active_session(id, selection)?.artifact.restore(text))
    }

    pub fn export_proposal(&self, id: &str, selection: u32) -> Result<(PathBuf, String), Error> {
        self.ensure_available()?;
        let session = self.active_session(id, selection)?;
        Ok((
            session.source.directory().to_owned(),
            session.summary.anonymized_filename.clone(),
        ))
    }

    pub fn export_destination(
        &self,
        id: &str,
        selection: u32,
        path: &Path,
    ) -> Result<Destination, Error> {
        self.ensure_available()?;
        self.active_session(id, selection)?;
        inspect_destination(path, self.sessions.values().map(|session| &session.source))
    }

    pub fn export(
        &mut self,
        id: &str,
        selection: u32,
        destination: Destination,
    ) -> Result<SessionView, Error> {
        self.ensure_available()?;
        let session = self.active_session(id, selection)?;
        let exported = publish(
            destination,
            self.sessions.values().map(|session| &session.source),
            &session.artifact.bytes,
        )?;
        let session = self.sessions.get_mut(id).ok_or(Error::SessionNotFound)?;
        session.exported = Some(exported);
        Ok(session.view())
    }

    pub fn use_export<T>(
        &self,
        id: &str,
        selection: u32,
        action: impl FnOnce(&Path) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.ensure_available()?;
        let session = self.active_session(id, selection)?;
        session
            .exported
            .as_ref()
            .ok_or(Error::NotExported)?
            .use_verified(&session.artifact.bytes, action)
    }

    fn active_session(&self, id: &str, selection: u32) -> Result<&Session, Error> {
        if self.active.as_deref() != Some(id) || self.selection != selection {
            return Err(Error::StaleSelection);
        }
        self.sessions.get(id).ok_or(Error::SessionNotFound)
    }
}

impl Session {
    fn view(&self) -> SessionView {
        SessionView {
            summary: self.summary.clone(),
            exported: self.exported.is_some(),
        }
    }
}

fn apply_edits(draft: &Draft, edits: ReviewEdits) -> Result<DetectionReport, Error> {
    let count = draft.report.entities.len();
    let excluded: BTreeSet<_> = edits.excluded.iter().copied().collect();
    if excluded.len() != edits.excluded.len()
        || excluded.last().is_some_and(|&index| index >= count)
        || edits.added.len() > MAX_INPUT
    {
        return Err(Error::InvalidReview);
    }
    let mut report = draft.report.clone();
    let mut index = 0;
    report.entities.retain(|_| {
        let keep = !excluded.contains(&index);
        index += 1;
        keep
    });
    report.entities.extend(edits.added.into_iter().map(|added| {
        Detection::manual(
            ByteSpan {
                start: added.start,
                end: added.end,
            },
            added.category,
        )
    }));
    report.entities.sort_by_key(Detection::span);
    let mut end = 0;
    for entity in &report.entities {
        let span = entity.span();
        if span.start < end
            || span.start >= span.end
            || draft
                .text()
                .get(span.start..span.end)
                .is_none_or(|text| text.trim() != text)
        {
            return Err(Error::InvalidReview);
        }
        end = span.end;
    }
    if report.entities.is_empty() {
        return Err(Error::NoSubstitutions);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anonym_core::inference::{EntitySpan, InferenceError, InferenceInput};
    use std::fs;

    struct Fixture;
    impl InferenceEngine for Fixture {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(vec![])
        }
    }

    fn edits() -> ReviewEdits {
        ReviewEdits {
            excluded: vec![],
            added: vec![],
        }
    }

    #[test]
    fn review_gates_export_and_binds_original_dictionary_and_artifact() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.TXT");
        let output = root.path().join("output.txt");
        let input = "\u{feff}Éloïse 📎\r\nContact synthetic@bureau.invalid.";
        fs::write(&source, input).unwrap();
        let mut workspace = Workspace::default();
        assert!(!workspace.needs_close_confirmation());
        let draft = Draft::detect(&source, &mut Fixture).unwrap();
        let token = workspace.begin(draft).unwrap();
        let review = workspace.review(Some(&token)).unwrap().unwrap();
        assert!(review.text.starts_with("Éloïse 📎\r\n"));
        assert_eq!(review.entities.len(), 1);
        assert!(workspace.needs_close_confirmation());
        assert!(workspace.sessions().is_empty());
        assert_eq!(
            workspace.export_proposal(&token, 0).unwrap_err(),
            Error::ReviewPending
        );
        assert!(matches!(
            workspace.approve("old", edits()),
            Err(Error::ReviewExpired)
        ));
        let span = |start, end| ManualSpan {
            start,
            end,
            category: Category::Person,
        };
        let invalid = |added| ReviewEdits {
            excluded: vec![],
            added,
        };
        assert!(matches!(
            workspace.approve(&token, invalid(vec![span(1, 7)])),
            Err(Error::InvalidReview)
        ));
        assert!(matches!(
            workspace.approve(&token, invalid(vec![span(0, 8), span(0, 8)])),
            Err(Error::InvalidReview)
        ));
        assert!(matches!(
            workspace.approve(
                &token,
                ReviewEdits {
                    excluded: vec![0],
                    added: vec![]
                }
            ),
            Err(Error::NoSubstitutions)
        ));
        let approved = workspace
            .approve(
                &token,
                ReviewEdits {
                    excluded: vec![0],
                    added: vec![span(0, "Éloïse".len())],
                },
            )
            .unwrap();
        assert_eq!(approved.summary.masked_count, 1);
        assert!(matches!(
            workspace.approve(&token, edits()),
            Err(Error::ReviewExpired)
        ));
        let selection = workspace.select(Some(token.clone())).unwrap();
        assert_eq!(
            workspace
                .use_export(&token, selection, |_| Ok(()))
                .unwrap_err(),
            Error::NotExported
        );
        assert!(matches!(
            workspace.export_destination(&token, selection, &source),
            Err(Error::OriginalDestination)
        ));
        let alias = root.path().join("alias.txt");
        fs::hard_link(&source, &alias).unwrap();
        assert!(matches!(
            workspace.export_destination(&token, selection, &alias),
            Err(Error::OriginalDestination)
        ));
        let destination = workspace
            .export_destination(&token, selection, &output)
            .unwrap();
        assert!(
            workspace
                .export(&token, selection, destination)
                .unwrap()
                .exported
        );
        let emitted = fs::read_to_string(&output).unwrap();
        assert!(emitted.contains("synthetic@bureau.invalid"));
        assert!(!emitted.contains("Éloïse"));
        assert_eq!(
            workspace
                .restore(&token, selection, &emitted)
                .unwrap()
                .plain_text,
            input
        );
        workspace.use_export(&token, selection, |_| Ok(())).unwrap();
        // Dropping and recreating a file with identical bytes invalidates its identity.
        let original_output = root.path().join("published.txt");
        fs::rename(&output, original_output).unwrap();
        fs::write(&output, &emitted).unwrap();
        assert_eq!(
            workspace
                .use_export(&token, selection, |_| Ok(()))
                .unwrap_err(),
            Error::ArtifactChanged
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), input);
        workspace.delete(&token).unwrap();
        assert!(!workspace.needs_close_confirmation());
        assert!(matches!(
            workspace.restore(&token, selection, &emitted),
            Err(Error::StaleSelection)
        ));
    }

    #[test]
    fn separate_sessions_reject_stale_selection_leases() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::default();
        let mut entries = Vec::new();
        for (index, address) in ["synthetic@first.invalid", "synthetic@second.invalid"]
            .iter()
            .enumerate()
        {
            let file = root.path().join(format!("{index}.txt"));
            fs::write(&file, format!("Contact : {address}.")).unwrap();
            let token = workspace
                .begin(Draft::detect(&file, &mut Fixture).unwrap())
                .unwrap();
            workspace.approve(&token, edits()).unwrap();
            entries.push(token);
        }
        let old = workspace.select(Some(entries[0].clone())).unwrap();
        let output = root.path().join("export.txt");
        let emitted = workspace
            .sessions
            .get(&entries[0])
            .unwrap()
            .artifact
            .bytes
            .clone();
        let current = workspace.select(Some(entries[1].clone())).unwrap();
        let emitted = std::str::from_utf8(&emitted).unwrap();
        assert!(matches!(
            workspace.export_destination(&entries[0], old, &output),
            Err(Error::StaleSelection)
        ));
        assert!(!output.exists());
        assert!(matches!(
            workspace.restore(&entries[0], old, emitted),
            Err(Error::StaleSelection)
        ));
        assert_eq!(
            workspace
                .restore(&entries[1], current, emitted)
                .unwrap()
                .restored_count,
            0
        );
    }

    #[test]
    fn unsupported_invalid_and_failed_inference_create_no_review() {
        let root = tempfile::tempdir().unwrap();
        let office = root.path().join("synthetic.docx");
        fs::write(&office, b"test").unwrap();
        assert!(matches!(
            Draft::detect(&office, &mut Fixture),
            Err(Error::UnsupportedFile)
        ));
        let bytes = root.path().join("synthetic.txt");
        fs::write(&bytes, b"\xff\xfe").unwrap();
        assert!(matches!(
            Draft::detect(&bytes, &mut Fixture),
            Err(Error::InvalidEncoding)
        ));
        struct Fail;
        impl InferenceEngine for Fail {
            fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
                Err(InferenceError::Execution)
            }
        }
        fs::write(&bytes, b"Contact : synthetic@exemple.invalid.").unwrap();
        assert!(matches!(
            Draft::detect(&bytes, &mut Fail),
            Err(Error::InferenceFailed)
        ));
    }
}
