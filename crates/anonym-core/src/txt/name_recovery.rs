#[cfg(feature = "identity-diagnostics")]
use super::identity_diagnostics::{self as diagnostics, Event, Reason, Stage};
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionSource, RecoveryBudget, TxtError,
    detection::{Form, Identity, titled_name},
    identity::{person_name, remove_accents, surname_particle},
    observations::{Admission, Evidence, ObservationOrigin, ObservationRegistry},
    protected::ProtectedRanges,
    review::masked_owner_id,
    surface::{canonical, restoration_boundary},
};

macro_rules! trace_recovery {
    ($span:expr, $reason:ident) => {
        #[cfg(feature = "identity-diagnostics")]
        diagnostics::emit(|| Event {
            category: Some(Category::Person),
            source: Some(DetectionSource::Propagation),
            ..Event::span(Stage::Recovery, Reason::$reason, $span)
        });
    };
}

use crate::inference::{InferenceEngine, InferenceError};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

const FLOOR: f32 = 0.65;
const SINGLE_FLOOR: f32 = 0.80;
const MAX_WINDOWS: usize = 8;
const MAX_WINDOW_BYTES: usize = 256;
const MAX_HINTS: usize = 4_096;
const MAX_PAIR_SIDE: usize = 4;
const RECOVERY_REGIONS: usize = 4;

pub(super) struct Recovery {
    pub detection: Detection,
    pub owners: Vec<Identity>,
}

#[derive(Default)]
struct Hint {
    owners: BTreeSet<Identity>,
    complete: bool,
    formatting: bool,
    field: bool,
    weak_with_context: bool,
}

type Owners = BTreeSet<Identity>;
type NamePairs = BTreeMap<String, BTreeMap<String, Owners>>;

#[derive(Default)]
struct Index {
    given: NamePairs,
    surname: NamePairs,
    single: BTreeMap<String, Owners>,
}

fn normalized(value: &str) -> String {
    remove_accents(&canonical(value))
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn decent(value: &str) -> bool {
    (3..=40).contains(&value.chars().count())
        && value.chars().all(char::is_alphabetic)
        && !surname_particle(value)
}

fn allowed_gap(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 16
        && !value.contains('\t')
        && value.chars().all(char::is_whitespace)
        && value.bytes().filter(|&b| b == b'\n').count() <= 1
        && value.bytes().filter(|&b| b == b'\r').count() <= 1
}

static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{N}]+(?:[-‐‑'’][\p{L}\p{M}\p{N}]+)*").unwrap());
static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)(?:^|\t)[\p{Zs}]*(?:nom[\p{Zs}]+et[\p{Zs}]+prénoms?|identité[\p{Zs}]+du[\p{Zs}]+signataire|signataire|à[\p{Zs}]+l['’]attention[\p{Zs}]+de)[\p{Zs}]*:[\p{Zs}]*(?<value>[^\r\n\t;]{3,88})").unwrap()
});

impl Index {
    fn new(
        text: &str,
        entities: &[Detection],
        independent: &BTreeSet<(ByteSpan, Category)>,
    ) -> Self {
        let mut me = Self::default();
        for entity in entities.iter().filter(|e| e.category == Category::Person) {
            let surface = &text[entity.span.start..entity.span.end];
            let owner = entity
                .identity
                .as_ref()
                .map_or_else(|| canonical(surface), |identity| identity.canonical.clone());
            // Legacy source shapes are retained as discovery hints, so a
            // neutral or uncertain protection is not deleted. Reusing the
            // matching spelling as an identity proof is a separate choice.
            let has_authority = independent.contains(&(entity.span, entity.category))
                && masked_owner_id(&owner).is_none();
            let identity = |form| {
                has_authority.then(|| Identity {
                    canonical: owner.clone(),
                    form,
                })
            };
            if let Some(parts) = person_name(surface) {
                let left = normalized(parts.given);
                let right = normalized(&surface[parts.given.len()..]);
                if !decent(&left) || !decent(&right) {
                    continue;
                }
                me.given
                    .entry(left.clone())
                    .or_default()
                    .entry(right.clone())
                    .or_default()
                    .extend(identity(Form::Full));
                me.surname
                    .entry(right)
                    .or_default()
                    .entry(left.clone())
                    .or_default()
                    .extend(identity(Form::Full));
                me.single
                    .entry(left)
                    .or_default()
                    .extend(identity(Form::Given));
                let family = normalized(parts.surname);
                if decent(&family) {
                    me.single
                        .entry(family)
                        .or_default()
                        .extend(identity(Form::Surname));
                }
            } else {
                let key = normalized(surface);
                // Do not turn arbitrary short spans containing punctuation or
                // whitespace into single-word dictionary entries.
                if decent(&key) && WORD.find(surface).is_some_and(|m| m.as_str() == surface) {
                    me.single
                        .entry(key)
                        .or_default()
                        .extend(identity(Form::Full));
                }
            }
        }
        me
    }
}

// Enumerate just the locally observed glyph confusion, not arbitrary edit
// distances. The other part of the name must match an anchor exactly.
fn alternatives(value: &str) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    if !(4..=40).contains(&value.chars().count()) {
        return result;
    }
    for (i, c) in value.char_indices() {
        let substitutes: &[char] = match c {
            '0' => &['o'],
            '1' => &['l', 'i'],
            '5' => &['s'],
            '8' => &['b'],
            _ => &[],
        };
        for replacement in substitutes {
            result.insert(format!(
                "{}{replacement}{}",
                &value[..i],
                &value[i + c.len_utf8()..]
            ));
        }
    }
    for (from, to) in [("rn", "m"), ("m", "rn")] {
        for (i, _) in value.match_indices(from) {
            result.insert(format!("{}{to}{}", &value[..i], &value[i + from.len()..]));
        }
    }
    result
}

fn taken(spans: &[ByteSpan], span: ByteSpan) -> bool {
    spans
        .get(spans.partition_point(|s| s.end <= span.start))
        .is_some_and(|s| s.start < span.end)
}

fn window(text: &str, span: ByteSpan) -> ByteSpan {
    // At most the current line plus its immediate neighbours. Never cross a
    // blank line; cap long OCR lines independently of the model limits.
    let before = &text[..span.start];
    let after = &text[span.end..];
    let left_break = ["\n\n", "\n\r\n"]
        .into_iter()
        .filter_map(|breaks| before.rfind(breaks).map(|pos| pos + breaks.len()))
        .max()
        .unwrap_or(0);
    let right_break = ["\n\n", "\n\r\n"]
        .into_iter()
        .filter_map(|breaks| after.find(breaks))
        .min()
        .unwrap_or(after.len());
    let padding = (MAX_WINDOW_BYTES.saturating_sub(span.end - span.start)) / 2;
    let left = before
        .rmatch_indices('\n')
        .nth(1)
        .map_or(0, |(i, _)| i + 1)
        .max(left_break)
        .max(span.start.saturating_sub(padding));
    let right = span.end
        + after
            .match_indices('\n')
            .nth(1)
            .map_or(after.len(), |(i, _)| i)
            .min(right_break)
            .min(padding);
    ByteSpan {
        start: text.ceil_char_boundary(left),
        end: text.floor_char_boundary(right),
    }
}

fn plausible_single(text: &str, span: ByteSpan) -> bool {
    if text[span.start..span.end].starts_with(char::is_uppercase) {
        return true;
    }
    let before =
        text[..span.start].trim_end_matches(|c: char| c.is_whitespace() && !c.is_control());
    let previous = before
        .rsplit(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("");
    !matches!(
        canonical(previous).as_str(),
        "un" | "une" | "le" | "la" | "les" | "du" | "des" | "ce" | "cette" | "ces"
    )
}

fn pair_hint(index: &Index, left: &str, right: &str) -> Hint {
    let mut hint = Hint::default();
    if let Some(exact) = index.given.get(left).and_then(|m| m.get(right)) {
        hint.owners.extend(exact.iter().cloned());
        hint.complete = true;
        hint.formatting = true;
    }
    for (map, exact, other) in [(&index.given, left, right), (&index.surname, right, left)] {
        if let Some(partners) = map.get(exact) {
            for alternate in alternatives(other) {
                if let Some(owners) = partners.get(&alternate) {
                    hint.owners.extend(owners.iter().cloned());
                    hint.complete = true;
                }
            }
        }
    }
    hint
}

pub(super) fn recover(
    text: &str,
    entities: &[Detection],
    pending: &[Detection],
    protected: &ProtectedRanges,
    engine: &mut dyn InferenceEngine,
    registry: &mut ObservationRegistry,
    budget: &mut RecoveryBudget,
) -> Result<Vec<Recovery>, TxtError> {
    let index = Index::new(text, entities, &registry.independent_anchors());
    let mut occupied: Vec<_> = entities
        .iter()
        .chain(pending)
        .map(Detection::span)
        .collect();
    occupied.sort_unstable();
    let mut farthest = 0;
    for s in &mut occupied {
        farthest = farthest.max(s.end);
        s.end = farthest;
    }
    let available = |span: ByteSpan| {
        !taken(&occupied, span)
            && !protected.overlaps(span)
            && restoration_boundary(text, span.start, span.end)
    };
    let mut hints = BTreeMap::<ByteSpan, Hint>::new();
    // Explicit fields and weak model observations with an independent local
    // nominative cue do not require any previously established person.
    for capture in FIELD.captures_iter(text) {
        let m = capture.name("value").unwrap();
        let value = m.as_str().trim_end();
        let span = ByteSpan {
            start: m.start(),
            end: m.start() + value.len(),
        };
        if available(span)
            && person_name(value).is_some()
            && !super::rules::generic_professional_role(value, &text[..span.start])
        {
            if hints.len() == MAX_HINTS {
                budget.hint_pool_limited = true;
                break;
            }
            hints.entry(span).or_default().field = true;
        }
    }
    for span in registry.weaker_people() {
        let Ok(value) = span.slice(text) else {
            continue;
        };
        if value.len() > MAX_WINDOW_BYTES
            || !available(span)
            || super::rules::generic_professional_role(value, &text[..span.start])
        {
            continue;
        }
        let explicit = hints.get(&span).is_some_and(|hint| hint.field);
        let titled = titled_name(text, span.start, span.end)
            && (person_name(value).is_some()
                || value.starts_with(char::is_uppercase)
                    && WORD.find(value).is_some_and(|m| m.as_str() == value));
        if explicit || titled {
            if !hints.contains_key(&span) && hints.len() == MAX_HINTS {
                budget.hint_pool_limited = true;
                continue;
            }
            hints.entry(span).or_default().weak_with_context = true;
        }
    }
    if !index.single.is_empty() || !index.given.is_empty() {
        let words: Vec<_> = WORD.find_iter(text).collect();
        let normalized_words: Vec<_> = words.iter().map(|m| normalized(m.as_str())).collect();
        for (i, token) in words.iter().enumerate() {
            if hints.len() >= MAX_HINTS {
                budget.hint_pool_limited = true;
                break;
            }
            let word_span = ByteSpan {
                start: token.start(),
                end: token.end(),
            };
            // Isolated, lowercase repetitions need positive model evidence.
            if let Some(owners) = index.single.get(&normalized_words[i])
                && available(word_span)
                && plausible_single(text, word_span)
            {
                let hint = hints.entry(word_span).or_default();
                hint.owners.extend(owners.iter().cloned());
            }
            // Form an adjacent pair of components, allowing splits inside a
            // compound name and a single soft line wrap, never a table tab.
            let mut left = String::new();
            for mid in i + 1..=(i + MAX_PAIR_SIDE).min(words.len()) {
                if mid > i + 1 && !allowed_gap(&text[words[mid - 2].end()..words[mid - 1].start()])
                {
                    break;
                }
                left.push_str(&normalized_words[mid - 1]);
                if left.len() > 80 || mid == words.len() {
                    break;
                }
                if !index.given.contains_key(&left)
                    && !alternatives(&left)
                        .iter()
                        .any(|other| index.given.contains_key(other))
                {
                    continue;
                }
                let mut right = String::new();
                for j in mid..(mid + MAX_PAIR_SIDE).min(words.len()) {
                    if !allowed_gap(&text[words[j - 1].end()..words[j].start()]) {
                        break;
                    }
                    right.push_str(&normalized_words[j]);
                    if right.len() > 80 {
                        break;
                    }
                    let span = ByteSpan {
                        start: token.start(),
                        end: words[j].end(),
                    };
                    if !available(span) {
                        continue;
                    }
                    let tail = &text[span.end..];
                    let next =
                        tail.trim_start_matches(|c: char| c.is_whitespace() && !c.is_control());
                    // This would be a prefix of a different (possibly longer)
                    // name, not a complete recovered mention.
                    if next.len() != tail.len()
                        && (next.starts_with(char::is_uppercase)
                            || next.split_whitespace().next().is_some_and(surname_particle))
                    {
                        continue;
                    }
                    let hint = pair_hint(&index, &left, &right);
                    if hint.complete {
                        if !hints.contains_key(&span) && hints.len() == MAX_HINTS {
                            budget.hint_pool_limited = true;
                            break;
                        }
                        let found = hints.entry(span).or_default();
                        found.owners.extend(hint.owners);
                        found.complete = true;
                        found.formatting |= hint.formatting;
                    }
                }
            }
        }
    }
    // Alternate regions, and the first and last occurrence within each
    // region/tier, so the fixed reread budget also reaches document endings.
    let width = text.len().div_ceil(RECOVERY_REGIONS).max(1);
    let group = |span: ByteSpan, hint: &Hint| {
        let tier = (
            !hint.formatting,
            !hint.complete,
            !hint.field,
            !hint.weak_with_context,
        );
        let region = (span.start / width).min(RECOVERY_REGIONS - 1);
        (tier, region)
    };
    let mut counts = BTreeMap::new();
    for (&span, hint) in &hints {
        *counts.entry(group(span, hint)).or_insert(0_u32) += 1;
    }
    let mut turns = BTreeMap::new();
    let mut balanced: Vec<_> = hints
        .into_iter()
        .map(|(span, hint)| {
            let (tier, region) = group(span, &hint);
            let count = turns.entry((tier, region)).or_insert(0_u32);
            let ends_first = (*count * 2).min((counts[&(tier, region)] - *count - 1) * 2 + 1);
            let rank = (
                tier,
                ends_first,
                region,
                span.start,
                std::cmp::Reverse(span.end),
            );
            *count += 1;
            (rank, span, hint)
        })
        .collect();
    balanced.sort_unstable_by_key(|(rank, _, _)| *rank);
    let mut selected = BTreeMap::<usize, Recovery>::new();
    let mut reads = BTreeMap::new();
    let mut enabled = true;
    for (_, span, hint) in balanced {
        let evidence = [
            (hint.formatting, Evidence::Formatting),
            (hint.field, Evidence::ExplicitField),
            (hint.complete, Evidence::NamePair),
            (hint.weak_with_context, Evidence::ModelBelowThreshold),
            (hint.weak_with_context, Evidence::NominativeContext),
        ]
        .into_iter()
        .filter_map(|(present, evidence)| present.then_some(evidence))
        .collect();
        let id = registry.len();
        let observation = registry.add(
            span,
            Category::Person,
            ObservationOrigin::RecoveryHint,
            None,
            evidence,
        );
        observation.identities.extend(hint.owners.iter().cloned());
        trace_recovery!(span, Proposed);
        if selected
            .range(..span.end)
            .next_back()
            .is_some_and(|(_, item)| item.detection.span.end > span.start)
        {
            observation.reject(Evidence::OverlappingWinner);
            trace_recovery!(span, OverlappingWinner);
            continue;
        }
        let plain = &text[span.start..span.end];
        // Two exactly matching name components already suffice to request
        // neutral masking; save the model budget for uncertain cases.
        if hint.formatting && person_name(plain).is_some() {
            observation.admission = Admission::ReviewRequired;
            trace_recovery!(span, RecoveryFormatting);
            push_recovery(&mut selected, span, hint.owners);
            continue;
        }
        if span.end - span.start > MAX_WINDOW_BYTES {
            observation.reject(Evidence::RecoveryWindowTooLarge);
            trace_recovery!(span, RecoveryWindowTooLarge);
            continue;
        }
        let context = window(text, span);
        let mut confirmation = false;
        if enabled && (reads.len() < MAX_WINDOWS || reads.contains_key(&context)) {
            if let std::collections::btree_map::Entry::Vacant(slot) = reads.entry(context) {
                let excerpt = &text[context.start..context.end];
                budget.reread_windows += 1;
                #[cfg(feature = "identity-diagnostics")]
                let output = diagnostics::model_reread(context.start, || {
                    engine.reread_people(excerpt, FLOOR)
                });
                #[cfg(not(feature = "identity-diagnostics"))]
                let output = engine.reread_people(excerpt, FLOOR);
                let Some(predictions) = output? else {
                    registry.at(id).reject(Evidence::RecoveryModelUnavailable);
                    trace_recovery!(span, RecoveryModelUnavailable);
                    // Inference engines that implement only the first pass
                    // cannot confirm this or any later window.
                    enabled = false;
                    continue;
                };
                for prediction in &predictions {
                    prediction.surface(excerpt)?;
                    if prediction.label != "person" {
                        return Err(InferenceError::InvalidOutput.into());
                    }
                    registry.add(
                        ByteSpan {
                            start: prediction.start + context.start,
                            end: prediction.end + context.start,
                        },
                        Category::Person,
                        ObservationOrigin::RecoveryModel,
                        Confidence::new(prediction.score),
                        vec![Evidence::ModelPrediction],
                    );
                }
                slot.insert(predictions);
            }
            confirmation = reads.get(&context).is_some_and(|predictions| {
                predictions.iter().any(|prediction| {
                    // Do not accept a neighbouring detection as evidence or widen
                    // model output across an identifier or another person's name.
                    prediction.start + context.start == span.start
                        && prediction.end + context.start == span.end
                        && prediction.score
                            >= if hint.complete || hint.field || hint.weak_with_context {
                                FLOOR
                            } else {
                                SINGLE_FLOOR
                            }
                })
            });
        } else if enabled {
            budget.reread_limited = true;
        }
        // Literal formatting equivalence has two matching name components.
        // Glyph confusions or isolated tokens need additional contextual
        // evidence from the separate model pass. No automatic identity link.
        if confirmation {
            let observation = registry.at(id);
            observation.favorable.push(Evidence::ModelPrediction);
            observation.admission = Admission::ReviewRequired;
            trace_recovery!(span, RecoveryModelConfirmed);
            push_recovery(&mut selected, span, hint.owners);
        } else {
            registry.at(id).reject(Evidence::RecoveryUnconfirmed);
            trace_recovery!(span, RecoveryModelUnconfirmed);
        }
    }
    Ok(selected.into_values().collect())
}

fn push_recovery(selected: &mut BTreeMap<usize, Recovery>, span: ByteSpan, owners: Owners) {
    selected.insert(
        span.start,
        Recovery {
            detection: Detection {
                span,
                category: Category::Person,
                confidence: Confidence(FLOOR),
                source: DetectionSource::Propagation,
                identity: None,
            },
            owners: owners.into_iter().collect(),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn propagated_shape_remains_a_hint_but_cannot_supply_an_owner() {
        let text = "Alba Rochedor confirme.";
        let entity = Detection {
            span: ByteSpan {
                start: 0,
                end: "Alba Rochedor".len(),
            },
            category: Category::Person,
            confidence: Confidence(0.90),
            source: DetectionSource::Propagation,
            identity: None,
        };
        let index = Index::new(text, std::slice::from_ref(&entity), &BTreeSet::new());
        let hint = pair_hint(&index, "alba", "rochedor");
        assert!(hint.formatting && hint.complete);
        assert!(hint.owners.is_empty());
        assert!(index.single.get("alba").unwrap().is_empty());

        let independent = BTreeSet::from([(entity.span, Category::Person)]);
        let index = Index::new(text, &[entity], &independent);
        let hint = pair_hint(&index, "alba", "rochedor");
        assert!(hint.formatting && hint.complete);
        assert_eq!(hint.owners.len(), 1);
    }
}
