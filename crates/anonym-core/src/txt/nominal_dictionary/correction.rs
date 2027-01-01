//! What the user says over the computed review: that a passage is something
//! else, or that it must be hidden. The review is computed without it, then
//! only the named ranges change: a result which would leave one replaced
//! letter readable is refused.
mod any_passage;

use super::{
    super::{
        ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError,
        decode,
        identity::name_component,
        surface::{name_hyphen, restoration_boundary, word},
    },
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

/// Grows a range until it cuts no word, a hyphen compound being one.
fn whole_words(text: &str, span: ByteSpan) -> ByteSpan {
    let joined = |c: char| word(c) || name_hyphen(c);
    let ByteSpan { mut start, mut end } = span;
    if text[start..].chars().next().is_some_and(joined) {
        start = text[..start].trim_end_matches(joined).len();
    }
    if text[..end].chars().next_back().is_some_and(joined) {
        end = text.len() - text[end..].trim_start_matches(joined).len();
    }
    ByteSpan { start, end }
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

/// Grows a passage to whole words and to whatever replacement it cuts.
fn grown(text: &str, span: ByteSpan, taken: &[ByteSpan]) -> ByteSpan {
    let mut span = span;
    loop {
        let mut next = whole_words(text, span);
        for &other in taken {
            if overlaps(next, other) {
                next.start = next.start.min(other.start);
                next.end = next.end.max(other.end);
            }
        }
        if next == span {
            return span;
        }
        span = next;
    }
}

/// Every replaced or asked range, as the export counts them.
fn taken(computed: &Computed) -> Vec<ByteSpan> {
    computed
        .occurrences
        .iter()
        .map(|o| o.span)
        .chain(computed.policy.slots.iter().map(|s| s.span))
        .chain(computed.standard.entities.iter().map(|d| d.span()))
        .chain(
            computed
                .standard
                .identifier_reviews()
                .iter()
                .map(|d| d.span()),
        )
        .collect()
}

/// Another writing, by its capitals only, of what the user said to leave: the
/// choice made on it stands.
fn left_as_chosen(computed: &Computed, left: &[ByteSpan], found: ByteSpan) -> bool {
    computed
        .policy
        .user_kept
        .iter()
        .map(|kept| kept.0)
        .chain(left.iter().copied())
        .any(|kept| overlaps(kept, found))
}

/// Masks one passage and every other writing of the same words, spaces, line
/// breaks and capitals aside, accents counted. What a mask holds is absorbed.
fn hide(
    text: &str,
    computed: &mut Computed,
    passages: &[ByteSpan],
    left: &[ByteSpan],
) -> Result<(), TxtError> {
    for &chosen in passages {
        let written = chosen.slice(text)?;
        let trimmed = written.trim();
        if !trimmed.chars().any(char::is_alphanumeric) {
            return Err(TxtError::InvalidSpan);
        }
        let start = chosen.start + written.len() - written.trim_start().len();
        let taken = taken(computed);
        let first = grown(
            text,
            ByteSpan {
                start,
                end: start + trimmed.len(),
            },
            &taken,
        );
        // Nothing more to hide.
        if taken
            .iter()
            .any(|t| t.start <= first.start && first.end <= t.end)
        {
            return Err(TxtError::InvalidSpan);
        }
        let pattern = first
            .slice(text)?
            .split_whitespace()
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join(r"\s+");
        let same = regex::Regex::new(&format!("^{pattern}$")).map_err(|_| TxtError::InvalidSpan)?;
        let pattern =
            regex::Regex::new(&format!("(?i){pattern}")).map_err(|_| TxtError::InvalidSpan)?;
        let mut spans = vec![first];
        for found in pattern.find_iter(text) {
            let found = ByteSpan {
                start: found.start(),
                end: found.end(),
            };
            if whole_words(text, found) != found
                || !same.is_match(&text[found.start..found.end])
                    && left_as_chosen(computed, left, found)
                || taken
                    .iter()
                    .any(|t| t.start <= found.start && found.end <= t.end)
            {
                continue;
            }
            spans.push(grown(text, found, &taken));
        }
        spans.sort_unstable();
        spans.dedup_by(|next, kept| {
            let merged = overlaps(*kept, *next);
            if merged {
                kept.end = kept.end.max(next.end);
            }
            merged
        });
        for span in spans {
            mask(computed, span);
        }
    }
    Ok(())
}

/// A range which cuts a word could not be restored: what replaces it would be
/// glued to the rest. The whole word is hidden instead, or asked about if that
/// range was a question.
pub(super) fn hide_cut_words(text: &str, computed: &mut Computed) {
    loop {
        let taken = taken(computed);
        let Some(cut) = taken
            .iter()
            .find(|s| !restoration_boundary(text, s.start, s.end))
            .copied()
        else {
            return;
        };
        let mut whole = grown(text, cut, &taken);
        // An underscore or a digit joins a word too.
        while !restoration_boundary(text, whole.start, whole.end) {
            let joined = |c: char| word(c) || name_hyphen(c);
            let wider = ByteSpan {
                start: text[..whole.start].trim_end_matches(joined).len(),
                end: text.len() - text[whole.end..].trim_start_matches(joined).len(),
            };
            if wider == whole {
                return;
            }
            whole = grown(text, wider, &taken);
        }
        widen(computed, &taken, cut, whole);
    }
}

fn widen(computed: &mut Computed, taken: &[ByteSpan], cut: ByteSpan, whole: ByteSpan) {
    let alone = taken.iter().filter(|&&t| overlaps(t, whole)).count() == 1;
    let standard = &mut computed.standard;
    let question = standard
        .identifier_reviews
        .iter_mut()
        .find(|d| d.span == cut);
    match question {
        Some(row) if alone => {
            row.span = whole;
            row.category = Category::SensitiveData;
            if standard.keepable_remainders.remove(&cut) {
                standard.keepable_remainders.insert(whole);
            }
            standard.identity_claims.remove(&cut);
        }
        _ => mask(computed, whole),
    }
}

pub(super) fn mask(computed: &mut Computed, span: ByteSpan) {
    clear(computed, span);
    computed.policy.masked.push(span);
    computed.policy.masked.sort_unstable();
    put(computed, span, Category::SensitiveData);
}

/// Asks nothing about this range: a rule row of `category` replaces it.
fn put(computed: &mut Computed, span: ByteSpan, category: Category) {
    let entities = &mut computed.standard.entities;
    entities.push(Detection {
        span,
        category,
        confidence: Confidence(1.0),
        source: DetectionSource::Nemo,
        identity: None,
    });
    entities.sort_by_key(Detection::span);
}

/// Forgets everything the review says of this range.
fn clear(computed: &mut Computed, span: ByteSpan) {
    let outside = |other: ByteSpan| !overlaps(span, other);
    computed.occurrences.retain(|o| outside(o.span));
    computed.candidates.retain(|c| outside(c.span));
    computed.corrected.retain(|&s| outside(s));
    let policy = &mut computed.policy;
    policy.slots.retain(|s| outside(s.span));
    policy.kept.retain(|k| outside(k.0));
    policy.user_kept.retain(|k| outside(k.0));
    policy.unwritten.retain(|&s| outside(s));
    policy.masked.retain(|&s| outside(s));
    // A temporal certificate says nothing of what the user hides.
    policy.uncertified.push(span);
    let standard = &mut computed.standard;
    standard.entities.retain(|d| outside(d.span()));
    standard.identifier_reviews.retain(|d| outside(d.span()));
    standard.identity_claims.retain(|&s, _| outside(s));
    // A key with no writing left has no pseudonym to show.
    let written: BTreeSet<&str> = computed
        .occurrences
        .iter()
        .flat_map(|o| &o.parts)
        .map(|p| p.key.as_str())
        .collect();
    let gone: Vec<String> = computed
        .statuses
        .keys()
        .filter(|k| !written.contains(k.as_str()))
        .cloned()
        .collect();
    computed.relabeled.extend(gone);
}

/// The corrections the review offers change only what they name. Any other one
/// is applied to the whole passage.
pub(super) fn apply(
    input: &[u8],
    report: &DetectionReport,
    applied: &Applied,
    known: Option<&Computed>,
) -> Result<Computed, TxtError> {
    // The corrections the review offers give no other writing than theirs.
    let first = if applied.aliased.is_empty() {
        offered(input, report, applied, known)
    } else {
        Err(TxtError::InvalidSpan)
    };
    match first {
        Err(TxtError::InvalidSpan) if !applied.recategorized.is_empty() => {
            let mut computed = any_passage::apply(input, report, applied, known)?;
            computed.newer = true;
            super::glued::hide_glued(decode(input)?.0, &mut computed);
            Ok(computed)
        }
        result => {
            let mut computed = result?;
            computed.newer |= applied.repeated;
            said_person(&mut computed, applied);
            Ok(computed)
        }
    }
}

/// A town written after a postcode does not become a name when it is said to
/// be a person: it stays hidden or asked, and the screen still shows what was
/// said.
fn said_person(computed: &mut Computed, applied: &Applied) {
    for &(span, category) in &applied.recategorized {
        let named = computed.occurrences.iter().any(|o| overlaps(o.span, span));
        if category == Recategory::Person && !named {
            computed.chosen.push((span, category));
        }
    }
}

fn offered(
    input: &[u8],
    report: &DetectionReport,
    applied: &Applied,
    known: Option<&Computed>,
) -> Result<Computed, TxtError> {
    let (text, _) = decode(input)?;
    let words = tokens::words(text);
    let before = match known {
        Some(computed) => computed.clone(),
        None => compute(input, report, applied)?,
    };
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
            // Never offered: any passage takes these.
            _ => return Err(TxtError::InvalidSpan),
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
    hide(text, &mut after, &applied.passages, &applied.left)?;
    check(text, &before, &after)?;
    Ok(after)
}
