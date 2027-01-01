//! Explicit product policy, applied only after NeMo final_entities.
use super::{
    ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource, TxtError,
    arbitration::reconcile,
    export_guard::name_hits,
    identity::{
        bounded_surname_shape, incompatible_full_names, name_component, person_name,
        surname_particle,
    },
    observations::ObservationRegistry,
    protected::ProtectedRanges,
    pseudonyms::generator_accepts,
    review::identity_category,
    rules::{self, ModelValidation},
    surface::restoration_boundary,
};
use crate::inference::{InferenceError, NemoEntity, NemoOutput, NemoProductFailure, NemoProfile};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoDisposition {
    /// Deliberately preserved as business content, not a model rejection.
    PreservedByProfile,
    /// A bounded nominal fallback is a generic role, civil title, or document marker.
    PreservedGenericNominalRole,
    CoveredByIndependentRule,
    ReviewRequired,
    /// The civil title stays in the source; the name still requires review.
    CivilTitleReview,
    /// A typed generator cannot handle the surface. Review an exact neutral mask.
    NeutralGeneratorReview,
    /// Only the non-covered parts become neutral, mandatory review items.
    PartialIndependentCoverage {
        neutral_fragments: usize,
    },
    /// Review the optional rule and native overlap together, without assigning
    /// either source's identity. Only the leading observation counts the gaps.
    OptionalRuleConflict {
        neutral_fragments: usize,
    },
    Accepted,
    /// A complete typed documentary field was independently identified.
    PreservedDocumentaryField,
    /// Exact date, age, duration, time or period in the explicit hybrid profile.
    PreservedHybridTemporal,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct NemoProductObservation {
    pub raw: NemoEntity,
    pub mapped_category: Option<Category>,
    pub disposition: NemoDisposition,
}

// `span`, taken on to the ends of a number or a word it cuts, and of the groups
// of digits written after or before that.
fn whole_number(text: &str, span: ByteSpan) -> ByteSpan {
    let word = char::is_alphanumeric;
    let group = |c: char| c.is_ascii_digit() || matches!(c, ' ' | '/' | '-' | '.');
    let (Some(written), Some(head), Some(tail)) = (
        text.get(span.start..span.end),
        text.get(..span.start),
        text.get(span.end..),
    ) else {
        return span;
    };
    let mut whole = span;
    if written.starts_with(word) && head.ends_with(word) {
        let rest = head.trim_end_matches(word).trim_end_matches(group);
        let gap = head.get(rest.len()..).unwrap_or_default();
        whole.start = rest.len() + gap.len() - gap.trim_start_matches(|c| !word(c)).len();
    }
    if written.ends_with(word) && tail.starts_with(word) {
        let rest = tail.trim_start_matches(word).trim_start_matches(group);
        let gap = tail.get(..tail.len() - rest.len()).unwrap_or_default();
        whole.end = span.end + gap.trim_end_matches(|c| !word(c)).len();
    }
    whole
}

// Subtract verified independent masks from one final native range. Whitespace
// at the edges of a gap is layout, not a second mixed-category replacement.
// Keep the separator between two pseudonyms: the inverse matcher deliberately
// does not recognize keys glued to another word. In the names review, the
// punctuation a gap starts or ends with beside a mask stays as written, and
// only what follows it is asked.
fn neutral_gaps(
    text: &str,
    span: ByteSpan,
    independent: &[Detection],
    protected: &ProtectedRanges,
    names_review: bool,
) -> Result<Vec<ByteSpan>, NemoProductFailure> {
    if protected.overlaps(span) || independent.iter().any(|rule| protected.overlaps(rule.span)) {
        return Err(NemoProductFailure::IndependentRulePreservedContent);
    }
    if independent
        .iter()
        .any(|rule| !rule.category.requires_masking())
    {
        return Err(NemoProductFailure::IndependentRuleUnverified);
    }
    let mut gaps = Vec::new();
    let mut cursor = span.start;
    let mut add_gap = |start: usize, end: usize, between_left: bool, between_right: bool| {
        let surface = text
            .get(start..end)
            .ok_or(NemoProductFailure::IndependentRuleUnsafeBoundary)?;
        let mut kept = surface.trim();
        let touches_left = between_left && surface.starts_with(kept);
        let touches_right = between_right && surface.ends_with(kept);
        // Punctuation beside a rule's mask holds nothing and stays as written:
        // replacing it would glue a pseudonym to the other.
        let mark = |c: char| !c.is_alphanumeric();
        if (touches_left || touches_right) && kept.chars().all(mark) {
            return Ok(());
        }
        if names_review && touches_left {
            kept = kept.trim_start_matches(mark);
        }
        if names_review && touches_right {
            kept = kept.trim_end_matches(mark);
        }
        if kept.is_empty() {
            return Ok(());
        }
        // `kept` is a part of `surface`.
        let at = start + (kept.as_ptr() as usize - surface.as_ptr() as usize);
        let gap = ByteSpan {
            start: at,
            end: at + kept.len(),
        };
        if (between_left && gap.start == start)
            || (between_right && gap.end == end)
            || !restoration_boundary(text, gap.start, gap.end)
        {
            return Err(NemoProductFailure::IndependentRuleUnsafeBoundary);
        }
        gaps.push(gap);
        Ok(())
    };
    for (index, rule) in independent.iter().enumerate() {
        if cursor < rule.span.start {
            add_gap(cursor, rule.span.start, index != 0, true)?;
        }
        cursor = rule.span.end;
    }
    if cursor < span.end {
        add_gap(cursor, span.end, !independent.is_empty(), false)?;
    }
    Ok(gaps)
}

/// The field headings a proposal takes in: what our protections keep readable
/// at the start of a line, up to its colon.
fn field_headings(text: &str, span: ByteSpan, protected: &ProtectedRanges) -> Vec<ByteSpan> {
    let from = text[..span.start].rfind('\n').map_or(0, |at| at + 1);
    let mut runs: Vec<ByteSpan> = Vec::new();
    for (at, c) in text[from..span.end].char_indices() {
        let next = ByteSpan {
            start: from + at,
            end: from + at + c.len_utf8(),
        };
        if protected.overlaps(next) {
            match runs.last_mut() {
                Some(run) if run.end == next.start => run.end = next.end,
                _ => runs.push(next),
            }
        }
    }
    runs.into_iter()
        .filter(|run| {
            let line = text[..run.start].rfind('\n').map_or(0, |at| at + 1);
            run.end > span.start
                && text[..run.end].ends_with(':')
                && text[line..run.start]
                    .chars()
                    .all(|c| c.is_whitespace() || matches!(c, '#' | '-' | '*' | '+'))
        })
        .map(|run| ByteSpan {
            start: run.start.max(span.start),
            end: run.end,
        })
        .collect()
}

/// `neutral_gaps` of a proposal read without the headings it takes in: they
/// stay readable, and each part between them is subtracted on its own. A rule
/// reaching into protected content is still refused.
fn gaps_beside_headings(
    text: &str,
    span: ByteSpan,
    independent: &[Detection],
    protected: &ProtectedRanges,
    names_review: bool,
) -> Result<Vec<ByteSpan>, NemoProductFailure> {
    let headings = field_headings(text, span, protected);
    // Beside rules, a heading is left out only when it names what one found:
    // the value written right after it. The names review leaves it out before
    // prose too, and asks about that prose.
    let names_a_value = |heading: &ByteSpan| {
        let value = text.len() - text[heading.end..].trim_start().len();
        independent.iter().any(|rule| rule.span.start == value)
    };
    if headings.is_empty()
        || independent.iter().any(|rule| protected.overlaps(rule.span))
        || (!names_review && !independent.is_empty() && !headings.iter().all(names_a_value))
    {
        return neutral_gaps(text, span, independent, protected, names_review);
    }
    let mut gaps = Vec::new();
    let mut start = span.start;
    for end in headings.iter().copied().chain([ByteSpan {
        start: span.end,
        end: span.end,
    }]) {
        if start < end.start {
            let part = ByteSpan {
                start,
                end: end.start,
            };
            gaps.extend(neutral_gaps(
                text,
                part,
                automatic_overlaps(independent, part),
                protected,
                names_review,
            )?);
        }
        start = end.end;
    }
    Ok(gaps)
}

fn product_category(label: &str, profile: NemoProfile) -> Option<Category> {
    use Category::*;
    Some(match label {
        // This is a conservative type-level profile, not a claim that every
        // standalone date or amount in a legal document is public.
        "date" | "date_time" | "time" | "court_name" | "monetary_amount"
            if matches!(profile, NemoProfile::LegalFr | NemoProfile::ExperimentalS2) =>
        {
            return None;
        }
        "first_name" | "last_name" | "person_name" => Person,
        "company_name"
        | "organization_name"
        | "university"
        | "court_name"
        | "prison_detention_facility" => Organization,
        "city" | "county" | "state" | "state_or_region" | "country" | "place_name" | "landmark" => {
            Location
        }
        "street_address" | "address" => Address,
        "phone_number" => PhoneNumber,
        "email" => Email,
        "url" => Url,
        "credit_debit_card" => CreditCard,
        "iban" => Iban,
        "employee_id" => EmployeeId,
        "license_plate" => LicensePlate,
        "passport_number" => Passport,
        "user_name" => Username,
        // A birth date may be detected in a format not supported by the
        // historical date shifter. A neutral exact-span mask is reversible.
        _ => SensitiveData,
    })
}

/// Semantic evidence for high-confusion S2 labels. This annotation and the
/// export disposition are separate: an age or duration is still protected.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NemoObservationMeaning {
    TransmissionMedium,
    DatedCorrespondenceReference,
    ProceduralDate,
    JudgmentPronouncementDate,
    DocumentaryDate,
    BirthDate,
    Age,
    Duration,
    UncertainTemporalValue,
    EmailAddress,
    MisclassifiedDocumentaryDate,
    UncertainEmailValue,
    DocumentedMiddleGivenName,
    GenericNominalRole,
    UncertainMiddleNameValue,
    DocumentSalutation,
    SubordinatePronoun,
    DocumentedProfessionalRole,
    ContextualRoleFragment,
    ExplicitCapacityPhrase,
    ExplicitDeliveryChannel,
    ProceduralDateInProse,
    CorrespondenceMediumInProse,
    CorrespondenceDateInProse,
    BirthDateInProse,
}

impl NemoObservationMeaning {
    fn permits_documentary_preservation(self) -> bool {
        matches!(
            self,
            Self::TransmissionMedium
                | Self::DatedCorrespondenceReference
                | Self::ProceduralDate
                | Self::DocumentaryDate
        )
    }
}

impl NemoProductObservation {
    /// Recompute local meaning using the source-bound bytes. Returns a fixed
    /// code only; it is not an edit, authority, or identity proposal.
    pub fn semantic_meaning(&self, source: &str) -> Option<NemoObservationMeaning> {
        let span = interval(&self.raw);
        if cfg!(feature = "nominal-dictionary")
            && standalone_public_date_label(source, span, &self.raw.label)
        {
            Some(NemoObservationMeaning::ProceduralDateInProse)
        } else {
            semantic_meaning(source, span, &self.raw.label)
        }
    }
}

// Only exact, complete fields with an explicit documentary heading are
// preservation proofs. A malformed address, a date merely near a marker, or
// a mixed value never qualifies. Existing independent masks take precedence.
pub(super) fn document_field(text: &str, span: ByteSpan) -> Option<String> {
    let value = span.slice(text).ok()?;
    if value.len() > 96 || value.trim() != value || value.contains(['\n', '\r', '\t']) {
        return None;
    }
    let prefix = text[..span.start].rsplit(['\r', '\n']).next()?;
    let suffix = text[span.end..].split(['\r', '\n']).next()?;
    if prefix.len() > 96 || !suffix.trim().is_empty() {
        return None;
    }
    let heading = prefix.trim().strip_suffix(':')?;
    Some(
        super::surface::canonical(heading)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn numbered_piece_field(heading: &str) -> bool {
    let mut words = heading.split_whitespace();
    matches!(words.next(), Some("pièce" | "piece"))
        && matches!(words.next(), Some("n°" | "no" | "nº"))
        && words
            .next()
            .is_some_and(|id| (1..=6).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
        && words.next().is_none()
}

fn typed_count(value: &str, age: bool) -> bool {
    let mut words = value.split_whitespace();
    words
        .next()
        .and_then(|amount| amount.parse::<u16>().ok())
        .is_some_and(|amount| !age || amount <= 130)
        && words.next().is_some_and(|unit| {
            if age {
                matches!(unit, "an" | "ans" | "mois")
            } else {
                matches!(
                    unit,
                    "jour"
                        | "jours"
                        | "semaine"
                        | "semaines"
                        | "mois"
                        | "an"
                        | "ans"
                        | "heure"
                        | "heures"
                )
            }
        })
        && words.next().is_none()
}

/// Bounded, adjacent lexical context. A date merely near one of these words
/// or a span embedded in a longer address is not a documentary field.
fn immediately_preceded(text: &str, span: ByteSpan, phrases: &[&str]) -> bool {
    let Some(left) = text.get(..span.start) else {
        return false;
    };
    let left = &left[left.ceil_char_boundary(left.len().saturating_sub(128))..];
    let left = left.rsplit(['\r', '\n']).next().unwrap_or_default();
    if !left.ends_with(char::is_whitespace) {
        return false;
    }
    let prefix = super::surface::canonical(left)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    phrases.iter().any(|phrase| {
        prefix.strip_suffix(phrase).is_some_and(|before| {
            before.is_empty() || before.ends_with(|ch: char| !super::surface::word(ch))
        })
    })
}

fn correspondence_medium_in_prose(text: &str, span: ByteSpan, surface: &str) -> bool {
    if !restoration_boundary(text, span.start, span.end) {
        return false;
    }
    let right = text[span.end..].trim_start_matches(char::is_whitespace);
    match surface {
        "mail" | "courriel" => {
            immediately_preceded(text, span, &["par", "ce"])
                && (right.starts_with(['.', ',', ';', ')']) || right.starts_with("et "))
        }
        "sms" => {
            immediately_preceded(text, span, &["échange de", "échanges de"])
                && right.starts_with("entre ")
        }
        "rar" => immediately_preceded(text, span, &["courrier"]) && right.starts_with("à "),
        _ => false,
    }
}

// A standalone, explicitly marked public procedural document reference.
// Do not use a near match, a colon with another claim, or a date inside
// running prose where it might also denote a personal event.
fn standalone_procedural_date(text: &str, span: ByteSpan) -> bool {
    if !restoration_boundary(text, span.start, span.end) {
        return false;
    }
    let left = text[..span.start]
        .rsplit(['\r', '\n'])
        .next()
        .unwrap_or_default();
    if left.len() > 96 || !left.ends_with(char::is_whitespace) {
        return false;
    }
    let right = text[span.end..]
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default()
        .trim();
    if !matches!(right, "" | "." | ":") {
        return false;
    }
    let head = super::surface::canonical(left)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        head.as_str(),
        "audience publique du" | "jugement rendu le" | "ordonnance rendue le" | "arrêt rendu le"
    )
}

fn standalone_public_date_label(text: &str, span: ByteSpan, label: &str) -> bool {
    label == "date_of_birth"
        && span
            .slice(text)
            .ok()
            .and_then(super::date::ParsedDate::parse)
            .is_some()
        && standalone_procedural_date(text, span)
}

fn c11_certain_birth(text: &str, span: ByteSpan, label: &str, lexical_temporal: bool) -> bool {
    semantic_meaning(text, span, label).is_some_and(|meaning| {
        (meaning == NemoObservationMeaning::BirthDateInProse
            || (lexical_temporal && meaning == NemoObservationMeaning::BirthDate))
            && c11_proof_enabled(meaning)
    })
}

fn semantic_meaning(text: &str, span: ByteSpan, label: &str) -> Option<NemoObservationMeaning> {
    use NemoObservationMeaning::*;
    if !matches!(label, "email" | "date_of_birth" | "middle_name") {
        return bounded_linguistic_proof(text, span, label);
    }
    let value = span.slice(text).ok()?;
    let heading = document_field(text, span);
    let heading = heading.as_deref().unwrap_or("");
    let surface = super::surface::canonical(value);
    Some(match label {
        "email" => {
            if matches!(
                rules::validate_model(Category::Email, value, "", ""),
                ModelValidation::Accept
            ) {
                EmailAddress
            } else if correspondence_medium_in_prose(text, span, &surface) {
                CorrespondenceMediumInProse
            } else if super::date::ParsedDate::parse(value).is_some()
                && immediately_preceded(text, span, &["mail du", "courriel du", "courrier du"])
                && restoration_boundary(text, span.start, span.end)
            {
                CorrespondenceDateInProse
            } else if matches!(
                heading,
                "date du jugement"
                    | "date de l'audience"
                    | "date de la décision"
                    | "date du prononcé du jugement"
                    | "date du courrier"
                    | "date d'envoi"
                    | "date de réception"
            ) && super::date::ParsedDate::parse(value).is_some()
            {
                MisclassifiedDocumentaryDate
            } else if matches!(
                heading,
                "canal de transmission"
                    | "canal de correspondance"
                    | "mode de notification"
                    | "mode de signification"
            ) && matches!(
                surface.as_str(),
                "courriel"
                    | "mail"
                    | "sms"
                    | "rar"
                    | "lettre recommandée"
                    | "lettre recommandée avec accusé de réception"
                    | "courrier recommandé"
                    | "courrier recommandé avec avis de réception"
            ) {
                ExplicitDeliveryChannel
            } else if (matches!(
                heading,
                "mode de transmission"
                    | "mode d'envoi"
                    | "mode de correspondance"
                    | "type de pièce"
            ) || numbered_piece_field(heading))
                && matches!(
                    surface.as_str(),
                    "courriel"
                        | "mail"
                        | "sms"
                        | "rar"
                        | "lettre recommandée"
                        | "lettre recommandée avec accusé de réception"
                )
            {
                TransmissionMedium
            } else if (matches!(
                heading,
                "type de pièce" | "référence du courrier" | "référence de la correspondance"
            ) || numbered_piece_field(heading))
                && surface.split_once(' ').is_some_and(|(medium, tail)| {
                    matches!(
                        medium,
                        "mail" | "courriel" | "courrier" | "sms" | "rar" | "lettre"
                    ) && if let Some(date) = tail.strip_prefix("du ") {
                        super::date::ParsedDate::parse(date).is_some()
                    } else {
                        // Accept month + year only with a documented heading
                        // and a valid month, never a partial name or address.
                        tail.split_whitespace().count() == 2
                            && tail.starts_with(char::is_alphabetic)
                            && super::date::ParsedDate::parse(&format!("1 {tail}")).is_some()
                    }
                })
            {
                DatedCorrespondenceReference
            } else {
                UncertainEmailValue
            }
        }
        "date_of_birth" => {
            if super::date::ParsedDate::parse(value).is_some() {
                match heading {
                    "date du jugement" | "date de l'audience" | "date de la décision" => {
                        ProceduralDate
                    }
                    "date du prononcé du jugement" => JudgmentPronouncementDate,
                    "date du courrier" | "date d'envoi" | "date de réception" => DocumentaryDate,
                    "date de naissance" | "date de naissance de l'enfant" => BirthDate,
                    _ if immediately_preceded(text, span, &["né le", "née le"])
                        && restoration_boundary(text, span.start, span.end) =>
                    {
                        BirthDateInProse
                    }
                    _ if immediately_preceded(
                        text,
                        span,
                        &[
                            "jugement du",
                            "jugement de divorce du",
                            "ordonnance du",
                            "arrêt du",
                        ],
                    ) && restoration_boundary(text, span.start, span.end) =>
                    {
                        ProceduralDateInProse
                    }
                    _ if immediately_preceded(
                        text,
                        span,
                        &["mail du", "courriel du", "courrier du"],
                    ) && restoration_boundary(text, span.start, span.end) =>
                    {
                        CorrespondenceDateInProse
                    }
                    _ => UncertainTemporalValue,
                }
            } else if matches!(
                heading,
                "âge" | "age" | "âge de l'enfant" | "age de l'enfant"
            ) && typed_count(&surface, true)
            {
                Age
            } else if matches!(
                heading,
                "durée" | "durée du délai" | "durée de la mesure" | "durée de la procédure"
            ) && typed_count(&surface, false)
            {
                Duration
            } else {
                UncertainTemporalValue
            }
        }
        "middle_name" => {
            if generic_role_surface(text, span, Category::Person) {
                GenericNominalRole
            } else if matches!(
                heading,
                "second prénom" | "deuxième prénom" | "prénom intermédiaire"
            ) && name_component(value)
                && value.starts_with(char::is_uppercase)
            {
                // A documented middle name is evidence, not a given-name
                // alias slot. The existing protective review stays mandatory.
                DocumentedMiddleGivenName
            } else {
                UncertainMiddleNameValue
            }
        }
        _ => return None,
    })
}

// Controlled ablation in the synthetic tests. No production setting or
// permission can bypass the recognized context or its independent guards.
#[cfg(test)]
std::thread_local! {
    static ABLATED_C11_PROOF: std::cell::Cell<Option<NemoObservationMeaning>> =
        const { std::cell::Cell::new(None) };
}

fn c11_proof_enabled(_meaning: NemoObservationMeaning) -> bool {
    #[cfg(test)]
    {
        ABLATED_C11_PROOF.get() != Some(_meaning)
    }
    #[cfg(not(test))]
    {
        true
    }
}

fn documentary_field_proof(text: &str, span: ByteSpan, label: &str, checked_c11: bool) -> bool {
    if !matches!(label, "email" | "date_of_birth") {
        return false;
    }
    semantic_meaning(text, span, label).is_some_and(|meaning| {
        meaning.permits_documentary_preservation()
            || (checked_c11
                && c11_proof_enabled(meaning)
                && matches!(
                    meaning,
                    NemoObservationMeaning::JudgmentPronouncementDate
                        | NemoObservationMeaning::MisclassifiedDocumentaryDate
                        | NemoObservationMeaning::ProceduralDateInProse
                        | NemoObservationMeaning::CorrespondenceMediumInProse
                        | NemoObservationMeaning::CorrespondenceDateInProse
                        | NemoObservationMeaning::ExplicitDeliveryChannel
                ))
    })
}

fn intersects(left: ByteSpan, right: ByteSpan) -> bool {
    left.start < right.end && right.start < left.end
}

fn contains(outer: ByteSpan, inner: ByteSpan) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn interval(entity: &NemoEntity) -> ByteSpan {
    ByteSpan {
        start: entity.start,
        end: entity.end,
    }
}

fn automatic_overlaps(rules: &[Detection], span: ByteSpan) -> &[Detection] {
    let begin = rules.partition_point(|d| d.span.end <= span.start);
    let end = rules.partition_point(|d| d.span.start < span.end);
    &rules[begin..end]
}

struct OptionalComponent {
    span: ByteSpan,
    members: Vec<usize>,
    conflict: usize,
}

/// Automatic rule proposals are not independent *coverage* when the product
/// allows leaving their category unchanged. Build strictly intersecting
/// components, not unions of neighbors that only touch. N6 and independent
/// automatic ranges are individually disjoint.
fn optional_components(
    entities: &[NemoEntity],
    categories: &[Option<Category>],
    automatic: &[Detection],
    independent_pending: &[Detection],
) -> Vec<OptionalComponent> {
    let has_optional = automatic
        .iter()
        .any(|item| !item.category.requires_masking());
    if !has_optional {
        return Vec::new();
    }
    let mut intervals: Vec<_> = entities
        .iter()
        .enumerate()
        .filter(|(index, _)| categories[*index].is_some())
        .map(|(index, entity)| (interval(entity), Some(index)))
        .chain(
            automatic
                .iter()
                .filter(|item| !item.category.requires_masking())
                .map(|item| (item.span, None)),
        )
        .collect();
    intervals.sort_unstable();
    let mut result = Vec::new();
    let mut remaining = intervals.as_slice();
    while let Some(&(first, _)) = remaining.first() {
        let mut end = first.end;
        let mut count = 1;
        while let Some(&(next, _)) = remaining.get(count) {
            if next.start >= end {
                break;
            }
            end = end.max(next.end);
            count += 1;
        }
        let (component, rest) = remaining.split_at(count);
        remaining = rest;
        if count == 1 || !component.iter().any(|(_, index)| index.is_none()) {
            continue;
        }
        let members: Vec<_> = component.iter().filter_map(|(_, index)| *index).collect();
        let Some(conflict) = members.iter().copied().find(|&index| {
            let category = categories[index].expect("only mapped members");
            let span = interval(&entities[index]);
            // Do not change components which previously needed no new
            // projection: exact mandatory review or full optional coverage
            // of a nonmandatory mention.
            let exact_review = category.requires_masking()
                && independent_pending
                    .iter()
                    .any(|d| d.span == span && d.category == category);
            let rules = automatic_overlaps(automatic, span);
            !exact_review
                && rules.iter().any(|d| !d.category.requires_masking())
                && (category.requires_masking() || !rules.iter().any(|d| contains(d.span, span)))
        }) else {
            continue;
        };
        result.push(OptionalComponent {
            span: ByteSpan {
                start: first.start,
                end,
            },
            members,
            conflict,
        });
    }
    result
}

fn neutral_review(span: ByteSpan) -> Detection {
    Detection {
        span,
        category: Category::SensitiveData,
        confidence: Confidence(0.0),
        source: DetectionSource::Nemo,
        identity: None,
    }
}

fn titled_fallback_name(
    text: &str,
    span: ByteSpan,
    protected: &ProtectedRanges,
) -> Option<ByteSpan> {
    let surface = span.slice(text).ok()?;
    if !surface.starts_with(char::is_uppercase) || !restoration_boundary(text, span.start, span.end)
    {
        return None;
    }
    let title = super::nominal_context::title_prefix(surface)?;
    if title.wrapped {
        // This path holds one generic observation, no corroborating observation
        // of a distinct surname. A wrap is not enough to clear the title.
        return None;
    }
    let start = title.name_start;
    let value = &surface[start..];
    let candidate = ByteSpan {
        start: span.start + start,
        end: span.end,
    };
    let full = value.starts_with(char::is_uppercase)
        && value.split_whitespace().all(|word| {
            name_component(word) && (word.starts_with(char::is_uppercase) || surname_particle(word))
        })
        && !value.chars().any(char::is_control)
        && person_name(value).is_some();
    ((full || bounded_surname_shape(value, false))
        && !protected.overlaps(candidate)
        && restoration_boundary(text, candidate.start, candidate.end)
        && generator_accepts(Category::Person, value))
    .then_some(candidate)
}

// Positive, exact evidence that a *nominal fallback* captured a French role
// description instead of a name. Unqualified terms, names inside the span,
// and all non-nominal labels still follow the existing review path.
pub(super) fn generic_role_surface(text: &str, span: ByteSpan, category: Category) -> bool {
    if !matches!(category, Category::Person | Category::Organization) {
        return false;
    }
    let Ok(surface) = span.slice(text) else {
        return false;
    };
    if !restoration_boundary(text, span.start, span.end) || surface.trim() != surface {
        return false;
    }
    let before = &text[..span.start];
    let after = text[span.end..].trim_start_matches([' ', '\u{00a0}', '\u{202f}']);
    let role_field = category == Category::Person
        && super::rules::professional_role_field(before)
        && (after.is_empty() || after.starts_with(['\r', '\n', '\t', ';', '|', '.']));
    let lexical_surface = surface
        .strip_prefix("L’")
        .or_else(|| surface.strip_prefix("L'"))
        .unwrap_or(surface);
    if lexical_surface.chars().any(|c| {
        !(if role_field {
            c.is_alphabetic()
        } else {
            c.is_lowercase()
        }) && !matches!(c, ' ' | '\u{00a0}' | '\u{202f}' | '-' | '\'' | '’')
    }) {
        return false;
    }
    let normalized = super::surface::canonical(surface);
    let is_determiner = |word: &str| {
        matches!(
            word,
            "le" | "la"
                | "les"
                | "un"
                | "une"
                | "des"
                | "du"
                | "au"
                | "aux"
                | "ce"
                | "cet"
                | "cette"
                | "ces"
                | "mon"
                | "ma"
                | "mes"
                | "ton"
                | "ta"
                | "tes"
                | "son"
                | "sa"
                | "ses"
                | "leurs"
                | "leur"
        )
    };
    let mut words = normalized.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    let starts_with_elided_article = |prefix: &str| {
        let Some(stem) = prefix
            .strip_suffix("l'")
            .or_else(|| prefix.strip_suffix("L'"))
            .or_else(|| prefix.strip_suffix("l’"))
            .or_else(|| prefix.strip_suffix("L’"))
        else {
            return false;
        };
        !stem.ends_with(char::is_alphabetic)
    };
    let role = if is_determiner(first) {
        words.collect::<Vec<_>>().join(" ")
    } else if let Some(body) = normalized.strip_prefix("l'") {
        body.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        let trimmed = before.trim_end_matches([' ', '\u{00a0}', '\u{202f}']);
        let determiner = trimmed
            .rsplit(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or_default();
        if !role_field
            && !starts_with_elided_article(before)
            && (before == trimmed || !is_determiner(&determiner.to_lowercase()))
        {
            return false;
        }
        normalized.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    if role_field && super::rules::generic_professional_role(&role, before) {
        return true;
    }
    if category == Category::Organization {
        return matches!(
            role.as_str(),
            "service de gendarmerie"
                | "service de police"
                | "services de police"
                | "centre de médiation"
                | "équipe pédagogique"
                | "service social"
                | "services sociaux"
                | "service médico-social"
                | "services médico-sociaux"
        );
    }
    category == Category::Person
        && matches!(
            role.as_str(),
            "juge"
                | "juge des enfants"
                | "juge aux affaires familiales"
                | "parent"
                | "parents"
                | "enfant"
                | "enfants"
                | "fils"
                | "fille"
                | "filles"
                | "mère"
                | "père"
                | "sœur"
                | "soeur"
                | "frère"
                | "grands parents"
                | "grands parents paternels"
                | "grands parents maternels"
                | "grands-parents"
                | "grands-parents paternels"
                | "grands-parents maternels"
                | "travailleur social"
                | "travailleurs sociaux"
                | "assistante sociale"
                | "assistantes sociales"
                | "enseignant"
                | "enseignants"
                | "enseignante"
                | "enseignantes"
                | "équipe pédagogique"
                | "psychologue"
                | "psychologues"
                | "médecin"
                | "médecins"
                | "médecin traitant"
                | "pédopsychiatre"
                | "praticien"
                | "infirmière"
                | "médiatrice"
                | "médiatrices"
                | "médiateur"
                | "médiateurs"
                | "infirmier"
                | "infirmiers"
                | "infirmières"
                | "professionnel de santé"
                | "professionnels de santé"
                | "greffier"
                | "greffière"
                | "huissier"
                | "commissaire de justice"
                | "assistants sociaux"
                | "chef d'établissement"
                | "cheffe d'établissement"
                | "proviseur"
                | "proviseure"
                | "proviseur adjoint"
                | "proviseure adjointe"
                | "conseiller principal d'éducation"
                | "conseillère principale d'éducation"
                | "collégien"
                | "collégienne"
                | "adolescent"
                | "adolescente"
        )
}

// A complete judicial function, with a definite article and a following
// predicate, is a role, even in title case. Neither a fragment ("Juge",
// "Familiales") nor an actual full name is enough for this proof.
pub(super) fn certified_judicial_role(text: &str, span: ByteSpan) -> bool {
    let Ok(value) = span.slice(text) else {
        return false;
    };
    let horizontal = |ch| matches!(ch, ' ' | '\u{00a0}' | '\u{202f}');
    if !restoration_boundary(text, span.start, span.end)
        || value.trim() != value
        || !value.chars().all(|ch| ch.is_alphabetic() || horizontal(ch))
    {
        return false;
    }
    let lower = value.to_lowercase();
    let words: Vec<_> = lower.split_whitespace().collect();
    let predicate = text[span.end..].trim_start_matches(horizontal);
    let Some(verb) = predicate.split(|ch: char| !ch.is_alphabetic()).next() else {
        return false;
    };
    if predicate.len() == text[span.end..].len()
        || !matches!(
            verb,
            "a" | "est"
                | "rend"
                | "ordonne"
                | "constate"
                | "rappelle"
                | "entend"
                | "estime"
                | "décide"
        )
    {
        return false;
    }
    let definite = |word| matches!(word, "le" | "la" | "au" | "du");
    let role = if words.first().is_some_and(|word| definite(*word)) {
        &words[1..]
    } else {
        let before = &text[..span.start];
        let trimmed = before.trim_end_matches(horizontal);
        let article = trimmed
            .rsplit(|ch: char| !ch.is_alphabetic())
            .next()
            .unwrap_or("");
        if trimmed.len() == before.len() || !definite(article.to_lowercase().as_str()) {
            return false;
        }
        &words[..]
    };
    matches!(
        role,
        ["juge", "aux", "affaires", "familiales"] | ["juge", "des", "enfants"]
    )
}

// Institutional language licensed by both its grammatical frame and a
// complete role or institutional complement. At most one short layout break
// in the proof; never treat tabular/paragraph adjacency as a sentence.
pub(super) fn institutional_prose_fragment(text: &str, span: ByteSpan) -> bool {
    use regex::Regex;
    use std::sync::LazyLock;
    const G: &str = r"(?:[\x20\u{a0}\u{202f}]{1,3}|\r?\n[\x20\u{a0}\u{202f}]{0,2})";
    static JUDICIAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
        r"(?i)\b(?:par{G}(?:jugement|ordonnance|arrêt){G})?(?:le|la|du|au){G}(?P<role>juge{G}(?:des{G}enfants|aux{G}affaires{G}familiales))(?:,{G}aux{G}termes{G}de\b|{G}près{G}(?:le|la|du){G}(?P<institution>tribunal|cour)\b|{G}(?:relevait|statuait){G}que\b|{G}de\b)"
    )).expect("fixed institutional expression")
    });
    static COURT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
        r"(?i)\b(?:devant|près|auprès{G}de|greffe{G}de){G}(?:le|la|du){G}(?P<role>tribunal|cour){G}(?:judiciaire|administrati[fv]e?|d['’]appel|de{G}cassation)\b"
    )).expect("fixed court expression")
    });
    static CLERK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
        r"(?i)\b(?:assisté[e]?{G}du|avec{G}le){G}(?P<role>greffier|greffière){G}(?:du|de{G}la){G}(?:tribunal|cour)\b"
    )).expect("fixed clerk expression")
    });
    let Some(left) = text.get(..span.start) else {
        return false;
    };
    let Some(right) = text.get(span.end..) else {
        return false;
    };
    let start = left.char_indices().rev().nth(128).map_or(0, |(i, _)| i);
    let end = span.end
        + right
            .char_indices()
            .nth(128)
            .map_or(right.len(), |(i, _)| i);
    let window = &text[start..end];
    [&*JUDICIAL, &*COURT, &*CLERK].iter().any(|grammar| {
        grammar.captures_iter(window).any(|caps| {
            let Some(proof) = caps.get(0) else {
                return false;
            };
            let proof_start = start + proof.start();
            let Some(role) = ["role", "institution"]
                .into_iter()
                .filter_map(|name| caps.name(name))
                .find(|range| {
                    let role_start = start + range.start();
                    let role_end = start + range.end();
                    let in_role = role_start <= span.start && span.end <= role_end;
                    let starts_with_article = proof_start <= span.start
                        && span.start < role_start
                        && role_start < span.end
                        && span.end <= role_end
                        && text.get(span.start..role_start).is_some_and(|p| {
                            p.ends_with(char::is_whitespace)
                                && matches!(
                                    p.trim_end().to_ascii_lowercase().as_str(),
                                    "le" | "la" | "du" | "au"
                                )
                        });
                    in_role || starts_with_article
                })
            else {
                return false;
            };
            if proof.as_str().matches('\n').count() > 1 {
                return false;
            }
            let prefix = text[..proof_start].trim_end();
            let prior = prefix.rsplit(['\r', '\n']).next().unwrap_or("");
            if ["nom :", "nom:", "identité :", "identité:"]
                .iter()
                .any(|field| prior.to_lowercase().ends_with(field))
            {
                return false;
            }
            if let Some(token) = prior.split_whitespace().next_back() {
                let buffer = format!("{token} ");
                if super::nominal_context::title_prefix(&buffer).is_some() {
                    return false;
                }
            }
            // "de" alone is not a predicate; only the document-introduction
            // frame licenses it as a following complement to this institution.
            let following = &window[role.end()..proof.end()];
            let norm = |s: &str| {
                s.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase()
            };
            if norm(following) == "de" {
                let frame = norm(&window[proof.start()..role.start()]);
                if !["par jugement ", "par ordonnance ", "par arrêt "]
                    .iter()
                    .any(|v| frame.starts_with(v))
                {
                    return false;
                }
            }
            true
        })
    })
}

// These are grammatical proofs for *this occurrence*, not words to
// blacklist. Only the exact nominal fallback is eligible; an independently
// protected range, an identifier, or a mixed range cannot be released here.
pub(super) fn contextual_prose_fragment(text: &str, span: ByteSpan) -> bool {
    use regex::Regex;
    use std::sync::LazyLock;
    static ROLE_FRAGMENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)\b(?:le|la|au|du)[ \u{a0}\u{202f}]+(?P<role>juge[ \u{a0}\u{202f}]+(?:des[ \u{a0}\u{202f}]+enfants|aux[ \u{a0}\u{202f}]+affaires[ \u{a0}\u{202f}]+familiales))[ \u{a0}\u{202f}]+(?:ordonne|statue|prononce)\b"
    ).expect("constant judicial grammar")
    });
    static FRAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\ben[ \u{a0}\u{202f}]+qualité[ \u{a0}\u{202f}]+de[ \u{a0}\u{202f}]+$")
            .expect("constant role frame")
    });
    static HEADING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^[ \u{a0}\u{202f}]+(?:[A-Z][.-][ \u{a0}\u{202f}]*)?[0-9]+(?:[.-][0-9]+)*[ \u{a0}\u{202f}]*[:—]"
    ).expect("constant document heading")
    });
    let Ok(value) = span.slice(text) else {
        return false;
    };
    if value.trim() != value || !restoration_boundary(text, span.start, span.end) {
        return false;
    }
    let h = |c: char| matches!(c, ' ' | '\u{00a0}' | '\u{202f}');
    let before = text[..span.start].rsplit(['\r', '\n']).next().unwrap_or("");
    let after = text[span.end..].split(['\r', '\n']).next().unwrap_or("");
    // Bound the context on Unicode scalar boundaries and never cross lines.
    let left = before.char_indices().rev().nth(64).map_or(0, |(i, _)| i);
    let right = after.char_indices().nth(64).map_or(after.len(), |(i, _)| i);
    let local_start = span.start - (before.len() - left);
    let local = &text[local_start..span.end + right];
    let start = span.start - local_start;
    let end = span.end - local_start;
    if institutional_prose_fragment(text, span) {
        return true;
    }
    if ROLE_FRAGMENT.captures_iter(local).any(|caps| {
        caps.name("role").is_some_and(|role| {
            role.start() <= start
                && end <= role.end()
                && (role.start() != start || end != role.end())
        })
    }) {
        return true;
    }
    if matches!(value, "Article" | "article" | "Art." | "art.")
        && before.chars().all(h)
        && HEADING.is_match(after)
    {
        return true;
    }
    let tail = after.trim_start_matches(h);
    let head = before.trim_end_matches(h);
    if head.len() == before.len() || tail.len() == after.len() {
        return false;
    }
    let prev = head
        .rsplit(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("");
    let next = tail
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("");
    let lower = value
        .chars()
        .all(|c| c.is_lowercase() || h(c) || matches!(c, '-' | '\'' | '’'));
    if !lower {
        return false;
    }
    if FRAME.is_match(&before[left..]) {
        return match value {
            "père" | "mère" | "parent" | "tuteur" | "tutrice" => next == "de",
            "représentant légal"
            | "représentante légale"
            | "mandataire"
            | "greffier"
            | "greffière" => next == "de" || next == "du" || tail.starts_with([',', ';', '.']),
            _ => false,
        };
    }
    // A determiner preceding a lowercase role with an independent lexical
    // proof, within a grammatical clause. Do not treat Le in Le Juge as one.
    if matches!(value, "le" | "la" | "les")
        && matches!(prev, "saisir" | "consulter" | "interroger" | "entendre")
        && !next.is_empty()
    {
        let start = span.end + after.len() - tail.len();
        if generic_role_surface(
            text,
            ByteSpan {
                start,
                end: start + next.len(),
            },
            Category::Person,
        ) {
            return true;
        }
    }
    if prev == "que"
        && matches!(
            value,
            "il" | "elle" | "ils" | "elles" | "on" | "nous" | "vous"
        )
        && matches!(
            next,
            "a" | "ont"
                | "avons"
                | "avez"
                | "est"
                | "sont"
                | "sommes"
                | "êtes"
                | "avait"
                | "avaient"
                | "sera"
                | "seront"
                | "ne"
        )
    {
        return true;
    }
    // A lower-case preposition or clitic only in a syntactic frame; never
    // trim a particle from a name, address, or a conflicting observation.
    matches!(
        (prev, value, next),
        (
            "vient" | "venait" | "viennent",
            "de",
            "signer" | "répondre" | "déposer" | "produire"
        ) | (
            "transmis" | "adressé" | "envoyé",
            "à" | "par",
            "la" | "le" | "les"
        ) | (
            "confirme" | "rappelle" | "indique" | "précise",
            "que",
            "le" | "la" | "les" | "cela"
        )
    )
}

// Reuse the exact existing role proof for every member; no one noun
// can clear a mixed range. Document headings never cover the reference value.
fn contextual_nominal_surface(text: &str, span: ByteSpan, category: Category) -> bool {
    let Ok(surface) = span.slice(text) else {
        return false;
    };
    if !restoration_boundary(text, span.start, span.end) {
        return false;
    }
    let horizontal = |ch| matches!(ch, ' ' | '\u{00a0}' | '\u{202f}');
    // Only the grammatical article at the beginning may be capitalized.
    if let Some((article, tail)) = surface.split_once(horizontal)
        && matches!(article, "Le" | "La" | "Les" | "Un" | "Une" | "Des")
    {
        let body = tail.trim_start_matches(horizontal);
        let body_span = ByteSpan {
            start: span.end - body.len(),
            end: span.end,
        };
        if body.chars().all(|c| !c.is_uppercase())
            && generic_role_surface(text, body_span, category)
        {
            return true;
        }
    }
    if let Some((left, right)) = surface.split_once(" et ") {
        let a = ByteSpan {
            start: span.start,
            end: span.start + left.len(),
        };
        let b = ByteSpan {
            start: span.end - right.len(),
            end: span.end,
        };
        if generic_role_surface(text, a, category) && generic_role_surface(text, b, category) {
            return true;
        }
    }
    if !matches!(surface, "Pièce" | "pièce" | "Annexe" | "annexe")
        || !text[..span.start]
            .rsplit(['\r', '\n'])
            .next()
            .is_some_and(|line| line.chars().all(horizontal))
    {
        return false;
    }
    let after = text[span.end..].trim_start_matches(horizontal);
    let Some(value) = after.strip_prefix("n°") else {
        return false;
    };
    let value = value.trim_start_matches(horizontal);
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0
        && value[digits..]
            .trim_start_matches(horizontal)
            .starts_with([':', '—'])
}

// A small set of positive grammatical proofs, on the full exact span.
// These are deliberately not export-guard exemptions: an independent mask,
// a residual name hit, or any separate review stays authoritative.
pub(super) fn bounded_linguistic_proof(
    text: &str,
    span: ByteSpan,
    label: &str,
) -> Option<NemoObservationMeaning> {
    use NemoObservationMeaning::*;
    if !matches!(label, "person_name" | "organization_name" | "company_name") {
        return None;
    }
    let value = span.slice(text).ok()?;
    if !restoration_boundary(text, span.start, span.end)
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return None;
    }
    if matches!(label, "organization_name" | "company_name") {
        // A whole explicitly typed field with a recognized professional role
        // is not a named organization. Never accept a role plus a name.
        return (document_field(text, span)
            .is_some_and(|heading| matches!(heading.as_str(), "fonction" | "profession"))
            && generic_role_surface(text, span, Category::Person))
        .then_some(DocumentedProfessionalRole);
    }
    let horizontal = |ch| matches!(ch, ' ' | '\u{00a0}' | '\u{202f}');
    let before = text.get(..span.start)?;
    let after = text.get(span.end..)?;
    if matches!(value, "Madame" | "Monsieur" | "Mademoiselle")
        && before.trim_start_matches('\u{feff}').trim().is_empty()
        && let Some(newline) = after.strip_prefix(',')
        && let Some(next) = newline
            .trim_start_matches(horizontal)
            .strip_prefix("\r\n")
            .or_else(|| newline.trim_start_matches(horizontal).strip_prefix('\n'))
        && ["Je ", "Nous ", "Veuillez "]
            .iter()
            .any(|start| next.trim_start_matches(horizontal).starts_with(*start))
    {
        return Some(DocumentSalutation);
    }
    let line_before = before.rsplit(['\n', '\r']).next()?;
    if let Some(prefix) = line_before
        .strip_suffix("qu’")
        .or_else(|| line_before.strip_suffix("qu'"))
        && !prefix.ends_with(char::is_alphabetic)
    {
        let predicate = after.trim_start_matches(horizontal);
        let token = predicate.split(|ch: char| !ch.is_alphabetic()).next()?;
        if predicate.len() < after.len()
            && matches!(
                (value, token),
                ("il" | "elle" | "on", "a" | "avait" | "est" | "était")
                    | ("ils" | "elles", "ont" | "avaient" | "sont" | "étaient")
            )
        {
            return Some(SubordinatePronoun);
        }
    }
    // A possessive capacity phrase is not a name, but removing a role
    // adjacent to a possible name must not suppress the larger observation.
    // Require the whole grammatical head and a clearly delimited clause;
    // leave free-standing role words and titular or relational tails alone.
    if !line_before.ends_with(super::surface::word)
        && let Some(role) = value
            .strip_prefix("en sa qualité de ")
            .or_else(|| value.strip_prefix("en leur qualité de "))
            .or_else(|| value.strip_prefix("En sa qualité de "))
            .or_else(|| value.strip_prefix("En leur qualité de "))
        && matches!(
            role,
            "greffier"
                | "greffière"
                | "mandataire"
                | "représentant légal"
                | "représentante légale"
                | "commissaire de justice"
        )
        && (after.is_empty()
            || after
                .trim_start_matches(horizontal)
                .starts_with([',', ';', '.', '\r', '\n']))
    {
        return Some(ExplicitCapacityPhrase);
    }
    // "en qualité de père" can be proposed as one native name. Certify the
    // functional phrase only when the body already passes the local grammar.
    // In particular, "en qualité de père de Lucie Martin" is never cleared.
    if let Some(body) = value.strip_prefix("en qualité de ")
        && !body.is_empty()
        && !before.ends_with(char::is_alphanumeric)
        && contextual_prose_fragment(
            text,
            ByteSpan {
                start: span.end - body.len(),
                end: span.end,
            },
        )
    {
        return Some(ContextualRoleFragment);
    }
    None
}

pub(super) fn standalone_civil_title(
    text: &str,
    span: ByteSpan,
    next: Option<&NemoEntity>,
) -> bool {
    let Some(next) = next else {
        return false;
    };
    if !matches!(
        next.label.as_str(),
        "person_name" | "first_name" | "last_name"
    ) || next.start <= span.end
    {
        return false;
    }
    let (Ok(title), Ok(name)) = (span.slice(text), interval(next).slice(text)) else {
        return false;
    };
    let Some(context) = super::nominal_context::title_before(text, next.start) else {
        return false;
    };
    matches!(
        title,
        "M." | "Mr" | "Mr." | "Mme" | "Mlle" | "Monsieur" | "Madame" | "Mademoiselle"
    ) && context.span == [span.start, span.end]
        && context.clearable
        && (!context.wrapped || next.label == "last_name")
        && restoration_boundary(text, span.start, span.end)
        && ((name.starts_with(char::is_uppercase)
            && !name.chars().any(char::is_control)
            && (name_component(name) || person_name(name).is_some()))
            || bounded_surname_shape(name, next.label == "last_name"))
        && restoration_boundary(text, next.start, next.end)
}

#[cfg(feature = "nominal-dictionary")]
fn temporal_query(label: &str) -> bool {
    matches!(
        label,
        "date_of_birth"
            | "sensitive_date"
            | "document_date"
            | "expiration_date"
            | "transaction_date"
            | "date"
            | "date_time"
            | "time"
    )
}

#[cfg(feature = "nominal-dictionary")]
pub(in crate::txt) fn hybrid_temporal_proof(text: &str, span: ByteSpan, label: &str) -> bool {
    temporal_query(label)
        && restoration_boundary(text, span.start, span.end)
        && span.slice(text).is_ok_and(|value| {
            super::temporal_lexical::classify(value, &text[..span.start], &text[span.end..])
                .is_some()
        })
}

pub(super) struct IndependentReviews<'a> {
    pub(super) pending: Vec<Detection>,
    pub(super) malformed_ibans: &'a [ByteSpan],
    pub(super) checked_c11_source: bool,
    pub(super) lexical_temporal: bool,
    pub(super) hybrid_temporal: bool,
}

pub(super) fn integrate(
    input: &[u8],
    text: &str,
    output: NemoOutput,
    rules: Vec<Detection>,
    reviews: IndependentReviews<'_>,
    observations: ObservationRegistry,
    mut failure: impl FnMut(NemoProductFailure, usize, usize),
) -> Result<DetectionReport, TxtError> {
    let IndependentReviews {
        mut pending,
        malformed_ibans,
        checked_c11_source,
        lexical_temporal,
        hybrid_temporal,
    } = reviews;
    let bad = || TxtError::Inference(InferenceError::IncompleteAnalysis);
    #[cfg(feature = "nominal-dictionary")]
    let original_protections = if hybrid_temporal {
        rules
            .iter()
            .filter(|row| row.category != Category::Date)
            .map(Detection::span)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let common = reconcile(rules, |_, _| {});
    pending.extend(common.review);
    let mut independent = common.automatic;
    let mut accepted = Vec::new();
    let pending_independent = pending.len();
    let protected = std::cell::OnceCell::new();
    let mut product_observations = Vec::with_capacity(output.entities.len());
    let mut last_end = 0;
    let mut first_unresolved = None;
    let total = output.entities.len();
    for (index, raw) in output.entities.iter().enumerate() {
        let span = interval(raw);
        if raw.start < last_end
            || raw.label.is_empty()
            || raw.source.is_empty()
            || raw.score.is_some_and(|score| !(0.0..=1.0).contains(&score))
        {
            #[cfg(feature = "nemo-qualification")]
            eprintln!("Windows NeMo synthetic qualification: product_failure=FinalEntityContract");
            failure(NemoProductFailure::FinalEntityContract, index, total);
            return Err(bad());
        }
        span.slice(text).map_err(|_| {
            #[cfg(feature = "nemo-qualification")]
            eprintln!("Windows NeMo synthetic qualification: product_failure=FinalEntityUtf8Span");
            failure(NemoProductFailure::Utf8Span, index, total);
            bad()
        })?;
        last_end = raw.end;
    }
    // A temporal label is not evidence that the actual source is a date.
    // The feature AND explicit runtime route are required. Independent
    // protections win, including a partial date/identity or date/ID overlap.
    #[cfg(feature = "nominal-dictionary")]
    let temporal: std::collections::BTreeSet<_> = if hybrid_temporal
        && checked_c11_source
        && output.profile == NemoProfile::ExperimentalS2
        && !output.llm_enabled
    {
        output
            .entities
            .iter()
            .filter_map(|raw| {
                let span = interval(raw);
                (hybrid_temporal_proof(text, span, &raw.label)
                    && !original_protections.iter().any(|r| intersects(*r, span))
                    && !pending.iter().any(|r| intersects(r.span, span))
                    && !independent.iter().any(|r| {
                        intersects(r.span, span)
                            && !(r.span == span && r.category == Category::Date)
                    })
                    && !protected
                        .get_or_init(|| ProtectedRanges::find(text))
                        .overlaps(span))
                .then_some(span)
            })
            .collect()
    } else {
        Default::default()
    };
    #[cfg(not(feature = "nominal-dictionary"))]
    let temporal = {
        let _ = hybrid_temporal;
        std::collections::BTreeSet::<ByteSpan>::new()
    };
    independent.retain(|d| !(d.category == Category::Date && temporal.contains(&d.span)));
    // An exact independent date proposal and an authenticated C11 birth
    // observation agree on the bytes. The explicit local birth grammar
    // resolves the type conflict in favour of mandatory protection. Never
    // absorb a partial overlap or an independent pending decision.
    if checked_c11_source && output.profile == NemoProfile::ExperimentalS2 && !output.llm_enabled {
        for item in independent
            .iter_mut()
            .filter(|item| item.category == Category::Date)
        {
            let span = item.span;
            let matched = output
                .entities
                .binary_search_by_key(&span.start, |raw| raw.start)
                .ok()
                .map(|index| &output.entities[index]);
            if matched.is_some_and(|raw| {
                interval(raw) == span
                    && raw.label == "date_of_birth"
                    && raw.source == "fallback"
                    && c11_certain_birth(text, span, &raw.label, lexical_temporal)
            }) && !pending.iter().any(|row| intersects(row.span, span))
                && !protected
                    .get_or_init(|| ProtectedRanges::find(text))
                    .overlaps(span)
            {
                item.category = Category::SensitiveData;
            }
        }
    }
    let categories: Vec<_> = output
        .entities
        .iter()
        .map(|raw| {
            if output.profile == NemoProfile::ExperimentalS2
                && !output.llm_enabled
                && raw.source == "fallback"
                && raw.label == "middle_name"
                && semantic_meaning(text, interval(raw), &raw.label)
                    == Some(NemoObservationMeaning::DocumentedMiddleGivenName)
            {
                // A proven nominal field needs a nominal review, but it does
                // not grant a claim or reuse another alias slot.
                Some(Category::Person)
            } else {
                // Hybrid certifies additional exact temporal values early.
                // Otherwise keep the prior mapping; a generic temporal
                // query alone is not evidence of an identifier.
                product_category(&raw.label, output.profile)
            }
        })
        .collect();
    let critical: Vec<_> = independent
        .iter()
        .filter(|d| d.category.requires_masking())
        .cloned()
        .collect();
    let mut grouped = vec![None; total];
    for (index, raw) in output.entities.iter().enumerate() {
        let span = interval(raw);
        if malformed_ibans
            .iter()
            .any(|field| intersects(*field, span) && !contains(*field, span))
        {
            failure(
                NemoProductFailure::IndependentRuleReviewPending,
                index,
                total,
            );
            return Err(bad());
        }
        // A whole-field mandatory neutral review already covers any native
        // subspan; do not promote the malformed number to a validated IBAN.
        if malformed_ibans.iter().any(|field| contains(*field, span)) {
            grouped[index] = Some(NemoDisposition::ReviewRequired);
        }
    }
    let mut absorbed_people = Vec::new();
    let mut first_absorbed_person = None;
    for component in optional_components(
        &output.entities,
        &categories,
        &independent,
        &pending[..pending_independent],
    ) {
        let span = component.span;
        let common_pending = &pending[..pending_independent];
        let result = if common_pending
            .iter()
            .any(|item| intersects(item.span, span))
        {
            Err(NemoProductFailure::IndependentRuleReviewPending)
        } else if output.entities[output.entities.partition_point(|raw| raw.end <= span.start)
            ..output.entities.partition_point(|raw| raw.start < span.end)]
            .iter()
            .any(|raw| product_category(&raw.label, output.profile).is_none())
        {
            // Do not replace native content deliberately kept by this profile.
            Err(NemoProductFailure::IndependentRulePreservedContent)
        } else {
            gaps_beside_headings(
                text,
                span,
                automatic_overlaps(&critical, span),
                protected.get_or_init(|| ProtectedRanges::find(text)),
                hybrid_temporal,
            )
        };
        let disposition = match result {
            Ok(gaps) if !gaps.is_empty() => {
                let fragments = gaps.len();
                pending.extend(gaps.into_iter().map(neutral_review));
                Ok(fragments)
            }
            Ok(_) => Err(NemoProductFailure::IndependentRuleUnverified),
            Err(reason) => Err(reason),
        };
        match disposition {
            Ok(fragments) => {
                let absorbed = automatic_overlaps(&independent, span)
                    .iter()
                    .filter(|rule| rule.category == Category::Person);
                if absorbed.clone().next().is_some() {
                    first_absorbed_person.get_or_insert(component.conflict);
                    absorbed_people.extend(absorbed.cloned());
                }
                for (ordinal, index) in component.members.into_iter().enumerate() {
                    grouped[index] = Some(NemoDisposition::OptionalRuleConflict {
                        neutral_fragments: if ordinal == 0 { fragments } else { 0 },
                    });
                }
            }
            Err(reason) => {
                first_unresolved.get_or_insert((reason, component.conflict));
                // No partial component can be prepared. Skip its raw members;
                // all other components are still checked before failing closed.
                for index in component.members {
                    grouped[index] = Some(NemoDisposition::ReviewRequired);
                }
            }
        }
    }
    let mut final_rows = output
        .entities
        .into_iter()
        .zip(categories)
        .enumerate()
        .peekable();
    while let Some((index, (raw, mapped_category))) = final_rows.next() {
        let span = interval(&raw);
        let disposition = if let Some(disposition) = grouped[index] {
            disposition
        } else if temporal.contains(&span) {
            NemoDisposition::PreservedHybridTemporal
        } else if let Some(category) = mapped_category {
            let independent = automatic_overlaps(&independent, span);
            let common_pending = &pending[..pending_independent];
            let needs_independent_review = common_pending.iter().any(|d| intersects(d.span, span));
            if independent.iter().any(|d| {
                contains(d.span, span)
                    && (!category.requires_masking() || d.category.requires_masking())
            }) && !needs_independent_review
            {
                NemoDisposition::CoveredByIndependentRule
            } else if common_pending
                .iter()
                .any(|d| d.span == span && d.category == category && category.requires_masking())
            {
                // An existing mandatory decision still protects this exact span.
                NemoDisposition::ReviewRequired
            } else if !independent.is_empty() || needs_independent_review {
                let projection = if needs_independent_review {
                    Err(NemoProductFailure::IndependentRuleReviewPending)
                } else {
                    gaps_beside_headings(
                        text,
                        span,
                        independent,
                        protected.get_or_init(|| ProtectedRanges::find(text)),
                        hybrid_temporal,
                    )
                };
                let gaps = match projection {
                    Ok(gaps) => gaps,
                    Err(reason) => {
                        // Continue auditing the rest but never expose this plan.
                        if first_unresolved.is_none_or(|(_, earlier)| index < earlier) {
                            first_unresolved = Some((reason, index));
                        }
                        continue;
                    }
                };
                if gaps.is_empty() {
                    NemoDisposition::CoveredByIndependentRule
                } else {
                    let neutral_fragments = gaps.len();
                    pending.extend(gaps.into_iter().map(neutral_review));
                    NemoDisposition::PartialIndependentCoverage { neutral_fragments }
                }
            } else if output.profile == NemoProfile::ExperimentalS2
                && !output.llm_enabled
                && raw.source == "fallback"
                && (documentary_field_proof(text, span, &raw.label, checked_c11_source)
                    || (checked_c11_source
                        && lexical_temporal
                        && standalone_public_date_label(text, span, &raw.label)
                        && c11_proof_enabled(NemoObservationMeaning::ProceduralDateInProse)))
            {
                NemoDisposition::PreservedDocumentaryField
            } else if output.profile == NemoProfile::ExperimentalS2
                && !output.llm_enabled
                && raw.source == "fallback"
                && ((checked_c11_source
                    && bounded_linguistic_proof(text, span, &raw.label)
                        .is_some_and(c11_proof_enabled))
                    || generic_role_surface(text, span, category)
                    || (raw.label == "middle_name"
                        && generic_role_surface(text, span, Category::Person))
                    || (category == Category::Person
                        && raw.label == "person_name"
                        && (certified_judicial_role(text, span)
                            || contextual_prose_fragment(text, span)))
                    || (matches!(
                        raw.label.as_str(),
                        "person_name" | "organization_name" | "company_name"
                    ) && contextual_nominal_surface(text, span, category))
                    || (category == Category::Person
                        && standalone_civil_title(
                            text,
                            span,
                            final_rows.peek().map(|(_, (next, _))| next),
                        )))
            {
                // Keep the raw observation for audit. This does not discharge
                // any independent mask or pending review.
                NemoDisposition::PreservedGenericNominalRole
            } else if !generator_accepts(category, span.slice(text)?)
                || (output.profile == NemoProfile::ExperimentalS2
                    && category == Category::Email
                    && !matches!(
                        rules::validate_model(Category::Email, span.slice(text)?, "", ""),
                        ModelValidation::Accept
                    ))
            {
                // Treat the label as unverified, but keep the exact range under
                // the critical export guard. Use the same boundaries as other
                // neutral NeMo reviews and keep the original label in evidence.
                let asked = |span| {
                    gaps_beside_headings(
                        text,
                        span,
                        &[],
                        protected.get_or_init(|| ProtectedRanges::find(text)),
                        hybrid_temporal,
                    )
                };
                // A range which stops inside a number cannot be replaced as
                // it is: the whole number is asked about.
                match asked(span).or_else(|error| match whole_number(text, span) {
                    whole if whole != span => asked(whole),
                    _ => Err(error),
                }) {
                    Ok(gaps) if !gaps.is_empty() => {
                        pending.extend(gaps.into_iter().map(neutral_review));
                        NemoDisposition::NeutralGeneratorReview
                    }
                    result => {
                        let reason = result
                            .err()
                            .unwrap_or(NemoProductFailure::IndependentRuleUnsafeBoundary);
                        if first_unresolved.is_none_or(|(_, earlier)| index < earlier) {
                            first_unresolved = Some((reason, index));
                        }
                        continue;
                    }
                }
            } else {
                let mut item = Detection {
                    span,
                    category,
                    confidence: Confidence(raw.score.unwrap_or_default() as f32),
                    source: DetectionSource::Nemo,
                    identity: None,
                };
                if output.profile == NemoProfile::ExperimentalS2
                    && !output.llm_enabled
                    && raw.label == "person_name"
                    && raw.source == "fallback"
                    && let Some(name) = titled_fallback_name(
                        text,
                        span,
                        protected.get_or_init(|| ProtectedRanges::find(text)),
                    )
                {
                    item.span = name;
                    pending.push(item);
                    NemoDisposition::CivilTitleReview
                } else if output.profile == NemoProfile::ExperimentalS2
                    && !output.llm_enabled
                    && checked_c11_source
                    && raw.label == "date_of_birth"
                    && raw.source == "fallback"
                    && category == Category::SensitiveData
                    && c11_certain_birth(text, span, &raw.label, lexical_temporal)
                {
                    // This is a validated mandatory protective value, not
                    // an identity attribution. The usual allocator and exact
                    // inverse dictionary checks still apply.
                    accepted.push(item);
                    NemoDisposition::Accepted
                } else if identity_category(category)
                    || (!output.llm_enabled && raw.source == "fallback")
                {
                    // Fallback-only output does not become an automatic mask
                    // in the explicit no-Qwen mode. A coalesced candidate
                    // with an accepted independent origin cannot have source
                    // "fallback" (N6 representative_source). First/last name
                    // still never imply that two spans share an identity.
                    pending.push(item);
                    NemoDisposition::ReviewRequired
                } else {
                    accepted.push(item);
                    NemoDisposition::Accepted
                }
            }
        } else {
            NemoDisposition::PreservedByProfile
        };
        product_observations.push(NemoProductObservation {
            raw,
            mapped_category,
            disposition,
        });
    }
    if let Some((reason, index)) = first_unresolved {
        #[cfg(feature = "nemo-qualification")]
        eprintln!("Windows NeMo synthetic qualification: product_failure={reason:?}");
        failure(reason, index, total);
        return Err(bad());
    }
    accepted.extend(independent);
    accepted.sort_by_key(Detection::span);
    pending.sort_by_key(|item| (item.span, item.category));
    pending.dedup_by_key(|item| (item.span, item.category));
    accepted.retain(|d| {
        !pending
            .iter()
            .any(|p| p.span.start < d.span.end && d.span.start < p.span.end)
    });
    if let Some(index) = first_absorbed_person {
        // The existing guard derives repeated-name keys from original Person
        // detections. Do not lose that protection by replacing a Person rule
        // with a neutral observation. Prove each possible key match is already
        // protected by a mandatory range or affirmatively kept as layout.
        // This does not add new masking, anchors or guard policy.
        let protected = protected.get_or_init(|| ProtectedRanges::find(text));
        let mut mandatory: Vec<_> = accepted
            .iter()
            .chain(&pending)
            .filter(|item| item.category.requires_masking())
            .map(Detection::span)
            .collect();
        mandatory.sort_unstable();
        let ends: Vec<_> = mandatory
            .iter()
            .scan(0usize, |max, span| {
                *max = (*max).max(span.end);
                Some(*max)
            })
            .collect();
        let safe = name_hits(text, &absorbed_people).is_ok_and(|hits| {
            hits.into_iter().all(|span| {
                protected.overlaps(span)
                    || mandatory
                        .partition_point(|item| item.start <= span.start)
                        .checked_sub(1)
                        .is_some_and(|last| ends[last] >= span.end)
            })
        });
        if !safe {
            failure(NemoProductFailure::IndependentRuleGuardAnchor, index, total);
            return Err(bad());
        }
    }
    let homonym_reviews = if output.profile == NemoProfile::ExperimentalS2 {
        incompatible_full_names(text, &pending)
    } else {
        Default::default()
    };
    Ok(DetectionReport {
        entities: accepted,
        observations: observations.into_observations(),
        recovery_budget: Default::default(),
        nemo_profile: Some(output.profile),
        detector: None,
        nemo_llm_enabled: Some(output.llm_enabled),
        nemo_product_observations: product_observations.into(),
        c11_functional_nominal: Default::default(),
        case_memory: Default::default(),
        family_attribution_proofs: Default::default(),
        #[cfg(feature = "nominal-dictionary")]
        lexical_staging: None,
        nemo_native_evidence: output.evidence.into(),
        identifier_reviews: pending,
        homonym_reviews,
        keepable_remainders: Default::default(),
        #[cfg(feature = "spoken")]
        voiced: Default::default(),
        passages: Vec::new(),
        reviewed_aliases: Vec::new(),
        identity_claims: Default::default(),
        review_choices: Default::default(),
        review_prepared: false,
        export_guard: Vec::new(),
        guard_context_conflicts: Vec::new(),
        guard_additions: Vec::new(),
        guard_additions_count: 0,
        source_digest: Sha256::digest(input).into(),
        historical_occurrence_scope: None,
        dictionary_digest: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference::{
        EntitySpan, InferenceEngine, InferenceInput, nominal_evidence::NominalEvidence,
    };
    use crate::txt::{ReviewDecision, TxtSession};

    struct Replay(Option<NemoOutput>);
    impl InferenceEngine for Replay {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("NeMo must not call historical model inference")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            self.0
                .take()
                .map(Some)
                .ok_or(InferenceError::IncompleteAnalysis)
        }
    }

    struct C11Replay(Replay, NominalEvidence);
    impl InferenceEngine for C11Replay {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            self.0.infer(input)
        }
        fn final_nemo_entities(
            &mut self,
            text: &str,
        ) -> Result<Option<NemoOutput>, InferenceError> {
            self.0.final_nemo_entities(text)
        }
        fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
            std::mem::take(&mut self.1)
        }
    }

    fn entity(text: &str, value: &str, label: &str) -> NemoEntity {
        let start = text.find(value).unwrap();
        NemoEntity {
            start,
            end: start + value.len(),
            label: label.to_owned(),
            source: "detector".to_owned(),
            score: Some(0.82),
        }
    }

    fn s2_fallback(text: &str, mentions: &[&str]) -> Replay {
        Replay(Some(NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            evidence: Default::default(),
            entities: mentions
                .iter()
                .map(|value| {
                    let mut row = entity(text, value, "person_name");
                    row.source = "fallback".to_owned();
                    row.score = Some(0.0);
                    row
                })
                .collect(),
        }))
    }

    #[test]
    fn s2_certifies_complete_judicial_roles_but_not_names_or_fragments() {
        for (text, value, expected) in [
            (
                "Le Juge aux Affaires Familiales statue.",
                "Juge aux Affaires Familiales",
                false,
            ),
            (
                "Le Juge aux Affaires Familiales rend son avis.",
                "Juge aux Affaires Familiales",
                true,
            ),
            (
                "La Juge des Enfants a répondu.",
                "La Juge des Enfants",
                true,
            ),
            (
                "La Juge des Enfants Éloane Terval répond.",
                "Juge des Enfants",
                false,
            ),
            ("Mme Lucie Le Juge rend son avis.", "Le Juge", false),
            (
                "Le Juge aux Affaires Familiales rend son avis.",
                "Familiales",
                false,
            ),
            (
                "Le Juge aux Affaires Familiales rend son avis.",
                "Juge aux Affaires",
                false,
            ),
            ("Juge des Enfants rend son avis.", "Juge des Enfants", false),
        ] {
            let at = text.find(value).unwrap();
            let span = ByteSpan {
                start: at,
                end: at + value.len(),
            };
            assert_eq!(certified_judicial_role(text, span), expected, "{text}");
            let mut observed = entity(text, value, "person_name");
            observed.source = "fallback".to_owned();
            let entities = vec![observed];
            let session = TxtSession::with_seed([42; 32]);
            let report = session
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities,
                    })),
                )
                .unwrap();
            assert_eq!(
                report.nemo_product_observations()[0].disposition
                    == NemoDisposition::PreservedGenericNominalRole,
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn s2_prose_fragments_need_a_complete_contextual_proof() {
        for (text, value, label, preserve) in [
            (
                "Le Juge aux Affaires Familiales statue.",
                "Familiales",
                "person_name",
                true,
            ),
            (
                "Mme Lucie Familiales statue.",
                "Familiales",
                "person_name",
                false,
            ),
            (
                "Le Juge aux Affaires Familiales statue.",
                "Juge",
                "person_name",
                true,
            ),
            ("Mme Lucie Le Juge statue.", "Le Juge", "person_name", false),
            (
                "Il y siège en qualité de mère de Léo.",
                "mère",
                "person_name",
                true,
            ),
            (
                "Lucie Mère signe en qualité de témoin.",
                "Mère",
                "person_name",
                false,
            ),
            (
                "Elle précise que nous avons déposé une pièce.",
                "nous",
                "person_name",
                true,
            ),
            (
                "Elle précise que nous sommes suivis.",
                "nous",
                "person_name",
                true,
            ),
            (
                "Elle précise que vous êtes venu.",
                "vous",
                "person_name",
                true,
            ),
            (
                "Le dossier mentionne M. Vous.",
                "Vous",
                "person_name",
                false,
            ),
            ("Elle vient de signer.", "de", "person_name", true),
            (
                "Mme de La Tour vient de signer.",
                "de La Tour",
                "person_name",
                false,
            ),
            (
                "Le colis a été transmis par la poste.",
                "par",
                "person_name",
                true,
            ),
            (
                "Le colis a été transmis par la poste.",
                "par",
                "employee_id",
                false,
            ),
            (
                "Article 3-2 : modalités de dépôt.",
                "Article",
                "person_name",
                true,
            ),
            ("Nom : Éloane Article.", "Article", "person_name", false),
            (
                "Article 3-2 : modalités de dépôt.",
                "Article 3-2",
                "person_name",
                false,
            ),
        ] {
            let text = format!("{text} Courriel : preuve@example.invalid.");
            let mut observed = entity(&text, value, label);
            observed.source = "fallback".to_owned();
            let session = TxtSession::with_seed([42; 32]);
            let report = session
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![observed],
                    })),
                )
                .unwrap();
            assert_eq!(
                report.nemo_product_observations()[0].disposition
                    == NemoDisposition::PreservedGenericNominalRole,
                preserve,
                "{value} — {text}"
            );
        }
    }

    #[test]
    fn s2_grammar_at_export_preserves_only_the_certified_occurrence() {
        let text = concat!(
            "Le Juge aux Affaires Familiales statue. ",
            "Madame Léonie Familiales indique le dépôt. Familiales a confirmé."
        );
        let input = text.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input,
                &mut s2_fallback(text, &["Familiales", "Léonie Familiales"]),
            )
            .unwrap();
        let plan = session.prepare_review(input, &mut report).unwrap();
        assert_eq!(
            report.nemo_product_observations()[0].disposition,
            NemoDisposition::PreservedGenericNominalRole
        );
        let known = report.clone();
        report
            .resolve_export_review(
                input,
                &plan,
                &vec![ReviewDecision::Automatic; plan.pending.len()],
                &known,
            )
            .unwrap();
        let result = session.rewrite(input, report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert!(output.starts_with("Le Juge aux Affaires Familiales statue."));
        assert!(!output.contains("Léonie Familiales"));
        assert!(!output.contains("Familiales a confirmé"));
        assert_eq!(result.restore(output).plain_text.as_bytes(), input);
    }

    #[test]
    fn s2_institutional_roles_accept_only_contextual_layout_breaks() {
        for (text, value, preserve) in [
            (
                "le Juge aux affaires\nfamiliales, aux termes de laquelle",
                "familiales",
                true,
            ),
            (
                "le Juge\r\naux Affaires Familiales près le Tribunal judiciaire",
                "Affaires",
                true,
            ),
            (
                "le Juge\naux Affaires Familiales près le Tribunal judiciaire",
                "Tribunal",
                true,
            ),
            (
                "Le juge aux affaires familiales statuait que le délai avait expiré.",
                "juge aux affaires familiales",
                true,
            ),
            (
                "Par jugement du Juge aux affaires familiales de Montfaucon",
                "Juge",
                true,
            ),
            ("Elle a comparu devant la Cour d’appel.", "Cour", true),
            (
                "Elle est assistée du Greffier du tribunal.",
                "Greffier",
                true,
            ),
            ("Mme Lucie Greffier statue.", "Greffier", false),
            ("Monsieur Le Juge répond.", "Le Juge", false),
            ("Madame Cour répond.", "Cour", false),
            (
                "Monsieur\nLe Juge aux affaires familiales statuait que le recours était tardif.",
                "Juge",
                false,
            ),
            (
                "Nom : Le Juge aux affaires familiales statuait que le recours était tardif.",
                "Juge",
                false,
            ),
            ("Il peut saisir le juge.", "le", true),
            ("Il peut consulter Le Juge.", "Le", false),
            (
                "le Juge aux affaires\n\nfamiliales, aux termes de laquelle",
                "familiales",
                false,
            ),
            (
                "le Juge\taux Affaires Familiales près le Tribunal",
                "Familiales",
                false,
            ),
            (
                "M. Le Juge aux affaires familiales statuait que le recours était tardif.",
                "Juge",
                false,
            ),
            (
                "Le Juge aux affaires familiales de Terval signe.",
                "Juge",
                false,
            ),
            (
                "devant la Cour d’appel, Mme Léonie Cour a répondu.",
                "Léonie Cour",
                false,
            ),
        ] {
            let mut observed = entity(text, value, "person_name");
            observed.source = "fallback".to_owned();
            let report = TxtSession::with_seed([42; 32])
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![observed],
                    })),
                )
                .unwrap();
            assert_eq!(
                report.nemo_product_observations()[0].disposition
                    == NemoDisposition::PreservedGenericNominalRole,
                preserve,
                "{value}: {text}"
            );
        }
    }

    #[test]
    fn s2_residual_guard_distinguishes_institution_from_compound_surname() {
        let text = concat!(
            "Le Juge aux affaires\r\nfamiliales, aux termes de laquelle… ",
            "M. Armand Le Juge signe. Le Juge a répondu.\r\n"
        );
        let input = text.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(input, &mut s2_fallback(text, &["Juge", "Armand Le Juge"]))
            .unwrap();
        assert_eq!(
            report.nemo_product_observations()[0].disposition,
            NemoDisposition::PreservedGenericNominalRole
        );
        let plan = session.prepare_review(input, &mut report).unwrap();
        let known = report.clone();
        report
            .resolve_export_review(
                input,
                &plan,
                &vec![ReviewDecision::Automatic; plan.pending.len()],
                &known,
            )
            .unwrap();
        let result = session.rewrite(input, report).unwrap();
        let rendered = std::str::from_utf8(&result.bytes).unwrap();
        assert!(rendered.starts_with("Le Juge aux affaires\r\nfamiliales,"));
        assert!(!rendered.contains("Armand Le Juge"));
        assert!(!rendered.contains("Le Juge a répondu"));
        assert_eq!(result.restore(rendered).plain_text.as_bytes(), input);
    }

    #[test]
    fn s2_preserves_bounded_generic_roles_but_not_names_or_mixed_references() {
        let text = concat!(
            "Le juge des enfants transmet la note à sa mère. Le médecin traitant répond. ",
            "Anne Parent est entendue. La mère Élodie Terval répond. ",
            "La référence ZZ-987 demeure à vérifier. Monsieur\u{a0}Émile Valmont signe. Le service de police répond."
        );
        let mut engine = s2_fallback(
            text,
            &[
                "juge des enfants",
                "mère",
                "médecin traitant",
                "Anne Parent",
                "mère Élodie Terval",
                "Monsieur",
                "Émile Valmont",
            ],
        );
        let output = engine.0.as_mut().unwrap();
        output.entities.push(NemoEntity {
            source: "fallback".to_owned(),
            ..entity(text, "ZZ-987", "sensitive_account_id")
        });
        output.entities.push(NemoEntity {
            source: "fallback".to_owned(),
            ..entity(text, "service de police", "organization_name")
        });
        output.entities.sort_by_key(|row| row.start);
        let mut session = TxtSession::with_seed([42; 32]);
        let report = session.detect(text.as_bytes(), &mut engine).unwrap();
        for row in report.nemo_product_observations.iter() {
            let surface = &text[row.raw.start..row.raw.end];
            assert_eq!(
                row.disposition == NemoDisposition::PreservedGenericNominalRole,
                matches!(
                    surface,
                    "juge des enfants"
                        | "mère"
                        | "médecin traitant"
                        | "Monsieur"
                        | "service de police"
                ),
                "{surface}"
            );
        }
        let pending: Vec<_> = report
            .identifier_reviews()
            .iter()
            .map(|row| row.span().slice(text).unwrap())
            .collect();
        assert_eq!(pending, ["Anne Parent", "mère Élodie Terval", "ZZ-987"]);
        assert!(matches!(
            session.rewrite(text.as_bytes(), report),
            Err(TxtError::ReviewRequired)
        ));
    }

    #[test]
    fn s2_role_and_title_preservation_keeps_protection_and_exact_restore() {
        let text = "Le juge des enfants écrit. Monsieur\u{202f}Éloi Terval répond. Contact : eloi@example.org.\r\n";
        let bytes = text.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let report = session
            .detect(
                bytes,
                &mut s2_fallback(text, &["juge des enfants", "Monsieur", "Éloi Terval"]),
            )
            .unwrap();
        assert!(report.identifier_reviews().is_empty());
        let result = session.rewrite(bytes, report).unwrap();
        let written = std::str::from_utf8(&result.bytes).unwrap();
        assert!(written.starts_with("Le juge des enfants écrit. Monsieur\u{202f}"));
        assert!(!written.contains("Éloi Terval"));
        assert!(!written.contains("eloi@example.org"));
        assert_eq!(result.restore(written).plain_text.as_bytes(), bytes);
    }

    #[test]
    fn s2_preserves_bounded_case_roles_and_generic_services_without_clearing_real_entities() {
        for (text, value, category, expected) in [
            (
                "L’enseignante est entendue.",
                "enseignante",
                Category::Person,
                true,
            ),
            (
                "L’équipe pédagogique répond.",
                "L’équipe pédagogique",
                Category::Organization,
                true,
            ),
            (
                "Les services médico-sociaux répondent.",
                "services médico-sociaux",
                Category::Organization,
                true,
            ),
            (
                "Fonction : Greffière\r\n",
                "Greffière",
                Category::Person,
                true,
            ),
            (
                "Fonction : Greffière Pauline Arveil\r\n",
                "Greffière Pauline Arveil",
                Category::Person,
                false,
            ),
            (
                "Fonction : Greffière Pauline Arveil\r\n",
                "Greffière",
                Category::Person,
                false,
            ),
            ("Mme Adjointe signe.", "Adjointe", Category::Person, false),
            (
                "Le centre de médiation Arveil ouvre.",
                "centre de médiation Arveil",
                Category::Organization,
                false,
            ),
            (
                "L'enseignante Aline signe.",
                "enseignante Aline",
                Category::Person,
                false,
            ),
            (
                "Un médecin traitant répond.",
                "médecin traitant",
                Category::SensitiveData,
                false,
            ),
            (
                "Fonction : Médecin\n",
                "Médecin",
                Category::Organization,
                false,
            ),
            ("Le\nmédecin signe.", "médecin", Category::Person, false),
            ("Profession : Médecin\n", "Médecin", Category::Person, true),
            (
                "L'adolescente est retenue.",
                "adolescente",
                Category::Person,
                true,
            ),
        ] {
            assert_eq!(
                generic_role_surface(
                    text,
                    interval(&entity(text, value, "person_name")),
                    category
                ),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn s2_role_forms_preserve_real_names_and_independent_contacts_at_export() {
        let text = concat!(
            "Fonction : Greffière\r\n",
            "L’enseignante répond aux services médico-sociaux. ",
            "Mme Alice Terval envoie un courriel à alice@example.invalid."
        );
        let bytes = text.as_bytes();
        let mut engine = s2_fallback(text, &["Greffière", "enseignante", "Alice Terval"]);
        let output = engine.0.as_mut().unwrap();
        output.entities.push(NemoEntity {
            source: "fallback".to_owned(),
            ..entity(text, "services médico-sociaux", "organization_name")
        });
        output.entities.sort_by_key(|row| row.start);
        let mut session = TxtSession::with_seed([42; 32]);
        let report = session.detect(bytes, &mut engine).unwrap();
        assert!(report.identifier_reviews().is_empty());
        assert_eq!(
            report
                .nemo_product_observations
                .iter()
                .filter(|row| { row.disposition == NemoDisposition::PreservedGenericNominalRole })
                .count(),
            3,
        );
        let result = session.rewrite(bytes, report).unwrap();
        let rendered = std::str::from_utf8(&result.bytes).unwrap();
        assert!(rendered.starts_with(
            "Fonction : Greffière\r\nL’enseignante répond aux services médico-sociaux."
        ));
        assert!(!rendered.contains("Alice Terval"));
        assert!(!rendered.contains("alice@example.invalid"));
        assert_eq!(result.restore(rendered).plain_text.as_bytes(), bytes);
    }

    #[test]
    fn s2_contextual_nominal_proof_is_exact_and_preserves_numbers_in_review() {
        for (text, value, label, expected) in [
            ("La juge répond.", "La juge", "person_name", true),
            (
                "Le témoin cite le juge des enfants et la greffière.",
                "le juge des enfants et la greffière",
                "person_name",
                true,
            ),
            (
                "Il appelle les services sociaux et les services de police.",
                "les services sociaux et les services de police",
                "organization_name",
                true,
            ),
            (
                "Bordereau\r\nPièce n°\u{00a0}14 : attestation.",
                "Pièce",
                "person_name",
                true,
            ),
            (
                "Bordereau\r\nAnnexe n° 8 — attestation.",
                "Annexe",
                "organization_name",
                true,
            ),
            (
                "Bordereau\r\nPièce n° 14 : attestation.",
                "Pièce n° 14",
                "sensitive_account_id",
                false,
            ),
            (
                "Bordereau\r\nPièce n° 14 : attestation.",
                "14",
                "employee_id",
                false,
            ),
            (
                "Pièce n° 14-57 : attestation.",
                "Pièce",
                "person_name",
                false,
            ),
            ("La Mère répond.", "La Mère", "person_name", false),
            ("La juge répond.", "La juge", "first_name", false),
            (
                "Le témoin cite le juge des enfants et Mme Favier.",
                "le juge des enfants et Mme Favier",
                "person_name",
                false,
            ),
            (
                "Il appelle les services sociaux et les Héritiers Associés.",
                "les services sociaux et les Héritiers Associés",
                "organization_name",
                false,
            ),
        ] {
            let text = format!("{text} Courriel : preuve@example.invalid.");
            let mut row = entity(&text, value, label);
            row.source = "fallback".to_owned();
            let mut session = TxtSession::with_seed([42; 32]);
            let report = session
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![row],
                    })),
                )
                .unwrap();
            assert_eq!(
                report.nemo_product_observations[0].disposition
                    == NemoDisposition::PreservedGenericNominalRole,
                expected,
                "{text} — {value}"
            );
            if expected {
                assert!(report.identifier_reviews().is_empty());
                let result = session.rewrite(text.as_bytes(), report).unwrap();
                let rendered = std::str::from_utf8(&result.bytes).unwrap();
                assert!(rendered.contains(value));
                assert!(!rendered.contains("preuve@example.invalid"));
                assert_eq!(
                    result.restore(rendered).plain_text.as_bytes(),
                    text.as_bytes()
                );
            } else {
                assert!(!report.identifier_reviews().is_empty(), "{text} — {value}");
                assert!(session.rewrite(text.as_bytes(), report).is_err());
            }
        }
        let text = "Pièce n° 14 : attestation. Courriel : preuve@example.invalid.";
        let mut marker = entity(text, "Pièce", "person_name");
        marker.source = "fallback".to_owned();
        let mut id = entity(text, "14", "employee_id");
        id.source = "fallback".to_owned();
        let mut session = TxtSession::with_seed([42; 32]);
        let report = session
            .detect(
                text.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![marker, id],
                })),
            )
            .unwrap();
        assert_eq!(
            report.nemo_product_observations[0].disposition,
            NemoDisposition::PreservedGenericNominalRole
        );
        assert!(
            report
                .identifier_reviews()
                .iter()
                .any(|row| row.span.slice(text).unwrap() == "14")
        );
        assert!(matches!(
            session.rewrite(text.as_bytes(), report),
            Err(TxtError::ReviewRequired)
        ));
    }

    #[test]
    fn s2_generic_role_proof_does_not_apply_to_other_labels_or_incomplete_context() {
        for (text, value, label) in [
            ("Subitement, médecin arrive.", "médecin", "person_name"),
            ("La mère Élodie est présente.", "mère Élodie", "person_name"),
            ("Le juge est présent.", "juge", "sensitive_account_id"),
            ("Monsieur a signé.", "Monsieur", "person_name"),
            ("Le\nmédecin est présent.", "médecin", "person_name"),
            ("La Mère a signé.", "Mère", "last_name"),
        ] {
            let mut row = entity(text, value, label);
            row.source = "fallback".to_owned();
            let report = TxtSession::with_seed([42; 32])
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![row],
                    })),
                )
                .unwrap();
            assert_ne!(
                report.nemo_product_observations[0].disposition,
                NemoDisposition::PreservedGenericNominalRole,
                "{text}"
            );
        }
    }

    #[test]
    fn s2_civil_title_stays_visible_and_only_the_name_requires_review() {
        let text = "Mme\u{a0}Élodie Terval a signé. Référence : RC-4728.";
        let bytes = text.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(bytes, &mut s2_fallback(text, &["Mme\u{a0}Élodie Terval"]))
            .unwrap();
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_eq!(
            report.identifier_reviews()[0].span().slice(text).unwrap(),
            "Élodie Terval"
        );
        assert_eq!(
            report.nemo_product_observations()[0].disposition,
            NemoDisposition::CivilTitleReview
        );
        let plan = session.prepare_review(bytes, &mut report).unwrap();
        let known = report.clone();
        report
            .resolve_export_review(bytes, &plan, &[ReviewDecision::Automatic], &known)
            .unwrap();
        let result = session.rewrite(bytes, report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert!(output.starts_with("Mme\u{a0}"));
        assert!(output.ends_with("a signé. Référence : RC-4728."));
        assert!(!output.contains("Élodie Terval"));
        assert_eq!(result.restore(output).plain_text, text);
    }

    #[test]
    fn s2_leaves_multi_owner_and_prose_ranges_unsplit() {
        for value in [
            "Mme Élodie Terval et Luc Mirande",
            "Mme Élodie Terval, pour la Société Boréale",
            "Mme\tÉlodie Terval",
        ] {
            let text = format!("Comparution : {value}.");
            let report = TxtSession::with_seed([42; 32])
                .detect(text.as_bytes(), &mut s2_fallback(&text, &[value]))
                .unwrap();
            assert_eq!(report.identifier_reviews().len(), 1);
            assert_eq!(
                report.identifier_reviews()[0].span().slice(&text).unwrap(),
                value
            );
        }
    }

    #[test]
    fn s2_title_refinement_does_not_authorize_keeping_another_critical_range() {
        let text = "Mme Élodie Terval signe. Référence : DP 82-2025-006.";
        let bytes = text.as_bytes();
        let mut engine = s2_fallback(text, &["Mme Élodie Terval"]);
        let mut critical = entity(text, "DP 82-2025-006", "unknown");
        critical.source = "fallback".to_owned();
        critical.score = Some(0.0);
        engine.0.as_mut().unwrap().entities.push(critical);
        let session = TxtSession::with_seed([42; 32]);
        let mut report = session.detect(bytes, &mut engine).unwrap();
        let plan = session.prepare_review(bytes, &mut report).unwrap();
        assert_eq!(
            report.identifier_reviews()[0].span().slice(text).unwrap(),
            "Élodie Terval"
        );
        let known = report.clone();
        assert_eq!(
            report.resolve_export_review(
                bytes,
                &plan,
                &[ReviewDecision::Automatic, ReviewDecision::Keep],
                &known
            ),
            Err(TxtError::UnmaskedCritical)
        );
    }

    #[test]
    fn s2_proposes_a_saved_full_name_variant_but_requires_explicit_confirmation() {
        struct Legacy(EntitySpan);
        impl InferenceEngine for Legacy {
            fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
                Ok(vec![self.0.clone()])
            }
        }
        let mut session = TxtSession::with_seed([42; 32]);
        let first = "Mme Élodie Terval, signataire.";
        let row = entity(first, "Élodie Terval", "person");
        let report = session
            .detect(
                first.as_bytes(),
                &mut Legacy(EntitySpan {
                    start: row.start,
                    end: row.end,
                    label: row.label,
                    score: 0.99,
                }),
            )
            .unwrap();
        let first_result = session.rewrite(first.as_bytes(), report).unwrap();
        let first_alias = first_result.replacement_spans()[0]
            .output
            .slice(std::str::from_utf8(&first_result.bytes).unwrap())
            .unwrap();

        let second = "Mme Elodie Terval, a relu.";
        let mut report = session
            .detect(
                second.as_bytes(),
                &mut s2_fallback(second, &["Mme Elodie Terval"]),
            )
            .unwrap();
        let plan = session
            .prepare_review(second.as_bytes(), &mut report)
            .unwrap();
        assert!(plan.proposed.is_empty());
        let [pending] = plan.pending.as_slice() else {
            panic!("expected one mandatory decision")
        };
        let [candidate] = pending.candidates.as_slice() else {
            panic!("expected a saved owner")
        };
        assert!(candidate.saved && candidate.compatible);
        assert_eq!(candidate.pseudonym, first_alias);
        let known = report.clone();
        report
            .resolve_export_review(
                second.as_bytes(),
                &plan,
                &[ReviewDecision::Link { candidate: 0 }],
                &known,
            )
            .unwrap();
        let result = session.rewrite(second.as_bytes(), report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        let alias = result.replacement_spans()[0].output.slice(output).unwrap();
        // Distinct spellings need different inverse keys, even for one owner.
        assert_ne!(alias, first_alias);
        let snapshot = serde_json::to_value(session.snapshot()).unwrap();
        let [reviewed] = snapshot["reviewed"].as_array().unwrap().as_slice() else {
            panic!("expected exactly one reviewed variant");
        };
        assert_eq!(reviewed["pseudonym"], alias);
        assert!(
            snapshot["name_bases"]
                .as_array()
                .unwrap()
                .iter()
                .any(|base| {
                    base["original"] == reviewed["owner"] && base["pseudonym"] == first_alias
                })
        );
        assert_eq!(result.restore(output).plain_text, second);
        assert_eq!(
            first_result
                .restore(std::str::from_utf8(&first_result.bytes).unwrap())
                .plain_text,
            first
        );
    }

    #[test]
    fn s2_conflicting_civil_titles_keep_same_name_in_neutral_review() {
        let text = "Mme Camille Terval, puis M. Camille Terval, signent.";
        let bytes = text.as_bytes();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                bytes,
                &mut s2_fallback(text, &["Mme Camille Terval", "M. Camille Terval"]),
            )
            .unwrap();
        let plan = session.prepare_review(bytes, &mut report).unwrap();
        assert_eq!(plan.pending.len(), 2);
        assert!(plan.pending.iter().all(|row| row.candidates.is_empty()
            && matches!(row.reason, super::super::ReviewReason::IdentityConflict)));
        let known = report.clone();
        report
            .resolve_export_review(bytes, &plan, &[ReviewDecision::Automatic; 2], &known)
            .unwrap();
        let result = session.rewrite(bytes, report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert!(!output.contains("Camille Terval"));
        let [first, second] = result.replacement_spans() else {
            panic!("expected two outputs")
        };
        assert_ne!(
            first.output.slice(output).unwrap(),
            second.output.slice(output).unwrap()
        );
        assert_eq!(result.restore(output).plain_text, text);
    }

    #[test]
    fn semantic_evidence_distinguishes_documentary_refs_from_sensitive_or_mixed_values() {
        use NemoObservationMeaning::*;
        let cases = [
            (
                "Pièce n° 12 : Mail du 07 février 2019\r\n",
                "Mail du 07 février 2019",
                "email",
                DatedCorrespondenceReference,
                true,
            ),
            (
                "Type de pièce : courriel juillet 2022\n",
                "courriel juillet 2022",
                "email",
                DatedCorrespondenceReference,
                true,
            ),
            (
                "Pièce n° 12 : Mail du 07 février 2019 de Léa Martin\n",
                "Mail du 07 février 2019 de Léa Martin",
                "email",
                UncertainEmailValue,
                false,
            ),
            (
                "Pièce n° 12 : Mail du 07 février 2019 de Léa Martin\n",
                "Mail du 07 février 2019",
                "email",
                UncertainEmailValue,
                false,
            ),
            (
                "Pièce n° 12 : mail nom [arobase] dossier.invalid\n",
                "mail nom [arobase] dossier.invalid",
                "email",
                UncertainEmailValue,
                false,
            ),
            (
                "Pièce n° 12 : personne@dossier.invalid\n",
                "personne@dossier.invalid",
                "email",
                EmailAddress,
                false,
            ),
            (
                "Date de naissance : 07 février 2019\n",
                "07 février 2019",
                "date_of_birth",
                BirthDate,
                false,
            ),
            (
                "Date du courrier : 07 février 2019\n",
                "07 février 2019",
                "date_of_birth",
                DocumentaryDate,
                true,
            ),
            (
                "Date du jugement : 07 février 2019\n",
                "07 février 2019",
                "date_of_birth",
                ProceduralDate,
                true,
            ),
            (
                "Âge de l’enfant : 14 ans\n",
                "14 ans",
                "date_of_birth",
                Age,
                false,
            ),
            (
                "Durée de la mesure : 3 mois\n",
                "3 mois",
                "date_of_birth",
                Duration,
                false,
            ),
            (
                "Contexte : 3 mois\n",
                "3 mois",
                "date_of_birth",
                UncertainTemporalValue,
                false,
            ),
            (
                "Second prénom : Émilie\n",
                "Émilie",
                "middle_name",
                DocumentedMiddleGivenName,
                false,
            ),
            (
                "Son père a transmis le courrier.\n",
                "père",
                "middle_name",
                GenericNominalRole,
                true,
            ),
        ];
        for (text, value, label, meaning, preserved) in cases {
            let mut observed = entity(text, value, label);
            observed.source = "fallback".to_owned();
            let raw = interval(&observed);
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![observed],
                    })),
                )
                .unwrap();
            assert_eq!(
                report.nemo_product_observations()[0].semantic_meaning(text),
                Some(meaning),
                "{text}"
            );
            if meaning == DocumentedMiddleGivenName {
                assert_eq!(report.identifier_reviews()[0].category(), Category::Person);
            }
            let plan = session
                .prepare_review(text.as_bytes(), &mut report)
                .unwrap();
            let original = report.clone();
            report
                .resolve_export_review(
                    text.as_bytes(),
                    &plan,
                    &vec![ReviewDecision::Automatic; plan.pending.len()],
                    &original,
                )
                .unwrap();
            let output = session.rewrite(text.as_bytes(), report).unwrap();
            assert_eq!(
                output
                    .replacement_spans()
                    .iter()
                    .any(|replacement| contains(replacement.source, raw)),
                !preserved,
                "{text}"
            );
            let rendered = std::str::from_utf8(&output.bytes).unwrap();
            assert_eq!(
                output.restore(rendered).plain_text.as_bytes(),
                text.as_bytes()
            );
        }
    }

    #[test]
    fn c11_exact_delivery_and_capacity_proofs_keep_true_contacts_and_names() {
        use NemoObservationMeaning::*;

        let cases = [
            (
                "Canal de transmission : courrier recommandé\r\n",
                "courrier recommandé",
                "email",
                Some(ExplicitDeliveryChannel),
            ),
            (
                "Mode de notification : mail\r\n",
                "mail",
                "email",
                Some(ExplicitDeliveryChannel),
            ),
            (
                "Canal de correspondance : SMS\r\n",
                "SMS",
                "email",
                Some(ExplicitDeliveryChannel),
            ),
            (
                "En leur qualité de mandataire, les personnes signent.",
                "En leur qualité de mandataire",
                "person_name",
                Some(ExplicitCapacityPhrase),
            ),
            (
                "Elle signe en sa qualité de greffière.",
                "en sa qualité de greffière",
                "person_name",
                Some(ExplicitCapacityPhrase),
            ),
            (
                "Canal de transmission : autre valeur\r\n",
                "autre valeur",
                "email",
                None,
            ),
            (
                "Contact : courrier recommandé\r\n",
                "courrier recommandé",
                "email",
                None,
            ),
            (
                "Canal de transmission : mail de Tess Morval\r\n",
                "mail de Tess Morval",
                "email",
                None,
            ),
            (
                "Canal de transmission : mail, Tess Morval\r\n",
                "mail",
                "email",
                None,
            ),
            (
                "Canal de correspondance : tess@example.invalid\r\n",
                "tess@example.invalid",
                "email",
                None,
            ),
            (
                "Elle signe en sa qualité de greffière Tess Morval.",
                "en sa qualité de greffière",
                "person_name",
                None,
            ),
            (
                "Elle signe en sa qualité de greffière Tess Morval.",
                "en sa qualité de greffière Tess Morval",
                "person_name",
                None,
            ),
            (
                "Elle signe en sa qualité de mère de Tess Morval.",
                "en sa qualité de mère de Tess Morval",
                "person_name",
                None,
            ),
            (
                "Elle signe en sa qualité de mandataire.",
                "en sa qualité de mandataire",
                "employee_id",
                None,
            ),
        ];
        let mut baseline_count = 0;
        let mut active_count = 0;
        const EMAIL: &str = "preuve@example.invalid";
        const IBAN: &str = "FR76 3000 6000 0112 3456 7890 189";
        for (text, value, label, expected) in cases {
            let text = format!("{text}\r\nContact : {EMAIL}.\r\nIBAN : {IBAN}");
            let source = text.as_bytes();
            let mut observed = entity(&text, value, label);
            observed.source = "fallback".to_owned();
            let span = interval(&observed);
            let proof = semantic_meaning(&text, span, label)
                .filter(|m| matches!(m, ExplicitCapacityPhrase | ExplicitDeliveryChannel));
            assert_eq!(proof, expected, "{text}");
            for authenticated in [false, true] {
                let mut session = TxtSession::with_seed([42; 32]);
                let raw_engine = Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![observed.clone()],
                }));
                let mut report = session
                    .detect(
                        source,
                        &mut C11Replay(
                            raw_engine,
                            if authenticated {
                                NominalEvidence::from_source(&text, []).unwrap()
                            } else {
                                NominalEvidence::default()
                            },
                        ),
                    )
                    .unwrap();
                let plan = session.prepare_review(source, &mut report).unwrap();
                let original = report.clone();
                let preserved = authenticated && expected.is_some();
                let local_pending = plan
                    .pending
                    .iter()
                    .filter(|row| intersects(row.span, span))
                    .count();
                if authenticated {
                    active_count += local_pending;
                } else {
                    baseline_count += local_pending;
                }
                report
                    .resolve_export_review(
                        source,
                        &plan,
                        &vec![ReviewDecision::Automatic; plan.pending.len()],
                        &original,
                    )
                    .unwrap();
                let output = session.rewrite(source, report).unwrap();
                let rendered = std::str::from_utf8(&output.bytes).unwrap();
                assert_eq!(
                    output
                        .replacement_spans()
                        .iter()
                        .any(|row| contains(row.source, span)),
                    !preserved,
                    "{text}"
                );
                assert!(!rendered.contains(EMAIL));
                assert!(!rendered.contains(IBAN));
                assert_eq!(output.restore(rendered).plain_text.as_bytes(), source);
            }
        }
        assert_eq!(baseline_count - active_count, 5);
    }

    #[test]
    fn nominal_semantic_proofs_refuse_stale_or_non_utf8_boundaries() {
        for span in [ByteSpan { start: 5, end: 9 }, ByteSpan { start: 1, end: 2 }] {
            let text = "Élu.";
            assert_eq!(semantic_meaning(text, span, "person_name"), None);
            assert_eq!(semantic_meaning(text, span, "organization_name"), None);
        }
    }

    #[test]
    fn s2_c11_linguistic_proofs_require_exact_context_and_keep_export_reversible() {
        use NemoObservationMeaning::*;
        let cases = [
            (
                "Madame,\r\nJe vous écris au sujet du courrier.",
                "Madame",
                "person_name",
                Some(DocumentSalutation),
            ),
            (
                "Monsieur,\nVeuillez consulter le dossier.",
                "Monsieur",
                "person_name",
                Some(DocumentSalutation),
            ),
            (
                "Nom : Madame,\nJe vous écris.",
                "Madame",
                "person_name",
                None,
            ),
            (
                "Madame Favier,\nJe vous écris.",
                "Madame Favier",
                "person_name",
                None,
            ),
            (
                "Je confirme qu’elle est partie.",
                "elle",
                "person_name",
                Some(SubordinatePronoun),
            ),
            (
                "Je confirme qu'iels sont partis.",
                "iels",
                "person_name",
                None,
            ),
            (
                "Je confirme qu’Elle est partie.",
                "Elle",
                "person_name",
                None,
            ),
            (
                "Je confirme qu’elle est partie.",
                "elle",
                "employee_id",
                None,
            ),
            (
                "La personne intervient en qualité de père de la partie défenderesse.",
                "en qualité de père",
                "person_name",
                Some(ContextualRoleFragment),
            ),
            (
                "La personne intervient en qualité de père de Lucie Martin.",
                "en qualité de père de Lucie Martin",
                "person_name",
                None,
            ),
            (
                "Profession : Médecin\r\n",
                "Médecin",
                "organization_name",
                Some(DocumentedProfessionalRole),
            ),
            (
                "Fonction : Greffière\r\n",
                "Greffière",
                "company_name",
                Some(DocumentedProfessionalRole),
            ),
            (
                "Profession : Médecin Lucie Martin\r\n",
                "Médecin Lucie Martin",
                "organization_name",
                None,
            ),
            (
                "Entreprise : Médecin\r\n",
                "Médecin",
                "organization_name",
                None,
            ),
            (
                "Date du prononcé du jugement : 07 février 2019\r\n",
                "07 février 2019",
                "date_of_birth",
                Some(JudgmentPronouncementDate),
            ),
            (
                "Date de l’audience : 07 février 2019\r\n",
                "07 février 2019",
                "email",
                Some(MisclassifiedDocumentaryDate),
            ),
            (
                "Date de naissance : 07 février 2019\r\n",
                "07 février 2019",
                "email",
                Some(UncertainEmailValue),
            ),
            (
                "Date de l’audience : Lucie Martin, 07 février 2019\r\n",
                "Lucie Martin, 07 février 2019",
                "email",
                Some(UncertainEmailValue),
            ),
            (
                "Date de naissance : 07 février 2019\r\n",
                "07 février 2019",
                "date_of_birth",
                Some(BirthDate),
            ),
            (
                "Référence : courriel de Lucie Martin\r\n",
                "courriel de Lucie Martin",
                "email",
                Some(UncertainEmailValue),
            ),
        ];
        // The labels below are the synthetic evaluator only. The detector
        // receives the same raw observations in every arm.
        let mechanisms = [
            (DocumentSalutation, 2usize),
            (SubordinatePronoun, 1),
            (ContextualRoleFragment, 1),
            (DocumentedProfessionalRole, 2),
            (JudgmentPronouncementDate, 1),
            (MisclassifiedDocumentaryDate, 1),
        ];
        let mut totals = std::collections::BTreeMap::new();
        const EMAIL: &str = "preuve@example.invalid";
        const IBAN: &str = "FR76 3000 6000 0112 3456 7890 189";
        for (text, value, label, meaning) in cases {
            let text = format!("{text}\r\nContact : {EMAIL}.\r\nIBAN : {IBAN}");

            let bytes = text.as_bytes();
            let mut observed = entity(&text, value, label);
            observed.source = "fallback".to_owned();
            let raw = interval(&observed);
            let preserve = mechanisms.iter().any(|(proof, _)| Some(*proof) == meaning);
            for (arm, pool_source, authenticated, ablated) in [
                ("no_pool", None, false, None),
                ("stale_pool", Some("Other source."), false, None),
                ("full", Some(text.as_str()), true, None),
            ]
            .into_iter()
            .chain(mechanisms.iter().map(|(proof, _)| {
                let name = match proof {
                    DocumentSalutation => "omit_salutation",
                    SubordinatePronoun => "omit_pronoun",
                    ContextualRoleFragment => "omit_role_fragment",
                    DocumentedProfessionalRole => "omit_profession",
                    JudgmentPronouncementDate => "omit_judgment_date",
                    MisclassifiedDocumentaryDate => "omit_documentary_date_wrong_label",
                    _ => unreachable!(),
                };
                (name, Some(text.as_str()), true, Some(*proof))
            })) {
                // The switch is only consumed during detection; restore it
                // immediately, before making any assertions.
                let _ = ABLATED_C11_PROOF.replace(ablated);
                let mut session = TxtSession::with_seed([42; 32]);
                let raw_engine = Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![observed.clone()],
                }));
                let report = session.detect(
                    bytes,
                    &mut C11Replay(
                        raw_engine,
                        pool_source
                            .and_then(|source| NominalEvidence::from_source(source, []))
                            .unwrap_or_default(),
                    ),
                );
                let _ = ABLATED_C11_PROOF.replace(None);
                let mut report = report.unwrap();
                assert_eq!(
                    report.c11_functional_nominal().is_available(),
                    authenticated
                );
                assert_eq!(
                    report.nemo_product_observations()[0].semantic_meaning(&text),
                    meaning,
                    "{text} — {value}"
                );
                let preserve =
                    preserve && authenticated && ablated.is_none_or(|old| Some(old) != meaning);
                let plan = session.prepare_review(bytes, &mut report).unwrap();
                let original = report.clone();
                let pending = plan
                    .pending
                    .iter()
                    .filter(|entry| intersects(entry.span, raw))
                    .count();
                assert_eq!(pending, usize::from(!preserve), "{arm}: {text} — {value}");
                *totals.entry(arm).or_insert(0usize) += pending;
                if !preserve {
                    assert!(matches!(
                        session.rewrite(bytes, report.clone()),
                        Err(TxtError::ReviewRequired)
                    ));
                }
                report
                    .resolve_export_review(
                        bytes,
                        &plan,
                        &vec![ReviewDecision::Automatic; plan.pending.len()],
                        &original,
                    )
                    .unwrap();
                let output = session.rewrite(bytes, report).unwrap();
                let rendered = std::str::from_utf8(&output.bytes).unwrap();
                assert_eq!(
                    output
                        .replacement_spans()
                        .iter()
                        .any(|row| intersects(row.source, raw)),
                    !preserve,
                    "{text} — {value}"
                );
                assert!(!rendered.contains(EMAIL));
                assert!(!rendered.contains(IBAN));
                assert_eq!(output.restore(rendered).plain_text.as_bytes(), bytes);
            }
        }
        assert_eq!(
            totals,
            std::collections::BTreeMap::from([
                ("no_pool", 20),
                ("stale_pool", 20),
                ("full", 12),
                ("omit_salutation", 14),
                ("omit_pronoun", 13),
                ("omit_role_fragment", 13),
                ("omit_profession", 14),
                ("omit_judgment_date", 13),
                ("omit_documentary_date_wrong_label", 13),
            ])
        );
        println!(
            "C11_FALSE_POSITIVE_ABLATION synthetic_documents={} pending_by_arm={totals:?}",
            cases.len()
        );
    }

    #[test]
    fn c11_adjacent_documentary_dates_and_media_preserve_only_proven_ranges() {
        use NemoObservationMeaning::*;
        let cases = [
            (
                "Le jugement de divorce du 07 février 2019 est définitif.",
                "07 février 2019",
                "date_of_birth",
                ProceduralDateInProse,
                false,
            ),
            (
                "Elle répond au mail du 07 février 2019.",
                "07 février 2019",
                "date_of_birth",
                CorrespondenceDateInProse,
                false,
            ),
            (
                "Je vous réponds par mail.",
                "mail",
                "email",
                CorrespondenceMediumInProse,
                false,
            ),
            (
                "Échanges de sms entre les parties.",
                "sms",
                "email",
                CorrespondenceMediumInProse,
                false,
            ),
            (
                "Courrier RAR à la partie adverse.",
                "RAR",
                "email",
                CorrespondenceMediumInProse,
                false,
            ),
            (
                "Mme Exemple est née le 07 février 2019.",
                "07 février 2019",
                "date_of_birth",
                BirthDateInProse,
                true,
            ),
            (
                "Le jugement précise sa naissance le 07 février 2019.",
                "07 février 2019",
                "date_of_birth",
                UncertainTemporalValue,
                true,
            ),
            (
                "On le contacte par mail@example.invalid.",
                "mail@example.invalid",
                "email",
                EmailAddress,
                true,
            ),
            (
                "Référence du jugement : 07 février 2019 et Mme Exemple.",
                "07 février 2019 et Mme Exemple",
                "date_of_birth",
                UncertainTemporalValue,
                true,
            ),
        ];
        for (text, value, label, meaning, covered) in cases {
            let text = format!("{text}\r\nContact : preuve@example.invalid.");
            let bytes = text.as_bytes();
            let mut observed = entity(&text, value, label);
            observed.source = "fallback".to_owned();
            let raw = interval(&observed);
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    bytes,
                    &mut C11Replay(
                        Replay(Some(NemoOutput {
                            profile: NemoProfile::ExperimentalS2,
                            llm_enabled: false,
                            evidence: Default::default(),
                            entities: vec![observed],
                        })),
                        NominalEvidence::from_source(&text, []).unwrap(),
                    ),
                )
                .unwrap();
            assert_eq!(
                report.nemo_product_observations()[0].semantic_meaning(&text),
                Some(meaning)
            );
            let plan = session.prepare_review(bytes, &mut report).unwrap();
            if matches!(
                meaning,
                BirthDateInProse
                    | ProceduralDateInProse
                    | CorrespondenceDateInProse
                    | CorrespondenceMediumInProse
            ) {
                assert!(
                    plan.pending.iter().all(|row| !intersects(row.span, raw)),
                    "{text} — {value}: {:?}",
                    report.nemo_product_observations()[0].disposition
                );
            }
            let original = report.clone();
            report
                .resolve_export_review(
                    bytes,
                    &plan,
                    &vec![ReviewDecision::Automatic; plan.pending.len()],
                    &original,
                )
                .unwrap();
            let output = session.rewrite(bytes, report).unwrap();
            assert_eq!(
                output
                    .replacement_spans()
                    .iter()
                    .any(|row| intersects(row.source, raw)),
                covered
            );
            let rendered = std::str::from_utf8(&output.bytes).unwrap();
            assert!(!rendered.contains("preuve@example.invalid"));
            assert_eq!(output.restore(rendered).plain_text.as_bytes(), bytes);
        }
    }

    #[test]
    fn s2_preserves_only_exact_documentary_fields_and_generic_middle_name_roles() {
        for (text, value, label, expected) in [
            (
                "Mode de transmission : RAR\r\n",
                "RAR",
                "email",
                Some(NemoDisposition::PreservedDocumentaryField),
            ),
            (
                "Date du jugement : 07 février 2019\r\n",
                "07 février 2019",
                "date_of_birth",
                Some(NemoDisposition::PreservedDocumentaryField),
            ),
            (
                "Le père a été entendu.\n",
                "père",
                "middle_name",
                Some(NemoDisposition::PreservedGenericNominalRole),
            ),
            (
                "Son second prénom est Renée.\n",
                "Renée",
                "middle_name",
                None,
            ),
            (
                "Mode de transmission : zoe [arobase] courrier [point] invalid\n",
                "zoe [arobase] courrier [point] invalid",
                "email",
                None,
            ),
            (
                "Mode de transmission : mail de Zoé Martin\r\n",
                "mail",
                "email",
                None,
            ),
            (
                "Date du jugement : 07 février 2019 ; née le même jour.\n",
                "07 février 2019",
                "date_of_birth",
                None,
            ),
            (
                "Date de naissance : 07 février 2019\n",
                "07 février 2019",
                "date_of_birth",
                None,
            ),
            ("Âge : 14 ans\r\n", "14 ans", "date_of_birth", None),
            (
                "Date du jugement : 31/02/2022\n",
                "31/02/2022",
                "date_of_birth",
                None,
            ),
        ] {
            let mut observed = entity(text, value, label);
            observed.source = "fallback".to_owned();
            let raw = interval(&observed);
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![observed],
                    })),
                )
                .unwrap();
            let observed = &report.nemo_product_observations()[0];
            if let Some(disposition) = expected {
                assert_eq!(observed.disposition, disposition, "{text}");
            } else {
                assert!(
                    !matches!(
                        observed.disposition,
                        NemoDisposition::PreservedDocumentaryField
                            | NemoDisposition::PreservedGenericNominalRole
                    ),
                    "{text}"
                );
            }
            let plan = session
                .prepare_review(text.as_bytes(), &mut report)
                .unwrap();
            let known = report.clone();
            report
                .resolve_export_review(
                    text.as_bytes(),
                    &plan,
                    &vec![ReviewDecision::Automatic; plan.pending.len()],
                    &known,
                )
                .unwrap();
            let result = session.rewrite(text.as_bytes(), report).unwrap();
            let output = std::str::from_utf8(&result.bytes).unwrap();
            if expected.is_some() {
                assert!(
                    result
                        .replacement_spans()
                        .iter()
                        .all(|r| !intersects(r.source, raw)),
                    "{text}"
                );
                assert!(output.contains(value), "{text}");
            } else {
                assert!(
                    result
                        .replacement_spans()
                        .iter()
                        .any(|r| contains(r.source, raw)),
                    "{text}"
                );
            }
            assert_eq!(
                result.restore(output).plain_text.as_bytes(),
                text.as_bytes()
            );
        }
    }

    #[test]
    fn s2_non_email_shape_is_not_exported_as_an_email_and_stays_protected() {
        for surface in [
            "RAR",
            "sms",
            "17/06/2026",
            "zoe [arobase] courrier [point] invalid",
            "zoe@courrier",
        ] {
            let input = format!("Mention : {surface} ; fin.\r\n");
            let mut observed = entity(&input, surface, "email");
            observed.source = "fallback".to_owned();
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    input.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![observed],
                    })),
                )
                .unwrap();
            let plan = session
                .prepare_review(input.as_bytes(), &mut report)
                .unwrap();
            assert_eq!(plan.pending.len(), 1, "{surface}");
            assert_eq!(
                report.identifier_reviews()[0].category(),
                Category::SensitiveData,
                "{surface}"
            );
            assert_eq!(
                report.nemo_product_observations()[0].mapped_category,
                Some(Category::Email)
            );
            assert_eq!(
                report.nemo_product_observations()[0].disposition,
                NemoDisposition::NeutralGeneratorReview
            );
            let known = report.clone();
            assert!(report.clone().resolve_export_review(
                input.as_bytes(), &plan, &[ReviewDecision::Keep], &known,
            ).is_err());
            report
                .resolve_export_review(
                    input.as_bytes(),
                    &plan,
                    &[ReviewDecision::Automatic],
                    &known,
                )
                .unwrap();
            let result = session.rewrite(input.as_bytes(), report).unwrap();
            let output = std::str::from_utf8(&result.bytes).unwrap();
            assert!(!output.contains(surface), "{surface}");
            assert!(!output.contains('@'), "typed pseudonym for {surface}");
            assert_eq!(
                result.restore(output).plain_text.as_bytes(),
                input.as_bytes()
            );
        }
    }

    #[test]
    fn digitless_neural_phone_stays_protected_and_rewrites_reversibly() {
        let input = "Mention : Formule confidentielle.\r\n";
        let mut phone = entity(input, "Formule confidentielle", "phone_number");
        phone.source = "fallback".to_owned();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![phone],
                })),
            )
            .unwrap();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 1);
        let mut guarded = report.clone();
        guarded
            .resolve_export_review(
                input.as_bytes(),
                &plan,
                &[ReviewDecision::Automatic],
                &report,
            )
            .unwrap();
        let prepared = session.rewrite(input.as_bytes(), guarded).unwrap();
        assert_eq!(prepared.substitution_count, 1);
        let output = std::str::from_utf8(&prepared.bytes).unwrap();
        assert!(!output.contains("Formule confidentielle"));
        assert_eq!(
            session.restore(output).plain_text.as_bytes(),
            input.as_bytes()
        );

        assert_eq!(
            report.identifier_reviews()[0].category(),
            Category::SensitiveData
        );
        assert_eq!(
            report.nemo_product_observations()[0].mapped_category,
            Some(Category::PhoneNumber)
        );
        assert_eq!(
            report.nemo_product_observations()[0].disposition,
            NemoDisposition::NeutralGeneratorReview
        );
        assert!(matches!(
            report.clone().resolve_export_review(
                input.as_bytes(),
                &plan,
                &[ReviewDecision::Keep],
                &report,
            ),
            Err(TxtError::UnmaskedCritical)
        ));
    }

    #[test]
    fn evidence_is_local_and_does_not_change_review_or_rewrite_after_resume() {
        use crate::inference::nemo_evidence::NemoEvidence;
        use crate::txt::ReviewBasis;
        let text = "\u{feff}Élodie signe à Lyon. Contact : test@example.invalid.\r\n";
        let entity = entity(text.trim_start_matches('\u{feff}'), "Lyon", "city");
        let evidence: NemoEvidence = serde_json::from_value(serde_json::json!({
            "availability": "complete",
            "observations": [{
                "reference": {"detection_result_id":"r1","observation_id":"o1"},
                "start": entity.start, "end":entity.end, "proposed_label":"city",
                "effective_label":"city", "native_score":0.82,"source":"initial_detector",
                "source_instance":"gliner-pii-detector","route":"llm_validation","admission":"accepted",
                "reason":"validator_keep","arbitration":"published"
            }]
        })).unwrap();
        let historic = TxtSession::with_seed([42; 32]);
        let make = |evidence| {
            historic
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::LegalFr,
                        llm_enabled: true,
                        evidence,
                        entities: vec![entity.clone()],
                    })),
                )
                .unwrap()
        };
        let with = make(evidence.clone());
        let without = make(NemoEvidence::Unavailable);
        assert_eq!(
            serde_json::to_vec(&with).unwrap(),
            serde_json::to_vec(&without).unwrap()
        );
        let snapshot = ReviewBasis::capture(&with).unwrap();
        let old_snapshot = ReviewBasis::capture(&without).unwrap();
        let snapshot_json = serde_json::to_string(&snapshot).unwrap();
        assert!(!snapshot_json.contains("Lyon") && !snapshot_json.contains("Élodie"));
        let restored: ReviewBasis = serde_json::from_str(&snapshot_json).unwrap();
        let old_json = serde_json::to_string(&old_snapshot).unwrap();
        assert!(!old_json.contains("nemo_native_evidence"));
        let restored_old: ReviewBasis = serde_json::from_str(&old_json).unwrap();
        let mut a = TxtSession::from_snapshot(historic.snapshot()).unwrap();
        let mut b = TxtSession::from_snapshot(historic.snapshot()).unwrap();
        let with = restored.restore(text.as_bytes(), &historic, &a).unwrap();
        let without = restored_old
            .restore(text.as_bytes(), &historic, &b)
            .unwrap();
        assert!(with.nemo_native_evidence() == &evidence);
        assert!(without.nemo_native_evidence().is_unavailable());
        assert_eq!(
            serde_json::to_vec(&with).unwrap(),
            serde_json::to_vec(&without).unwrap()
        );
        let a_bytes = a.rewrite(text.as_bytes(), with).unwrap().bytes;
        let b_bytes = b.rewrite(text.as_bytes(), without).unwrap().bytes;
        assert_eq!(a_bytes, b_bytes);
        let pseudonymized = std::str::from_utf8(&a_bytes).unwrap();
        assert!(!pseudonymized.contains("test@example.invalid"));
        assert_eq!(
            a.restore(pseudonymized).plain_text.as_bytes(),
            text.as_bytes()
        );
        assert!(
            snapshot
                .without_large_nemo_evidence(true)
                .unwrap()
                .restore(text.as_bytes(), &historic, &a)
                .unwrap()
                .nemo_native_evidence()
                .observations()
                .is_none()
        );
        assert_eq!(
            serde_json::to_string(&snapshot.without_large_nemo_evidence(false).unwrap()).unwrap(),
            old_json
        );
    }

    #[test]
    fn no_llm_requires_explicit_review_for_fallback_without_discarding_critical_rules() {
        let text = "Courriel : test@example.invalid. Rendez-vous à Toulouse.";
        let start = text.find("Toulouse").unwrap();
        let candidate = NemoEntity {
            start,
            end: start + "Toulouse".len(),
            label: "city".to_owned(),
            source: "fallback".to_owned(),
            score: Some(0.9),
        };
        let mut session = TxtSession::with_seed([42; 32]);
        let report = session
            .detect(
                text.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    evidence: Default::default(),
                    profile: NemoProfile::LegalFr,
                    llm_enabled: false,
                    entities: vec![candidate],
                })),
            )
            .unwrap();
        assert_eq!(report.nemo_llm_enabled(), Some(false));
        assert!(matches!(
            session.rewrite(text.as_bytes(), report.clone()),
            Err(TxtError::ReviewRequired)
        ));
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_eq!(
            report.identifier_reviews()[0].category(),
            Category::Location
        );
        assert!(
            report
                .entities
                .iter()
                .any(|item| item.category() == Category::Email)
        );
    }

    #[test]
    fn exact_spans_profiles_critical_and_round_trip() {
        let input =
            "État civil : Zoé Brune | 12 rue du Lys | à Laval | 6,40 € | preuve@example.test\r\n";
        let entities = vec![
            entity(input, "Zoé", "first_name"),
            entity(input, "Brune", "last_name"),
            entity(input, "12 rue du Lys", "street_address"),
            entity(input, "Laval", "city"),
            entity(input, "6,40 €", "monetary_amount"),
            entity(input, "preuve@example.test", "email"),
        ];
        for profile in [
            NemoProfile::LegalFr,
            NemoProfile::ExperimentalS2,
            NemoProfile::Reference,
        ] {
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    input.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        evidence: Default::default(),
                        profile,
                        llm_enabled: profile != NemoProfile::ExperimentalS2,
                        entities: entities.clone(),
                    })),
                )
                .unwrap();
            assert_eq!(report.nemo_profile(), Some(profile));
            let audit = report.nemo_product_observations();
            assert_eq!(audit.len(), 6);
            assert_eq!(audit[0].raw.start, input.find("Zoé").unwrap());
            assert_eq!(audit[0].disposition, NemoDisposition::ReviewRequired);
            assert_eq!(audit[1].disposition, NemoDisposition::ReviewRequired);
            assert_eq!(audit[2].mapped_category, Some(Category::Address));
            assert_eq!(audit[3].mapped_category, Some(Category::Location));
            assert_eq!(
                audit[5].disposition,
                NemoDisposition::CoveredByIndependentRule
            );
            assert_eq!(report.identifier_reviews().len(), 2);
            assert!(matches!(
                session.rewrite(input.as_bytes(), report.clone()),
                Err(TxtError::ReviewRequired)
            ));
            let known = report.clone();
            let plan = session
                .prepare_review(input.as_bytes(), &mut report)
                .unwrap();
            report
                .resolve_export_review(
                    input.as_bytes(),
                    &plan,
                    &[ReviewDecision::Mask, ReviewDecision::Mask],
                    &known,
                )
                .unwrap();
            let output = session.rewrite(input.as_bytes(), report).unwrap();
            let written = std::str::from_utf8(&output.bytes).unwrap();
            for value in [
                "Zoé",
                "Brune",
                "12 rue du Lys",
                "Laval",
                "preuve@example.test",
            ] {
                assert!(!written.contains(value));
            }
            assert_eq!(
                written.contains("6,40 €"),
                profile != NemoProfile::Reference
            );
            assert_eq!(
                output.restore(written).plain_text.as_bytes(),
                input.as_bytes()
            );
        }
    }

    #[test]
    fn s2_monetary_policy_preserves_amounts_and_independent_identifiers() {
        let input = concat!(
            "IBAN : FR14 2004 1010 0505 0001 3M02 606\r\n",
            "SIREN : 000 000 000\r\n",
            "SIRET : 000 000 000 00000\r\n",
            "NIR : 2 90 01 75 000 100 74\r\n",
            "Matricule : EMP-0042\r\n",
            "Date de naissance : 29 février 2000\r\n",
            "Courriel : contact@example.invalid\r\n",
            "Salaire : 1\u{202f}234,56 EUR ; indemnité : 75,40 € ; total : CHF 500\r\n",
            "Audience : 31/12/2030\r\n"
        );
        let independent = [
            ("FR14 2004 1010 0505 0001 3M02 606", Category::Iban),
            ("000 000 000\r\n", Category::Siren),
            ("000 000 000 00000", Category::Siret),
            ("2 90 01 75 000 100 74", Category::Nir),
            ("EMP-0042", Category::EmployeeId),
            ("29 février 2000", Category::Date),
            ("contact@example.invalid", Category::Email),
        ];
        let amounts = ["1\u{202f}234,56 EUR", "75,40 €", "CHF 500"];
        let mut baseline = None;
        for mislabel in [false, true] {
            let mut entities = Vec::new();
            if mislabel {
                // A wrong monetary label is not a waiver of an independent rule.
                for (value, _) in independent {
                    entities.push(entity(input, value.trim_end(), "monetary_amount"));
                }
            }
            entities.extend(amounts.into_iter().map(|value| {
                let mut e = entity(input, value, "monetary_amount");
                e.source = "fallback".to_owned();
                e
            }));
            entities.push(entity(input, "31/12/2030", "date"));
            entities.sort_by_key(|e| e.start);
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    input.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities,
                    })),
                )
                .unwrap();
            let known = report.clone();
            let contract = (
                serde_json::to_value(&known.entities).unwrap(),
                serde_json::to_value(known.identifier_reviews()).unwrap(),
                known.export_guard.clone(),
                known.guard_context_conflicts.clone(),
            );
            if let Some(first) = &baseline {
                assert_eq!(
                    &contract, first,
                    "A false monetary label changed the protection plan"
                );
            } else {
                baseline = Some(contract);
            }
            for (value, category) in independent {
                let value = value.trim_end();
                let start = input.find(value).unwrap();
                // Exact category/range remains independently protected.
                // For the SIREN, assert the exact shorter value, not the SIRET prefix.
                assert!(
                    known
                        .entities
                        .iter()
                        .chain(known.identifier_reviews())
                        .any(|d| d.span().start == start
                            && d.span().end == start + value.len()
                            && d.category() == category),
                    "{category:?} {value}"
                );
            }
            for value in amounts {
                let start = input.find(value).unwrap();
                assert!(
                    !known
                        .entities
                        .iter()
                        .chain(known.identifier_reviews())
                        .any(|d| intersects(
                            d.span(),
                            ByteSpan {
                                start,
                                end: start + value.len()
                            }
                        ))
                );
            }
            let plan = session
                .prepare_review(input.as_bytes(), &mut report)
                .unwrap();
            let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
            report
                .resolve_export_review(input.as_bytes(), &plan, &decisions, &known)
                .unwrap();
            let output = session.rewrite(input.as_bytes(), report).unwrap();
            let written = std::str::from_utf8(&output.bytes).unwrap();
            for (value, _) in independent {
                assert!(!written.contains(value.trim_end()), "{value}");
            }
            for value in amounts.into_iter().chain(["31/12/2030"]) {
                assert!(written.contains(value), "{value}");
            }
            assert_eq!(
                output.restore(written).plain_text.as_bytes(),
                input.as_bytes()
            );
        }
    }

    #[test]
    fn s2_monetary_policy_does_not_release_mixed_protected_span() {
        let input = "Paiement : contact@example.invalid ; 80,20 €.";
        let value = "contact@example.invalid";
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    evidence: Default::default(),
                    llm_enabled: false,
                    entities: vec![entity(
                        input,
                        "contact@example.invalid ; 80,20 €",
                        "monetary_amount",
                    )],
                })),
            )
            .unwrap();
        let known = report.clone();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        report
            .resolve_export_review(
                input.as_bytes(),
                &plan,
                &vec![ReviewDecision::Automatic; plan.pending.len()],
                &known,
            )
            .unwrap();
        let output = session.rewrite(input.as_bytes(), report).unwrap();
        let written = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!written.contains(value));
        assert!(written.contains("80,20 €"));
        assert_eq!(
            output.restore(written).plain_text.as_bytes(),
            input.as_bytes()
        );
    }

    #[test]
    fn s2_monetary_policy_mixed_name_preserves_existing_protection_or_fails_closed() {
        let input = "Mme Alba Fictive 80,20 €.";
        let mut session = TxtSession::with_seed([42; 32]);
        let result = session.detect(
            input.as_bytes(),
            &mut Replay(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                evidence: Default::default(),
                llm_enabled: false,
                entities: vec![entity(input, "Alba Fictive 80,20 €", "person_name")],
            })),
        );
        // A mixed observation is not an amount-only observation. Existing guard
        // is allowed to reject an unsafe boundary instead of partly releasing it.
        match result {
            Err(TxtError::Inference(InferenceError::IncompleteAnalysis)) => {}
            Ok(report) => {
                let start = input.find("Alba Fictive").unwrap();
                assert!(
                    report
                        .entities
                        .iter()
                        .chain(report.identifier_reviews())
                        .any(|d| d.span().start <= start
                            && d.span().end >= start + "Alba Fictive".len())
                );
                // Still use existing approval; no decision is injected here.
                if !report.identifier_reviews().is_empty() {
                    assert!(matches!(
                        session.rewrite(input.as_bytes(), report),
                        Err(TxtError::ReviewRequired)
                    ));
                }
            }
            Err(e) => panic!("unexpected failure: {e:?}"),
        }
    }

    #[test]
    fn s2_monetary_policy_does_not_exclude_other_native_sensitive_types() {
        let input = "Santé : interdiction de port de charge ; date privée : printemps 1982 ; compte : ACCT-0037X ; somme 800,00 €.";
        let candidates = [
            ("interdiction de port de charge", "medical_condition"),
            ("printemps 1982", "date_of_birth"),
            ("ACCT-0037X", "sensitive_account_id"),
        ];
        let entities = candidates
            .into_iter()
            .chain([("800,00 €", "monetary_amount")])
            .map(|(value, label)| {
                let mut e = entity(input, value, label);
                e.source = "fallback".to_owned();
                e
            })
            .collect();
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities,
                })),
            )
            .unwrap();
        let known = report.clone();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 3);
        assert!(
            known
                .identifier_reviews()
                .iter()
                .all(|d| d.category() == Category::SensitiveData)
        );
        assert!(matches!(
            session.rewrite(input.as_bytes(), known.clone()),
            Err(TxtError::ReviewRequired)
        ));
        report
            .resolve_export_review(
                input.as_bytes(),
                &plan,
                &[ReviewDecision::Substitute; 3],
                &known,
            )
            .unwrap();
        let output = session.rewrite(input.as_bytes(), report).unwrap();
        let written = std::str::from_utf8(&output.bytes).unwrap();
        for (value, _) in candidates {
            assert!(!written.contains(value));
        }
        assert!(written.contains("800,00 €"));
        assert_eq!(
            output.restore(written).plain_text.as_bytes(),
            input.as_bytes()
        );
    }

    #[test]
    fn s2_monetary_policy_unseparated_iban_and_amount_must_not_export_clear_iban() {
        let iban = "FR76 3000 6000 0112 3456 7890 189";
        for (separator, amount) in [
            (" ", "100 EUR"),
            (" ", "100€"),
            (" ", "1 234,56 EUR"),
            ("\u{202f}", "150,20 €"),
            ("\u{a0}", "500 euros"),
            ("\u{2003}", "200 USD"),
            ("\t", "100 EUR"),
            (" ; ", "100 EUR"),
            ("\r\n", "100 EUR"),
            (" ", "EUR 100"),
            (" ", "CHF 500"),
            (" ", "€ 100"),
            (" ", "-50,25 €"),
            (" ", "100 EUR. Suite de la procédure"),
        ] {
            let input = format!("IBAN : {iban}{separator}{amount}");
            let mut session = TxtSession::with_seed([42; 32]);
            let mut report = session
                .detect(
                    input.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![],
                    })),
                )
                .unwrap_or_else(|e| panic!("{input}: {e:?}"));
            let known = report.clone();
            assert!(
                known
                    .entities
                    .iter()
                    .any(|d| d.category() == Category::Iban
                        && d.span().slice(&input).unwrap() == iban),
                "{input}"
            );
            let plan = session
                .prepare_review(input.as_bytes(), &mut report)
                .unwrap();
            assert!(plan.pending.is_empty(), "{input}");
            report
                .resolve_export_review(input.as_bytes(), &plan, &[], &known)
                .unwrap();
            let output = session.rewrite(input.as_bytes(), report).unwrap();
            let written = std::str::from_utf8(&output.bytes).unwrap();
            assert!(!written.contains(iban), "{input}");
            assert!(written.starts_with("IBAN : "));
            assert!(
                written.ends_with(&format!("{separator}{amount}")),
                "{input}: {written}"
            );
            assert_eq!(output.substitution_count, 1, "{input}");
            assert_eq!(
                output.restore(written).plain_text.as_bytes(),
                input.as_bytes()
            );
        }
    }

    #[test]
    fn s2_iban_amount_ambiguous_continuations_fail_closed() {
        let iban = "FR76 3000 6000 0112 3456 7890 189";
        for tail in [
            "100 EUR",
            "EUR100",
            "€100",
            ",50 EUR",
            "-100 EUR",
            " 100 12 EUR",
            " 100,123 EUR",
            " 100 EURX",
            " 100",
            " 100 EUR 200",
        ] {
            let input = format!("IBAN : {iban}{tail}");
            let session = TxtSession::with_seed([42; 32]);
            let result = session.detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![],
                })),
            );
            assert!(matches!(result, Err(TxtError::UnmaskedCritical)), "{input}");
        }
        let invalid = "IBAN : FR75 3000 6000 0112 3456 7890 189 100 EUR";
        let session = TxtSession::with_seed([42; 32]);
        assert!(matches!(
            session.detect(
                invalid.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![]
                }))
            ),
            Err(TxtError::UnmaskedCritical)
        ));
    }

    #[test]
    fn s2_iban_amount_proven_split_cannot_be_removed_from_an_old_plan() {
        let input = "IBAN : FR76 3000 6000 0112 3456 7890 189 100 EUR";
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![],
                })),
            )
            .unwrap();
        report.entities.clear();
        report.export_guard.clear();
        let known = report.clone();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(
            report.resolve_export_review(input.as_bytes(), &plan, &[], &known),
            Err(TxtError::UnmaskedCritical)
        );
        assert!(matches!(
            session.rewrite(input.as_bytes(), report),
            Err(TxtError::UnmaskedCritical)
        ));
    }

    #[test]
    fn s2_iban_amount_both_filters_are_independently_addressed() {
        let iban = "FR76 3000 6000 0112 3456 7890 1 89";
        let input = format!("IBAN : {iban} 100 EUR");
        let span = ByteSpan {
            start: 7,
            end: 7 + iban.len(),
        };
        // This grouping forces the legacy monetary regex to overlap the
        // actual IBAN tail. Only the checksum-proven split releases that prefix
        // from the monetary preservation range, not from other safety rules.
        assert!(ProtectedRanges::find(&input).overlaps(span));
        let splits = super::super::rules::iban_amount_boundaries(&input)
            .unwrap()
            .splits;
        assert_eq!(splits, vec![span]);
        assert!(!ProtectedRanges::find_with_iban_splits(&input, &splits).overlaps(span));
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![],
                })),
            )
            .unwrap();
        let known = report.clone();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        report
            .resolve_export_review(input.as_bytes(), &plan, &[], &known)
            .unwrap();
        let output = session.rewrite(input.as_bytes(), report).unwrap();
        let written = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!written.contains(iban));
        assert!(written.ends_with(" 100 EUR"));
        assert_eq!(
            output.restore(written).plain_text.as_bytes(),
            input.as_bytes()
        );
    }

    #[test]
    fn s2_iban_amount_shared_currency_without_separate_number_blocks() {
        let input = "IBAN : FR76 3000 6000 0112 3456 7890 1 89 EUR";
        let span = ByteSpan {
            start: 7,
            end: input.find(" EUR").unwrap(),
        };
        assert!(ProtectedRanges::find(input).overlaps(span));
        let session = TxtSession::with_seed([42; 32]);
        assert!(matches!(
            session.detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![]
                }))
            ),
            Err(TxtError::UnmaskedCritical)
        ));
    }

    #[test]
    fn malformed_iban_cannot_disappear_from_an_old_plan() {
        let input = "IBAN : FR76 8419 2978 9175 8031 3145 8120";
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![],
                })),
            )
            .unwrap();
        report.identifier_reviews.clear();
        report.entities.clear();
        report.export_guard.clear();
        let known = report.clone();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(
            report.resolve_export_review(input.as_bytes(), &plan, &[], &known),
            Err(TxtError::UnmaskedCritical)
        );
        assert!(matches!(
            session.rewrite(input.as_bytes(), report),
            Err(TxtError::UnmaskedCritical)
        ));
    }

    #[test]
    fn s2_iban_amount_wrong_monetary_label_cannot_release_verified_account() {
        let input = "IBAN : FR76 3000 6000 0112 3456 7890 189 100 EUR";
        let iban = "FR76 3000 6000 0112 3456 7890 189";
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![entity(
                        input,
                        "FR76 3000 6000 0112 3456 7890 189 100 EUR",
                        "monetary_amount",
                    )],
                })),
            )
            .unwrap();
        let known = report.clone();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        assert!(plan.pending.is_empty());
        report
            .resolve_export_review(input.as_bytes(), &plan, &[], &known)
            .unwrap();
        let output = session.rewrite(input.as_bytes(), report).unwrap();
        let written = std::str::from_utf8(&output.bytes).unwrap();
        assert!(!written.contains(iban));
        assert!(written.ends_with(" 100 EUR"));
        assert_eq!(
            output.restore(written).plain_text.as_bytes(),
            input.as_bytes()
        );
    }

    #[test]
    fn s2_iban_amount_no_new_mask_on_ordinary_amounts() {
        let input = "Total : 1\u{202f}234,56 EUR ; indemnité 100 € ; GBP 225 ; référence 3000 6000 0112 3456 7890 189.";
        let mut session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                input.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    profile: NemoProfile::ExperimentalS2,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![],
                })),
            )
            .unwrap();
        assert!(report.entities.is_empty() && report.identifier_reviews().is_empty());
        let known = report.clone();
        let plan = session
            .prepare_review(input.as_bytes(), &mut report)
            .unwrap();
        report
            .resolve_export_review(input.as_bytes(), &plan, &[], &known)
            .unwrap();
        let output = session.rewrite(input.as_bytes(), report).unwrap();
        assert_eq!(output.bytes, input.as_bytes());
        assert_eq!(
            output
                .restore(std::str::from_utf8(&output.bytes).unwrap())
                .plain_text
                .as_bytes(),
            input.as_bytes()
        );
    }

    #[test]
    fn native_taxonomy_is_mapped_without_inferring_ownership() {
        let cases = [
            ("first_name", Category::Person),
            ("last_name", Category::Person),
            ("company_name", Category::Organization),
            ("organization_name", Category::Organization),
            ("city", Category::Location),
            ("address", Category::Address),
            ("street_address", Category::Address),
            ("date_of_birth", Category::SensitiveData),
            ("password", Category::SensitiveData),
            ("national_id", Category::SensitiveData),
        ];
        for (label, category) in cases {
            for profile in [NemoProfile::Reference, NemoProfile::LegalFr] {
                assert_eq!(product_category(label, profile), Some(category));
            }
        }
        let text = "Zoé puis Zoé";
        let a = entity(text, "Zoé", "first_name");
        let b = NemoEntity {
            start: text.rfind("Zoé").unwrap(),
            end: text.len(),
            ..a.clone()
        };
        let session = TxtSession::with_seed([42; 32]);
        let mut report = session
            .detect(
                text.as_bytes(),
                &mut Replay(Some(NemoOutput {
                    evidence: Default::default(),
                    llm_enabled: true,
                    profile: NemoProfile::Reference,
                    entities: vec![a, b],
                })),
            )
            .unwrap();
        let basis = super::super::ReviewBasis::capture(&report).unwrap();
        let reopened = basis.restore(text.as_bytes(), &session, &session).unwrap();
        assert_eq!(reopened.nemo_profile(), Some(NemoProfile::Reference));
        let plan = session
            .prepare_review(text.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 2);
        assert!(plan.pending.iter().all(|item| item.candidates.is_empty()));
    }

    #[test]
    fn invalid_geometry_and_partial_overlap_do_not_create_a_report() {
        let text = "Objet : Écrire à preuve@example.test.";
        let session = TxtSession::with_seed([42; 32]);
        let mut bad = entity(text, "Écrire", "person_name");
        bad.start += 1;
        let conflict = entity(text, "Objet : Écrire à preuve@example", "organization_name");
        struct ObservedReplay {
            replay: Replay,
            failure: Option<(crate::inference::NemoProductFailure, usize, usize)>,
        }
        impl InferenceEngine for ObservedReplay {
            fn infer(
                &mut self,
                input: InferenceInput<'_>,
            ) -> Result<Vec<EntitySpan>, InferenceError> {
                self.replay.infer(input)
            }
            fn final_nemo_entities(
                &mut self,
                input: &str,
            ) -> Result<Option<NemoOutput>, InferenceError> {
                self.replay.final_nemo_entities(input)
            }
            fn report_nemo_product_failure(
                &mut self,
                reason: crate::inference::NemoProductFailure,
                completed: usize,
                total: usize,
            ) {
                self.failure = Some((reason, completed, total));
            }
        }
        use crate::inference::NemoProductFailure;
        for (raw, expected) in [
            (bad, NemoProductFailure::Utf8Span),
            (
                conflict,
                NemoProductFailure::IndependentRulePreservedContent,
            ),
        ] {
            let mut observed = ObservedReplay {
                replay: Replay(Some(NemoOutput {
                    evidence: Default::default(),
                    llm_enabled: true,
                    profile: NemoProfile::LegalFr,
                    entities: vec![raw],
                })),
                failure: None,
            };
            let result = session.detect(text.as_bytes(), &mut observed);
            assert!(matches!(
                result,
                Err(TxtError::Inference(InferenceError::IncompleteAnalysis))
            ));
            assert_eq!(observed.failure, Some((expected, 0, 1)));
        }
    }

    #[test]
    fn nested_and_equal_different_categories_keep_the_original_independent_mask() {
        let text = "Contacter alpha@example.test.";
        let email = entity(text, "alpha@example.test", "email");
        for value in ["alpha", "alpha@example.test"] {
            let session = TxtSession::with_seed([42; 32]);
            let report = session
                .detect(
                    text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::LegalFr,
                        llm_enabled: false,
                        evidence: Default::default(),
                        entities: vec![entity(text, value, "person_name")],
                    })),
                )
                .unwrap();
            assert!(report.identifier_reviews().is_empty());
            assert_eq!(
                report.nemo_product_observations()[0].disposition,
                NemoDisposition::CoveredByIndependentRule
            );
            assert_eq!(report.entities.len(), 1);
            assert_eq!(report.entities[0].category(), Category::Email);
            assert_eq!(
                report.entities[0].span(),
                ByteSpan {
                    start: email.start,
                    end: email.end
                }
            );
        }
    }

    fn seeded_rule(text: &str, value: &str, category: Category) -> Detection {
        Detection {
            span: interval(&entity(text, value, "rule")),
            category,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        }
    }

    fn seed_report(
        text: &str,
        raws: Vec<NemoEntity>,
        rules: Vec<Detection>,
    ) -> (
        DetectionReport,
        crate::inference::nemo_evidence::NemoEvidence,
    ) {
        let evidence: crate::inference::nemo_evidence::NemoEvidence = serde_json::from_value(serde_json::json!({
            "availability": "complete",
            "observations": raws.iter().enumerate().map(|(i, raw)| serde_json::json!({
                "reference": {"detection_result_id":"r1","observation_id":format!("o{}", i + 1)},
                "start": raw.start, "end":raw.end, "proposed_label":raw.label,
                "effective_label":raw.label, "native_score":raw.score,"source":"initial_detector",
                "source_instance":"gliner-pii-detector","route":"llm_validation",
                "admission":"fallback_protected","reason":"llm_disabled_review","arbitration":"published"
            })).collect::<Vec<_>>(),
        })).unwrap();
        let mut observations = ObservationRegistry::default();
        for rule in &rules {
            observations.rule(rule);
        }
        let report = integrate(
            text.as_bytes(),
            text,
            NemoOutput {
                profile: NemoProfile::LegalFr,
                llm_enabled: false,
                evidence: evidence.clone(),
                entities: raws,
            },
            rules,
            IndependentReviews {
                pending: vec![],
                malformed_ibans: &[],
                checked_c11_source: false,
                lexical_temporal: false,
                hybrid_temporal: false,
            },
            observations,
            |reason, _, _| panic!("unexpected failure: {reason:?}"),
        )
        .unwrap();
        (report, evidence)
    }

    #[test]
    fn optional_rule_overlap_projects_exact_union_across_all_geometries() {
        let text = "État civil : Alpha Bravo Charlie Delta.";
        for (neural, independent, union) in [
            ("Alpha Bravo Charlie", "Bravo", "Alpha Bravo Charlie"),
            ("Bravo", "Alpha Bravo Charlie", "Alpha Bravo Charlie"),
            ("Alpha Bravo", "Bravo Charlie", "Alpha Bravo Charlie"),
            ("Bravo Charlie", "Alpha Bravo", "Alpha Bravo Charlie"),
            ("Alpha Bravo", "Alpha Bravo", "Alpha Bravo"),
        ] {
            let raw = entity(text, neural, "date_of_birth");
            let rule = seeded_rule(text, independent, Category::Location);
            let (report, evidence) = seed_report(text, vec![raw.clone()], vec![rule]);
            let rows = report.nemo_product_observations();
            assert_eq!(rows.len(), 1);
            assert_eq!(interval(&rows[0].raw), interval(&raw));
            assert_eq!(rows[0].raw.label, raw.label);
            assert_eq!(
                rows[0].disposition,
                NemoDisposition::OptionalRuleConflict {
                    neutral_fragments: 1
                }
            );
            assert!(report.nemo_native_evidence() == &evidence);
            assert!(report.entities.is_empty());
            assert_eq!(report.observations().len(), 1);
            let review = &report.identifier_reviews()[0];
            assert_eq!(review.span, interval(&entity(text, union, "union")));
            assert_eq!(review.category, Category::SensitiveData);
            assert!(review.identity.is_none());
        }

        // Fully covered nonmandatory native mentions never used the failing path.
        let (report, _) = seed_report(
            text,
            vec![entity(text, "Bravo", "person_name")],
            vec![seeded_rule(text, "Alpha Bravo Charlie", Category::Location)],
        );
        assert_eq!(
            report.nemo_product_observations()[0].disposition,
            NemoDisposition::CoveredByIndependentRule
        );
        assert!(report.identifier_reviews().is_empty());
        assert_eq!(report.entities.len(), 1);
    }

    #[test]
    fn optional_rule_overlap_groups_shared_mentions_and_keeps_mandatory_rules() {
        let text = "Indication : Alpha Bravo Charlie Delta Écho Foxtrot ; Toulouse ; preuve@example.test.\r\n";
        let expected = "Alpha Bravo Charlie Delta Écho Foxtrot";
        let other = "Toulouse";
        let email = "preuve@example.test";
        let raws = ["Alpha Bravo", "Charlie Delta", "Écho Foxtrot"]
            .map(|term| entity(text, term, "person_name"));
        let rules = [
            seeded_rule(text, "Bravo Charlie", Category::Location),
            seeded_rule(text, "Delta Écho", Category::Organization),
            seeded_rule(text, other, Category::Location),
            seeded_rule(text, email, Category::Email),
        ];
        let (mut report, expected_evidence) = seed_report(text, raws.to_vec(), rules.to_vec());
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_eq!(
            report
                .entities
                .iter()
                .map(Detection::span)
                .collect::<Vec<_>>(),
            vec![rules[2].span, rules[3].span]
        );
        assert_eq!(report.observations().len(), rules.len());
        let obs = report.nemo_product_observations();
        for (i, row) in obs.iter().enumerate() {
            assert_eq!(interval(&row.raw), interval(&raws[i]));
            assert_eq!(
                row.disposition,
                NemoDisposition::OptionalRuleConflict {
                    neutral_fragments: usize::from(i == 0)
                }
            );
        }
        let mut session = TxtSession::with_seed([42; 32]);
        report.dictionary_digest = Some(session.dictionary_digest().unwrap());
        let basis = crate::txt::ReviewBasis::capture(&report).unwrap();
        let mut report = basis.restore(text.as_bytes(), &session, &session).unwrap();
        assert!(report.nemo_native_evidence() == &expected_evidence);
        assert!(matches!(
            session.rewrite(text.as_bytes(), report.clone()),
            Err(TxtError::ReviewRequired)
        ));
        let known = report.clone();
        let plan = session
            .prepare_review(text.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 1);
        assert!(plan.pending[0].candidates.is_empty());
        assert_eq!(
            report.clone().resolve_export_review(
                text.as_bytes(),
                &plan,
                &[ReviewDecision::Keep],
                &known
            ),
            Err(TxtError::UnmaskedCritical)
        );
        report
            .resolve_export_review(
                text.as_bytes(),
                &plan,
                &[ReviewDecision::Substitute],
                &known,
            )
            .unwrap();
        let output = session.rewrite(text.as_bytes(), report).unwrap();
        let written = std::str::from_utf8(&output.bytes).unwrap();
        assert_eq!(
            output
                .replacement_spans()
                .iter()
                .map(|r| r.source)
                .collect::<Vec<_>>(),
            [
                interval(&entity(text, expected, "union")),
                rules[2].span,
                rules[3].span
            ]
        );
        assert!(
            session
                .mappings()
                .any(|m| m.original == expected && m.category == Category::SensitiveData)
        );
        assert!(
            session
                .mappings()
                .any(|m| m.original == email && m.category == Category::Email)
        );
        assert!(
            session
                .mappings()
                .all(|m| !matches!(m.category, Category::Organization | Category::Person))
        );
        assert_eq!(
            output.restore(written).plain_text.as_bytes(),
            text.as_bytes()
        );
    }

    #[test]
    fn optional_rule_overlap_never_absorbs_a_verified_independent_mask() {
        let text = "Indication : Alice Bravo témoin@example.test Charlie Écho.";
        let email = "témoin@example.test";
        let raw = entity(
            text,
            "Bravo témoin@example.test Charlie",
            "organization_name",
        );
        let (report, _) = seed_report(
            text,
            vec![raw],
            vec![
                seeded_rule(text, "Alice Bravo", Category::Organization),
                seeded_rule(text, email, Category::Email),
                seeded_rule(text, "Charlie Écho", Category::Location),
            ],
        );
        assert_eq!(report.entities.len(), 1);
        assert_eq!(report.entities[0].category, Category::Email);
        assert_eq!(
            report.entities[0].span,
            interval(&entity(text, email, "email"))
        );
        let actual: Vec<_> = report
            .identifier_reviews()
            .iter()
            .map(Detection::span)
            .collect();
        assert_eq!(
            actual,
            ["Alice Bravo", "Charlie Écho"].map(|value| interval(&entity(text, value, "neutral")))
        );
    }

    #[test]
    fn optional_person_group_requires_proof_for_every_original_guard_match() {
        let local = "L'audience confirme Alice Bravo Charlie.";
        let (report, _) = seed_report(
            local,
            vec![entity(local, "Bravo Charlie", "organization_name")],
            vec![seeded_rule(local, "Alice Bravo", Category::Person)],
        );
        assert_eq!(
            report.identifier_reviews()[0].span,
            interval(&entity(local, "Alice Bravo Charlie", "union"))
        );
        for repeat in ["Alice Bravo", "Alice", "Bravo"] {
            let text = format!("{local} {repeat} était présent.");
            let mut observed = None;
            let result = integrate(
                text.as_bytes(),
                &text,
                NemoOutput {
                    profile: NemoProfile::LegalFr,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![entity(&text, "Bravo Charlie", "organization_name")],
                },
                vec![seeded_rule(&text, "Alice Bravo", Category::Person)],
                IndependentReviews {
                    pending: vec![],
                    malformed_ibans: &[],
                    checked_c11_source: false,
                    lexical_temporal: false,
                    hybrid_temporal: false,
                },
                ObservationRegistry::default(),
                |reason, index, total| observed = Some((reason, index, total)),
            );
            assert!(matches!(
                result,
                Err(TxtError::Inference(InferenceError::IncompleteAnalysis))
            ));
            assert_eq!(
                observed,
                Some((NemoProductFailure::IndependentRuleGuardAnchor, 0, 1))
            );
        }
        let text = format!("{local} Alice Bravo était présent.");
        let start = text.rfind("Alice Bravo").unwrap();
        let other_protection = Detection {
            span: ByteSpan {
                start,
                end: start + "Alice Bravo".len(),
            },
            ..seeded_rule(&text, "Alice Bravo", Category::SensitiveData)
        };
        let (report, _) = seed_report(
            &text,
            vec![entity(&text, "Bravo Charlie", "organization_name")],
            vec![
                seeded_rule(&text, "Alice Bravo", Category::Person),
                other_protection.clone(),
            ],
        );
        assert_eq!(report.identifier_reviews().len(), 1);
        assert!(
            report
                .entities
                .iter()
                .any(|rule| rule.span == other_protection.span && rule.category.requires_masking())
        );
    }

    #[test]
    fn optional_rule_overlap_through_session_detect_handles_successive_labeled_rules() {
        let text = concat!(
            "Établissement scolaire : École Des Fougères\r\n",
            "Établissement scolaire : Lycée Des Érables\r\n",
            "Courriel : preuve@example.test\r\n"
        );
        let mut session = TxtSession::with_seed([42; 32]);
        let mut replay = Replay(Some(NemoOutput {
            profile: NemoProfile::LegalFr,
            llm_enabled: false,
            evidence: Default::default(),
            entities: vec![
                entity(text, "Fougères", "national_id"),
                entity(text, "Érables", "date_of_birth"),
            ],
        }));
        let mut report = session.detect(text.as_bytes(), &mut replay).unwrap();
        let known = report.clone();
        let plan = session
            .prepare_review(text.as_bytes(), &mut report)
            .unwrap();
        assert_eq!(plan.pending.len(), 2);
        assert!(plan.pending.iter().all(|item| item.candidates.is_empty()));
        assert!(
            report
                .observations()
                .iter()
                .any(|e| e.category == Category::Organization)
        );
        report
            .resolve_export_review(
                text.as_bytes(),
                &plan,
                &[ReviewDecision::Substitute; 2],
                &known,
            )
            .unwrap();
        let output = session.rewrite(text.as_bytes(), report).unwrap();
        let written = std::str::from_utf8(&output.bytes).unwrap();
        for value in [
            "École Des Fougères",
            "Lycée Des Érables",
            "preuve@example.test",
        ] {
            assert!(!written.contains(value));
        }
        assert_eq!(written.matches("Établissement scolaire :").count(), 2);
        assert_eq!(
            output.restore(written).plain_text.as_bytes(),
            text.as_bytes()
        );
    }

    #[test]
    fn optional_group_cannot_absorb_profile_preserved_native_content() {
        let text = "Indication : Alpha Bravo 20 janvier.";
        let mut observed = None;
        let result = integrate(
            text.as_bytes(),
            text,
            NemoOutput {
                profile: NemoProfile::LegalFr,
                llm_enabled: false,
                evidence: Default::default(),
                entities: vec![
                    entity(text, "Alpha Bravo", "person_name"),
                    entity(text, "20 janvier", "date"),
                ],
            },
            vec![seeded_rule(text, "Bravo 20 janvier", Category::Location)],
            IndependentReviews {
                pending: vec![],
                malformed_ibans: &[],
                checked_c11_source: false,
                lexical_temporal: false,
                hybrid_temporal: false,
            },
            ObservationRegistry::default(),
            |reason, index, total| observed = Some((reason, index, total)),
        );
        assert!(matches!(
            result,
            Err(TxtError::Inference(InferenceError::IncompleteAnalysis))
        ));
        assert_eq!(
            observed,
            Some((NemoProductFailure::IndependentRulePreservedContent, 0, 2))
        );
    }

    #[test]
    fn pending_or_unsafe_rules_remain_unresolved() {
        let text = "Sujet : Plaideur associé";
        let range = |value: &str| {
            let found = entity(text, value, "person_name");
            ByteSpan {
                start: found.start,
                end: found.end,
            }
        };
        let rule = |value, category| Detection {
            span: range(value),
            category,
            confidence: Confidence(1.0),
            source: DetectionSource::Rule,
            identity: None,
        };
        let run = |value, accepted, pending, reason| {
            let mut observed = None;
            let result = integrate(
                text.as_bytes(),
                text,
                NemoOutput {
                    profile: NemoProfile::LegalFr,
                    llm_enabled: false,
                    evidence: Default::default(),
                    entities: vec![entity(text, value, "person_name")],
                },
                accepted,
                IndependentReviews {
                    pending,
                    malformed_ibans: &[],
                    checked_c11_source: false,
                    lexical_temporal: false,
                    hybrid_temporal: false,
                },
                ObservationRegistry::default(),
                |reason, index, total| observed = Some((reason, index, total)),
            );
            assert!(matches!(
                result,
                Err(TxtError::Inference(InferenceError::IncompleteAnalysis))
            ));
            assert_eq!(observed, Some((reason, 0, 1)));
        };
        run(
            "Plaideur associé",
            vec![],
            vec![rule("Plaideur", Category::Email)],
            NemoProductFailure::IndependentRuleReviewPending,
        );
        run(
            "Plaideur associé",
            vec![rule("Plaideur", Category::Location)],
            vec![rule("associé", Category::Email)],
            NemoProductFailure::IndependentRuleReviewPending,
        );
        run(
            "Plaideur associé",
            vec![rule("Plai", Category::Email)],
            vec![],
            NemoProductFailure::IndependentRuleUnsafeBoundary,
        );
    }
}

#[cfg(test)]
mod independent_overlap_qualification {
    use super::*;
    use crate::inference::{EntitySpan, InferenceEngine, InferenceInput, NemoOutput};
    use crate::txt::{ReviewDecision, TxtSession};
    use std::collections::BTreeSet;

    struct Seeded(Option<NemoOutput>);
    impl InferenceEngine for Seeded {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("no historical-engine fallback or actual inference in this witness")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    fn locate(text: &str, source: &str) -> (usize, usize) {
        assert_eq!(text.match_indices(source).count(), 1);
        let start = text.find(source).unwrap();
        (start, start + source.len())
    }

    #[test]
    fn long_seeded_overlap_keeps_independent_masks_and_requires_neutral_reviews() {
        let mut text = String::new();
        for page in 1..=23 {
            use std::fmt::Write;
            if page > 1 {
                text.push_str("\r\n\x0c\r\n");
            }
            write!(text, "Dossier synthétique — page {page:02}\r\n").unwrap();
            for _ in 0..53 {
                text.push_str(
                    "La juridiction examine les demandes contradictoires et détermine la portée des pièces.\r\n",
                );
            }
            if page == 2 {
                text.push_str("Courriel exact : strict@example.test.\r\n");
            }
            if page == 9 {
                text.push_str("Mise en cause : Éloïse ; alpha@example.test.\r\n");
            }
            if page == 15 {
                text.push_str("Témoin : bravo@example.test ; Mae\u{308}lle.\r\n");
            }
            if page == 23 {
                text.push_str("Autres contacts : Chloé ; charlie@example.test référent 01 99 00 23 45 ; Paul.\r\n");
            }
        }
        assert!((100_000..128 * 1024).contains(&text.len()));
        let automatic = [
            "strict@example.test",
            "alpha@example.test",
            "bravo@example.test",
            "charlie@example.test",
            "01 99 00 23 45",
        ];
        let projected = [
            "Éloïse ;",
            "; Mae\u{308}lle",
            "Chloé ;",
            "référent",
            "; Paul",
        ];
        let expected_automatic: BTreeSet<_> = automatic.map(|s| locate(&text, s)).into();
        let expected_projected: BTreeSet<_> = projected.iter().map(|s| locate(&text, s)).collect();
        let source_input = format!("\u{feff}{text}");
        let mut expected_substitutions = expected_automatic.clone();
        expected_substitutions.extend(expected_projected.iter().copied());

        for llm_enabled in [false, true] {
            for profile in [NemoProfile::Reference, NemoProfile::LegalFr] {
                let entities = [
                    ("strict@example.test", "email"),
                    ("Éloïse ; alpha@example", "person_name"),
                    ("@example.test ; Mae\u{308}lle", "organization_name"),
                    (
                        "Chloé ; charlie@example.test référent 01 99 00 23 45 ; Paul",
                        "person_name",
                    ),
                ];
                // Anchor the suffix overlap to its unique e-mail instead of selecting
                // the shared domain blindly. All spans are original UTF-8 geometry.
                let seeds = entities
                    .into_iter()
                    .enumerate()
                    .map(|(i, (value, label))| {
                        let (start, end) = if i == 2 {
                            let anchor = text.find("bravo@example.test ; Mae\u{308}lle").unwrap();
                            let start = anchor + "bravo".len();
                            (start, start + value.len())
                        } else {
                            locate(&text, value)
                        };
                        assert_eq!(text.get(start..end), Some(value));
                        NemoEntity {
                            start,
                            end,
                            label: label.into(),
                            source: if llm_enabled { "detector" } else { "fallback" }.into(),
                            score: Some(0.82),
                        }
                    })
                    .collect::<Vec<_>>();

                let evidence: crate::inference::nemo_evidence::NemoEvidence = serde_json::from_value(serde_json::json!({
                    "availability": "complete",
                    "observations": seeds.iter().enumerate().map(|(i, entity)| serde_json::json!({
                        "reference": {"detection_result_id":"r1","observation_id":format!("o{}", i + 1)},
                        "start": entity.start, "end":entity.end, "proposed_label":entity.label,
                        "effective_label":entity.label, "native_score":entity.score,
                        "source":"initial_detector", "source_instance":"gliner-pii-detector",
                        "route":"llm_validation",
                        "admission": if llm_enabled { "accepted" } else { "fallback_protected" },
                        "reason": if llm_enabled { "validator_keep" } else { "llm_disabled_review" },
                        "arbitration":"published"
                    })).collect::<Vec<_>>(),
                })).unwrap();
                let mut session = TxtSession::with_seed([42; 32]);
                let report = session
                    .detect(
                        source_input.as_bytes(),
                        &mut Seeded(Some(NemoOutput {
                            profile,
                            llm_enabled,
                            evidence,
                            entities: seeds.clone(),
                        })),
                    )
                    .unwrap();
                assert_eq!(report.nemo_product_observations().len(), seeds.len());
                for (raw, seed) in report.nemo_product_observations().iter().zip(&seeds) {
                    assert_eq!((raw.raw.start, raw.raw.end), (seed.start, seed.end));
                    assert_eq!(raw.raw.label, seed.label);
                }
                assert_eq!(
                    report.nemo_product_observations()[0].disposition,
                    NemoDisposition::CoveredByIndependentRule
                );
                assert_eq!(
                    report.nemo_product_observations()[1..]
                        .iter()
                        .map(|o| o.disposition)
                        .collect::<Vec<_>>(),
                    [1, 1, 3].map(|neutral_fragments| {
                        NemoDisposition::PartialIndependentCoverage { neutral_fragments }
                    })
                );
                let evidence = report.nemo_native_evidence().clone();
                assert_eq!(evidence.observations().unwrap().len(), seeds.len());
                let review_basis = crate::txt::ReviewBasis::capture(&report).unwrap();
                let roundtrip = serde_json::from_slice::<crate::txt::ReviewBasis>(
                    &serde_json::to_vec(&review_basis).unwrap(),
                )
                .unwrap();
                let mut report = roundtrip
                    .restore(source_input.as_bytes(), &session, &session)
                    .unwrap();
                assert!(&evidence == report.nemo_native_evidence());
                let neutral = report
                    .identifier_reviews()
                    .iter()
                    .map(|review| {
                        assert_eq!(review.category, Category::SensitiveData);
                        assert!(review.identity.is_none());
                        (review.span.start, review.span.end)
                    })
                    .collect::<BTreeSet<_>>();
                assert_eq!(neutral, expected_projected);
                assert!(matches!(
                    session.rewrite(source_input.as_bytes(), report.clone()),
                    Err(TxtError::ReviewRequired)
                ));
                let known = report.clone();
                let plan = session
                    .prepare_review(source_input.as_bytes(), &mut report)
                    .unwrap();
                assert_eq!(plan.pending.len(), expected_projected.len());
                assert!(plan.pending.iter().all(|item| item.candidates.is_empty()));
                let mut rejected = report.clone();
                let mut with_keep = vec![ReviewDecision::Substitute; plan.pending.len()];
                with_keep[0] = ReviewDecision::Keep;
                assert_eq!(
                    rejected.resolve_export_review(
                        source_input.as_bytes(),
                        &plan,
                        &with_keep,
                        &known
                    ),
                    Err(TxtError::UnmaskedCritical)
                );
                // Exception only for synthetic qualification: real review remains
                // mandatory and is never auto-approved by the product.
                let decisions = vec![ReviewDecision::Substitute; plan.pending.len()];
                report
                    .resolve_export_review(source_input.as_bytes(), &plan, &decisions, &known)
                    .unwrap();
                let output = session.rewrite(source_input.as_bytes(), report).unwrap();
                let source_spans: BTreeSet<_> = output
                    .replacement_spans()
                    .iter()
                    .map(|r| (r.source.start, r.source.end))
                    .collect();
                assert_eq!(source_spans, expected_substitutions);
                assert_eq!(output.substitution_count, expected_substitutions.len());
                for fixed in automatic {
                    assert!(session.mappings().any(|m| m.original == fixed
                        && matches!(m.category, Category::Email | Category::PhoneNumber)));
                }
                assert!(
                    session
                        .mappings()
                        .all(|m| !matches!(m.category, Category::Person | Category::Organization))
                );
                let written = std::str::from_utf8(&output.bytes).unwrap();
                assert_eq!(
                    output.restore(written).plain_text.as_bytes(),
                    source_input.as_bytes()
                );
            }
        }
    }
}
#[cfg(all(test, feature = "nominal-dictionary"))]
mod heading_matrix {
    use super::*;
    use crate::inference::{
        EntitySpan, InferenceEngine, InferenceInput, nominal_evidence::NominalEvidence,
    };
    use crate::txt::TxtSession;
    struct Probe {
        output: Option<NemoOutput>,
        nominal: NominalEvidence,
        reason: Option<NemoProductFailure>,
    }

    impl InferenceEngine for Probe {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            unreachable!()
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.output.take())
        }
        fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
            std::mem::take(&mut self.nominal)
        }
        fn report_nemo_product_failure(&mut self, reason: NemoProductFailure, _: usize, _: usize) {
            self.reason = Some(reason);
        }
    }

    fn detect(text: &str, span: ByteSpan, label: &str) -> Result<DetectionReport, String> {
        let raw = NemoEntity {
            start: span.start,
            end: span.end,
            label: label.to_owned(),
            source: "fallback".to_owned(),
            score: Some(0.96),
        };
        let mut engine = Probe {
            output: Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                evidence: Default::default(),
                entities: vec![raw],
            }),
            nominal: NominalEvidence::from_source(text, []).unwrap(),
            reason: None,
        };
        TxtSession::with_seed([7; 32])
            .detect_c11_hybrid(text.as_bytes(), &mut engine, &[])
            .map_err(|error| {
                engine
                    .reason
                    .map_or_else(|| error.code().to_owned(), |r| format!("{r:?}"))
            })
    }

    /// What a report masks or asks about.
    fn covered(report: &DetectionReport) -> Vec<ByteSpan> {
        let mut spans: Vec<_> = report
            .entities
            .iter()
            .chain(report.identifier_reviews())
            .map(Detection::span)
            .collect();
        spans.sort_unstable();
        spans
    }

    /// Every label over every field, its proposal exact or reaching further:
    /// no document is refused, and all that the rules mask stays masked.
    #[test]
    fn a_heading_in_a_proposal_refuses_no_document() {
        let labels: Vec<String> =
            serde_json::from_str(include_str!("../nemo_s2_labels.json")).unwrap();
        let fields = [
            ("Téléphone", "01 99 00 04 76"),
            ("E-mail", "azur@example.invalid"),
            ("Courriel", "azur@example.invalid"),
            ("IBAN", "FR76 3000 6000 0112 3456 7890 189"),
            ("SIRET", "732 829 320 00074"),
            ("Matricule", "45712"),
            ("Date de naissance", "03/03/1980"),
            ("Élève", "Milo Arborin"),
            ("Tél.", "01 99 00 04 76"),
            ("Portable", "06 39 98 12 34"),
            ("N° SECURITE SOCIALE", "1 84 12 75 123 456 74"),
            ("Adresse", "17 rue des Tilleuls"),
            ("Immatriculation", "AB-123-CD"),
        ];
        let mut cases = 0;
        for (heading, value) in fields {
            for separator in [" : ", " ", " — ", "\t", ":\n", "\n"] {
                let text = format!("Note\n{heading}{separator}{value}\nFin");
                let (start, end) = (5, text.len() - 4);
                let none = detect(&text, ByteSpan { start, end }, "court_name").unwrap();
                let ruled = covered(&none);
                for span in [
                    ByteSpan { start, end },
                    ByteSpan { start: 0, end },
                    ByteSpan {
                        start,
                        end: text.len(),
                    },
                    ByteSpan {
                        start: 0,
                        end: text.len(),
                    },
                ] {
                    for label in &labels {
                        let query = match label.as_str() {
                            "person" | "full_name" => "person_name",
                            "username" => "user_name",
                            "state_or_region" => "state",
                            "postal_code" => "postcode",
                            "routing_number" => "bank_routing_number",
                            "payment_card" => "credit_debit_card",
                            other => other,
                        };
                        let report = detect(&text, span, query).unwrap_or_else(|reason| {
                            panic!("{heading}{separator:?}{label} {span:?}: {reason}")
                        });
                        let now = covered(&report);
                        for &rule in &ruled {
                            let mut reached = rule.start;
                            for part in &now {
                                if part.start <= reached {
                                    reached = reached.max(part.end);
                                }
                            }
                            assert!(
                                reached >= rule.end,
                                "{heading}{separator:?}{label} {span:?}: {rule:?} shows"
                            );
                        }
                        cases += 1;
                    }
                }
            }
        }
        assert_eq!(cases, 13 * 6 * 4 * 54);
    }
}
