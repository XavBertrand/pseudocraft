//! "Écrire à l'IA": the message is a names review like a document's, held in
//! memory. It is copied, never exported, and only its new correspondences are
//! saved, before the text reaches the clipboard.
use super::{Approval, Error, Review, ReviewEdits, Selection, Workspace};
use anonym_service::{Message, MessageQuestion, TxtDraft, message_suspects};
use serde::Serialize;
use std::collections::BTreeSet;
use zeroize::Zeroizing;

/// What the screen needs besides the review itself. Holds text: never logged.
#[derive(Serialize)]
pub(in crate::experimental) struct Prepared {
    pub(super) review: Review,
    pub(super) questions: Vec<MessageQuestion>,
    /// Words left readable which the user must still decide about.
    pub(super) suspects: Vec<String>,
    /// Replacement names of the case which were typed, and are kept.
    pub(super) kept: Vec<String>,
}

pub(super) struct Session {
    token: String,
    /// A question about the typed text is still open.
    unanswered: bool,
    /// Words already asked about the typed text.
    settled: BTreeSet<String>,
    /// The message already copied, to copy it again: stamp and text.
    copied: Option<(String, Zeroizing<String>)>,
}

impl Workspace {
    pub(super) fn reviewing_message(&self) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|operation| operation.draft.is_message())
    }

    /// A new preparation replaces the message being reviewed, never a document.
    pub(in crate::experimental) fn discard_message(
        &mut self,
        selection: &Selection,
    ) -> Result<(), Error> {
        self.require_selection(selection)?;
        if self.reviewing_message() {
            self.operation = None;
        }
        self.message = None;
        if self.operation.is_some() {
            return Err(Error::ReviewPending);
        }
        Ok(())
    }

    /// The message as the engine must read it, against the case as it is now.
    pub(in crate::experimental) fn message_text(
        &self,
        selection: &Selection,
        revision: &str,
        typed: &str,
        answers: &[anonym_service::MessageAnswer],
    ) -> Result<Message, Error> {
        self.require_selection(selection)?;
        Ok(self
            .store()?
            .message_text(&selection.case_id, revision, typed, answers)?)
    }

    pub(in crate::experimental) fn begin_message(
        &mut self,
        selection: &Selection,
        revision: String,
        draft: TxtDraft,
        message: Message,
    ) -> Result<Prepared, Error> {
        // What the engine left readable although the case replaces it.
        let actions = self.store()?.message_actions(&draft, &message)?;
        let mut review = self.begin(selection, revision, draft)?;
        let token = review.token.clone();
        if !actions.is_empty() {
            let names = review.names.as_ref().ok_or(Error::Integrity)?;
            let revision = names.revision.clone();
            review = self
                .decide_names(selection, &token, &revision, actions, &[])?
                .review;
        }
        let suspects = message_suspects(
            review.names.as_ref().ok_or(Error::Integrity)?,
            &message.settled,
        );
        self.message = Some(Session {
            token,
            unanswered: !message.questions.is_empty(),
            settled: message.settled,
            copied: None,
        });
        Ok(Prepared {
            review,
            questions: message.questions,
            suspects,
            kept: message.kept,
        })
    }

    /// The text to put on the clipboard, once the same checks as for a file
    /// have passed and the new correspondences are saved.
    pub(in crate::experimental) fn copy_message(
        &mut self,
        selection: &Selection,
        token: &str,
        edits: ReviewEdits,
        left: &BTreeSet<String>,
        stamp: &str,
    ) -> Result<Zeroizing<String>, Error> {
        self.require_selection(selection)?;
        let session = self
            .message
            .as_ref()
            .filter(|session| session.token == token)
            .ok_or(Error::ReviewExpired)?;
        if let Some((copied, text)) = &session.copied {
            return if copied == stamp {
                Ok(text.clone())
            } else {
                Err(Error::ReviewExpired)
            };
        }
        if session.unanswered {
            return Err(Error::ReviewPending);
        }
        let settled = session.settled.clone();
        let operation = self.operation(selection, token)?;
        if !operation.draft.is_message() {
            return Err(Error::OperationUnavailable);
        }
        let revision = operation.revision_id.clone();
        let map = self
            .store()?
            .names_review(&operation.draft, &operation.name_decisions)?
            .map;
        // A word which may be a name is never copied without a choice.
        if message_suspects(&map, &settled)
            .iter()
            .any(|w| !left.contains(w))
        {
            return Err(Error::ReviewPending);
        }
        let Approval::Approved(approved) =
            self.approve_review(selection, token, edits, false, Some(stamp))?
        else {
            return Err(Error::InvalidReview);
        };
        let text = Zeroizing::new(approved.text);
        let draft = self
            .operation
            .as_mut()
            .and_then(|operation| operation.approved.take())
            .ok_or(Error::ReviewExpired)?;
        // Saved first: a refusal leaves the clipboard as it was.
        self.write_store()?
            .commit_message(&selection.case_id, &revision, &draft)?;
        self.operation = None;
        if let Some(session) = &mut self.message {
            session.copied = Some((stamp.to_owned(), text.clone()));
        }
        Ok(text)
    }
}
