//! Fixed S2 n°2 evidence policy for the opt-in distribution.
use super::surface::{canonical, name_hyphen, restoration_boundary};
use nemo_gliner2_qualification::infer::{Entity, EntityMap};

#[derive(Debug)]
pub(crate) struct SourceGeometry;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(feature = "nemo-runtime")]
const NAME_EVIDENCE: [&str; 6] = [
    "person",
    "full_name",
    "first_name",
    "last_name",
    "organization_name",
    "company_name",
];

pub(crate) fn admission_threshold(label: &str) -> f32 {
    if matches!(label, "person" | "full_name") {
        0.15
    } else {
        0.30
    }
}

/// Weak evidence is read only for the existing name labels. It never becomes
/// an ordinary detection without passing the unchanged admission threshold.
#[cfg(feature = "nemo-runtime")]
pub(crate) fn review_evidence_thresholds() -> BTreeMap<String, f32> {
    NAME_EVIDENCE
        .into_iter()
        .map(|label| (label.to_owned(), 0.05))
        .collect()
}

pub(crate) fn admitted(candidates: &EntityMap) -> EntityMap {
    candidates
        .iter()
        .filter(|(_, row)| row.score >= admission_threshold(&row.label))
        .map(|(key, row)| (key.clone(), row.clone()))
        .collect()
}

fn words(text: &str) -> impl DoubleEndedIterator<Item = &str> {
    text.split(|c: char| !c.is_alphabetic() && c != '-' && c != '\'' && c != '’')
        .filter(|word| word.chars().any(char::is_alphabetic))
}

fn immediate_title(prefix: &str) -> bool {
    let line = prefix.rsplit(['\n', '\r']).next().unwrap_or_default();
    let trimmed = line.trim_end_matches([' ', '\t', '\u{a0}', '\u{202f}']);
    if trimmed.len() == line.len() {
        return false;
    }
    let previous = trimmed.split_whitespace().next_back().unwrap_or_default();
    matches!(
        previous.to_ascii_lowercase().as_str(),
        "m." | "mme"
            | "mme."
            | "mlle"
            | "madame"
            | "monsieur"
            | "me"
            | "me."
            | "maître"
            | "maitre"
            | "dr"
            | "dr."
    )
}

fn insert(result: &mut EntityMap, entity: &Entity, label: &str) {
    let key = (entity.utf8, label.to_owned());
    if result.get(&key).is_none_or(|old| old.score < entity.score) {
        result.insert(
            key,
            Entity {
                label: label.to_owned(),
                ..entity.clone()
            },
        );
    }
}

fn route(label: &str) -> &str {
    match label {
        "username" => "user_name",
        "state_or_region" => "state",
        "postal_code" => "postcode",
        "routing_number" => "bank_routing_number",
        "payment_card" => "credit_debit_card",
        _ => label,
    }
}

fn reconcile(source: &str, candidates: &EntityMap) -> Result<EntityMap, SourceGeometry> {
    let surface = |entity: &Entity| {
        source
            .get(entity.utf8[0]..entity.utf8[1])
            .ok_or(SourceGeometry)
    };
    let mut full = BTreeMap::<[usize; 2], &Entity>::new();
    let mut surnames = BTreeSet::new();
    for entity in candidates
        .values()
        .filter(|e| matches!(e.label.as_str(), "person" | "full_name"))
    {
        let value = surface(entity)?;
        let mut parts = words(value);
        let first = parts.next();
        let last = parts.next_back();
        if let (Some(_), Some(surname)) = (first, last) {
            let at = full.entry(entity.utf8).or_insert(entity);
            if entity.score > at.score {
                *at = entity;
            }
            // Only a confident complete name or an agreeing surname
            // component may corroborate another occurrence in the document.
            let start = entity.utf8[0] + value.rfind(surname).ok_or(SourceGeometry)?;
            let component = [start, start + surname.len()];
            if entity.score >= 0.30 || candidates.contains_key(&(component, "last_name".into())) {
                surnames.insert(canonical(surname));
            }
        }
    }

    // Prefix maximum end lets each component find a containing full span
    // without joining crossing ranges or building transitive overlap groups.
    let mut enclosing = Vec::new();
    let mut max_end = 0;
    for &[start, end] in full.keys() {
        max_end = max_end.max(end);
        enclosing.push((start, max_end));
    }
    let covered = |[start, end]: [usize; 2]| {
        let i = enclosing.partition_point(|(left, _)| *left <= start);
        i > 0 && end <= enclosing[i - 1].1
    };

    let mut result = EntityMap::new();
    for entity in full.into_values() {
        insert(&mut result, entity, "person_name");
    }
    for entity in candidates.values() {
        let [start, _] = entity.utf8;
        let label = entity.label.as_str();
        match label {
            "first_name" | "last_name" | "person" | "full_name" if covered(entity.utf8) => {}
            "last_name" => {
                let value = surface(entity)?;
                if surnames.contains(&canonical(value)) || immediate_title(&source[..start]) {
                    insert(&mut result, entity, label);
                }
            }
            "person" | "full_name" => {
                // A competing one-token surname cannot bypass corroboration.
                if !candidates.contains_key(&(entity.utf8, "last_name".into()))
                    && words(surface(entity)?).next().is_some()
                {
                    insert(&mut result, entity, "person_name");
                }
            }
            _ => insert(&mut result, entity, route(label)),
        }
    }
    Ok(result)
}

fn includes(outer: [usize; 2], inner: [usize; 2]) -> bool {
    outer[0] <= inner[0] && inner[1] <= outer[1]
}

fn capitalized_parts(value: &str) -> usize {
    words(value)
        .filter(|word| word.chars().next().is_some_and(char::is_uppercase))
        .count()
}

fn initial(value: &str) -> bool {
    let Some(letter) = value.trim_end().strip_suffix('.') else {
        return false;
    };
    let mut chars = letter.chars();
    chars.next().is_some_and(char::is_uppercase) && chars.next().is_none()
}

fn compound(source: &str, span: [usize; 2], evidence: &EntityMap) -> bool {
    let [start, end] = span;
    // Whole-span evidence plus two distinct name components and an explicit
    // compound connector. Case or proximity alone never creates this range.
    let mut parts = source[start..end].split(name_hyphen);
    let (Some(first), Some(last)) = (parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    let first = first.trim_end();
    let last = last.trim_start();
    if capitalized_parts(first) != 1
        || capitalized_parts(last) != 1
        || words(first).count() != 1
        || words(last).count() != 1
    {
        return false;
    }
    let left = [start, start + first.len()];
    let right = [end - last.len(), end];
    match (
        evidence.get(&(left, "first_name".into())),
        evidence.get(&(right, "last_name".into())),
    ) {
        (Some(first), Some(last)) => {
            first.score >= admission_threshold("person")
                || last.score >= admission_threshold("person")
        }
        _ => false,
    }
}

/// Native GLiNER2 indexes its map in Unicode scalar positions. The S2
/// geometry rules use UTF-8 byte positions to index the original source.
#[cfg(any(test, feature = "nemo-runtime"))]
pub(crate) fn project_native_evidence(
    source: &str,
    native: &EntityMap,
) -> Result<EntityMap, SourceGeometry> {
    let evidence: EntityMap = native
        .values()
        .map(|entity| ((entity.utf8, entity.label.clone()), entity.clone()))
        .collect();
    with_review_evidence(source, &admitted(&evidence), &evidence)
}

#[cfg(feature = "nemo-c11")]
fn c11_horizontal(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}')
}

#[cfg(feature = "nemo-c11")]
pub(super) fn c11_name_atom(value: &str) -> bool {
    value.starts_with(char::is_uppercase)
        && super::identity::name_component(value)
        && value.chars().filter(|ch| ch.is_alphabetic()).count() >= 2
}

#[cfg(feature = "nemo-c11")]
pub(super) fn c11_surname(value: &str) -> bool {
    let parts: Vec<_> = value
        .split(c11_horizontal)
        .filter(|v| !v.is_empty())
        .collect();
    (1..=4).contains(&parts.len())
        && parts.iter().all(|v| {
            super::identity::surname_particle(v) && super::identity::name_component(v)
                || c11_name_atom(v)
        })
        && parts.last().is_some_and(|v| {
            c11_name_atom(v)
                || v.split_once(['\'', '’']).is_some_and(|(particle, core)| {
                    matches!(particle, "d" | "D") && c11_name_atom(core)
                })
        })
}

#[cfg(feature = "nemo-c11")]
fn c11_title_before(source: &str, name_start: usize) -> Option<(usize, usize)> {
    let title = super::nominal_context::title_before(source, name_start)?;
    title.clearable.then_some((title.span[0], title.span[1]))
}

#[cfg(feature = "nemo-c11")]
pub(super) fn c11_full_name(source: &str, span: [usize; 2]) -> bool {
    let [start, end] = span;
    source.get(start..end).is_some_and(|value| {
        if value.contains(['\t', '\r', '\n']) || super::identity::person_title_end(value).is_some()
        {
            return false;
        }
        let Some((given, surname)) = value.split_once(c11_horizontal) else {
            return false;
        };
        c11_name_atom(given)
            && c11_surname(surname.trim_start_matches(c11_horizontal))
            && !value.ends_with(c11_horizontal)
            && restoration_boundary(source, start, end)
    })
}

/// The C11 projector has rekeyed rows by absolute UTF-8 start before this
/// point. Prefix max ends avoid re-scanning the whole document for each local
/// reconstruction while still seeing long overlapping candidates.
#[cfg(feature = "nemo-c11")]
struct C11SpanIndex<'a> {
    rows: Vec<&'a Entity>,
    max_ends: Vec<usize>,
}

#[cfg(feature = "nemo-c11")]
impl<'a> C11SpanIndex<'a> {
    fn new(map: &'a EntityMap) -> Self {
        let rows: Vec<_> = map.values().collect();
        let max_ends = rows
            .iter()
            .scan(0, |end, row| {
                *end = (*end).max(row.utf8[1]);
                Some(*end)
            })
            .collect();
        Self { rows, max_ends }
    }

    fn overlapping(&self, [start, end]: [usize; 2]) -> impl Iterator<Item = &'a Entity> {
        let left = self.max_ends.partition_point(|max| *max <= start);
        let right = self.rows.partition_point(|row| row.utf8[0] < end);
        self.rows
            .get(left..right)
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(move |row| row.utf8[1] > start)
    }
}

#[cfg(feature = "nemo-c11")]
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum C11ProjectionReason {
    JoinedTypedRoles,
    PartitionedOversizedName,
    RetainedTitleAnchoredSurname,
    ClearedDetachedTitle,
}

#[cfg(feature = "nemo-c11")]
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct C11ProjectionEvent {
    pub reason: C11ProjectionReason,
    pub source_utf8: Vec<[usize; 2]>,
    pub result_utf8: Vec<[usize; 2]>,
}

/// Combine independently admitted roles, not two capitalized neighbors.
/// Preserve line separators (only a detached title can cross a line break),
/// commas, coordination and uncertain overlaps. The derived confidence never
/// exceeds either observed component. No new query/score cutoff is introduced.
#[cfg(feature = "nemo-c11")]
fn c11_recompose(
    source: &str,
    candidates: &EntityMap,
    emit: &mut impl FnMut(C11ProjectionEvent),
) -> Vec<Entity> {
    let mut result = Vec::new();
    let index = C11SpanIndex::new(candidates);
    for first in candidates.values().filter(|row| row.label == "first_name") {
        let [start, first_end] = first.utf8;
        if !source.get(start..first_end).is_some_and(c11_name_atom) {
            continue;
        }
        let Some(tail) = source.get(first_end..) else {
            continue;
        };
        let surname = tail.trim_start_matches(c11_horizontal);
        let gap_len = tail.len() - surname.len();
        if gap_len == 0 || tail[..gap_len].chars().count() > 3 {
            continue;
        }
        let last_start = first_end + gap_len;
        let mut lasts = candidates
            .range(([last_start, 0], String::new())..([last_start + 1, 0], String::new()))
            .map(|(_, row)| row)
            .filter(|row| row.label == "last_name" && c11_full_name(source, [start, row.utf8[1]]));
        let Some(last) = lasts.next() else { continue };
        if lasts.next().is_some() {
            continue;
        }
        let full = [start, last.utf8[1]];
        let same_line_title = super::nominal_context::title_before(source, start)
            .is_some_and(|title| !title.wrapped && title.clearable);
        // A written title or an entire explicitly named identity field
        // can corroborate two admitted components. A bare heading, a prose
        // prefix or a field with trailing material is not sufficient.
        let complete_identity_field =
            super::nemo_identity::structured_full_name_field(source, start)
                && source[full[1]..]
                    .split(['\r', '\n'])
                    .next()
                    .is_some_and(|tail| tail.chars().all(c11_horizontal));
        // A coextensive generic label on a single atom does not contradict
        // both roles in this scope. Keep any competing full-name
        // interpretation, other roles and crossings.
        let alias_of_component = |span: [usize; 2]| {
            (same_line_title || complete_identity_field)
                && (span == first.utf8
                    || (span == last.utf8
                        && source.get(span[0]..span[1]).is_some_and(c11_name_atom)))
        };
        if index.overlapping(full).any(|row| {
            let other = row.utf8;
            let name_alias = matches!(row.label.as_str(), "person" | "full_name");
            !(name_alias && (includes(other, full) || alias_of_component(other)))
                && !(other == first.utf8 && row.label == "first_name")
                && !(other == last.utf8 && row.label == "last_name")
        }) {
            continue;
        }
        let score = first.score.min(last.score);
        if candidates
            .get(&(full, "person".into()))
            .is_none_or(|old| old.score < score)
        {
            emit(C11ProjectionEvent {
                reason: C11ProjectionReason::JoinedTypedRoles,
                source_utf8: vec![first.utf8, last.utf8],
                result_utf8: vec![full],
            });
        }
        result.push(Entity {
            label: "person".into(),
            utf8: full,
            char: [first.char[0], last.char[1]],
            score,
        });
    }
    result
}

/// Add an exact title-anchored short name when the legacy line-local S2
/// projector could not see the title. Remove an independently observed title
/// only when a separate surviving Person span protects the following name.
#[cfg(feature = "nemo-c11")]
fn c11_finish_titles(
    source: &str,
    admitted: &EntityMap,
    output: &mut EntityMap,
    emit: &mut impl FnMut(C11ProjectionEvent),
) {
    let index = C11SpanIndex::new(admitted);
    // A wrapped courtesy title can be preserved when a complete enclosing
    // name observation and an independently admitted exact surname agree on
    // the boundary. An initial such as "M." or a separately tagged surname
    // at the title position remains protected.
    let wrapped: Vec<_> = output
        .values()
        .filter_map(|row| {
            if row.label != "person_name" {
                return None;
            }
            let outer = row.utf8;
            let surface = source.get(outer[0]..outer[1])?;
            let title = super::nominal_context::title_prefix(surface)?;
            if !title.wrapped
                || !matches!(
                    &surface[..title.span[1]],
                    "Madame"
                        | "Monsieur"
                        | "Mme"
                        | "Mme."
                        | "Mlle"
                        | "Mlle."
                        | "Mademoiselle"
                        | "Mr"
                        | "Mr."
                )
            {
                return None;
            }
            let title_span = [outer[0], outer[0] + title.span[1]];
            let name_span = [outer[0] + title.name_start, outer[1]];
            let surname = admitted.get(&(name_span, "last_name".into()))?;
            if !c11_surname(source.get(name_span[0]..name_span[1])?)
                || !restoration_boundary(source, outer[0], outer[1])
                || !restoration_boundary(source, name_span[0], name_span[1])
                || !["person", "full_name"]
                    .iter()
                    .any(|label| admitted.contains_key(&(outer, (*label).into())))
                || index.overlapping(outer).any(|other| !match other.utf8 {
                    span if span == outer => matches!(other.label.as_str(), "person" | "full_name"),
                    span if span == title_span => {
                        matches!(other.label.as_str(), "person" | "full_name" | "first_name")
                    }
                    span if span == name_span => {
                        matches!(other.label.as_str(), "person" | "full_name" | "last_name")
                    }
                    _ => false,
                })
                || output.values().any(|other| {
                    other.utf8 != outer
                        && other.utf8 != name_span
                        && other.utf8[0] < outer[1]
                        && outer[0] < other.utf8[1]
                })
            {
                return None;
            }
            Some((outer, surname.clone()))
        })
        .collect();
    for (outer, surname) in wrapped {
        output.remove(&(outer, "person_name".into()));
        output.remove(&(surname.utf8, "person_name".into()));
        insert(output, &surname, "last_name");
        emit(C11ProjectionEvent {
            reason: C11ProjectionReason::PartitionedOversizedName,
            source_utf8: vec![outer, surname.utf8],
            result_utf8: vec![surname.utf8],
        });
    }
    for row in admitted.values().filter(|row| row.label == "last_name") {
        let [start, end] = row.utf8;
        let generic_same_span = (row.utf8, "person_name".into());
        let exact_native_full = ["person", "full_name"]
            .iter()
            .any(|label| admitted.contains_key(&(row.utf8, (*label).into())));
        if let Some(title) = super::nominal_context::title_before(source, start)
            && source.get(start..end).is_some_and(c11_surname)
            && restoration_boundary(source, start, end)
            && !output.iter().any(|(key, r)| {
                r.utf8[0] < end
                    && start < r.utf8[1]
                    && (exact_native_full || *key != generic_same_span)
            })
        {
            // The generic S2 review may already have emitted the exact range
            // as person_name for two capitalized tokens. Keep the explicit
            // last_name role when it is the only evidence at these bounds.
            output.remove(&generic_same_span);
            insert(output, row, "last_name");
            emit(C11ProjectionEvent {
                reason: C11ProjectionReason::RetainedTitleAnchoredSurname,
                source_utf8: vec![title.span, row.utf8],
                result_utf8: vec![row.utf8],
            });
        }
    }
    let clear_title: Vec<_> = output
        .values()
        .filter_map(|row| {
            if !(row.label == "last_name"
                && source
                    .get(row.utf8[0]..row.utf8[1])
                    .is_some_and(c11_surname)
                || row.label == "person_name" && c11_full_name(source, row.utf8))
            {
                return None;
            }
            let (start, end) = c11_title_before(source, row.utf8[0])?;
            // Never clear a separately observed nonnominal or overlapping span.
            if index.overlapping([start, end]).any(|r| {
                !(r.utf8 == [start, end]
                    && matches!(r.label.as_str(), "person" | "full_name" | "first_name"))
            }) {
                return None;
            }
            Some(([start, end], row.utf8))
        })
        .collect();
    for (span, retained) in clear_title {
        let mut removed = false;
        for label in ["person_name", "first_name", "last_name"] {
            removed |= output.remove(&(span, label.into())).is_some();
        }
        if removed {
            emit(C11ProjectionEvent {
                reason: C11ProjectionReason::ClearedDetachedTitle,
                source_utf8: vec![span],
                result_utf8: vec![retained],
            });
        }
    }
}

/// C11's shared boundary pool can present both an oversized PERSON and
/// independently admitted inner names. Only remove the oversized candidate
/// if exact inner observations and a closed grammatical proof account for
/// every byte. This does not invent an observation, an owner, or a new score.
#[cfg(all(test, feature = "nemo-c11"))]
pub(crate) fn project_c11_native_evidence(
    source: &str,
    native: &EntityMap,
) -> Result<EntityMap, SourceGeometry> {
    project_c11_native_evidence_traced(source, native, &mut |_| {})
}

#[cfg(feature = "nemo-c11")]
pub(crate) fn project_c11_native_evidence_traced(
    source: &str,
    native: &EntityMap,
    emit: &mut impl FnMut(C11ProjectionEvent),
) -> Result<EntityMap, SourceGeometry> {
    let mut evidence: EntityMap = native
        .values()
        .map(|entity| ((entity.utf8, entity.label.clone()), entity.clone()))
        .collect();
    for row in c11_recompose(source, &admitted(&evidence), emit) {
        insert(&mut evidence, &row, "person");
    }
    let ordinary = admitted(&evidence);
    let index = C11SpanIndex::new(&ordinary);
    let overshoots: Vec<_> = ordinary
        .iter()
        .filter(|(_, row)| matches!(row.label.as_str(), "person" | "full_name"))
        .filter_map(|(key, row)| {
            c11_name_partition(source, &ordinary, &index, row).map(|spans| (key.0, spans))
        })
        .collect();
    let mut recorded = BTreeSet::new();
    for (span, result_utf8) in overshoots {
        if recorded.insert(span) {
            emit(C11ProjectionEvent {
                reason: C11ProjectionReason::PartitionedOversizedName,
                source_utf8: vec![span],
                result_utf8,
            });
        }
        // Remove the exact oversized span under both synonymous name labels,
        // including a weaker duplicate that could otherwise re-enter review.
        for label in ["person", "full_name"] {
            evidence.remove(&(span, label.into()));
        }
    }
    let ordinary = admitted(&evidence);
    let mut output = with_review_evidence(source, &ordinary, &evidence)?;
    c11_finish_titles(source, &ordinary, &mut output, emit);
    Ok(output)
}

// A clipped suffix immediately adjacent to an apostrophe may be part of a name.
#[cfg(feature = "nemo-c11")]
fn crosses_apostrophized_name(source: &str, start: usize, end: usize) -> bool {
    let joined = |left: Option<char>, right: Option<char>| {
        left.is_some_and(super::surface::word) && right.is_some_and(super::surface::word)
    };
    (source[..start]
        .strip_suffix(['\'', '’'])
        .is_some_and(|left| joined(left.chars().next_back(), source[start..].chars().next())))
        || (source[end..]
            .strip_prefix(['\'', '’'])
            .is_some_and(|right| joined(source[..end].chars().next_back(), right.chars().next())))
}

/// Justify only clipped punctuation or a clipped grammatical elision after
/// an independently protected nominal span. The following text is read, never
/// modified or assumed nonsensitive. A new line, uppercase continuation or
/// a competing independently admitted observation causes abstention.
#[cfg(feature = "nemo-c11")]
fn trailing_nominal_prose(clipped: &str, continuation: &str) -> bool {
    if clipped.is_empty() || clipped.chars().any(char::is_control) {
        return false;
    }
    let fragment = clipped.trim_matches(c11_horizontal);
    if !fragment.is_empty()
        && fragment
            .chars()
            .all(|c| matches!(c, ',' | ';' | ':' | '?' | '!' | '.'))
    {
        // Do not turn a clipped period inside an abbreviation into evidence.
        return !continuation.starts_with(|c: char| c.is_alphanumeric());
    }
    // Require a true separator before and no separator inside the elision.
    if !clipped.starts_with(c11_horizontal) || clipped.ends_with(c11_horizontal) {
        return false;
    }
    let Some(apostrophe_tail) = continuation.strip_prefix(['\'', '’']) else {
        return false;
    };
    if !apostrophe_tail.starts_with(char::is_lowercase) {
        return false;
    }
    let mut words = apostrophe_tail
        .split(c11_horizontal)
        .filter(|s| !s.is_empty())
        .map(|w| w.trim_end_matches([',', ';', ':', '.', '!', '?']));
    let Some(next) = words
        .next()
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_alphabetic() && c.is_lowercase()))
    else {
        return false;
    };
    let auxiliary = matches!(
        next,
        "a" | "ai"
            | "as"
            | "ont"
            | "avait"
            | "avais"
            | "avaient"
            | "est"
            | "étais"
            | "était"
            | "étaient"
            | "suis"
            | "sera"
            | "serait"
            | "soit"
            | "eut"
    );
    match fragment {
        // The postverbal negative particle corroborates n' independently of
        // the lexical root, including unfamiliar forms and modal verbs.
        "n" => words.next().is_some_and(|marker| {
            matches!(
                marker,
                "pas" | "plus" | "jamais" | "guère" | "point" | "rien" | "aucun" | "aucune" | "ni"
            )
        }),
        "qu" => matches!(next, "il" | "ils" | "elle" | "elles" | "on" | "eux" | "en"),
        "c" | "j" | "s" => auxiliary,
        // A lexical continuation can be a lower-case apostrophized surname.
        // Only a closed grammatical pronoun supplies positive evidence here.
        "l" | "d" => matches!(next, "eux" | "elle" | "elles" | "en"),
        _ => false,
    }
}

#[cfg(feature = "nemo-c11")]
fn c11_name_partition(
    source: &str,
    candidates: &EntityMap,
    index: &C11SpanIndex<'_>,
    outer: &Entity,
) -> Option<Vec<[usize; 2]>> {
    let [start, end] = outer.utf8;
    if start >= end || source.get(start..end).is_none() {
        return None;
    }
    let h = c11_horizontal;
    let title_only = |gap: &str| {
        let gap = gap.trim_start_matches(h);
        let token = gap
            .strip_prefix("le ")
            .or_else(|| gap.strip_prefix("la "))
            .unwrap_or(gap);
        super::nominal_context::title_prefix(token)
            .is_some_and(|title| !title.wrapped && title.name_start == token.len())
    };
    let plain_name = |row: &Entity| {
        let [left, right] = row.utf8;
        let Some(value) = source.get(left..right) else {
            return false;
        };
        (match row.label.as_str() {
            "person" | "full_name" => c11_full_name(source, row.utf8),
            "first_name" => c11_name_atom(value),
            "last_name" => c11_title_before(source, left).is_some() && c11_surname(value),
            _ => false,
        }) && restoration_boundary(source, left, right)
            && !crosses_apostrophized_name(source, left, right)
    };

    let inside: BTreeSet<_> = candidates
        .range(([start, 0], String::new())..([end, 0], String::new()))
        .filter_map(|(_, row)| {
            let span = row.utf8;
            (span != outer.utf8 && includes(outer.utf8, span) && plain_name(row)).then_some(span)
        })
        .collect();
    // A validated full name owns its interior components. Crossing
    // alternatives remain competitors and stop the repair.
    let mut spans = Vec::<[usize; 2]>::new();
    for span in inside {
        if let Some(previous) = spans.last_mut() {
            if includes(*previous, span) {
                continue;
            }
            if includes(span, *previous) {
                *previous = span;
                continue;
            }
            if previous[1] > span[0] {
                return None;
            }
        }
        spans.push(span);
        if spans.len() > 4 {
            return None;
        }
    }
    if spans.is_empty() {
        return None;
    }
    let prefix = &source[start..spans[0][0]];
    let suffix = &source[spans[spans.len() - 1][1]..end];
    let predicate = |value: &str| {
        // No unconstrained lower-case wildcard: a surname, identifier,
        // circumstance, or other unknown atom blocks the correction.
        let finite_report_verb = |word: &str| {
            [
                "menac", "menaç", "contact", "interrog", "inform", "signal", "invit", "écout",
            ]
            .iter()
            .filter_map(|root| word.strip_prefix(root))
            .any(|ending| {
                matches!(
                    ending,
                    "e" | "es" | "ent" | "ait" | "aient" | "a" | "èrent" | "era" | "eront"
                )
            })
        };
        let negative_tail = value
            .strip_prefix("n'")
            .and_then(|tail| tail.split_once(" aucune "))
            .is_some_and(|(verb, object)| {
                matches!(object, "réponse" | "suite")
                    && ["obtiend", "recev", "donne", "présente"]
                        .iter()
                        .filter_map(|root| verb.strip_prefix(root))
                        .any(|ending| matches!(ending, "ra" | "ront" | "rait" | "raient"))
            });
        finite_report_verb(value)
            || negative_tail
            || matches!(
                value,
                "signe"
                    | "signent"
                    | "a signé"
                    | "ont signé"
                    | "ne signe pas"
                    | "ne signent pas"
                    | "n'a pas signé"
                    | "n'ont pas signé"
                    | "répond"
                    | "a répondu"
                    | "ne répond pas"
                    | "n'a pas répondu"
                    | "confirme"
                    | "a confirmé"
                    | "ne confirme pas"
                    | "n'a pas confirmé"
            )
    };
    let grammar = |gap: &str| {
        if gap.chars().any(|ch| ch.is_control() || ch.is_uppercase()) {
            return None;
        }
        Some(
            canonical(gap)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        )
    };
    let known_join = |gap: &str| {
        let known = |fragment: &str| {
            grammar(fragment).is_some_and(|normalized| {
                [
                    ",",
                    "à",
                    "par",
                    "et",
                    "ou",
                    "mais",
                    "contrairement à",
                    "n'est pas",
                    "n'est pas la même personne que",
                ]
                .contains(&normalized.as_str())
                    || predicate(&normalized)
                    || [
                        " et",
                        " ou",
                        ", mais",
                        " mais",
                        ", contrairement à",
                        " contrairement à",
                    ]
                    .iter()
                    .any(|connector| normalized.strip_suffix(connector).is_some_and(predicate))
            })
        };
        // Account for an explicit title of the second name, if present,
        // while validating all remaining bytes as the same closed grammar.
        known(gap)
            || gap.char_indices().any(|(i, _)| {
                i > 0 && gap[..i].ends_with(h) && title_only(&gap[i..]) && known(&gap[..i])
            })
    };
    if (spans.len() == 1 && prefix.chars().all(h) && suffix.chars().all(h))
        || (!prefix.chars().all(h) && !title_only(prefix))
        || (!suffix.chars().all(h)
            && !grammar(suffix).is_some_and(|value| predicate(&value))
            && !trailing_nominal_prose(suffix, &source[end..]))
        || spans
            .windows(2)
            .any(|p| p[0][1] >= p[1][0] || !known_join(&source[p[0][1]..p[1][0]]))
    {
        return None;
    }

    // Do not reinterpret a competing admitted observation in material that
    // would be removed. Independent, wholly preserved inner components stay.
    // Each overlap must be one of the harmless cases.
    index
        .overlapping(outer.utf8)
        .all(|row| {
            let [left, right] = row.utf8;
            let person = matches!(row.label.as_str(), "person" | "full_name");
            (row.utf8 == outer.utf8 && person)
                || spans.iter().any(|span| includes(*span, row.utf8))
                || (includes(outer.utf8, row.utf8)
                    && person
                    && spans.iter().any(|span| {
                        let [a, b] = *span;
                        b == right && left < a && source.get(left..a).is_some_and(title_only)
                    }))
                || ((person || row.label == "first_name")
                    && spans.iter().any(|span| {
                        c11_title_before(source, span[0]).is_some_and(|t| t == (left, right))
                    }))
        })
        .then_some(spans)
}

/// A second route exclusively for named spans that the product already sends
/// to review in no-Qwen mode. It uses actual model geometry, creates no owner,
/// and leaves intersecting non-name candidates to the existing policy.
pub(crate) fn with_review_evidence(
    source: &str,
    admitted: &EntityMap,
    evidence: &EntityMap,
) -> Result<EntityMap, SourceGeometry> {
    let mut result = reconcile(source, admitted)?;
    let automatic: Vec<_> = result.values().collect();
    let max_ends: Vec<_> = automatic
        .iter()
        .scan(0, |max, row| {
            *max = (*max).max(row.utf8[1]);
            Some(*max)
        })
        .collect();
    let mut reviewed = EntityMap::new();
    for row in evidence.values() {
        let span @ [start, end] = row.utf8;
        let label = row.label.as_str();
        let kind = match label {
            "last_name" if row.score >= admission_threshold(label) => "person_name",
            "person" | "full_name" if row.score < admission_threshold(label) => "person_name",
            "organization_name" if row.score < admission_threshold(label) => "organization_name",
            _ => continue,
        };
        let value = source.get(start..end).ok_or(SourceGeometry)?;
        if !restoration_boundary(source, start, end) || capitalized_parts(value) == 0 {
            continue;
        }
        let left = max_ends.partition_point(|max| *max <= start);
        let right = automatic.partition_point(|r| r.utf8[0] < end);
        let overlapping = automatic[left..right]
            .iter()
            .copied()
            .filter(|r| r.utf8[1] > start);
        // A wider review must not consume an unrelated candidate, cross its
        // boundary, or replace a named span that already covers it.
        if overlapping.clone().any(|r| {
            !includes(span, r.utf8)
                || span == r.utf8
                || !matches!(r.label.as_str(), "person_name" | "first_name" | "last_name")
        }) {
            continue;
        }
        let suffix = overlapping.clone().find(|r| r.utf8[1] == end);
        let eligible = match label {
            "last_name" => {
                capitalized_parts(value) >= 2 || evidence.contains_key(&(span, "full_name".into()))
            }
            "person" | "full_name" => {
                suffix
                    .is_some_and(|r| r.label == "first_name" && initial(&source[start..r.utf8[0]]))
                    || compound(source, span, evidence)
            }
            "organization_name" => {
                suffix.is_some()
                    && capitalized_parts(value) >= 2
                    && evidence.contains_key(&(span, "company_name".into()))
            }
            _ => false,
        };
        if eligible {
            insert(&mut reviewed, row, kind);
        }
    }
    for entity in reviewed.into_values() {
        insert(&mut result, &entity, &entity.label);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "nemo-c11")]
    fn c11_native(source: &str, observations: &[(&str, &str, f32)]) -> EntityMap {
        observations
            .iter()
            .map(|(surface, label, score)| {
                let start = source.find(surface).unwrap();
                let utf8 = [start, start + surface.len()];
                let char = utf8.map(|offset| source[..offset].chars().count());
                let entity = Entity {
                    label: (*label).into(),
                    utf8,
                    char,
                    score: *score,
                };
                ((char, (*label).into()), entity)
            })
            .collect()
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_repairs_a_cut_inside_a_french_clitic_not_the_rest_of_the_sentence() {
        for (source, outer, inner) in [
            (
                "Mr Merval n’obtiendra pas ses réponses.",
                "Mr Merval n",
                "Merval",
            ),
            (
                "M. Sylvan n'appliquera jamais cette mesure.",
                "M. Sylvan n",
                "Sylvan",
            ),
            ("Mme Corval n’a plus répondu.", "Mme Corval n", "Corval"),
            ("M. Harnel qu’il a rencontré.", "M. Harnel qu", "Harnel"),
            ("Mme Bertan s’était présentée.", "Mme Bertan s", "Bertan"),
            ("Mme Derval, a parlé.", "Mme Derval,", "Derval"),
        ] {
            let input = c11_native(source, &[(outer, "person", 0.9), (inner, "last_name", 0.8)]);
            let actual = project_c11_native_evidence(source, &input).unwrap();
            assert!(
                actual.values().any(|r| r.utf8
                    == [
                        source.find(inner).unwrap(),
                        source.find(inner).unwrap() + inner.len()
                    ]),
                "{source}"
            );
            assert!(
                actual
                    .values()
                    .all(|r| r.utf8[1] <= source.find(inner).unwrap() + inner.len()),
                "{source}"
            );
        }
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_does_not_trim_apostrophized_names_or_unproven_clitics() {
        for (source, outer, rival) in [
            (
                "Mme Anne d'Artagnan a paru.",
                "Mme Anne d'Artagnan",
                "Artagnan",
            ),
            ("Mme Anne D’Armont a paru.", "Mme Anne D’Armont", "Armont"),
            (
                "Mme Anne O'Connor est arrivée.",
                "Mme Anne O'Connor",
                "Connor",
            ),
            (
                "Mme Anne L'Hermitte est arrivée.",
                "Mme Anne L'Hermitte",
                "Hermitte",
            ),
            ("Mme Derval d'artois a signé.", "Mme Derval d", "Derval"),
            ("Mme Derval n’impasse commune.", "Mme Derval n", "Derval"),
        ] {
            let input = c11_native(source, &[(outer, "person", 0.9), (rival, "last_name", 0.8)]);
            let actual = project_c11_native_evidence(source, &input).unwrap();
            assert!(
                actual.values().any(|r| r.utf8 == [0, outer.len()]),
                "{source}: {actual:?}"
            );
        }
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_rebuilds_adjacent_typed_first_and_surname_without_eating_layout() {
        for (source, rows, expected) in [
            (
                "Éloane\u{202f}de Montfort répond.",
                vec![
                    ("Éloane", "first_name", 0.88),
                    ("de Montfort", "last_name", 0.92),
                ],
                vec![("Éloane\u{202f}de Montfort", "person_name", 0.88)],
            ),
            (
                "Mme Lucie d’Armont répond.",
                vec![
                    ("Mme", "person", 0.88),
                    ("Lucie", "first_name", 0.83),
                    ("d’Armont", "last_name", 0.82),
                ],
                vec![("Lucie d’Armont", "person_name", 0.82)],
            ),
            (
                "Mme\r\nLe Gaven répond.",
                vec![("Mme", "person", 0.88), ("Le Gaven", "last_name", 0.82)],
                vec![("Le Gaven", "last_name", 0.82)],
            ),
            (
                "Madame\u{a0}Méral répond.",
                vec![("Madame", "person", 0.88), ("Méral", "last_name", 0.82)],
                vec![("Méral", "last_name", 0.82)],
            ),
        ] {
            let native = c11_native(source, &rows);
            let result = project_c11_native_evidence(source, &native).unwrap();
            let actual: Vec<_> = result
                .values()
                .map(|e| {
                    assert_eq!(e.utf8.map(|b| source[..b].chars().count()), e.char);
                    (&source[e.utf8[0]..e.utf8[1]], e.label.as_str(), e.score)
                })
                .collect();
            assert_eq!(actual, expected, "{source}");
        }
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_does_not_clear_a_potential_surname_on_another_line() {
        let source = "Madame\nMéral.";
        let native = c11_native(
            source,
            &[("Madame", "person", 0.88), ("Méral", "last_name", 0.82)],
        );
        let actual = project_c11_native_evidence(source, &native).unwrap();
        assert!(actual.values().any(|e| e.utf8 == [0, "Madame".len()]));
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_wrapped_title_requires_enclosing_name_and_exact_unopposed_surname() {
        for (source, outer, title, extra, refined) in [
            (
                "Madame\r\nMéral répond.",
                "Madame\r\nMéral",
                "Madame",
                None,
                true,
            ),
            (
                "Monsieur\nMéral répond.",
                "Monsieur\nMéral",
                "Monsieur",
                None,
                true,
            ),
            ("M.\r\nMéral répond.", "M.\r\nMéral", "M.", None, false),
            (
                "Madame\r\nMéral répond.",
                "Madame\r\nMéral",
                "Madame",
                Some("last_name"),
                false,
            ),
        ] {
            let mut rows = vec![(outer, "person", 0.9), ("Méral", "last_name", 0.9)];
            if let Some(label) = extra {
                rows.push((title, label, 0.9));
            }
            let native = c11_native(source, &rows);
            let actual = project_c11_native_evidence(source, &native).unwrap();
            assert_eq!(
                actual.values().any(|row| row.utf8 == [0, outer.len()]),
                !refined,
                "{source}"
            );
            if refined {
                assert!(
                    actual
                        .values()
                        .any(|row| &source[row.utf8[0]..row.utf8[1]] == "Méral"
                            && row.label == "last_name")
                );
            }
        }
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_does_not_clear_an_explicitly_observed_surname_like_a_courtesy_title() {
        let source = "Madame Méral.";
        let native = c11_native(
            source,
            &[("Madame", "last_name", 0.88), ("Méral", "last_name", 0.82)],
        );
        let input: EntityMap = native
            .values()
            .map(|r| ((r.utf8, r.label.clone()), r.clone()))
            .collect();
        let mut output = EntityMap::new();
        for row in input.values() {
            insert(
                &mut output,
                row,
                if row.utf8[0] == 0 {
                    "person_name"
                } else {
                    "last_name"
                },
            );
        }
        c11_finish_titles(source, &input, &mut output, &mut |_| {});
        assert!(output.contains_key(&([0, "Madame".len()], "person_name".into())));
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_never_combines_rows_across_unrelated_layout_or_competing_role() {
        for (source, surname, extra) in [
            ("Éloane et Méral.", "Méral", None),
            ("Éloane\r\n\r\nMéral.", "Méral", None),
            ("Éloane\tMéral.", "Méral", None),
            (
                "Éloane Méral Dupin.",
                "Méral Dupin",
                Some(("Méral", "last_name", 0.83)),
            ),
            (
                "Éloane Méral.",
                "Méral",
                Some(("Méral", "organization_name", 0.83)),
            ),
        ] {
            let mut rows = vec![("Éloane", "first_name", 0.83), (surname, "last_name", 0.85)];
            rows.extend(extra);
            let native = c11_native(source, &rows);
            let out = project_c11_native_evidence(source, &native).unwrap();
            let base = project_native_evidence(source, &native).unwrap();
            assert_eq!(
                out.values().map(|e| (&e.label, e.utf8)).collect::<Vec<_>>(),
                base.values()
                    .map(|e| (&e.label, e.utf8))
                    .collect::<Vec<_>>(),
                "{source}"
            );
        }
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_structural_anchors_keep_courtesy_verbs_negation_and_prepositions_outside() {
        for (source, rows, expected) in [
            (
                "Mme Méral menaçait Monsieur Dorval.",
                vec![("Méral", "last_name"), ("Dorval", "last_name")],
                vec!["Méral", "Dorval"],
            ),
            (
                "Monsieur Dorval à Madame Méral.",
                vec![("Dorval", "last_name"), ("Méral", "last_name")],
                vec!["Dorval", "Méral"],
            ),
            (
                "Monsieur Dorval par Madame Méral.",
                vec![("Dorval", "last_name"), ("Méral", "last_name")],
                vec!["Dorval", "Méral"],
            ),
            (
                "Monsieur Dorval n’obtiendra aucune réponse.",
                vec![("Dorval", "last_name")],
                vec!["Dorval"],
            ),
            (
                "Éloane, le Dr. Bernier.",
                vec![("Éloane", "first_name"), ("Bernier", "last_name")],
                vec!["Éloane", "Bernier"],
            ),
            (
                "Arthur Méral à Nicolas Dorval.",
                vec![
                    ("Arthur", "first_name"),
                    ("Méral", "last_name"),
                    ("Nicolas", "first_name"),
                    ("Dorval", "last_name"),
                ],
                vec!["Arthur Méral", "Nicolas Dorval"],
            ),
        ] {
            let mut rows: Vec<_> = rows
                .into_iter()
                .map(|(value, label)| (value, label, 0.85))
                .collect();
            rows.push((source.trim_end_matches('.'), "person", 0.97));
            let native = c11_native(source, &rows);
            let actual = project_c11_native_evidence(source, &native).unwrap();
            assert_eq!(
                actual
                    .values()
                    .map(|r| &source[r.utf8[0]..r.utf8[1]])
                    .collect::<Vec<_>>(),
                expected,
                "{source}"
            );
        }
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_exact_inner_names_keep_titles_and_signed_negation_outside_replacement() {
        let source = "Écho : Mme Élodie Varnel n’a pas signé, contrairement à M. Luc Méran.";
        let oversized = "Mme Élodie Varnel n’a pas signé, contrairement à M. Luc Méran";
        let native = c11_native(
            source,
            &[
                (oversized, "person", 0.99),
                (oversized, "full_name", 0.12),
                ("Élodie Varnel", "full_name", 0.81),
                ("Luc Méran", "person", 0.77),
                ("Élodie", "first_name", 0.78),
                ("Méran", "last_name", 0.76),
            ],
        );
        assert!(
            project_native_evidence(source, &native)
                .unwrap()
                .values()
                .any(|row| row.utf8 == [source.find(oversized).unwrap(), source.len() - 1])
        );
        let result = project_c11_native_evidence(source, &native).unwrap();
        let actual: Vec<_> = result
            .values()
            .map(|e| {
                assert_eq!(
                    e.char
                        .map(|offset| source.char_indices().nth(offset).unwrap().0),
                    e.utf8
                );
                (&source[e.utf8[0]..e.utf8[1]], e.label.as_str())
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("Élodie Varnel", "person_name"),
                ("Luc Méran", "person_name")
            ]
        );
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_trim_is_conservative_for_temporal_mixed_unknown_and_weak_geometry() {
        for (source, outer, inner, competitor) in [
            (
                "Mme Élodie Varnel a signé.",
                "Mme Élodie Varnel a signé",
                "Élodie Varnel",
                None,
            ),
            (
                "Mme Élodie Varnel 4 avril.",
                "Mme Élodie Varnel 4 avril",
                "Élodie Varnel",
                Some(("4 avril", "date_of_birth", 0.91)),
            ),
            (
                "Mme Élodie Varnel était malade.",
                "Mme Élodie Varnel était malade",
                "Élodie Varnel",
                None,
            ),
            (
                "Mme Élodie Varnel n’a pas signé.",
                "Mme Élodie Varnel n’a pas signé",
                "Élodie Varnel",
                Some(("signé", "employee_id", 0.91)),
            ),
        ] {
            let mut rows = vec![(outer, "person", 0.99), (inner, "full_name", 0.81)];
            rows.extend(competitor);
            let native = c11_native(source, &rows);
            let result = project_c11_native_evidence(source, &native).unwrap();
            let oversized = result
                .values()
                .any(|e| &source[e.utf8[0]..e.utf8[1]] == outer);
            assert_eq!(oversized, source != "Mme Élodie Varnel a signé.");
        }
        let source = "Mme Élodie Varnel ne signe pas.";
        let native = c11_native(
            source,
            &[
                ("Mme Élodie Varnel ne signe pas", "person", 0.91),
                ("Élodie Varnel", "full_name", 0.10),
            ],
        );
        assert_eq!(
            project_c11_native_evidence(source, &native)
                .unwrap()
                .values()
                .map(|e| e.utf8)
                .collect::<Vec<_>>(),
            [[0, source.len() - 1]],
        );
    }

    #[cfg(all(feature = "nemo-c11", feature = "nemo-replay"))]
    #[test]
    fn c11_titled_recomposition_uses_typed_components_despite_exact_generic_aliases() {
        use crate::inference::NemoProfile;
        use crate::nemo_replay::{ProductPhase, replay};
        use crate::txt::{ReviewDecision, TxtSession};

        for (title, first, gap, last, last_alias) in [
            ("Madame", "Éloane", "\u{202f}", "de Varenne", false),
            ("Mme", "Lucie", " ", "D’Armont", true),
            ("Dr.", "Léane", "\u{a0}", "Morval", true),
        ] {
            let source = format!("{title}\u{a0}{first}{gap}{last} répond.\r\n");
            let mut rows = vec![
                (title, "person", 0.90),
                (first, "first_name", 0.83),
                (first, "person", 0.97),
                (last, "last_name", 0.82),
            ];
            if last_alias {
                rows.push((last, "full_name", 0.94));
            }
            let native = c11_native(&source, &rows);
            let name = format!("{first}{gap}{last}");
            let start = source.find(&name).unwrap();
            let span = [start, start + name.len()];
            let mut events = Vec::new();
            let projected = project_c11_native_evidence_traced(&source, &native, &mut |event| {
                events.push(event);
            })
            .unwrap();
            assert!(
                events
                    .iter()
                    .any(|e| e.reason == C11ProjectionReason::JoinedTypedRoles
                        && e.result_utf8 == [span]),
                "{source:?}"
            );
            let rows = projected.values().collect::<Vec<_>>();
            assert_eq!(rows.len(), 1, "{source:?}");
            assert_eq!(rows[0].utf8, span);
            assert_eq!(rows[0].char, span.map(|i| source[..i].chars().count()));
            assert_eq!(rows[0].label, "person_name");
            assert_eq!(rows[0].score, 0.82);

            let mut session = TxtSession::with_seed([42; 32]);
            let ProductPhase::Ready { mut report, review } = replay(
                source.as_bytes(),
                &projected,
                &session,
                &[],
                NemoProfile::ExperimentalS2,
            )
            .unwrap()
            .product
            else {
                panic!("expected an exact product plan");
            };
            assert_eq!(report.entities.len() + review.pending.len(), 1);
            let original = (*report).clone();
            report
                .resolve_export_review(
                    source.as_bytes(),
                    &review,
                    &vec![ReviewDecision::Automatic; review.pending.len()],
                    &original,
                )
                .unwrap();
            let output = session.rewrite(source.as_bytes(), *report).unwrap();
            let rendered = std::str::from_utf8(&output.bytes).unwrap();
            assert!(
                rendered.starts_with(&format!("{title}\u{a0}")),
                "{source:?}"
            );
            assert!(rendered.ends_with(" répond.\r\n"));
            assert!(!rendered.contains(first) && !rendered.contains(last));
            assert_eq!(
                output.restore(rendered).plain_text.as_bytes(),
                source.as_bytes()
            );
        }
    }

    #[cfg(all(feature = "nemo-c11", feature = "nemo-replay"))]
    #[test]
    fn c11_complete_identity_field_resolves_two_disjoint_components_once() {
        use crate::inference::NemoProfile;
        use crate::nemo_replay::{ProductPhase, replay};
        use crate::txt::{ReviewDecision, TxtSession};

        for (text, joins, competing) in [
            ("Nom complet : Éloane\u{202f}Morval\r\n", true, false),
            ("Prénom et nom : Éloane\u{a0}Morval   \n", true, false),
            ("Identité complète : Éloane Morval", true, false),
            ("Nom : Éloane Morval", false, false),
            ("Note : Nom complet : Éloane Morval", false, false),
            ("Nom complet : Éloane à Morval", false, false),
            ("Nom complet : Éloane et Morval", false, false),
            ("Nom complet : Éloane Morval ou Tess", false, false),
            ("Nom complet : Éloane\r\nMorval", false, false),
            ("Nom complet : Éloane Morval", false, true),
        ] {
            let mut rows = vec![
                ("Éloane", "first_name", 0.88),
                ("Éloane", "person", 0.97),
                ("Morval", "last_name", 0.82),
                ("Morval", "full_name", 0.95),
            ];
            if competing {
                rows.push(("Morval", "account_id", 0.98));
            }
            let mut events = Vec::new();
            let projected =
                project_c11_native_evidence_traced(text, &c11_native(text, &rows), &mut |event| {
                    events.push(event);
                })
                .unwrap();
            assert_eq!(
                events
                    .iter()
                    .any(|e| e.reason == C11ProjectionReason::JoinedTypedRoles),
                joins,
                "{text}"
            );
            if !joins {
                continue;
            }
            let mut session = TxtSession::with_seed([42; 32]);
            let ProductPhase::Ready { mut report, review } = replay(
                text.as_bytes(),
                &projected,
                &session,
                &[],
                NemoProfile::ExperimentalS2,
            )
            .unwrap()
            .product
            else {
                panic!("expected an exact product plan");
            };
            assert_eq!(report.entities.len() + review.pending.len(), 1);
            let original = (*report).clone();
            report
                .resolve_export_review(
                    text.as_bytes(),
                    &review,
                    &vec![ReviewDecision::Automatic; review.pending.len()],
                    &original,
                )
                .unwrap();
            let output = session.rewrite(text.as_bytes(), *report).unwrap();
            let rendered = std::str::from_utf8(&output.bytes).unwrap();
            let start = text.find("Éloane").unwrap();
            let end = text.find("Morval").unwrap() + "Morval".len();
            assert!(rendered.starts_with(&text[..start]), "{text}");
            assert!(rendered.ends_with(&text[end..]), "{text}");
            assert_eq!(output.replacement_spans().len(), 1);
            assert!(!rendered.contains("Éloane") && !rendered.contains("Morval"));
            assert_eq!(
                output.restore(rendered).plain_text.as_bytes(),
                text.as_bytes()
            );
        }
    }

    #[cfg(feature = "nemo-c11")]
    #[test]
    fn c11_titled_recomposition_abstains_on_competing_roles_names_and_fragments() {
        for (source, first, last, extra) in [
            ("Mme Anne Claire Perval.", "Anne", "Claire Perval", None),
            ("Mme Anne,\u{a0}Perval.", "Anne", "Perval", None),
            ("Mme Anne\r\nPerval.", "Anne", "Perval", None),
            ("Madame\nAnne Perval.", "Anne", "Perval", None),
            ("Madame la juge a signé.", "la", "juge", None),
            ("Mme Anne Perval.", "Anne", "Perval", Some("account_id")),
            ("Mme Anne Perval.", "Anne", "Perval", Some("first_name")),
        ] {
            let mut observations = vec![
                (first, "first_name", 0.83),
                (last, "last_name", 0.82),
                (first, "person", 0.97),
                (last, "full_name", 0.94),
            ];
            if let Some(label) = extra {
                observations.push((last, label, 0.98));
            }
            let mut events = Vec::new();
            project_c11_native_evidence_traced(
                source,
                &c11_native(source, &observations),
                &mut |event| events.push(event),
            )
            .unwrap();
            assert!(
                !events
                    .iter()
                    .any(|e| e.reason == C11ProjectionReason::JoinedTypedRoles),
                "{source:?}"
            );
        }
    }

    #[cfg(all(feature = "nemo-c11", feature = "nemo-replay"))]
    #[test]
    fn c11_replay_exports_whole_clitic_after_a_clipped_name_and_restores() {
        use crate::inference::NemoProfile;
        use crate::nemo_replay::{ProductPhase, replay};
        use crate::txt::{ReviewDecision, TxtSession};

        let source = "Mr Derval n’arrosera pas les plantes du balcon.\r\n";
        let native = c11_native(
            source,
            &[
                ("Mr Derval n", "person", 0.99),
                ("Derval", "last_name", 0.83),
            ],
        );
        let projected = project_c11_native_evidence(source, &native).unwrap();
        let mut session = TxtSession::with_seed([42; 32]);
        let result = replay(
            source.as_bytes(),
            &projected,
            &session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .unwrap();
        let ProductPhase::Ready { mut report, review } = result.product else {
            panic!("expected an exact surname in review");
        };
        assert_eq!(review.pending.len(), 1);
        assert!(
            session
                .rewrite(source.as_bytes(), (*report).clone())
                .is_err()
        );
        let original = (*report).clone();
        report
            .resolve_export_review(
                source.as_bytes(),
                &review,
                &[ReviewDecision::Automatic],
                &original,
            )
            .unwrap();
        let output = session.rewrite(source.as_bytes(), *report).unwrap();
        let masked = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!masked.contains("Derval"));
        assert!(masked.starts_with("Mr "));
        assert!(masked.ends_with(" n’arrosera pas les plantes du balcon.\r\n"));
        assert_eq!(
            output.restore(masked).plain_text.as_bytes(),
            source.as_bytes()
        );
    }

    #[cfg(all(feature = "nemo-c11", feature = "nemo-replay"))]
    #[test]
    fn c11_replay_preserves_the_verb_and_restores_both_names_exactly() {
        use crate::inference::NemoProfile;
        use crate::nemo_replay::{ProductPhase, replay};
        use crate::txt::{ReviewDecision, TxtSession};

        let source = "Élodie Varnel n’a pas signé, contrairement à Luc Méran.\r\n";
        let native = c11_native(
            source,
            &[
                (source.trim_end().trim_end_matches('.'), "person", 0.99),
                ("Élodie Varnel", "full_name", 0.81),
                ("Luc Méran", "person", 0.77),
            ],
        );
        let projected = project_c11_native_evidence(source, &native).unwrap();
        let mut session = TxtSession::with_seed([42; 32]);
        let result = replay(
            source.as_bytes(),
            &projected,
            &session,
            &[],
            NemoProfile::ExperimentalS2,
        )
        .unwrap();
        let ProductPhase::Ready { mut report, review } = result.product else {
            panic!("expected two safely bounded names in review");
        };
        assert_eq!(review.pending.len(), 2);
        assert!(
            session
                .rewrite(source.as_bytes(), (*report).clone())
                .is_err()
        );
        let original = (*report).clone();
        report
            .resolve_export_review(
                source.as_bytes(),
                &review,
                &[ReviewDecision::Automatic; 2],
                &original,
            )
            .unwrap();
        let output = session.rewrite(source.as_bytes(), *report).unwrap();
        let masked = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!masked.contains("Élodie Varnel") && !masked.contains("Luc Méran"));
        assert!(masked.contains(" n’a pas signé, contrairement à ") && masked.ends_with(".\r\n"));
        assert_eq!(
            output.restore(masked).plain_text.as_bytes(),
            source.as_bytes()
        );
    }

    #[test]
    fn resolves_nested_evidence_and_checks_isolated_surnames() {
        let source = "Émile Durand, Durand, Mme Aubry, Société et Duranton.";
        let mut candidates = EntityMap::new();
        for (text, label, all) in [
            ("Émile Durand", "full_name", false),
            ("Émile Durand", "person", false),
            ("Émile", "first_name", false),
            ("Durand", "last_name", true),
            ("Aubry", "last_name", false),
            ("Société", "last_name", false),
            ("Société", "person", false),
            ("Duranton", "last_name", false),
            ("Société", "organization_name", false),
        ] {
            for (start, _) in source.match_indices(text).take(if all { 2 } else { 1 }) {
                let utf8 = [start, start + text.len()];
                candidates.insert(
                    (utf8, label.to_owned()),
                    Entity {
                        label: label.into(),
                        utf8,
                        char: [0; 2],
                        score: 0.31,
                    },
                );
            }
        }
        let result = reconcile(source, &candidates).unwrap();
        let got: Vec<_> = result
            .values()
            .map(|e| (&source[e.utf8[0]..e.utf8[1]], e.label.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("Émile Durand", "person_name"),
                ("Durand", "last_name"),
                ("Aubry", "last_name"),
                ("Société", "organization_name"),
            ]
        );
    }
    #[test]
    fn corroborated_weak_names_become_review_seeds_without_widening_other_types() {
        let source = "B. Luc, ALPHA ‑ LUNE, Éloi Berger, Ateliers des Peupliers, Bruit.";
        let mut evidence = EntityMap::new();
        for (text, label, score) in [
            ("B. Luc", "person", 0.12),
            ("Luc", "first_name", 0.90),
            ("ALPHA ‑ LUNE", "person", 0.13),
            ("ALPHA", "first_name", 0.25),
            ("LUNE", "last_name", 0.11),
            ("Éloi Berger", "last_name", 0.37),
            ("Ateliers des Peupliers", "organization_name", 0.07),
            ("Ateliers des Peupliers", "company_name", 0.09),
            ("Peupliers", "first_name", 0.71),
            ("Bruit", "person", 0.14),
        ] {
            let start = source.find(text).unwrap();
            let utf8 = [start, start + text.len()];
            let char = utf8.map(|offset| source[..offset].chars().count());
            let entity = Entity {
                label: label.into(),
                utf8,
                char,
                score,
            };
            evidence.insert((utf8, label.into()), entity);
        }
        let ordinary = admitted(&evidence);
        assert!(
            ordinary
                .values()
                .all(|e| e.score >= admission_threshold(&e.label))
        );
        let reviewed = with_review_evidence(source, &ordinary, &evidence).unwrap();
        for (text, label) in [
            ("B. Luc", "person_name"),
            ("ALPHA ‑ LUNE", "person_name"),
            ("Éloi Berger", "person_name"),
            ("Ateliers des Peupliers", "organization_name"),
        ] {
            let start = source.find(text).unwrap();
            assert!(reviewed.contains_key(&([start, start + text.len()], label.into())));
        }
        assert!(
            !reviewed
                .values()
                .any(|row| row.utf8[0] == source.find("Bruit").unwrap())
        );
    }
    #[test]
    fn native_unicode_keys_are_converted_before_checking_independent_name_parts() {
        let source = "Écho : ALPHA ‑ LUNE.";
        let mut native = EntityMap::new();
        for (text, label, score) in [
            ("ALPHA ‑ LUNE", "person", 0.13),
            ("ALPHA", "first_name", 0.25),
            ("LUNE", "last_name", 0.11),
        ] {
            let start = source.find(text).unwrap();
            let utf8 = [start, start + text.len()];
            let char = utf8.map(|offset| source[..offset].chars().count());
            assert_ne!(char, utf8);
            native.insert(
                (char, label.into()),
                Entity {
                    label: label.into(),
                    utf8,
                    char,
                    score,
                },
            );
        }
        let target = [source.find("ALPHA").unwrap(), source.len() - 1];
        let key = (target, "person_name".into());
        let wrong = with_review_evidence(source, &admitted(&native), &native).unwrap();
        assert!(!wrong.contains_key(&key));
        let correct = project_native_evidence(source, &native).unwrap();
        assert!(correct.contains_key(&key));
    }

    #[cfg(feature = "nemo-replay")]
    #[test]
    fn extended_name_requires_review_and_guarded_rewrite_restores_exactly() {
        use crate::inference::NemoProfile;
        use crate::nemo_replay::{ProductPhase, replay};
        use crate::txt::{ReviewDecision, TxtSession};
        let source = "B. Luc répond à contact@example.test.\r\n";
        let evidence = [("B. Luc", "person", 0.13), ("Luc", "first_name", 0.91)]
            .into_iter()
            .map(|(surface, label, score)| {
                let start = source.find(surface).unwrap();
                let utf8 = [start, start + surface.len()];
                let char = utf8.map(|i| source[..i].chars().count());
                (
                    (utf8, label.into()),
                    Entity {
                        label: label.into(),
                        utf8,
                        char,
                        score,
                    },
                )
            })
            .collect();
        let candidates = with_review_evidence(source, &admitted(&evidence), &evidence).unwrap();
        let bytes = source.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let result = replay(bytes, &candidates, &session, &[], NemoProfile::LegalFr).unwrap();
        let ProductPhase::Ready { mut report, review } = result.product else {
            panic!("review blocked");
        };
        assert_eq!(report.identifier_reviews()[0].span().end, "B. Luc".len());
        assert!(session.rewrite(bytes, (*report).clone()).is_err());
        let original = (*report).clone();
        let choices = vec![ReviewDecision::Automatic; review.pending.len()];
        report
            .resolve_export_review(bytes, &review, &choices, &original)
            .unwrap();
        let output = session.rewrite(bytes, *report).unwrap();
        let masked = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!masked.contains("B. Luc"));
        assert!(!masked.contains("contact@example.test"));
        assert_eq!(output.restore(masked).plain_text.as_bytes(), bytes);
    }
}
