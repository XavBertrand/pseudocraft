//! Convert explicit webview controls to sealed, source-bound core choices.
use super::{
    BTreeMap, BTreeSet, ByteSpan, Deserialize, DetectionReport, Error, ReviewEdits, Serialize,
    Store, TxtDraft,
};
use crate::experimental::nemo_engine::{ReviewStage, review_step_error};
use anonym_core::txt::lexical_components::{ComponentClass, LexicalKind};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Scope {
    index: usize,
    members: Vec<ByteSpan>,
    can_confirm: bool,
    can_protect: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    scope: usize,
    action: Action,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Given,
    Surname,
    Protect,
}

pub(super) fn scopes(draft: &TxtDraft) -> Result<(Option<Vec<Scope>>, Option<usize>), Error> {
    if !draft.is_hybrid() {
        return Ok((None, None));
    }
    let (plan, _) = draft.hybrid_lexical_plan().map_err(|error| {
        let cause = super::export_cause(&error);
        review_step_error(
            draft.report().nemo_profile().is_some(),
            ReviewStage::LexicalPlan,
            cause,
            error.into(),
        )
    })?;
    let automatic = plan.occurrences.len();
    let kinds = plan
        .residual
        .iter()
        .map(|r| (r.span, r.kind))
        .collect::<BTreeMap<_, _>>();
    Ok((
        Some(
            plan.review_scopes
                .into_iter()
                .enumerate()
                .map(|(index, members)| {
                    let can_confirm = members
                        .iter()
                        .all(|span| kinds.get(span) == Some(&LexicalKind::ReviewNature));
                    let can_protect = members.iter().all(|span| {
                        matches!(
                            kinds.get(span),
                            Some(LexicalKind::ReviewNature | LexicalKind::ReviewBoundary)
                        )
                    });
                    Scope {
                        index,
                        members,
                        can_confirm,
                        can_protect,
                    }
                })
                .collect(),
        ),
        Some(automatic),
    ))
}

pub(super) fn prepare(
    store: &Store,
    draft: &TxtDraft,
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
    {
        return Err(Error::InvalidReview);
    }
    let (plan, revision) = draft.hybrid_lexical_plan()?;
    let mut seen = BTreeSet::new();
    let mut approvals = Vec::new();
    let mut protections = Vec::new();
    for choice in edits.lexical_choices {
        if choice.scope >= plan.review_scopes.len() || !seen.insert(choice.scope) {
            return Err(Error::InvalidReview);
        }
        match choice.action {
            Action::Given => approvals.push(revision.confirm(choice.scope, ComponentClass::Given)),
            Action::Surname => {
                approvals.push(revision.confirm(choice.scope, ComponentClass::Surname))
            }
            Action::Protect => protections.push(revision.protect(choice.scope)),
        }
    }
    Ok(store.prepare_hybrid_export(draft, &approvals, &protections, &edits.decisions)?)
}
