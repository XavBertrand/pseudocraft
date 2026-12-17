//! One deterministic overlap policy for candidate seeds, propagation and review.
use super::{Category, Detection, DetectionSource, detection::Form};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Reconciliation {
    pub automatic: Vec<Detection>,
    pub review: Vec<Detection>,
}

fn priority(item: &Detection) -> u8 {
    match (item.source, &item.identity) {
        (DetectionSource::Manual, _) => 6,
        (DetectionSource::Rule, _) if item.category.requires_masking() => 5,
        (DetectionSource::Rule, _) => 4,
        (DetectionSource::Model, _) if structured(item.category) => 3,
        (DetectionSource::Propagation, Some(identity)) if identity.form != Form::Full => 2,
        (DetectionSource::Model, _) => 1,
        _ => 0,
    }
}

fn width_key(item: &Detection) -> isize {
    let bytes = (item.span.end - item.span.start) as isize;
    if matches!(item.category, Category::Person | Category::Organization)
        && item.source != DetectionSource::Propagation
    {
        bytes
    } else {
        -bytes
    }
}

pub(super) fn reconcile(
    mut candidates: Vec<Detection>,
    mut record: impl FnMut(&Detection, Option<&Detection>),
) -> Reconciliation {
    candidates.sort_by(|a, b| {
        priority(b)
            .cmp(&priority(a))
            .then_with(|| {
                // Rule and propagation priorities carry no calibrated score.
                // Compare native scores only for two outputs of the model.
                if a.source == DetectionSource::Model && b.source == DetectionSource::Model {
                    b.confidence.0.total_cmp(&a.confidence.0)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| {
                (width_key(a), a.span, a.category, &a.identity).cmp(&(
                    width_key(b),
                    b.span,
                    b.category,
                    &b.identity,
                ))
            })
    });
    let mut accepted = BTreeMap::<usize, Detection>::new();
    let mut conflicts = Vec::new();
    let mut competing = BTreeSet::new();
    for candidate in candidates {
        let overlaps: Vec<_> = accepted
            .range(..candidate.span.end)
            .rev()
            .map(|(_, item)| item)
            .take_while(|item| item.span.end > candidate.span.start)
            .collect();
        if let Some(winner) = overlaps.first() {
            record(&candidate, Some(winner));
            for other in overlaps {
                // If two independently verified critical rules cross, dropping
                // either exact candidate could leave sensitive bytes in clear.
                // Keep both separate for review; do not invent a union type.
                if candidate.source == DetectionSource::Rule
                    && other.source == DetectionSource::Rule
                    && candidate.category.requires_masking()
                    && other.category.requires_masking()
                    && !(other.span.start <= candidate.span.start
                        && candidate.span.end <= other.span.end)
                {
                    if competing.insert((other.span, other.category)) {
                        conflicts.push(other.clone());
                    }
                    if competing.insert((candidate.span, candidate.category)) {
                        conflicts.push(candidate.clone());
                    }
                }
            }
        } else {
            record(&candidate, None);
            accepted.insert(candidate.span.start, candidate);
        }
    }
    let automatic = accepted
        .into_values()
        .filter(|item| !competing.contains(&(item.span, item.category)))
        .collect();
    conflicts.sort_by_key(|item| (item.span, item.category));
    Reconciliation {
        automatic,
        review: conflicts,
    }
}

pub(super) fn structured(category: Category) -> bool {
    matches!(
        category,
        Category::Email
            | Category::PhoneNumber
            | Category::Iban
            | Category::CreditCard
            | Category::BankAccount
            | Category::Passport
            | Category::LicensePlate
            | Category::EmployeeId
            | Category::StudentId
            | Category::DrivingLicence
            | Category::IdentityCard
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::txt::{ByteSpan, Confidence};

    fn hit(
        start: usize,
        end: usize,
        category: Category,
        source: DetectionSource,
        score: f32,
    ) -> Detection {
        Detection {
            span: ByteSpan { start, end },
            category,
            source,
            confidence: Confidence(score),
            identity: None,
        }
    }

    #[test]
    fn exact_duplicates_and_interior_predictions_keep_the_critical_rule_and_adjacent_values() {
        let expected = vec![
            hit(0, 10, Category::Iban, DetectionSource::Rule, 0.1),
            hit(10, 20, Category::Person, DetectionSource::Model, 0.9),
        ];
        let mut candidates = expected.clone();
        candidates.extend([
            hit(2, 8, Category::Person, DetectionSource::Model, 0.99),
            hit(10, 20, Category::Person, DetectionSource::Model, 0.9),
        ]);
        for _ in 0..candidates.len() {
            let result = reconcile(candidates.clone(), |_, _| {});
            assert!(result.automatic == expected);
            assert!(result.review.is_empty());
            candidates.rotate_right(1);
        }
    }

    #[test]
    fn a_partial_verified_critical_conflict_is_never_silently_excluded() {
        let expected = vec![
            hit(0, 10, Category::Iban, DetectionSource::Rule, 1.0),
            hit(8, 15, Category::EmployeeId, DetectionSource::Rule, 1.0),
        ];
        for candidates in [expected.clone(), expected.iter().rev().cloned().collect()] {
            let result = reconcile(candidates, |_, _| {});
            assert!(result.automatic.is_empty());
            assert!(result.review == expected);
        }
    }
}
