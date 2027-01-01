//! A second reading of a Word text, where paragraphs and cells follow one
//! another as lines do. Same length, so every position holds. It only adds, and
//! each addition lies within one passage: a label and its value, the lines
//! under a street, a company announced by the line above. Only the user's
//! choice to leave a value holds against it.
use super::{Occurrence, Policy, Values};
use crate::txt::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError,
    nominal_dictionary::{clear::ClearReason, standard_policy::ValueKind, wrapped::Hidden},
    rules,
};
use regex::Regex;
use std::sync::LazyLock;

/// The text with "space, break" for each blank line between two passages.
fn joined(text: &str, passages: &[ByteSpan]) -> String {
    let mut joined = text.as_bytes().to_vec();
    for pair in passages.windows(2) {
        let (from, to) = (pair[0].end, pair[1].start);
        if text.get(from..to) == Some("\n\n") {
            joined[from] = b' ';
        }
    }
    String::from_utf8(joined).expect("one ASCII byte for another")
}

/// A title of the document, which is no company.
fn heading(written: &str) -> bool {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?i:article|titre|chapitre|section|annexe)\b").expect("static heading")
    });
    HEADING.is_match(written)
}

/// An employee number alone in the passage under its label, with no colon to
/// say so.
pub(super) fn numbers_under_a_label(text: &str, passages: &[ByteSpan]) -> Vec<ByteSpan> {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?i:(?:n[°º][\p{Zs}]*(?:de[\p{Zs}]+)?)?matricule",
            r"(?:[\p{Zs}]+(?:rh|salarié))?)[\p{Zs}]*[:=]?$",
        ))
        .expect("static label")
    });
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Z0-9][A-Z0-9._/-]{2,23}$").expect("static number"));
    passages
        .windows(2)
        .filter(|pair| LABEL.is_match(text[pair[0].start..pair[0].end].trim()))
        .filter_map(|pair| {
            let written = &text[pair[1].start..pair[1].end];
            let value = written.trim();
            let start = pair[1].start + (written.len() - written.trim_start().len());
            (NUMBER.is_match(value) && value.contains(|c: char| c.is_ascii_digit())).then(|| {
                ByteSpan {
                    start,
                    end: start + value.len(),
                }
            })
        })
        .collect()
}

/// The ranges already decided, which nothing added may touch.
struct Taken<'a> {
    passages: &'a [ByteSpan],
    spans: Vec<ByteSpan>,
}

impl Taken<'_> {
    /// Whether `span` lies within one passage.
    fn inside(&self, span: ByteSpan) -> bool {
        let after = self.passages.partition_point(|p| p.end < span.end);
        self.passages
            .get(after)
            .is_some_and(|p| p.start <= span.start)
    }

    /// Whether `span` is new and within one passage; then it is taken.
    fn takes(&mut self, span: ByteSpan) -> bool {
        let free = self.inside(span)
            && !self
                .spans
                .iter()
                .any(|t| t.start < span.end && span.start < t.end);
        if free {
            self.spans.push(span);
        }
        free
    }
}

fn decided(
    standard: &DetectionReport,
    policy: &Policy,
    wrapped: &Hidden,
    occurrences: &[Occurrence],
) -> Vec<ByteSpan> {
    standard
        .entities
        .iter()
        .chain(&standard.identifier_reviews)
        .chain(&wrapped.whole)
        .map(|d| d.span)
        .chain(policy.slots.iter().map(|s| s.span))
        .chain(
            policy
                .kept
                .iter()
                .filter(|k| k.1 == ClearReason::UserKept)
                .map(|k| k.0),
        )
        .chain(policy.user_kept.iter().map(|k| k.0))
        .chain(policy.masked.iter().copied())
        .chain(occurrences.iter().flat_map(|o| &o.parts).map(|p| p.span))
        .chain(wrapped.pieces.iter().copied())
        .chain(wrapped.lines.iter().copied())
        .chain(wrapped.asked.iter().copied())
        .collect()
}

/// Adds to the first reading what the second one finds. The caller then hides
/// the pieces and the lines, and asks the rest, as for the first.
pub(super) fn add(
    values: &Values<'_>,
    text: &str,
    mut before: DetectionReport,
    standard: &mut DetectionReport,
    policy: &mut Policy,
    wrapped: &mut Hidden,
) -> Result<(), TxtError> {
    let passages = &values.report.passages;
    let view = joined(text, passages);
    let mut taken = Taken {
        passages,
        spans: decided(standard, policy, wrapped, values.occurrences),
    };
    let first = taken.spans.len();
    // What the inspection's rules of labels only see line after line. Names are
    // not read again.
    let mut held = Taken {
        passages,
        spans: before
            .entities
            .iter()
            .chain(&before.identifier_reviews)
            .map(|d| d.span)
            .collect(),
    };
    before.entities.extend(
        rules::detections_observed(&view, None)
            .into_iter()
            .filter(|d| d.category != Category::Person && held.takes(d.span)),
    );
    before.entities.sort_by_key(Detection::span);
    let mut automatic = Vec::new();
    let mut theirs = Vec::new();
    // By the rules alone first, so that a proposal of the model never makes
    // readable what they hide without it; then as the proposals shape it.
    for rules_only in [true, false] {
        let again = Values {
            limits: passages,
            rules_only,
            ..*values
        };
        let mut rows = before.clone();
        let (mut second, under, _) = again.read(&view, &mut rows)?;
        let company = |span: ByteSpan| !heading(&text[span.start..span.end]);

        for (into, from) in [
            (&mut standard.entities, rows.entities),
            (&mut standard.identifier_reviews, rows.identifier_reviews),
        ] {
            for row in from {
                if row.category != Category::Person
                    && (row.category != Category::Organization || company(row.span))
                    && taken.takes(row.span)
                {
                    if rows.keepable_remainders.contains(&row.span) {
                        standard.keepable_remainders.insert(row.span);
                    }
                    into.push(row);
                }
            }
        }
        for slot in second.slots.drain(..) {
            if (slot.kind != ValueKind::Organization || company(slot.span))
                && taken.takes(slot.span)
            {
                policy.slots.push(slot);
            }
        }
        // A value the user left is listed twice: in clear, and as left by them.
        let mut left = Vec::new();
        for kept in second.kept.drain(..) {
            if kept.1 != ClearReason::UserKept {
                if taken.inside(kept.0) {
                    automatic.push(kept);
                }
            } else if taken.takes(kept.0) {
                left.push(kept.0);
                theirs.push(kept.0);
                policy.kept.push(kept);
            }
        }
        policy.user_kept.extend(
            second
                .user_kept
                .iter()
                .filter(|k| left.contains(&k.0))
                .copied(),
        );
        policy.masked.extend(
            second
                .masked
                .iter()
                .copied()
                .filter(|&span| taken.takes(span)),
        );
        for row in under.whole {
            if row.category != Category::Person
                && (row.category != Category::Organization || company(row.span))
                && taken.takes(row.span)
            {
                wrapped.whole.push(row);
            }
        }
        // A value announced by the passage above, or a line under a street.
        for (into, from) in [
            (&mut wrapped.pieces, under.pieces),
            (&mut wrapped.lines, under.lines),
            (&mut wrapped.asked, under.asked),
        ] {
            into.extend(
                from.into_iter()
                    .filter(|&span| company(span) && taken.takes(span)),
            );
        }
        policy.questions = policy.questions.max(second.questions);
        policy.uncertified.extend(second.uncertified);
        // A choice names something if either reading holds it.
        policy.unmatched &= second.unmatched;
        policy
            .to_leave
            .retain(|span| second.to_leave.contains(span));
    }
    for span in numbers_under_a_label(text, passages) {
        if taken.takes(span) {
            standard.keepable_remainders.insert(span);
            standard.identifier_reviews.push(Detection {
                span,
                category: Category::EmployeeId,
                confidence: Confidence(1.0),
                source: DetectionSource::Rule,
                identity: None,
            });
        }
    }
    for line in automatic {
        if !policy
            .kept
            .iter()
            .any(|k| k.0.start < line.0.end && line.0.start < k.0.end)
        {
            policy.kept.push(line);
        }
    }
    // An automatic line goes where this reading hides, asks or takes the user's
    // choice. What it hides is no date certified as left in clear either.
    let added = &taken.spans[first..];
    policy.kept.retain(|k| {
        k.1 == ClearReason::UserKept
            || !added.iter().any(|t| t.start < k.0.end && k.0.start < t.end)
    });
    policy
        .uncertified
        .extend(added.iter().filter(|t| !theirs.contains(t)).copied());
    standard.entities.sort_by_key(Detection::span);
    policy.slots.sort_by_key(|s| s.span);
    policy.kept.sort_by_key(|k| k.0);
    policy.user_kept.sort_by_key(|k| k.0);
    policy.masked.sort_unstable();
    wrapped.pieces.sort_unstable();
    wrapped.lines.sort_unstable();
    Ok(())
}
