//! Read-only context for manual review. Neither quoted roles nor different
//! roles establishes (non-)identity. This module never alters review or export.
use super::{ByteSpan, DetectionReport, TxtError, TxtSession, decode,
    nemo_exact_group_research::inspect_exact_person_groups};
use std::collections::BTreeMap;

/// Source spans only; not a verified role, owner, or decision. A future UI
/// may display an explicitly attributed role, clearly marked unverified.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct DocumentaryRoleCue {
    pub person: ByteSpan,
    pub role_surface: ByteSpan,
}

fn unquoted_prefix(prefix: &str) -> bool {
    if prefix.matches('"').count() % 2 != 0 { return false; }
    for (open, close) in [('«', '»'), ('“', '”')] {
        let mut depth = 0usize;
        for c in prefix.chars() {
            if c == open { depth += 1; }
            if c == close && depth > 0 { depth -= 1; }
        }
        if depth != 0 { return false; }
    }
    true
}

fn role_span(text: &str, person: ByteSpan) -> Option<ByteSpan> {
    let before = text.get(..person.start)?;
    let clause = before.rsplit(['.', '!', '?', '\r', '\n']).next()?;
    // The detected subject must start its sentence. Reject introductions,
    // neighbouring names and reported speech rather than guessing scope.
    if !clause.trim().is_empty() || !unquoted_prefix(before) { return None; }
    let tail = text.get(person.end..)?;
    let (marker, value) = [", en qualité de ", ", en qualité d’", ", en qualité d'"]
        .into_iter().find_map(|marker| tail.strip_prefix(marker).map(|value| (marker, value)))?;
    // Cap the lookahead before splitting or examining a phrase in bulk.
    let stop = value.char_indices().take(49)
        .find(|(_, c)| matches!(c, ',' | '.' | ';' | ':' | '\r' | '\n'))?;
    if stop.1 != ',' || stop.0 == 0 { return None; }
    let role = value.get(..stop.0)?;
    const NON_RESTRICTIVE: [&str; 25] = ["a", "à", "de", "du", "des", "en", "et", "ou", "pour",
        "par", "avec", "sans", "selon", "comme", "contre", "sous", "sur", "chez", "dite", "dit",
        "le", "la", "les", "lui", "elle"];
    if role.trim() != role || !(1..=4).contains(&role.split(' ').count())
        || role.split(' ').any(|word| {
            word.is_empty() || NON_RESTRICTIVE.contains(&word)
                || !word.starts_with(char::is_lowercase)
                || !word.ends_with(char::is_lowercase)
                || word.chars().any(|c| !c.is_lowercase() && c != '-')
        })
    {
        return None;
    }
    let start = person.end + marker.len();
    Some(ByteSpan { start, end: start + stop.0 })
}

/// Local sidecar for already-pending exact-graphy groups. Repeated role
/// strings within a group are not useful contrastive cues and are omitted.
/// A cue is never consumed by grouping, confirmation, or export.
pub fn inspect_exact_person_role_cues(
    session: &TxtSession, input: &[u8], report: &DetectionReport,
) -> Result<Vec<DocumentaryRoleCue>, TxtError> {
    let (text, _) = decode(input)?;
    let groups = inspect_exact_person_groups(session, input, report)?;
    let mut cues = Vec::new();
    for group in groups {
        let mut distinct: BTreeMap<&str, Option<DocumentaryRoleCue>> = BTreeMap::new();
        for member in group.members.into_iter().filter(|member| member.vetoes.is_empty()) {
            if let Some(role_surface) = role_span(text, member.span) {
                let key = role_surface.slice(text)?;
                distinct.entry(key).and_modify(|previous| *previous = None)
                    .or_insert(Some(DocumentaryRoleCue { person: member.span, role_surface }));
            }
        }
        cues.extend(distinct.into_values().flatten());
    }
    cues.sort_by_key(|cue| cue.person);
    Ok(cues)
}
