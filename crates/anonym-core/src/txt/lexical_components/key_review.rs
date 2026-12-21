//! CP4 v3: component-level decisions, separate from identity links. A
//! known string is reusable only with local lexical evidence. Unknown
//! syntax, mixed ranges and actual generic counterparts are never cleared.
use super::review_context::{LocalProof, ReviewContext};
use super::{
    ByteSpan, DetectionReport, LexicalKey, LexicalKind, LexicalSegment, component_key, intersects,
    role, title_before,
};
use crate::{
    inference::nominal_evidence::NominalRole,
    txt::{
        identity::{name_component, surname_particle},
        nominal_context::horizontal,
        surface::{canonical, restoration_boundary},
    },
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum KeyBlock {
    NoExactKey,
    HomographDocumented,
    GrammaticalOrCivilTitle,
    IndependentOrProtected,
    UnresolvedBoundary,
    CompetingNativeGeometry,
    NoConfirmedNativeRole,
    LocalRoleDisagrees,
    ModalityOrCasing,
    NeedsProofOfNominalUse,
    EligibleSameComponent,
    PriorFrameNotRecognized,
    PartitionNotProven,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum Typed {
    Given,
    Surname,
    Mixed,
    None,
}
fn typed(report: &DetectionReport, span: ByteSpan) -> Typed {
    let n = report.c11_functional_nominal();
    let given = role(n, span, NominalRole::FirstName);
    let surname = role(n, span, NominalRole::LastName);
    let middle = role(n, span, NominalRole::MiddleName);
    match (given, surname, middle) {
        (true, false, false) => Typed::Given,
        (false, true, false) => Typed::Surname,
        (true, true, false) => Typed::Mixed,
        _ => Typed::None,
    }
}
fn written_role(text: &str, span: ByteSpan) -> Typed {
    match super::document_field(text, span).as_deref() {
        Some("nom" | "patronyme" | "nom de famille") => Typed::Surname,
        Some("prénom" | "prénoms") => Typed::Given,
        _ => Typed::None,
    }
}
fn compatible(kind: super::ComponentClass, role: Typed) -> bool {
    use super::ComponentClass::*;
    matches!(
        (kind, role),
        (Given, Typed::Given)
            | (Surname, Typed::Surname)
            | (Mixed, Typed::Given | Typed::Surname | Typed::Mixed)
    )
}
/// These are local grammatical counter-signals, never a global ban on a
/// spelling. The same token in a typed field, after a title or a verified
/// component partition may still denote a person.
fn counterframe(text: &str, span: ByteSpan) -> bool {
    let prefix = &text[text.floor_char_boundary(span.start.saturating_sub(96))..span.start];
    let tail = prefix.rsplit(['\n', '\r']).next().unwrap_or("").trim_end();
    let article = tail
        .rsplit(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("");
    matches!(
        canonical(article).as_str(),
        "le" | "la"
            | "les"
            | "un"
            | "une"
            | "des"
            | "ce"
            | "ces"
            | "cette"
            | "son"
            | "sa"
            | "ses"
            | "leur"
            | "leurs"
    )
}
fn documentary_professionally_unqualified(text: &str, span: ByteSpan) -> bool {
    super::document_field(text, span).is_some_and(|field| {
        matches!(
            field.as_str(),
            "fonction"
                | "qualité"
                | "profession"
                | "objet"
                | "service"
                | "catégorie"
                | "pièce"
                | "référence"
        )
    })
}
pub(super) fn key_status(
    text: &str,
    report: &DetectionReport,
    ctx: &ReviewContext<'_>,
    span: ByteSpan,
    key: Option<&LexicalKey>,
    observed_homographs: &BTreeSet<String>,
) -> KeyBlock {
    let Some(key) = key else {
        return KeyBlock::NoExactKey;
    };
    if observed_homographs.contains(&key.key) {
        return KeyBlock::HomographDocumented;
    }
    let proof = ctx.proof(span);
    match proof {
        LocalProof::IndependentProtection => return KeyBlock::IndependentOrProtected,
        LocalProof::GenericCertified | LocalProof::IsolatedCivilTitle => {
            return KeyBlock::GrammaticalOrCivilTitle;
        }
        LocalProof::MixedNativeGeometry => return KeyBlock::CompetingNativeGeometry,
        LocalProof::IncompleteOrMixedSurface => return KeyBlock::UnresolvedBoundary,
        _ => (),
    }
    let Ok(value) = span.slice(text) else {
        return KeyBlock::UnresolvedBoundary;
    };
    if !value.starts_with(char::is_uppercase)
        || counterframe(text, span)
        || documentary_professionally_unqualified(text, span)
    {
        return KeyBlock::ModalityOrCasing;
    }
    let typed_slot = typed(report, span);
    let written = written_role(text, span);
    if written != Typed::None && !compatible(key.class, written) {
        return KeyBlock::LocalRoleDisagrees;
    }
    if typed_slot == Typed::None {
        return if ctx.same_lexeme_proven(span, key.class) {
            KeyBlock::EligibleSameComponent
        } else if ctx.origin_usable(span) {
            KeyBlock::NeedsProofOfNominalUse
        } else {
            KeyBlock::NoConfirmedNativeRole
        };
    }
    if !compatible(key.class, typed_slot) {
        return KeyBlock::LocalRoleDisagrees;
    }
    // Existing independently qualified spelling + precisely admitted
    // occurrence with compatible explicit component role. Generic
    // contexts, conflicting raw geometry and technical risks were excluded.
    KeyBlock::EligibleSameComponent
}

pub(super) fn equivalence(
    text: &str,
    report: &DetectionReport,
    ctx: &ReviewContext<'_>,
    span: ByteSpan,
    observed_homographs: &BTreeSet<String>,
) -> Option<String> {
    let value = span.slice(text).ok()?;
    if observed_homographs.contains(&component_key(value))
        || counterframe(text, span)
        || documentary_professionally_unqualified(text, span)
        || !value.starts_with(char::is_uppercase)
    {
        return None;
    }
    match ctx.proof(span) {
        LocalProof::ExactCompatibleFrame { .. } | LocalProof::NominalEvidenceOnly => (),
        _ => return None,
    }
    let typed_slot = typed(report, span);
    let written = written_role(text, span);
    let title = title_before(text, span.start).is_some_and(|t| t.clearable && !t.wrapped);
    if (typed_slot != Typed::None
        && written != Typed::None
        && typed_slot != written
        && typed_slot != Typed::Mixed)
        || (title && typed_slot == Typed::Given)
    {
        return None;
    }
    // A component-role assertion and compatible case/modal frame support
    // one explicit question per lexical key. Does not license automation
    // for a novel key and never asserts that the occurrences have one owner.
    match (typed_slot, written, title) {
        (Typed::Given, _, false) | (_, Typed::Given, false) => Some("typed_given".into()),
        (Typed::Surname, _, _) | (_, Typed::Surname, true) | (_, Typed::Surname, false) => {
            Some("typed_surname".into())
        }
        (Typed::Mixed, _, _) => None,
        _ => ctx.context_group(span),
    }
}

/// A question may bundle compatible unresolved uses without asserting
/// a titular identity or relaxing the evidence for an automatic edit.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum ConfirmationUse {
    Given,
    Surname,
    Unspecified,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ConfirmationBlock {
    DocumentaryHomograph,
    GenericOrDocumentaryCounterframe,
    NonUppercaseOrPotentialHomograph,
    IndependentProtection,
    UncertainBoundary,
    ConflictingNominalRoles,
    InsufficientEvidenceForNewKey,
}

pub(super) fn confirmation_use(
    text: &str,
    report: &DetectionReport,
    ctx: &ReviewContext<'_>,
    span: ByteSpan,
    known: Option<&LexicalKey>,
    documented_title_split: bool,
    homograph: bool,
) -> Result<ConfirmationUse, ConfirmationBlock> {
    use ConfirmationBlock::*;
    let value = span.slice(text).map_err(|_| UncertainBoundary)?;
    let written = written_role(text, span);
    if homograph
        && (!cfg!(feature = "lexical-review-cp4-v5")
            || !matches!(
                super::document_field(text, span).as_deref(),
                Some("patronyme" | "nom de famille" | "prénom" | "prénoms")
            )
            || !matches!(ctx.proof(span), LocalProof::ExactCompatibleFrame { .. }))
    {
        return Err(DocumentaryHomograph);
    }
    if counterframe(text, span) || documentary_professionally_unqualified(text, span) {
        return Err(GenericOrDocumentaryCounterframe);
    }
    if !value.starts_with(char::is_uppercase) {
        return Err(NonUppercaseOrPotentialHomograph);
    }
    let proof = ctx.proof(span);
    match proof {
        LocalProof::IndependentProtection => return Err(IndependentProtection),
        LocalProof::GenericCertified | LocalProof::IsolatedCivilTitle => {
            return Err(GenericOrDocumentaryCounterframe);
        }
        LocalProof::IncompleteOrMixedSurface => return Err(UncertainBoundary),
        // A certified stripping of an included title makes that particular
        // overlay expected. No other uncertain geometry is bundled.
        LocalProof::MixedNativeGeometry if !documented_title_split => {
            return Err(UncertainBoundary);
        }
        _ => (),
    }
    let role = typed(report, span);
    let titled = documented_title_split
        || title_before(text, span.start).is_some_and(|t| t.clearable && !t.wrapped);
    if role == Typed::Mixed
        || (role != Typed::None && written != Typed::None && role != written)
        || (titled && (role == Typed::Given || written == Typed::Given))
    {
        return Err(ConflictingNominalRoles);
    }
    let asserted = match (role, written, titled) {
        (Typed::Given, _, _) | (_, Typed::Given, _) => ConfirmationUse::Given,
        (Typed::Surname, _, _) | (_, Typed::Surname, _) | (_, _, true) => ConfirmationUse::Surname,
        _ => ConfirmationUse::Unspecified,
    };
    if (known.is_none()
        && value.split_whitespace().count() > 1
        && asserted == ConfirmationUse::Unspecified)
        || (known.is_none() && proof == LocalProof::NoNominalProof)
    {
        return Err(InsufficientEvidenceForNewKey);
    }
    Ok(asserted)
}

pub(super) struct CompositeRepair {
    pub original: ByteSpan,
    pub hits: Vec<(ByteSpan, usize)>,
    pub preserved: Vec<ByteSpan>,
    pub remaining: Vec<LexicalSegment>,
}

fn no_name_connectors(value: &str, at_start: bool, at_end: bool) -> bool {
    let v = canonical(value.trim());
    if v.is_empty()
        || v.chars()
            .all(|c| matches!(c, ',' | ';' | ':' | '.' | '(' | ')' | '«' | '»' | '•' | '●'))
    {
        return true;
    }
    if at_start {
        return matches!(
            v.as_str(),
            "de" | "à" | "par" | "selon" | "d'après" | "et" | "● de" | "• de"
        );
    }
    if at_end {
        return matches!(
            v.as_str(),
            "déclare"
                | "déclare."
                | "confirme."
                | "répond."
                | "signe."
                | "conteste."
                | "n'obtiendra aucune réponse."
        );
    }
    matches!(
        v.as_str(),
        "de" | "à"
            | "par"
            | "et"
            | "ou"
            | "menaçait"
            | "répondait"
            | "a déclaré"
            | "a répondu"
            | "confirme"
            | "signe"
            | "conteste"
    )
}

// Extends only a proven internal connector between two independently
// established components. Do not treat arbitrary lowercase prose as clear.
fn coordinated_components(text: &str, from: usize, to: usize, ctx: &ReviewContext<'_>) -> bool {
    if !cfg!(feature = "lexical-review-cp4-v5") || from >= to {
        return false;
    }
    let raw = &text[from..to];
    let value = raw.trim_matches(horizontal);
    if value.chars().any(char::is_uppercase) {
        return false;
    }
    let start = from + raw.len() - raw.trim_start_matches(horizontal).len();
    let span = ByteSpan {
        start,
        end: start + value.len(),
    };
    let grammar = value
        .split(horizontal)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        grammar.as_str(),
        "ainsi que" | "en présence de" | "auprès de"
    ) && !ctx.pinned_at(span)
        && !ctx.origin_usable(span)
        && !ctx.nominal_component_inside(span)
}

fn safe_piece(
    text: &str,
    span: ByteSpan,
    idx: usize,
    keys: &[LexicalKey],
    report: &DetectionReport,
    ctx: &ReviewContext<'_>,
) -> bool {
    use super::ComponentClass::*;
    let Ok(value) = span.slice(text) else {
        return false;
    };
    if !value.starts_with(char::is_uppercase)
        || !super::plan::strict_boundary(text, span)
        || surname_particle(value)
        || !value
            .split(horizontal)
            .filter(|r| !r.is_empty())
            .all(name_component)
        || ctx.pinned_at(span)
        || counterframe(text, span)
    {
        return false;
    }
    let title = title_before(text, span.start).is_some_and(|t| t.clearable && !t.wrapped);
    let explicit = typed(report, span);
    if title && keys[idx].class != Given && explicit != Typed::Given {
        return crate::txt::identity::bounded_surname_shape(value, false);
    }
    // For given/surname adjacent to each other, do not claim coverage
    // merely because both strings happen to be known: raw exact role
    // evidence is mandatory, including for the names in a longer span.
    compatible(keys[idx].class, explicit)
}

/// Extract only independently supported known components. A lexical miss
/// or unexplained connector remains a mandatory residual rather than being
/// swallowed by a replacement. No protection is pruned by substring.
pub(super) fn composite(
    text: &str,
    report: &DetectionReport,
    ctx: &ReviewContext<'_>,
    outer: ByteSpan,
    exact_hits: &[(ByteSpan, usize)],
    keys: &[LexicalKey],
    counter: &BTreeSet<String>,
) -> Option<CompositeRepair> {
    if ctx.pinned_at(outer) || !restoration_boundary(text, outer.start, outer.end) {
        return None;
    }
    let source = outer.slice(text).ok()?;
    if source
        .chars()
        .any(|c| c.is_ascii_digit() || matches!(c, '@' | '/' | '\\' | '\r' | '\n' | '\t'))
        || source.split_whitespace().count() < 2
    {
        return None;
    }
    let native = report.c11_functional_nominal();
    let usable_outer =
        role(native, outer, NominalRole::Person) || role(native, outer, NominalRole::FullName);
    let mut hits = Vec::new();
    for &(span, idx) in exact_hits {
        if span == outer
            || span.start < outer.start
            || span.end > outer.end
            || counter.contains(&keys[idx].key)
        {
            continue;
        }
        if !safe_piece(text, span, idx, keys, report, ctx) {
            continue;
        }
        if !usable_outer && typed(report, span) == Typed::None {
            continue;
        }
        if let Some((previous, _)) = hits.last()
            && intersects(*previous, span)
        {
            if previous.start <= span.start && previous.end >= span.end {
                continue;
            }
            return None;
        }
        hits.push((span, idx));
    }
    if hits.is_empty() {
        return None;
    }
    let mut out = CompositeRepair {
        original: outer,
        hits,
        preserved: vec![],
        remaining: vec![],
    };
    let mut cursor = outer.start;
    let mark = |output: &mut CompositeRepair, start: usize, end: usize, known: bool| {
        if start >= end {
            return;
        }
        let span = ByteSpan { start, end };
        if known {
            output.preserved.push(span);
        } else {
            let fragment = &text[start..end];
            let left = start + fragment.len() - fragment.trim_start_matches(horizontal).len();
            let right = left + fragment.trim_matches(horizontal).len();
            if start < left {
                output.preserved.push(ByteSpan { start, end: left });
            }
            if left < right {
                output.remaining.push(LexicalSegment {
                    span: ByteSpan {
                        start: left,
                        end: right,
                    },
                    kind: LexicalKind::ReviewBoundary,
                });
            }
            if right < end {
                output.preserved.push(ByteSpan { start: right, end });
            }
        }
    };
    for (span, _) in out.hits.clone() {
        if let Some(t) = title_before(text, span.start)
            .filter(|t| t.clearable && !t.wrapped && cursor <= t.span[0])
        {
            mark(
                &mut out,
                cursor,
                t.span[0],
                no_name_connectors(&text[cursor..t.span[0]], cursor == outer.start, false)
                    || (cursor > outer.start
                        && coordinated_components(text, cursor, t.span[0], ctx)),
            );
            mark(&mut out, t.span[0], span.start, true);
        } else {
            mark(
                &mut out,
                cursor,
                span.start,
                no_name_connectors(&text[cursor..span.start], cursor == outer.start, false)
                    || (cursor > outer.start
                        && coordinated_components(text, cursor, span.start, ctx)),
            );
        }
        cursor = span.end;
    }
    mark(
        &mut out,
        cursor,
        outer.end,
        no_name_connectors(&text[cursor..outer.end], false, true),
    );
    Some(out)
}

pub(super) fn originals_index(keys: &[LexicalKey]) -> BTreeMap<&str, &LexicalKey> {
    keys.iter().map(|k| (k.key.as_str(), k)).collect()
}
