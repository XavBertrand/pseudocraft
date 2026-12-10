use super::*;

pub(super) fn validate_canonical_labels(
    plan: &ReviewPlan,
    report: &DetectionReport,
    edits: &ReviewEdits,
) -> Result<(), Error> {
    let labels = &edits.canonical_labels;
    if labels.len() > report.entities.len() {
        return Err(Error::InvalidReview);
    }
    let mut keys = BTreeSet::new();
    for CanonicalLabel { target, label } in labels {
        if label.is_empty()
            || label.trim() != label
            || label.chars().count() > 180
            || label.chars().any(|c| {
                c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return Err(Error::InvalidReview);
        }
        let key = match target {
            MappingTarget::Existing { group } => {
                let present = plan
                    .proposed
                    .iter()
                    .any(|proposal| proposal.group == *group)
                    || plan.pending.iter().any(|pending| {
                        pending
                            .candidates
                            .iter()
                            .any(|candidate| candidate.id == *group)
                    });
                if !present {
                    return Err(Error::InvalidReview);
                }
                (Some(*group), None)
            }
            MappingTarget::New { anchor } | MappingTarget::Replacement { anchor, .. } => {
                if !edits
                    .mapping
                    .iter()
                    .any(|mapping| mapping.span == *anchor && mapping.target == *target)
                {
                    return Err(Error::InvalidReview);
                }
                (None, Some(*anchor))
            }
        };
        if !keys.insert(key) {
            return Err(Error::InvalidReview);
        }
    }
    Ok(())
}
