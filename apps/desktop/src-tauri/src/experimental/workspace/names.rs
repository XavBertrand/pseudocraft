//! The name dictionary review: decisions about names recompute, in one step,
//! the name map and the standard review that depends on them.
use super::{
    DetectionReport, Error, Review, ReviewDecision, ReviewEdits, Selection, Store, TxtDraft,
    Workspace, review_view_with_report,
};
use anonym_service::{NameAction, carry_decisions};
use serde::Serialize;

/// Name decisions accepted in one review; bounded like other manual edits.
const MAX_NAME_DECISIONS: usize = 4096;

#[derive(Serialize)]
pub(in crate::experimental) struct Passage {
    start: usize,
    end: usize,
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
