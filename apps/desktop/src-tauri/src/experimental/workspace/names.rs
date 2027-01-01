//! The name dictionary review: decisions about names recompute, in one step,
//! the name map and the standard review that depends on them.
use super::{
    DetectionReport, Error, HistoricalEdits, Review, ReviewDecision, ReviewEdits, ReviewOperation,
    Selection, Store, StoredReview, TxtDraft, Workspace, review_view_with_report,
};
use anonym_core::txt::ReviewBasis;
use anonym_service::{ExportError, NameAction, carry_decisions};
use serde::Serialize;

/// Name decisions accepted in one review; bounded like other manual edits.
const MAX_NAME_DECISIONS: usize = 4096;

#[derive(Serialize)]
pub(in crate::experimental) struct Passage {
    start: usize,
    end: usize,
}

#[derive(Serialize)]
pub(in crate::experimental) struct Left {
    left: Vec<Passage>,
    hidden: Vec<Passage>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::experimental) struct Decided {
    pub(super) review: Review,
    /// Standard answers aligned on the new review.
    pub(super) decisions: Vec<ReviewDecision>,
    /// Answers whose question changed or vanished; never applied elsewhere.
    pub(super) dropped_decisions: usize,
}

impl Workspace {
    /// What hiding a selection would mask. Nothing of the review changes.
    pub(in crate::experimental) fn hidden_passage(
        &self,
        selection: &Selection,
        token: &str,
        revision: &str,
        name_decisions: &[NameAction],
        start: usize,
        end: usize,
    ) -> Result<Vec<Passage>, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some() {
            return Err(Error::ReviewExpired);
        }
        if !operation.draft.is_names()
            || name_decisions.len() > MAX_NAME_DECISIONS
            || operation.names_revision.as_deref() != Some(revision)
        {
            return Err(Error::InvalidReview);
        }
        let spans =
            self.store()?
                .names_hidden_passage(&operation.draft, name_decisions, start, end)?;
        Ok(spans
            .into_iter()
            .map(|span| Passage {
                start: span.start,
                end: span.end,
            })
            .collect())
    }

    /// What leaving a sensitive value in clear would show. Nothing of the
    /// review changes.
    pub(in crate::experimental) fn left_value(
        &self,
        selection: &Selection,
        token: &str,
        revision: &str,
        name_decisions: &[NameAction],
        start: usize,
        end: usize,
    ) -> Result<Left, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some() {
            return Err(Error::ReviewExpired);
        }
        if !operation.draft.is_names()
            || name_decisions.len() > MAX_NAME_DECISIONS
            || operation.names_revision.as_deref() != Some(revision)
        {
            return Err(Error::InvalidReview);
        }
        let shown = self
            .store()?
            .names_left_value(&operation.draft, name_decisions, start, end)?;
        let passages = |spans: Vec<anonym_core::txt::ByteSpan>| {
            spans
                .into_iter()
                .map(|span| Passage {
                    start: span.start,
                    end: span.end,
                })
                .collect()
        };
        Ok(Left {
            left: passages(shown.left),
            hidden: passages(shown.hidden),
        })
    }

    /// Back to the names review of a saved copy, with every choice. The model
    /// does not run again: the saved inspection is planned once more, and a
    /// new export passes every guard.
    pub(super) fn reopen_names(
        &mut self,
        selection: &Selection,
        revision_id: String,
        draft: TxtDraft,
        serialized: &str,
    ) -> Result<Review, Error> {
        let stored: StoredReview =
            serde_json::from_str(serialized).map_err(|_| Error::Integrity)?;
        let name_decisions = stored.edits.name_decisions.clone();
        if name_decisions.len() > MAX_NAME_DECISIONS {
            return Err(Error::Integrity);
        }
        let next = match self.store()?.names_review(&draft, &name_decisions) {
            // The original is gone or changed: nothing is reviewed without it.
            Err(ExportError::File(_)) => return Err(Error::SourceChanged),
            // A saved choice no longer names anything in this review.
            Err(ExportError::Txt(anonym_core::txt::TxtError::InvalidSpan)) => {
                return Err(Error::HistoricalReviewConflict);
            }
            outcome => outcome?,
        };
        // Answers are given back to the very same questions, or not at all.
        let asked = |keys| -> Result<serde_json::Value, Error> {
            let mut keys = serde_json::to_value(keys).map_err(|_| Error::Integrity)?;
            let pending = keys["pending"].take();
            Ok(pending
                .as_array()
                .ok_or(Error::Integrity)?
                .iter()
                .map(|row| row[0].clone())
                .collect())
        };
        if asked(&stored.keys)? != asked(&next.plan.historical_keys())?
            || stored.edits.decisions.len() != next.plan.pending.len()
        {
            return Err(Error::HistoricalReviewConflict);
        }
        let historical_edits = HistoricalEdits {
            excluded: Vec::new(),
            added: Vec::new(),
            separated: Vec::new(),
            mapping: Vec::new(),
            iteration_proofs: Vec::new(),
            decisions: stored.edits.decisions.iter().copied().map(Some).collect(),
            reclassified: Vec::new(),
            merged: Vec::new(),
            canonical_labels: Vec::new(),
        };
        let mut view =
            review_view_with_report(selection, &revision_id, &draft, &next.plan, &next.standard)?;
        let names_revision = Some(next.map.revision.clone());
        view.names = Some(next.map);
        view.name_decisions = name_decisions.clone();
        view.historical_edits = Some(historical_edits.clone());
        self.operation = Some(ReviewOperation {
            revision_id,
            draft,
            plan: next.plan,
            approved: None,
            approved_diagnostic: None,
            last_refused_preparation: None,
            names_plan_ms: None,
            #[cfg(feature = "local-llm")]
            assistance_epoch: 0,
            legacy_basis: None,
            hybrid_display_report: Some(next.standard),
            name_decisions,
            names_revision,
            historical_edits: Some(historical_edits),
            suggested_spellings: Default::default(),
            grouped_alias_scopes: Default::default(),
        });
        Ok(view)
    }

    /// The accepted transcript of the open review, to be corrected.
    #[cfg(feature = "audio")]
    pub(in crate::experimental) fn audio_transcript_of(
        &mut self,
        selection: &Selection,
        token: &str,
    ) -> Result<
        (
            anonym_service::audio::AudioSession,
            std::collections::HashMap<u8, String>,
            anonym_service::audio::Recording,
        ),
        Error,
    > {
        self.operation(selection, token)?
            .draft
            .transcript()
            .ok_or(Error::TranscriptInvalid)
    }

    /// The text of the open review.
    #[cfg(feature = "audio")]
    pub(in crate::experimental) fn review_text(
        &mut self,
        selection: &Selection,
        token: &str,
    ) -> Result<String, Error> {
        Ok(self.operation(selection, token)?.draft.text().to_owned())
    }

    /// What the user decided on the open review of a transcript, and an
    /// inspection for the corrected one. The review stays open meanwhile.
    #[cfg(feature = "audio")]
    pub(in crate::experimental) fn audio_choices(
        &mut self,
        selection: &Selection,
        token: &str,
        decisions: &[ReviewDecision],
    ) -> Result<
        (
            anonym_service::Choices,
            anonym_service::TxtInspection,
            String,
        ),
        Error,
    > {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some() || !operation.draft.is_audio() {
            return Err(Error::ReviewExpired);
        }
        let store = self.store()?;
        let choices =
            store.names_choices(&operation.draft, &operation.name_decisions, decisions)?;
        let revision = store.case(&selection.case_id)?.active_revision;
        let inspection = store.txt_inspection(&selection.case_id, &revision)?;
        Ok((choices, inspection, revision))
    }

    /// The review of the corrected transcript takes the place of the open one,
    /// with the choices which follow. On any failure the open one stays.
    #[cfg(feature = "audio")]
    pub(in crate::experimental) fn replace_transcript(
        &mut self,
        selection: &Selection,
        token: &str,
        revision_id: String,
        mut draft: TxtDraft,
        choices: &anonym_service::Choices,
    ) -> Result<Review, Error> {
        draft.take_over(&self.operation(selection, token)?.draft);
        let carried = self.store()?.carry_choices(choices, &mut draft)?;
        let before = self.operation.take();
        let next = self
            .begin(selection, revision_id, draft)
            .and_then(|review| self.carried(selection, &review.token, carried));
        if next.is_err() {
            self.operation = before;
        }
        next
    }

    /// Puts the carried choices on the review just begun.
    #[cfg(feature = "audio")]
    fn carried(
        &mut self,
        selection: &Selection,
        token: &str,
        carried: anonym_service::Carried,
    ) -> Result<Review, Error> {
        let operation = self.operation(selection, token)?;
        let next = self
            .store()?
            .names_review(&operation.draft, &carried.actions)?;
        let historical_edits = HistoricalEdits {
            excluded: Vec::new(),
            added: Vec::new(),
            separated: Vec::new(),
            mapping: Vec::new(),
            iteration_proofs: Vec::new(),
            decisions: carried.answers,
            reclassified: Vec::new(),
            merged: Vec::new(),
            canonical_labels: Vec::new(),
        };
        let mut view = review_view_with_report(
            selection,
            &operation.revision_id,
            &operation.draft,
            &next.plan,
            &next.standard,
        )?;
        let names_revision = Some(next.map.revision.clone());
        view.names = Some(next.map);
        view.name_decisions = carried.actions.clone();
        view.historical_edits = Some(historical_edits.clone());
        view.check_again = carried.again;
        let operation = self.operation.as_mut().expect("checked operation");
        operation.plan = next.plan;
        operation.hybrid_display_report = Some(next.standard);
        operation.name_decisions = carried.actions;
        operation.names_revision = names_revision;
        operation.historical_edits = Some(historical_edits);
        Ok(view)
    }

    /// Replace the name decisions of the current review. `revision` is that of
    /// the name map the user saw.
    pub(in crate::experimental) fn decide_names(
        &mut self,
        selection: &Selection,
        token: &str,
        revision: &str,
        name_decisions: Vec<NameAction>,
        decisions: &[ReviewDecision],
    ) -> Result<Decided, Error> {
        let operation = self.operation(selection, token)?;
        if operation.approved.is_some() {
            return Err(Error::ReviewExpired);
        }
        if !operation.draft.is_names() || name_decisions.len() > MAX_NAME_DECISIONS {
            return Err(Error::InvalidReview);
        }
        if operation.names_revision.as_deref() != Some(revision) {
            return Err(Error::InvalidReview);
        }
        let store = self.store()?;
        // The same source and dictionary checks as for any names review.
        let next = store.names_review(&operation.draft, &name_decisions)?;
        let shown = operation
            .hybrid_display_report
            .as_ref()
            .ok_or(Error::Integrity)?;
        let (carried, dropped_decisions) = carry_decisions(
            (shown, &operation.plan),
            decisions,
            (&next.standard, &next.plan),
        )?;
        let mut review = review_view_with_report(
            selection,
            &operation.revision_id,
            &operation.draft,
            &next.plan,
            &next.standard,
        )?;
        let names_revision = Some(next.map.revision.clone());
        review.names = Some(next.map);
        review.name_decisions = name_decisions.clone();
        let operation = self.operation.as_mut().expect("checked operation");
        operation.names_revision = names_revision;
        operation.plan = next.plan;
        operation.hybrid_display_report = Some(next.standard);
        operation.name_decisions = name_decisions;
        Ok(Decided {
            review,
            decisions: carried,
            dropped_decisions,
        })
    }
}

/// What a saved copy keeps of the sealed inspection, to reopen this review.
pub(super) fn basis(inspection: &DetectionReport) -> Result<ReviewBasis, Error> {
    Ok(ReviewBasis::capture_names(inspection).map_err(ExportError::from)?)
}

/// Seal the approved choices. A names review takes standard decisions and the
/// name decisions its projection was computed with, nothing else.
pub(super) fn prepare(
    store: &Store,
    draft: &TxtDraft,
    current: &[NameAction],
    edits: ReviewEdits,
) -> Result<DetectionReport, Error> {
    if !edits.excluded.is_empty()
        || !edits.separated.is_empty()
        || !edits.added.is_empty()
        || !edits.mapping.is_empty()
        || !edits.iteration_proofs.is_empty()
        || !edits.reclassified.is_empty()
        || !edits.merged.is_empty()
        || !edits.canonical_labels.is_empty()
        || !edits.unassigned.is_empty()
        || edits.name_decisions != current
    {
        return Err(Error::InvalidReview);
    }
    Ok(store.prepare_names_actions(draft, current, &edits.decisions)?)
}
