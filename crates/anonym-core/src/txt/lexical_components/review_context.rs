//! Typed, holder-free documentary context. These certificates are local
//! to a source range; a match in another context does not inherit them.
use super::{
    ByteSpan, DetectionReport, LexicalKind, bounded_non_nominal_object, document_field,
    grammatical_role_subject, grammatical_title_subject, has_legacy_proof, intersects, role,
    title_before,
};
use crate::{
    inference::nominal_evidence::NominalRole,
    txt::{
        Category,
        surface::{canonical, restoration_boundary},
    },
};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Frame {
    WrittenNominalValue,
    OpinionAttribution,
    SubjectWithSpeechPredicate,
    TitledWithSpeechPredicate,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum LocalProof {
    IndependentProtection,
    GenericCertified,
    IsolatedCivilTitle,
    MixedNativeGeometry,
    IncompleteOrMixedSurface,
    ExactCompatibleFrame { frame: Frame },
    NominalEvidenceOnly,
    NoNominalProof,
}

fn head(text: &str, at: usize) -> &str {
    let start = text.floor_char_boundary(at.saturating_sub(96));
    text[start..at].rsplit(['\r', '\n']).next().unwrap_or("")
}
fn tail(text: &str, at: usize) -> &str {
    let end = text.floor_char_boundary((at + 120).min(text.len()));
    text[at..end].split(['\r', '\n']).next().unwrap_or("")
}
fn documentary_frame(text: &str, span: ByteSpan) -> Option<Frame> {
    let field = document_field(text, span);
    if field.as_deref().is_some_and(|s| {
        matches!(
            s,
            "nom"
                | "nom complet"
                | "nom de famille"
                | "patronyme"
                | "prénom"
                | "prénoms"
                | "nom déclaré"
                | "nom d'usage"
                | "identité déclarée"
        )
    }) {
        return Some(Frame::WrittenNominalValue);
    }
    static OPINION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[\p{Zs},;:.])(?:selon|d['’]après)[\p{Zs}]+$")
            .expect("fixed attribution frame")
    });
    static SPEECH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^[\p{Zs}]+(?:(?:a|avait)\p{Zs}+(?:affirmé|déclaré|répondu|indiqué|ajouté|confirmé|soutenu)|(?:affirme|déclare|répond|indique|ajoute|confirme|soutient|conteste|témoigne|explique))(?:[\p{Zs},:;.?!]|$)"
    ).expect("fixed speech predicate")
    });
    if OPINION.is_match(head(text, span.start))
        && tail(text, span.end)
            .trim_start_matches(super::horizontal)
            .starts_with([',', ':', ';', '.'])
    {
        return Some(Frame::OpinionAttribution);
    }
    if !SPEECH.is_match(tail(text, span.end)) {
        return None;
    }
    if title_before(text, span.start).is_some_and(|t| t.clearable && !t.wrapped) {
        return Some(Frame::TitledWithSpeechPredicate);
    }
    let before = head(text, span.start).trim_end();
    if before.is_empty() || before.ends_with(['.', '!', '?', ';', ':']) {
        return Some(Frame::SubjectWithSpeechPredicate);
    }
    None
}

fn generic_documented_subject(text: &str, span: ByteSpan) -> bool {
    static FRAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:^|[.!?;:][\p{Zs}]+)(?:le|la|les)[\p{Zs}]+(?P<role>",
        r"parents|enfants|mère|père|représentants légaux|grands[-‐‑]parents(?:[\p{Zs}]+(?:maternels|paternels))?|",
        r"travailleurs sociaux|professionnels de santé|enseignants|assistantes sociales|médecin traitant)",
        r"[\p{Zs}]+(?:ont été entendus|ont été entendues|a été entendu|a été entendue|ont été consultés|",
        r"ont été consultées|a été consulté|a été consultée|ont été convoqués|ont été convoquées|",
        r"exercent leurs fonctions|exerce ses fonctions|ont comparu|a comparu)(?:[\p{Zs},.;:]|$)"
    )).expect("fixed report-role frame")
    });
    let left = head(text, span.start);
    let at = span.start - left.len();
    let right = tail(text, span.end);
    let local = &text[at..span.end + right.len()];
    FRAME.captures_iter(local).any(|found| {
        found
            .name("role")
            .is_some_and(|r| at + r.start() == span.start && at + r.end() == span.end)
    }) && restoration_boundary(text, span.start, span.end)
}

fn fixed_civility(value: &str) -> bool {
    matches!(
        canonical(value).as_str(),
        "m." | "mr"
            | "mr."
            | "mme"
            | "mme."
            | "mlle"
            | "mlle."
            | "monsieur"
            | "madame"
            | "mademoiselle"
    )
}

pub(super) struct ReviewContext<'a> {
    source: &'a str,
    report: &'a DetectionReport,
    pinned: Vec<ByteSpan>,
    model: Vec<(ByteSpan, usize)>,
    protected: crate::txt::protected::ProtectedRanges,
}
impl<'a> ReviewContext<'a> {
    pub(super) fn new(source: &'a str, report: &'a DetectionReport) -> Self {
        let mut pinned: Vec<_> = report
            .entities
            .iter()
            .chain(report.identifier_reviews())
            .filter(|r| {
                r.category() != Category::Person || r.source() != crate::txt::DetectionSource::Nemo
            })
            .map(|r| r.span())
            .collect();
        pinned.sort_unstable();
        let mut joined: Vec<ByteSpan> = Vec::new();
        for row in pinned {
            if let Some(last) = joined.last_mut()
                && row.start <= last.end
            {
                last.end = last.end.max(row.end);
            } else {
                joined.push(row);
            }
        }
        let mut max_end = 0;
        let model = report
            .c11_functional_nominal()
            .observations()
            .iter()
            .filter(|row| {
                row.score
                    >= crate::txt::experimental_s2::admission_threshold(row.role.native_label())
                    && matches!(
                        row.role,
                        NominalRole::Person
                            | NominalRole::FullName
                            | NominalRole::FirstName
                            | NominalRole::LastName
                            | NominalRole::MiddleName
                    )
            })
            .map(|row| {
                max_end = max_end.max(row.end);
                (
                    ByteSpan {
                        start: row.start,
                        end: row.end,
                    },
                    max_end,
                )
            })
            .collect();
        Self {
            source,
            report,
            pinned: joined,
            model,
            protected: crate::txt::protected::ProtectedRanges::find(source),
        }
    }

    pub(super) fn exact_detected(&self, span: ByteSpan) -> bool {
        !self
            .report
            .c11_functional_nominal()
            .roles_at(span.start, span.end)
            .is_empty()
    }

    pub(super) fn observed_overlap(&self, span: ByteSpan) -> bool {
        // This is a measurement over all raw hypotheses, including weak
        // evidence, not an admission decision.
        self.report
            .c11_functional_nominal()
            .observations()
            .iter()
            .take_while(|row| row.start < span.end)
            .any(|row| row.end > span.start)
    }

    pub(super) fn origin_usable(&self, span: ByteSpan) -> bool {
        let native = self.report.c11_functional_nominal();
        [
            NominalRole::Person,
            NominalRole::FullName,
            NominalRole::FirstName,
            NominalRole::LastName,
            NominalRole::MiddleName,
        ]
        .into_iter()
        .any(|r| role(native, span, r))
    }

    pub(super) fn nominal_overlaps(&self, span: ByteSpan) -> bool {
        let at = self
            .model
            .partition_point(|(_, max_end)| *max_end <= span.start);
        self.model[at..]
            .iter()
            .take_while(|(other, _)| other.start < span.end)
            .any(|(other, _)| {
                *other != span
                    && (other.start < span.start
                        || other.end > span.end
                        || !restoration_boundary(self.source, span.start, span.end))
            })
    }

    pub(super) fn nominal_component_inside(&self, span: ByteSpan) -> bool {
        let start = self
            .model
            .partition_point(|(row, _)| row.start < span.start);
        self.model[start..]
            .iter()
            .take_while(|(row, _)| row.start < span.end)
            .any(|(row, _)| row.end <= span.end)
    }

    pub(super) fn pinned_at(&self, span: ByteSpan) -> bool {
        let at = self.pinned.partition_point(|r| r.end <= span.start);
        self.pinned.get(at).is_some_and(|r| intersects(*r, span)) || self.protected.overlaps(span)
    }

    pub(super) fn proof(&self, span: ByteSpan) -> LocalProof {
        let text = self.source;
        let Ok(value) = span.slice(text) else {
            return LocalProof::IncompleteOrMixedSurface;
        };
        let at = self.pinned.partition_point(|r| r.end <= span.start);
        if self.pinned.get(at).is_some_and(|r| intersects(*r, span))
            || self.protected.overlaps(span)
        {
            return LocalProof::IndependentProtection;
        }
        if grammatical_title_subject(text, span)
            || grammatical_role_subject(text, span)
            || bounded_non_nominal_object(text, span)
            || generic_documented_subject(text, span)
            || has_legacy_proof(text, span, "person_name")
        {
            return LocalProof::GenericCertified;
        }
        if fixed_civility(value) {
            return LocalProof::IsolatedCivilTitle;
        }
        if !restoration_boundary(text, span.start, span.end)
            || !super::plan::strict_boundary(text, span)
            || value.trim() != value
            || value
                .split(super::horizontal)
                .filter(|s| !s.is_empty())
                .any(|s| !crate::txt::identity::name_component(s))
        {
            return LocalProof::IncompleteOrMixedSurface;
        }
        if self.nominal_overlaps(span) {
            return LocalProof::MixedNativeGeometry;
        }
        if !self.origin_usable(span) || !value.starts_with(char::is_uppercase) {
            return LocalProof::NoNominalProof;
        }
        if let Some(frame) = documentary_frame(text, span) {
            return LocalProof::ExactCompatibleFrame { frame };
        }
        LocalProof::NominalEvidenceOnly
    }

    pub(super) fn included_title(&self, whole: ByteSpan) -> Option<(ByteSpan, ByteSpan)> {
        let text = self.source;
        let value = whole.slice(text).ok()?;
        let native = self.report.c11_functional_nominal();
        let anchored =
            role(native, whole, NominalRole::Person) || role(native, whole, NominalRole::FullName);
        if !anchored
            || self.nominal_overlaps(whole)
            || !restoration_boundary(text, whole.start, whole.end)
        {
            return None;
        }
        let title = crate::txt::nominal_context::title_prefix(value)?;
        if !title.clearable || title.wrapped || title.span[0] != 0 {
            return None;
        }
        let suffix = ByteSpan {
            start: whole.start + title.name_start,
            end: whole.end,
        };
        let prefix = ByteSpan {
            start: whole.start,
            end: suffix.start,
        };
        let remainder = suffix.slice(text).ok()?;
        // Never split unknown multiword phrases. An attested compound may
        // be treated as a whole surname, particles remain attached.
        if !remainder.starts_with(char::is_uppercase)
            || fixed_civility(remainder)
            || !crate::txt::identity::bounded_surname_shape(remainder, false)
            || !super::plan::strict_boundary(text, suffix)
            || matches!(
                self.proof(whole),
                LocalProof::IndependentProtection | LocalProof::GenericCertified
            )
            || matches!(
                self.proof(suffix),
                LocalProof::IndependentProtection | LocalProof::GenericCertified
            )
        {
            return None;
        }
        Some((prefix, suffix))
    }

    pub(super) fn same_lexeme_proven(&self, span: ByteSpan, class: super::ComponentClass) -> bool {
        let LocalProof::ExactCompatibleFrame { frame } = self.proof(span) else {
            return false;
        };
        let native = self.report.c11_functional_nominal();
        let given = role(native, span, NominalRole::FirstName);
        let surname = role(native, span, NominalRole::LastName);
        let untyped =
            role(native, span, NominalRole::Person) || role(native, span, NominalRole::FullName);
        let literal_field = document_field(self.source, span);
        if matches!(
            (class, literal_field.as_deref()),
            (
                super::ComponentClass::Given,
                Some("nom" | "patronyme" | "nom de famille")
            ) | (super::ComponentClass::Surname, Some("prénom" | "prénoms"))
        ) {
            return false;
        }
        // A tentative heading supports a collective question, not
        // automatic use of an untyped observation (e.g. "nom déclaré").
        if frame == Frame::WrittenNominalValue && untyped && !given && !surname {
            return false;
        }
        match (class, frame) {
            (super::ComponentClass::Surname, _) => (surname || untyped) && !given,
            (super::ComponentClass::Given, Frame::TitledWithSpeechPredicate) => false,
            (super::ComponentClass::Given, _) => (given || untyped) && !surname,
            (super::ComponentClass::Mixed, _) => given || surname || untyped,
        }
    }

    pub(super) fn context_group(&self, span: ByteSpan) -> Option<String> {
        let LocalProof::ExactCompatibleFrame { frame } = self.proof(span) else {
            return None;
        };
        let native = self.report.c11_functional_nominal();
        let roles = (
            role(native, span, NominalRole::FirstName),
            role(native, span, NominalRole::LastName),
            role(native, span, NominalRole::MiddleName),
        );
        if matches!(roles, (true, true, _) | (_, _, true)) {
            return None;
        }
        // Separate proven given/surname frames and different written fields.
        // Titled occurrences retain the actual title gender as context, never
        // as a person identity or recorded alias.
        let title = title_before(self.source, span.start)
            .and_then(|t| t.gender)
            .map(|g| g as u8);
        let field = document_field(self.source, span);
        Some(format!("{:?}:{:?}:{:?}:{:?}", frame, roles, title, field))
    }

    pub(super) fn lexical_counterproofs(
        &self,
        segments: &[super::LexicalSegment],
    ) -> std::collections::BTreeSet<String> {
        segments
            .iter()
            .filter(|r| matches!(r.kind, LexicalKind::Generic | LexicalKind::CivilTitle))
            .filter_map(|row| row.span.slice(self.source).ok())
            .map(super::component_key)
            .collect()
    }
}
