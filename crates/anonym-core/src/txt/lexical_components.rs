//! CP2: read-only lexical qualification. This plan has no write or export
//! authority. It does not interpret holders, suggestions, scores as votes, or
//! alter the A review, the detector, the thresholds or independent masks.
use super::{
    ByteSpan, Category, DetectionReport, DetectionSource, NemoDisposition, TxtError, decode,
    experimental_s2::{admission_threshold, c11_full_name, c11_name_atom, c11_surname},
    identity::{bounded_surname_shape, person_name, person_title_end},
    nemo_adapter::{
        bounded_linguistic_proof, certified_judicial_role, contextual_prose_fragment,
        document_field, generic_role_surface, standalone_civil_title,
    },
    nominal_context::{horizontal, title_before},
    protected::ProtectedRanges,
    surface::{canonical, restoration_boundary},
};
use crate::inference::{
    NemoProfile,
    nominal_evidence::{NominalEvidence, NominalRole},
};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LexicalKind {
    Given,
    Surname,
    NominalRoleUnknown,
    CivilTitle,
    Generic,
    Layout,
    AlreadyCovered,
    CriticalConflict,
    ReviewNature,
    ReviewBoundary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LexicalSegment {
    pub span: ByteSpan,
    pub kind: LexicalKind,
}

#[derive(Debug, Eq, PartialEq)]
pub struct LexicalQualification {
    /// Disjoint segments. Gaps outside the union of qualified ranges are not
    /// classified by CP2. This value and its geometry must not be logged.
    pub segments: Vec<LexicalSegment>,
}

impl LexicalQualification {
    pub fn counts(&self) -> BTreeMap<LexicalKind, usize> {
        let mut counts = BTreeMap::new();
        for seg in &self.segments {
            *counts.entry(seg.kind).or_default() += 1;
        }
        counts
    }
}

fn nominal_label(label: &str) -> bool {
    matches!(
        label,
        "person_name" | "first_name" | "last_name" | "middle_name"
    )
}

fn is_nominal_field(field: &str) -> bool {
    matches!(
        field,
        "nom"
            | "nom de famille"
            | "patronyme"
            | "prénom"
            | "prénoms"
            | "nom complet"
            | "identité complète"
            | "prénom et nom"
            | "nom, prénom"
            | "nom et prénom"
    )
}

fn has_legacy_proof(text: &str, span: ByteSpan, label: &str) -> bool {
    generic_role_surface(text, span, Category::Person)
        || certified_judicial_role(text, span)
        || contextual_prose_fragment(text, span)
        || bounded_linguistic_proof(text, span, label).is_some()
}

fn sentence_start(text: &str, position: usize) -> bool {
    text[..position]
        .rsplit(['\r', '\n'])
        .next()
        .is_some_and(|line| {
            let tail = line.trim_end();
            tail.is_empty() || tail.ends_with(['.', '!', '?'])
        })
}

fn grammatical_title_subject(text: &str, span: ByteSpan) -> bool {
    let Ok(value) = span.slice(text) else {
        return false;
    };
    if person_title_end(&format!("{value} ")) != Some(value.len() + 1)
        || !restoration_boundary(text, span.start, span.end)
        || !sentence_start(text, span.start)
    {
        return false;
    }
    static PREDICATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^[ \x{a0}\x{202f}]+(?:a signé|a répondu|répond|signe|confirme|indique)(?:[ \x{a0}\x{202f}.,;:]|$)"
    ).expect("fixed grammar")
    });
    PREDICATE.is_match(&text[span.end..])
}

fn bounded_non_nominal_object(text: &str, span: ByteSpan) -> bool {
    static OBJECT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b(?:reçoit|offre|dépose|cueille)[ \x{a0}\x{202f}]+(?:une|des)[ \x{a0}\x{202f}]+$",
        )
        .expect("fixed non-nominal object frame")
    });
    let Ok(value) = span.slice(text) else {
        return false;
    };
    if !matches!(
        value,
        "rose" | "roses" | "tulipe" | "tulipes" | "fleur" | "fleurs"
    ) || !restoration_boundary(text, span.start, span.end)
    {
        return false;
    }
    let left = text[..span.start].floor_char_boundary(span.start.saturating_sub(96));
    OBJECT.is_match(&text[left..span.start])
        && text[span.end..]
            .trim_start_matches(horizontal)
            .starts_with(['.', ',', ';', '\n', '\r'])
}

fn bounded_signature_predicate(text: &str, span: ByteSpan) -> bool {
    static PREDICATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^[ \x{a0}\x{202f}]+(?:a signé|témoigne|signe|répond|confirme)(?:[ \x{a0}\x{202f}.,;:]|$)"
    ).expect("fixed personal predicate")
    });
    sentence_start(text, span.start) && PREDICATE.is_match(&text[span.end..])
}

fn grammatical_role_subject(text: &str, span: ByteSpan) -> bool {
    static FRAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)^(?:le|la|les)[ \x{a0}\x{202f}]+(?P<role>",
        r"juge(?:[ \x{a0}\x{202f}]+des[ \x{a0}\x{202f}]+enfants|[ \x{a0}\x{202f}]+aux[ \x{a0}\x{202f}]+affaires[ \x{a0}\x{202f}]+familiales)?",
        r"|médecin|mère|père|parents)[ \x{a0}\x{202f}]+",
        r"(?:statue|répond(?:ent)?|parle(?:nt)?|arrive(?:nt)?|ont été entendus|ordonne)(?:[ \x{a0}\x{202f}.,;:]|$)"
    )).expect("fixed role frame")
    });
    let line_left = text[..span.start].rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let at = line_left;
    let rest = &text[at..];
    let limit = rest.floor_char_boundary(rest.len().min(256));
    FRAME
        .captures(&rest[..limit])
        .and_then(|c| c.name("role"))
        .is_some_and(|role| at + role.start() <= span.start && span.end <= at + role.end())
        && restoration_boundary(text, span.start, span.end)
}

fn intersects(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

fn within(outer: ByteSpan, inner: ByteSpan) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn role(native: &NominalEvidence, span: ByteSpan, role: NominalRole) -> bool {
    native
        .roles_at(span.start, span.end)
        .iter()
        .any(|row| row.role == role && row.score >= admission_threshold(role.native_label()))
}

fn append_span(out: &mut Vec<LexicalSegment>, start: usize, end: usize, kind: LexicalKind) {
    if start < end {
        out.push(LexicalSegment {
            span: ByteSpan { start, end },
            kind,
        });
    }
}

/// Decompose only admissible geometry, reusing the existing C11 shapes.
/// A positive typed field or title can confirm role; a standalone native
/// component without documentary support still needs review of its nature.
fn nominal_parts(
    text: &str,
    span: ByteSpan,
    native: &NominalEvidence,
) -> Option<Vec<LexicalSegment>> {
    let value = span.slice(text).ok()?;
    if !restoration_boundary(text, span.start, span.end) {
        return None;
    }
    if let Some(("nom, prénom" | "nom et prénom", (left, right))) = document_field(text, span)
        .as_deref()
        .zip(value.split_once(','))
        && c11_surname(left)
        && right.starts_with(horizontal)
        && c11_name_atom(right.trim_start_matches(horizontal))
    {
        let a = ByteSpan {
            start: span.start,
            end: span.start + left.len(),
        };
        let b = ByteSpan {
            start: span.end - right.trim_start_matches(horizontal).len(),
            end: span.end,
        };
        if role(native, a, NominalRole::LastName) && role(native, b, NominalRole::FirstName) {
            return Some(vec![
                LexicalSegment {
                    span: a,
                    kind: LexicalKind::Surname,
                },
                LexicalSegment {
                    span: ByteSpan {
                        start: a.end,
                        end: b.start,
                    },
                    kind: LexicalKind::Layout,
                },
                LexicalSegment {
                    span: b,
                    kind: LexicalKind::Given,
                },
            ]);
        }
    }
    let field = document_field(text, span);
    let explicit = field.as_deref();
    let title = title_before(text, span.start).filter(|title| title.clearable);
    let given = role(native, span, NominalRole::FirstName);
    let surname = role(native, span, NominalRole::LastName);
    let middle = role(native, span, NominalRole::MiddleName);
    let full = role(native, span, NominalRole::FullName) || role(native, span, NominalRole::Person);
    if c11_full_name(text, [span.start, span.end]) {
        let parts = person_name(value)?;
        // A middle component requires independent exact typing later. Never
        // discard it to make an otherwise attractive partition pass.
        if !parts.middle.is_empty()
            || matches!(
                explicit,
                Some("nom" | "nom de famille" | "patronyme" | "prénom" | "prénoms")
            )
        {
            return None;
        }
        let given_end = span.start + parts.given.len();
        let surname_start = span.end - parts.surname.len();
        let a = ByteSpan {
            start: span.start,
            end: given_end,
        };
        let b = ByteSpan {
            start: surname_start,
            end: span.end,
        };
        let corroborated = title.is_some()
            || matches!(
                explicit,
                Some("nom complet" | "identité complète" | "prénom et nom")
            )
            || (role(native, a, NominalRole::FirstName) && role(native, b, NominalRole::LastName))
            || (full
                && bounded_signature_predicate(text, span)
                && super::pseudonyms::given_name_gender(&super::pseudonyms::fold_name(
                    parts.given,
                ))
                .is_some());
        if corroborated
            && (full
                || (role(native, a, NominalRole::FirstName)
                    && role(native, b, NominalRole::LastName)))
        {
            let mut out = vec![];
            append_span(&mut out, span.start, given_end, LexicalKind::Given);
            append_span(&mut out, given_end, surname_start, LexicalKind::Layout);
            append_span(&mut out, surname_start, span.end, LexicalKind::Surname);
            return Some(out);
        }
    }
    let surname_shape = c11_surname(value) || bounded_surname_shape(value, true);
    let single = if matches!(explicit, Some("nom" | "nom de famille" | "patronyme"))
        && surname_shape
        && (surname || full)
    {
        LexicalKind::Surname
    } else if matches!(explicit, Some("prénom" | "prénoms"))
        && c11_name_atom(value)
        && (given || full)
    {
        LexicalKind::Given
    } else if title.is_some() && surname_shape && (surname || full && !value.contains(horizontal)) {
        if given || middle {
            LexicalKind::NominalRoleUnknown
        } else {
            LexicalKind::Surname
        }
    } else {
        return None;
    };
    Some(vec![LexicalSegment { span, kind: single }])
}

struct Inputs<'a> {
    text: &'a str,
    report: &'a DetectionReport,
    native: &'a NominalEvidence,
    protected: ProtectedRanges,
    unrelated: Vec<ByteSpan>,
    required: Vec<ByteSpan>,
    exact_middle_fallback: BTreeSet<ByteSpan>,
}

impl Inputs<'_> {
    fn classify(
        &self,
        span: ByteSpan,
        label: &str,
        disposition: NemoDisposition,
        next: Option<&crate::inference::NemoEntity>,
    ) -> Vec<LexicalSegment> {
        let one = |kind| vec![LexicalSegment { span, kind }];
        let Ok(value) = span.slice(self.text) else {
            return one(LexicalKind::ReviewBoundary);
        };
        // An exact model-only middle_name fallback can have a grammatical
        // interpretation without changing the existing protective disposition.
        // This is a CP2 finding, never permission to clear or bypass a mask.
        let grammatical_middle = label == "middle_name"
            && self.exact_middle_fallback.contains(&span)
            && !self.protected.overlaps(span)
            && grammatical_role_subject(self.text, span);
        if grammatical_middle {
            return one(LexicalKind::Generic);
        }
        if self.required.iter().any(|&item| intersects(item, span)) {
            return one(
                if self.required.iter().any(|&item| within(item, span))
                    && self
                        .report
                        .entities
                        .iter()
                        .any(|item| item.category().requires_masking() && within(item.span(), span))
                {
                    LexicalKind::AlreadyCovered
                } else {
                    LexicalKind::CriticalConflict
                },
            );
        }
        // Never reinterpret another category's active proposal, independent
        // source span, or preserved boundary as a nominal substitution.
        if self.unrelated.iter().any(|&item| intersects(item, span))
            || self.protected.overlaps(span)
        {
            return one(LexicalKind::ReviewBoundary);
        }
        if !restoration_boundary(self.text, span.start, span.end) {
            return one(LexicalKind::ReviewBoundary);
        }
        let is_title = standalone_civil_title(self.text, span, next)
            || grammatical_title_subject(self.text, span);
        if is_title && !document_field(self.text, span).is_some_and(|x| is_nominal_field(&x)) {
            return one(LexicalKind::CivilTitle);
        }
        if !document_field(self.text, span).is_some_and(|x| is_nominal_field(&x))
            && (disposition == NemoDisposition::PreservedGenericNominalRole
                || has_legacy_proof(self.text, span, label)
                || grammatical_role_subject(self.text, span)
                || bounded_non_nominal_object(self.text, span))
        {
            return one(LexicalKind::Generic);
        }
        if let Some(parts) = nominal_parts(self.text, span, self.native) {
            return parts;
        }

        let native = self.native.observations();
        let lo = native.partition_point(|row| row.start < span.start);
        let hi = native.partition_point(|row| row.start < span.end);
        let mut exact: BTreeMap<ByteSpan, Vec<LexicalSegment>> = BTreeMap::new();
        for row in &native[lo..hi] {
            let inside = ByteSpan {
                start: row.start,
                end: row.end,
            };
            if inside != span
                && within(span, inside)
                && let Some(parts) = nominal_parts(self.text, inside, self.native)
            {
                exact.insert(inside, parts);
            }
        }
        if exact.is_empty() {
            return one(LexicalKind::ReviewNature);
        }
        let mut kept = Vec::<(ByteSpan, Vec<LexicalSegment>)>::new();
        for (part, segments) in exact {
            if let Some((before, _)) = kept.last() {
                if within(*before, part) {
                    continue;
                }
                if intersects(*before, part) {
                    return one(LexicalKind::ReviewBoundary);
                }
            }
            kept.push((part, segments));
        }
        let mut out = Vec::new();
        let mut cursor = span.start;
        for (part, segments) in kept {
            // Derivation of civil titles requires a separately qualified
            // nominal value at their right edge. Do not retain arbitrary
            // prepositions or clause fragments as name components.
            let title =
                title_before(self.text, part.start).filter(|t| t.clearable && cursor <= t.span[0]);
            if let Some(title) = title {
                self.gap(&mut out, cursor, title.span[0]);
                append_span(
                    &mut out,
                    title.span[0],
                    title.span[1],
                    LexicalKind::CivilTitle,
                );
                self.gap(&mut out, title.span[1], part.start);
            } else {
                self.gap(&mut out, cursor, part.start);
            }
            out.extend(segments);
            cursor = part.end;
        }
        self.gap(&mut out, cursor, span.end);
        debug_assert_eq!(
            out.iter().map(|x| x.span.end - x.span.start).sum::<usize>(),
            value.len()
        );
        out
    }

    fn gap(&self, out: &mut Vec<LexicalSegment>, start: usize, end: usize) {
        if start == end {
            return;
        }
        let gap = &self.text[start..end];
        let trimmed = gap.trim();
        let head = gap.len() - gap.trim_start().len();
        let content_start = start + head;
        if trimmed.is_empty() {
            append_span(out, start, end, LexicalKind::Layout);
            return;
        }
        let content_end = content_start + trimmed.len();
        let lowered = canonical(trimmed);
        let grammar = matches!(
            lowered.as_str(),
            "de" | "à"
                | "par"
                | "et"
                | "●"
                | "•"
                | ","
                | ";"
                | ":"
                | "."
                | "menaçait"
                | "répond"
                | "répondit"
                | "a répondu"
                | "signe"
                | "a signé"
                | "ne signe pas"
                | "n'obtiendra aucune réponse"
        );
        append_span(out, start, content_start, LexicalKind::Layout);
        append_span(
            out,
            content_start,
            content_end,
            if grammar {
                LexicalKind::Generic
            } else {
                LexicalKind::ReviewBoundary
            },
        );
        append_span(out, content_end, end, LexicalKind::Layout);
    }
}

/// Explicit CP2 opt-in for the already prepared C11 report; merely compiling
/// the feature does not alter any runtime or the legacy arm.
pub fn qualify(input: &[u8], report: &DetectionReport) -> Result<LexicalQualification, TxtError> {
    let (text, _) = decode(input)?;
    if report.source_digest != <[u8; 32]>::from(Sha256::digest(input))
        || report.nemo_profile != Some(NemoProfile::ExperimentalS2)
        || report.nemo_llm_enabled != Some(false)
        || !report.c11_functional_nominal().is_available()
        || !report.c11_functional_nominal().checked_for_source(text)
    {
        return Err(TxtError::StaleReport);
    }
    let mut stages = Inputs {
        text,
        report,
        native: report.c11_functional_nominal(),
        protected: ProtectedRanges::find(text),
        unrelated: vec![],
        required: vec![],
        exact_middle_fallback: BTreeSet::new(),
    };
    for row in report.entities.iter().chain(&report.identifier_reviews) {
        if !row.category().requires_masking()
            && row.category() == Category::Person
            && row.source() == DetectionSource::Nemo
        {
            continue;
        }
        if row.category().requires_masking() {
            stages.required.push(row.span());
        } else {
            stages.unrelated.push(row.span());
        }
    }
    let rows = report.nemo_product_observations();
    if rows.iter().any(|row| row.raw.label == "middle_name") {
        let independent = super::rules::detections(text);
        for row in rows.iter().filter(|row| {
            row.raw.label == "middle_name"
                && row.raw.source == "fallback"
                && row.mapped_category == Some(Category::SensitiveData)
                && row.disposition == NemoDisposition::ReviewRequired
        }) {
            let span = ByteSpan {
                start: row.raw.start,
                end: row.raw.end,
            };
            if !independent
                .iter()
                .any(|r| r.category().requires_masking() && intersects(r.span(), span))
                && !stages.unrelated.iter().any(|&r| intersects(r, span))
                && !report
                    .entities
                    .iter()
                    .any(|r| r.category().requires_masking() && intersects(r.span(), span))
                && stages
                    .required
                    .iter()
                    .filter(|&&other| intersects(other, span))
                    .copied()
                    .eq([span])
                && report.identifier_reviews.iter().any(|r| {
                    r.span() == span
                        && r.category() == Category::SensitiveData
                        && r.source() == DetectionSource::Nemo
                })
            {
                stages.exact_middle_fallback.insert(span);
            }
        }
    }
    let mut segments: Vec<LexicalSegment> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if !nominal_label(&row.raw.label) {
            continue;
        }
        let span = ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        };
        if span.start >= span.end
            || span.slice(text).is_err()
            || segments
                .last()
                .is_some_and(|prev| prev.span.end > span.start)
        {
            return Err(TxtError::InvalidSpan);
        }
        // Explicit typed documentary fields, e.g. a middle_name false label,
        // are not a precedent for clearing a different category.
        let classified = stages.classify(
            span,
            &row.raw.label,
            row.disposition,
            rows.get(i + 1).map(|r| &r.raw),
        );
        segments.extend(classified);
    }
    // A native component can be absent from the final labels. Use an
    // unopposed exact role with an independent, complete written field, or
    // the same bounded grammatical evidence. The score alone never adds
    // a range. A later protection path still has to revalidate these spans.
    let mut nominal_spans: Vec<_> = segments.iter().map(|seg| seg.span).collect();
    nominal_spans.sort_unstable();
    let touches = |span: ByteSpan| {
        let start = nominal_spans.partition_point(|s| s.end <= span.start);
        nominal_spans
            .get(start)
            .is_some_and(|s| intersects(*s, span))
    };
    let mut supplemental = BTreeMap::<ByteSpan, Vec<LexicalSegment>>::new();
    for row in stages.native.observations() {
        let span = ByteSpan {
            start: row.start,
            end: row.end,
        };
        if touches(span) || row.score < admission_threshold(row.role.native_label()) {
            continue;
        }
        let certified_context = document_field(text, span)
            .is_some_and(|heading| is_nominal_field(&heading))
            || grammatical_role_subject(text, span)
            || grammatical_title_subject(text, span)
            || bounded_non_nominal_object(text, span);
        if certified_context {
            let label = match row.role {
                NominalRole::Person | NominalRole::FullName => "person_name",
                NominalRole::FirstName => "first_name",
                NominalRole::LastName => "last_name",
                NominalRole::MiddleName => "middle_name",
            };
            supplemental.entry(span).or_insert_with(|| {
                stages.classify(span, label, NemoDisposition::ReviewRequired, None)
            });
        }
    }
    let mut accepted: Vec<(ByteSpan, Vec<LexicalSegment>)> = Vec::new();
    for (span, rows) in supplemental {
        if let Some((previous, before)) = accepted.last_mut()
            && intersects(*previous, span)
        {
            previous.end = previous.end.max(span.end);
            *before = vec![LexicalSegment {
                span: *previous,
                kind: LexicalKind::ReviewBoundary,
            }];
        } else {
            accepted.push((span, rows));
        }
    }
    segments.extend(accepted.into_iter().flat_map(|(_, parts)| parts));
    // Retain every unclassified portion of any product person range,
    // including partially overlapping obligations. Adaptation is additive
    // with respect to the review boundary: covering one slice must never
    // erase the residual on either side.
    segments.sort_by_key(|row| row.span);
    let mut nominal_product: Vec<_> = report
        .identifier_reviews
        .iter()
        .chain(&report.entities)
        .filter(|row| row.category() == Category::Person)
        .map(|row| row.span())
        .collect();
    nominal_product.sort_unstable();
    let mut union: Vec<ByteSpan> = Vec::new();
    for span in nominal_product {
        if let Some(last) = union.last_mut()
            && span.start <= last.end
        {
            last.end = last.end.max(span.end);
        } else {
            union.push(span);
        }
    }
    let mut residual = Vec::new();
    for span in union {
        let start = segments.partition_point(|seg| seg.span.end <= span.start);
        let mut cursor = span.start;
        for seg in segments[start..]
            .iter()
            .take_while(|seg| seg.span.start < span.end)
        {
            append_span(
                &mut residual,
                cursor,
                seg.span.start.min(span.end),
                LexicalKind::ReviewBoundary,
            );
            cursor = cursor.max(seg.span.end);
        }
        append_span(&mut residual, cursor, span.end, LexicalKind::ReviewBoundary);
    }
    segments.extend(residual);
    segments.sort_by_key(|row| row.span);
    if segments.windows(2).any(|p| p[0].span.end > p[1].span.start) {
        return Err(TxtError::InvalidSpan);
    }
    Ok(LexicalQualification { segments })
}

mod plan;
pub use plan::{
    ComponentClass, ComponentGender, LexicalApproval, LexicalKey, LexicalPlan, LexicalRevision, LexicalProtection,
    Occurrence, inspect_revision, plan, with_approvals,
};

mod export;
pub use export::{inspect_standard_review,prepare_export,prepare_export_with_protections};
pub(super) use export::{ExportStaging, seal as export_state_seal};
#[cfg(feature = "nominal-dictionary")]
pub(super) use export::standard_unprepared;
pub(super) use plan::key as component_key;

mod residual_audit;
mod review_context;
pub use residual_audit::{AuditSummary, PrivateNatureAudit, nature_audit};

/// Recomputed from the original authenticated B observation. No caller-supplied
/// span, lexical key, candidate, or lack of a person owner waives the guard.
#[cfg(feature = "lexical-review-cp4-v2")]
pub(super) fn guard_generic_proofs(
    input: &[u8],
    report: &DetectionReport,
) -> Result<BTreeSet<ByteSpan>, TxtError> {
    if !matches!(report.lexical_staging,Some(ExportStaging::Unprepared(state)) if state==export_state_seal(report)?)
    {
        return Err(TxtError::StaleReport);
    }
    let (text, _) = decode(input)?;
    let qualification = qualify(input, report)?;
    let proofs = review_context::ReviewContext::new(text, report);
    Ok(qualification
        .segments
        .into_iter()
        .filter(|row| {
            row.kind == LexicalKind::ReviewNature
                && proofs.proof(row.span) == review_context::LocalProof::GenericCertified
        })
        .map(|r| r.span)
        .collect())
}

mod key_review;
