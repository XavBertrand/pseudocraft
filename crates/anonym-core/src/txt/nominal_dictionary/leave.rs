//! Leaving a sensitive value in clear, once the user has confirmed it. The
//! review is computed again without it, so that a name it holds is found and
//! keeps its own decision.
use super::{
    super::{ByteSpan, Detection, TxtError, export_guard::residual_words},
    report::Computed,
    standard_policy::{ValueKind, ValueSlot},
};

pub(super) fn within(spans: &[ByteSpan], span: ByteSpan) -> bool {
    spans
        .iter()
        .any(|s| s.start <= span.start && span.end <= s.end)
}

/// The letters and digits of a writing, whatever separates them.
fn letters(text: &str, span: ByteSpan) -> String {
    residual_words(&text[span.start..span.end])
        .into_iter()
        .map(|word| word.2)
        .collect()
}

/// A birth date is one more writing of its day.
fn family(kind: ValueKind) -> ValueKind {
    match kind {
        ValueKind::BirthDate => ValueKind::Date,
        other => other,
    }
}

fn rows(computed: &Computed) -> impl Iterator<Item = &Detection> {
    computed
        .standard
        .entities
        .iter()
        .chain(&computed.standard.identifier_reviews)
}

/// Every writing of each value confirmed at `chosen`. A name, or words already
/// in clear, are no value to leave.
pub(super) fn spans(
    text: &str,
    computed: &Computed,
    chosen: &[ByteSpan],
) -> Result<Vec<(ByteSpan, usize)>, TxtError> {
    let slots = &computed.policy.slots;
    let mut left = Vec::new();
    for &span in chosen {
        span.slice(text)?;
        let holds = |outer: ByteSpan| outer.start <= span.start && span.end <= outer.end;
        let value = slots.iter().find(|s| holds(s.span));
        let written = match value {
            Some(slot) => slot.span,
            None => rows(computed)
                .map(Detection::span)
                .find(|&row| holds(row))
                .ok_or(TxtError::InvalidSpan)?,
        };
        let same = letters(text, written);
        if same.is_empty() {
            return Err(TxtError::InvalidSpan);
        }
        let of_value = |s: &ValueSlot| {
            value.is_some_and(|v| family(v.kind) == family(s.kind) && v.key == s.key)
        };
        left.extend(
            slots
                .iter()
                .filter(|s| of_value(s) || letters(text, s.span) == same)
                .map(|s| s.span)
                .chain(
                    rows(computed)
                        .map(Detection::span)
                        .filter(|&row| letters(text, row) == same),
                )
                // With the confirmation which shows it.
                .map(|found| (found, span.start)),
        );
    }
    left.sort_unstable();
    left.dedup();
    Ok(left)
}

/// What is replaced elsewhere stays replaced inside a passage left in clear: a
/// town in the street the user shows keeps its own decision, as a name does.
pub(super) fn keep_hidden(text: &str, computed: &mut Computed) {
    let words = residual_words(text);
    let mut hidden = Vec::<ValueSlot>::new();
    let taken: Vec<ByteSpan> = computed
        .occurrences
        .iter()
        .map(|o| o.span)
        .chain(computed.policy.slots.iter().map(|s| s.span))
        .chain(rows(computed).map(Detection::span))
        .collect();
    for slot in &computed.policy.slots {
        if !matches!(
            slot.kind,
            ValueKind::Place
                | ValueKind::Department
                | ValueKind::Organization
                | ValueKind::Street
                | ValueKind::PostalCode
        ) {
            continue;
        }
        let wanted: Vec<&str> = slot.key.split(' ').collect();
        for window in words.windows(wanted.len()) {
            let found = ByteSpan {
                start: window[0].0,
                end: window[window.len() - 1].1,
            };
            let free = !taken
                .iter()
                .chain(hidden.iter().map(|h| &h.span))
                .any(|t| t.start < found.end && found.start < t.end);
            if free
                && within(&computed.confirmed, found)
                && window
                    .iter()
                    .map(|w| w.2.as_str())
                    .eq(wanted.iter().copied())
            {
                hidden.push(ValueSlot {
                    span: found,
                    ..slot.clone()
                });
            }
        }
    }
    computed.policy.slots.extend(hidden);
    computed.policy.slots.sort_by_key(|s| s.span);
}
