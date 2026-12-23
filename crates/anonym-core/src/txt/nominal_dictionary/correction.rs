//! Saying that a replaced word is something else. The review is computed
//! without the correction, then only the nature of the word's ranges changes:
//! a correction which would leave one replaced letter readable is refused.
use super::{
    super::{ByteSpan, DetectionReport, TxtError, decode, identity::name_component},
    admission::title_key,
    decisions::{Applied, Recategory},
    lexicon, places,
    report::{Computed, compute},
    standard_policy::{ValueKind, ValueSlot},
    tokens,
};
use std::collections::{BTreeMap, BTreeSet};

/// What a correction is about.
enum Source {
    /// A spelling and every spelling which shares its pseudonym.
    Name(BTreeSet<String>),
    /// Every writing of one replaced value.
    Value(Vec<ValueSlot>),
}

fn family(computed: &Computed, key: &str) -> BTreeSet<String> {
    let root = computed.attached.get(key).map_or(key, String::as_str);
    computed
        .attached
        .iter()
        .filter(|(_, base)| *base == root)
        .map(|(variant, _)| variant.clone())
        .chain([root.to_owned()])
        .collect()
}

/// A name becomes another thing only when each of its writings stands alone: a
/// compound holding another name cannot be cut.
fn name_offers(computed: &Computed, family: &BTreeSet<String>) -> Vec<Recategory> {
    let alone = computed
        .occurrences
        .iter()
        .filter(|o| o.parts.iter().any(|p| family.contains(&p.key)))
        .all(|o| matches!(o.parts.as_slice(), [part] if part.span == o.span));
    if alone {
        vec![Recategory::Place, Recategory::Organization]
    } else {
        Vec::new()
    }
}

/// Whether every written word of this range can be a name of the dictionary.
fn all_names(text: &str, words: &[ByteSpan], span: ByteSpan) -> bool {
    let from = words.partition_point(|w| w.end <= span.start);
    words[from..]
        .iter()
        .take_while(|w| w.start < span.end)
        .flat_map(|&word| {
            let parts = tokens::parts(text, word);
            if parts.is_empty() { vec![word] } else { parts }
        })
        .all(|word| {
            let surface = &text[word.start..word.end];
            let key = tokens::key(surface);
            !title_key(&key)
                && !lexicon::is_particle(&key)
                && name_component(&key)
                // A lowercase common word would stay ordinary prose.
                && (tokens::upper_initial(surface) || !lexicon::is_common_word(&key))
        })
}

fn value_offers(text: &str, words: &[ByteSpan], slots: &[ValueSlot]) -> Vec<Recategory> {
    let other = match slots[0].kind {
        ValueKind::Place | ValueKind::Department => Recategory::Organization,
        ValueKind::Organization => Recategory::Place,
        _ => return Vec::new(),
    };
    let person = slots.iter().all(|s| all_names(text, words, s.span))
        && slots
            .iter()
            .any(|s| tokens::upper_initial(&text[s.span.start..s.span.end]));
    person
        .then_some(Recategory::Person)
        .into_iter()
        .chain([other])
        .collect()
}

fn values(computed: &Computed) -> BTreeMap<(ValueKind, &str), Vec<ValueSlot>> {
    let mut grouped = BTreeMap::<(ValueKind, &str), Vec<ValueSlot>>::new();
    for slot in &computed.policy.slots {
        grouped
            .entry((slot.kind, slot.key.as_str()))
            .or_default()
            .push(slot.clone());
    }
    grouped
}

pub(super) fn of_name(computed: &Computed, key: &str) -> Vec<Recategory> {
    name_offers(computed, &family(computed, key))
}

pub(super) fn of_values(text: &str, computed: &Computed) -> BTreeMap<ByteSpan, Vec<Recategory>> {
    let words = tokens::words(text);
    values(computed)
        .into_values()
        .flat_map(|slots| {
            let offers = value_offers(text, &words, &slots);
            slots.into_iter().map(move |s| (s.span, offers.clone()))
        })
        .filter(|(_, offers)| !offers.is_empty())
        .collect()
}

/// What `span` designates, and what it may become.
fn locate(
    text: &str,
    words: &[ByteSpan],
    computed: &Computed,
    span: ByteSpan,
) -> Result<(Source, Vec<Recategory>), TxtError> {
    let inside = |outer: ByteSpan| outer.start <= span.start && span.end <= outer.end;
    if let Some(part) = computed
        .occurrences
        .iter()
        .flat_map(|o| &o.parts)
        .find(|p| inside(p.span))
    {
        let family = family(computed, &part.key);
        let offers = name_offers(computed, &family);
        return Ok((Source::Name(family), offers));
    }
    let slots = values(computed)
        .into_values()
        .find(|slots| slots.iter().any(|s| inside(s.span)))
        .ok_or(TxtError::InvalidSpan)?;
    let offers = value_offers(text, words, &slots);
    Ok((Source::Value(slots), offers))
}

/// Every range the export replaces or asks about.
fn covered(computed: &Computed) -> impl Iterator<Item = ByteSpan> {
    computed
        .occurrences
        .iter()
        .flat_map(|o| o.parts.iter().map(|p| p.span))
        .chain(computed.policy.slots.iter().map(|s| s.span))
        .chain(computed.policy.masked.iter().copied())
        .chain(computed.standard.entities.iter().map(|d| d.span()))
        .chain(
            computed
                .standard
                .identifier_reviews()
                .iter()
                .map(|d| d.span()),
        )
}

/// Refuses a result which shows one letter or digit the review replaced, or
/// which could not be exported.
fn check(text: &str, before: &Computed, after: &Computed) -> Result<(), TxtError> {
    let mut kept = vec![false; text.len()];
    for span in covered(after) {
        kept[span.start..span.end].fill(true);
    }
    for span in covered(before) {
        let shown = text[span.start..span.end]
            .char_indices()
            .any(|(at, c)| c.is_alphanumeric() && !kept[span.start + at]);
        if shown {
            return Err(TxtError::InvalidSpan);
        }
    }
    let mut taken: Vec<ByteSpan> = after
        .occurrences
        .iter()
        .map(|o| o.span)
        .chain(after.policy.slots.iter().map(|s| s.span))
        .chain(after.standard.entities.iter().map(|d| d.span()))
        .chain(after.standard.identifier_reviews().iter().map(|d| d.span()))
        .collect();
    taken.sort_unstable();
    if taken.windows(2).any(|pair| pair[1].start < pair[0].end) {
        return Err(TxtError::InvalidSpan);
    }
    Ok(())
}

pub(super) fn apply(
    input: &[u8],
    report: &DetectionReport,
    applied: &Applied,
) -> Result<Computed, TxtError> {
    let (text, _) = decode(input)?;
    let words = tokens::words(text);
    let before = compute(input, report, applied)?;
    let mut names = Vec::new();
    let mut relabel = BTreeMap::<ByteSpan, ValueKind>::new();
    let mut persons = BTreeSet::new();
    let mut claimed = BTreeSet::new();
    for &(span, category) in &applied.recategorized {
        let (source, offers) = locate(text, &words, &before, span)?;
        if !offers.contains(&category) {
            return Err(TxtError::InvalidSpan);
        }
        let kind = match category {
            Recategory::Person => None,
            Recategory::Place => Some(ValueKind::Place),
            Recategory::Organization => Some(ValueKind::Organization),
        };
        match source {
            Source::Name(family) => {
                let kind = kind.ok_or(TxtError::InvalidSpan)?;
                if family.iter().any(|k| !claimed.insert(k.clone())) {
                    return Err(TxtError::InvalidSpan);
                }
                names.push((family, kind));
            }
            Source::Value(slots) => {
                if !claimed.insert(format!("{:?} {}", slots[0].kind, slots[0].key)) {
                    return Err(TxtError::InvalidSpan);
                }
                for slot in slots {
                    match kind {
                        Some(kind) => {
                            relabel.insert(slot.span, kind);
                        }
                        None => {
                            persons.insert(slot.span);
                        }
                    }
                }
            }
        }
    }

    // A value said to be a person is added to the dictionary. The other values
    // keep their ranges, a street holding that word for one.
    let mut next = applied.clone();
    if !persons.is_empty() {
        next.added.extend(
            persons
                .iter()
                .filter(|s| tokens::upper_initial(&text[s.start..s.end])),
        );
        next.held.extend(
            before
                .policy
                .slots
                .iter()
                .map(|s| s.span)
                .filter(|s| !persons.contains(s)),
        );
    }
    let mut after = compute(input, report, &next)?;

    for (family, kind) in names {
        let (moved, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut after.occurrences)
            .into_iter()
            .partition(|o| o.parts.iter().any(|p| family.contains(&p.key)));
        after.occurrences = rest;
        for occurrence in moved {
            let key = places::key(&text[occurrence.span.start..occurrence.span.end]);
            after.corrected.push(occurrence.span);
            after.policy.slots.push(ValueSlot {
                span: occurrence.span,
                kind,
                key,
            });
        }
        after.relabeled.extend(family);
    }
    for slot in &mut after.policy.slots {
        if let Some(&kind) = relabel.get(&slot.span) {
            slot.kind = kind;
            after.corrected.push(slot.span);
        }
    }
    after.policy.slots.sort_by_key(|s| s.span);
    after.corrected.sort_unstable();
    check(text, &before, &after)?;
    Ok(after)
}
