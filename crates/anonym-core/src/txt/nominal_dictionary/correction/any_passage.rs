//! The correction of any passage into any category. What the passage designates
//! is replaced everywhere as the chosen category, or behind a neutral mask when
//! its writing cannot be one. Nothing here ever shows more than before.
use super::*;

/// What a corrected passage designates.
enum Thing {
    /// A spelling and every spelling which shares its pseudonym.
    Name(BTreeSet<String>),
    /// One replaced value.
    Value(ValueKind, String),
    /// A row of the rules or of the model, a kept value, or plain words.
    Other,
}

struct Target {
    thing: Thing,
    /// Every place the choice applies to, sorted and apart.
    spans: Vec<ByteSpan>,
    category: Recategory,
}

fn meets(spans: &[ByteSpan], others: &[ByteSpan]) -> bool {
    spans.iter().any(|&a| others.iter().any(|&b| overlaps(a, b)))
}

/// The other places where the same words are written: exactly so, or again
/// with a capital, case and accents aside.
fn writings(text: &str, seed: ByteSpan) -> Vec<ByteSpan> {
    let words = crate::txt::export_guard::residual_words(text);
    let written = &text[seed.start..seed.end];
    let wanted: Vec<&str> = words
        .iter()
        .filter(|w| seed.start <= w.0 && w.1 <= seed.end)
        .map(|w| w.2.as_str())
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    words
        .windows(wanted.len())
        .filter(|window| {
            window
                .iter()
                .map(|w| w.2.as_str())
                .eq(wanted.iter().copied())
        })
        .map(|window| ByteSpan {
            start: window[0].0,
            end: window[window.len() - 1].1,
        })
        // A part of a compound is another word.
        .filter(|&found| {
            let other = &text[found.start..found.end];
            whole_words(text, found) == found
                && (other == written || other.starts_with(char::is_uppercase))
        })
        .collect()
}

fn target(
    text: &str,
    before: &Computed,
    span: ByteSpan,
    category: Recategory,
) -> Result<Target, TxtError> {
    if !span.slice(text)?.chars().any(char::is_alphanumeric) {
        return Err(TxtError::InvalidSpan);
    }
    let inside = |outer: ByteSpan| outer.start <= span.start && span.end <= outer.end;
    let parts = || before.occurrences.iter().flat_map(|o| &o.parts);
    let (thing, seeds) = if let Some(part) = parts().find(|p| inside(p.span)) {
        let family = family(before, &part.key);
        // A compound holding another name is taken whole.
        let spans = before
            .occurrences
            .iter()
            .filter(|o| o.parts.iter().any(|p| family.contains(&p.key)))
            .map(|o| o.span)
            .collect();
        (Thing::Name(family), spans)
    } else if let Some(slot) = before.policy.slots.iter().find(|s| inside(s.span)) {
        let spans = before
            .policy
            .slots
            .iter()
            .filter(|s| s.kind == slot.kind && s.key == slot.key)
            .map(|s| s.span)
            .collect();
        (Thing::Value(slot.kind, slot.key.clone()), spans)
    } else {
        let row = before
            .standard
            .entities
            .iter()
            .chain(&before.standard.identifier_reviews)
            .map(Detection::span)
            .chain(before.policy.kept.iter().map(|k| k.0))
            .find(|&s| inside(s));
        (Thing::Other, vec![row.unwrap_or(span)])
    };
    let taken = taken(before);
    let mut spans: Vec<ByteSpan> = seeds
        .iter()
        .map(|&seed| grown(text, seed, &taken))
        .collect();
    // The finder of names already reads every writing of a name.
    if !matches!(thing, Thing::Name(_)) {
        let others: Vec<ByteSpan> = spans
            .iter()
            .flat_map(|&seed| writings(text, seed))
            .map(|found| grown(text, found, &taken))
            .collect();
        spans.extend(others);
    }
    spans.sort_unstable();
    spans.dedup_by(|next, kept| {
        let merged = overlaps(*kept, *next);
        if merged {
            kept.end = kept.end.max(next.end);
        }
        merged
    });
    Ok(Target {
        thing,
        spans,
        category,
    })
}

/// Whether the dictionary replaces every letter of the range.
fn named(text: &str, computed: &Computed, span: ByteSpan) -> bool {
    text[span.start..span.end]
        .char_indices()
        .filter(|(_, c)| c.is_alphanumeric())
        .all(|(at, _)| {
            let at = span.start + at;
            computed
                .occurrences
                .iter()
                .any(|o| o.span.start <= at && at < o.span.end)
        })
}

/// Has the dictionary take the passages said to be persons, where their words
/// can be names, and returns those given to it. What another choice said of
/// them gives way.
fn say_names(
    text: &str,
    before: &Computed,
    targets: &[Target],
    next: &mut Applied,
) -> Vec<ByteSpan> {
    let words = tokens::words(text);
    let mut persons = Vec::new();
    for target in targets {
        match (&target.thing, target.category) {
            (Thing::Name(family), Recategory::Person) => {
                next.accepted.extend(family.iter().cloned());
            }
            (_, Recategory::Person) => persons.extend(target.spans.iter().copied().filter(|&s| {
                all_names(text, &words, s) && tokens::upper_initial(&text[s.start..s.end])
            })),
            _ => {}
        }
    }
    if persons.is_empty() {
        return persons;
    }
    let apart = |span: &ByteSpan| !persons.iter().any(|&p| overlaps(p, *span));
    for &span in &persons {
        let written = &text[span.start..span.end];
        for word in tokens::words(written) {
            next.rejected
                .remove(&tokens::key(&written[word.start..word.end]));
        }
    }
    next.values.keep.retain(apart);
    next.values.replace.retain(apart);
    next.values.places.retain(apart);
    next.values.organizations.retain(apart);
    next.held
        .extend(before.policy.slots.iter().map(|s| s.span).filter(apart));
    next.added.extend(&persons);
    persons
}

/// Replaces one target of `computed` as the user says. `given` are the passages
/// the dictionary was asked to take.
fn repose(text: &str, computed: &mut Computed, target: &Target, given: &[ByteSpan]) {
    for &span in &target.spans {
        let surface = &text[span.start..span.end];
        let kind = match target.category {
            Recategory::Person => {
                if named(text, computed, span) {
                    computed.corrected.push(span);
                // A value the dictionary leaves to another rule keeps its
                // replacement: a town written after its postcode stays one.
                } else if !(given.contains(&span)
                    && computed
                        .policy
                        .slots
                        .iter()
                        .any(|s| s.span.start <= span.start && span.end <= s.span.end))
                {
                    mask(computed, span);
                }
                continue;
            }
            Recategory::Place => ValueKind::Place,
            Recategory::Organization => ValueKind::Organization,
        };
        // A number or a sign is no place and no organization.
        if !surface.chars().any(char::is_alphabetic)
            || surface.contains(|c: char| c.is_numeric() || c == '@')
        {
            mask(computed, span);
            continue;
        }
        // A writing of a value keeps the key which gathers it.
        let key = match &target.thing {
            Thing::Value(_, key) => key.clone(),
            _ => places::key(surface),
        };
        clear(computed, span);
        computed.policy.slots.push(ValueSlot { span, kind, key });
        computed.policy.slots.sort_by_key(|s| s.span);
        computed.corrected.push(span);
    }
}

/// Whether the target already is what it is said to be, with nothing to ask.
fn already(target: &Target) -> bool {
    matches!(
        (&target.thing, target.category),
        (Thing::Name(_), Recategory::Person)
            | (
                Thing::Value(ValueKind::Place | ValueKind::Department, _),
                Recategory::Place
            )
            | (
                Thing::Value(ValueKind::Organization, _),
                Recategory::Organization
            )
    )
}

pub(super) fn apply(
    input: &[u8],
    report: &DetectionReport,
    applied: &Applied,
    known: Option<&Computed>,
) -> Result<Computed, TxtError> {
    let (text, _) = decode(input)?;
    let before = match known {
        Some(computed) => computed.clone(),
        None => compute(input, report, applied)?,
    };
    let mut targets = Vec::<Target>::new();
    for &(span, category) in &applied.recategorized {
        let next = target(text, &before, span, category)?;
        targets.retain(|earlier| !meets(&earlier.spans, &next.spans));
        targets.push(next);
    }
    let finish = |mut after: Computed, given: &[ByteSpan]| {
        for target in targets.iter().filter(|target| !already(target)) {
            repose(text, &mut after, target, given);
        }
        after.corrected.sort_unstable();
        after.corrected.dedup();
        hide(text, &mut after, &applied.passages)?;
        check(text, &before, &after)?;
        Ok(after)
    };
    let mut next = applied.clone();
    let given = say_names(text, &before, &targets, &mut next);
    let named = compute(input, report, &next).and_then(|after| finish(after, &given));
    match named {
        // Words the dictionary cannot take without showing something else are
        // masked.
        Err(TxtError::InvalidSpan) if !given.is_empty() => {
            finish(compute(input, report, applied)?, &[])
        }
        result => result,
    }
}
