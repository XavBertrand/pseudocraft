//! The Word document whose real names are being put back. Its path and what was
//! read of it stay here: the screen holds a number, and the number of another
//! dossier or of an earlier document is refused.

use super::{Error, Selection, Workspace};
use anonym_service::{Leftover, Untreated, WordRestoreDraft, WordRestoreReport};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) struct Session {
    token: u32,
    held: Held,
}

enum Held {
    /// A document given to the import, waiting for what to do with it.
    Asked(PathBuf),
    Read {
        draft: Box<WordRestoreDraft>,
        saved: Option<PathBuf>,
    },
}

#[derive(Serialize)]
pub struct Value {
    value: String,
    count: u32,
}

#[derive(Serialize)]
pub struct Doubt {
    id: usize,
    before: String,
    written: String,
    after: String,
    choices: Vec<String>,
    /// A replacement and its real value.
    links: Vec<(String, String)>,
}

/// A replacement still in the copy, in its sentence.
#[derive(Serialize)]
pub struct Remaining {
    before: String,
    written: String,
    after: String,
}

fn remaining(found: &[Leftover]) -> Vec<Remaining> {
    found
        .iter()
        .map(|l| Remaining {
            before: l.before.clone(),
            written: l.written.clone(),
            after: l.after.clone(),
        })
        .collect()
}

#[derive(Serialize)]
pub struct Left {
    kind: &'static str,
    count: u32,
}

#[derive(Serialize)]
pub struct View {
    token: u32,
    name: String,
    values: Vec<Value>,
    doubts: Vec<Doubt>,
    untreated: Vec<Left>,
    remaining: Vec<Remaining>,
    conflicts: u32,
}

/// The doubt the user took, and which of its values.
#[derive(Clone, Copy, Deserialize)]
pub struct Answer {
    id: usize,
    choice: usize,
}

#[derive(Serialize)]
pub struct Saved {
    remaining: Vec<Remaining>,
    conflicts: u32,
}

fn view(token: u32, source: &Path, report: &WordRestoreReport) -> View {
    View {
        token,
        name: source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        values: report
            .values
            .iter()
            .map(|(value, count)| Value {
                value: value.clone(),
                count: *count,
            })
            .collect(),
        doubts: report
            .doubts
            .iter()
            .map(|d| Doubt {
                id: d.id,
                before: d.before.clone(),
                written: d.written.clone(),
                after: d.after.clone(),
                choices: d.choices.clone(),
                links: d.links.clone(),
            })
            .collect(),
        untreated: report
            .untreated
            .iter()
            .filter_map(|&(kind, count)| {
                let kind = match kind {
                    Untreated::Image => "image",
                    // The small picture of the first page is not worth a word.
                    Untreated::Thumbnail => return None,
                    Untreated::EmbeddedObject => "embedded_object",
                    Untreated::ChartWorkbook => "chart_workbook",
                    Untreated::UnreadPart => "unread_part",
                    Untreated::Signature => "signature",
                };
                Some(Left { kind, count })
            })
            .collect(),
        remaining: remaining(&report.remaining),
        conflicts: report.conflicts,
    }
}

impl Workspace {
    fn hold(&mut self, held: Held) -> Result<u32, Error> {
        self.word_token = self
            .word_token
            .checked_add(1)
            .ok_or(Error::ProcessingFailed)?;
        let token = self.word_token;
        self.word = Some(Session { token, held });
        Ok(token)
    }

    fn held(&mut self, selection: &Selection, token: u32) -> Result<&mut Held, Error> {
        self.require_selection(selection)?;
        self.word
            .as_mut()
            .filter(|session| session.token == token)
            .map(|session| &mut session.held)
            .ok_or(Error::ReviewExpired)
    }

    fn head(&self, selection: &Selection) -> Result<String, Error> {
        self.require_selection(selection)?;
        Ok(self.store()?.case(&selection.case_id)?.active_revision)
    }

    /// Where a dropped document goes: to the restoration, or to the import.
    pub fn set_word_drop(&mut self, selection: &Selection, on: bool) -> Result<(), Error> {
        self.require_selection(selection)?;
        self.word_drop = on;
        Ok(())
    }

    pub fn takes_word_drop(&self, selection: &Selection) -> bool {
        self.require_selection(selection).is_ok() && self.word_drop
    }

    /// Whether an import must ask first. A document which cannot be checked
    /// goes on to the import, which only ever hides.
    pub fn holds_word(&self, selection: &Selection, path: &Path) -> bool {
        self.require_selection(selection).is_ok()
            && self.store().is_ok_and(|store| {
                store
                    .holds_pseudonyms(&selection.case_id, path)
                    .unwrap_or(false)
            })
    }

    pub fn ask_about_word(&mut self, selection: &Selection, path: &Path) -> Result<u32, Error> {
        self.require_selection(selection)?;
        self.hold(Held::Asked(path.to_owned()))
    }

    pub fn asked_word(&mut self, selection: &Selection, token: u32) -> Result<PathBuf, Error> {
        match self.held(selection, token)? {
            Held::Asked(path) => Ok(path.clone()),
            Held::Read { .. } => Err(Error::ReviewExpired),
        }
    }

    pub fn restore_word(&mut self, selection: &Selection, path: &Path) -> Result<View, Error> {
        let head = self.head(selection)?;
        let draft = self
            .store()?
            .inspect_word_restore(&selection.case_id, &head, path)?;
        let mut shown = view(0, draft.source(), &draft.report);
        shown.token = self.hold(Held::Read {
            draft: Box::new(draft),
            saved: None,
        })?;
        Ok(shown)
    }

    /// The folder of the document, and the name its restored copy is offered.
    pub fn word_destination(
        &mut self,
        selection: &Selection,
        token: u32,
    ) -> Result<(PathBuf, String), Error> {
        let Held::Read { draft, .. } = self.held(selection, token)? else {
            return Err(Error::ReviewExpired);
        };
        let source = draft.source();
        let stem = source
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Document".into());
        Ok((
            source.parent().unwrap_or(source).to_owned(),
            format!("{stem} (noms rétablis).docx"),
        ))
    }

    pub fn save_word(
        &mut self,
        selection: &Selection,
        token: u32,
        destination: &Path,
        answers: &[Answer],
        replace: bool,
    ) -> Result<Saved, Error> {
        let head = self.head(selection)?;
        let accepted: BTreeMap<usize, usize> = answers.iter().map(|a| (a.id, a.choice)).collect();
        let Some(Session {
            token: current,
            held: Held::Read { draft, saved },
        }) = self.word.as_mut()
        else {
            return Err(Error::ReviewExpired);
        };
        if *current != token {
            return Err(Error::ReviewExpired);
        }
        let store = self
            .store
            .as_ref()
            .filter(|_| self.recovered)
            .ok_or(Error::StorageUnavailable)?;
        *saved = None;
        let report = store.write_word_restore(draft, &head, destination, &accepted, replace)?;
        *saved = Some(destination.to_owned());
        Ok(Saved {
            remaining: remaining(&report.remaining),
            conflicts: report.conflicts,
        })
    }

    pub fn saved_word(&mut self, selection: &Selection, token: u32) -> Result<PathBuf, Error> {
        match self.held(selection, token)? {
            Held::Read { saved, .. } => saved.clone().ok_or(Error::NotExported),
            Held::Asked(_) => Err(Error::ReviewExpired),
        }
    }
}
