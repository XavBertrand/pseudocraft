//! Assign admitted S2 names using civil-title and name-component evidence.
//! A documentary owner has both positive anchors and a separate contradiction
//! check. Geometry and role eligibility are then evaluated per occurrence.
//! Unresolved observations retain their original protection and review span.
use super::{
    ByteSpan, Category, Detection, DetectionReport, DetectionSource, NemoDisposition,
    detection::{Form, Identity},
    identity::{
        AliasLists, name_component, person_name, person_owners, person_spelling, remove_accents,
        surname_particle,
    },
    nominal_context::{horizontal, title_before, title_prefix},
    protected::ProtectedRanges,
    pseudonyms::{Dictionary, GivenNameGender, generator_accepts},
    surface::{canonical, name_hyphen, restoration_boundary},
};
use crate::inference::nominal_evidence::{NominalEvidence, NominalRole};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
};
use unicode_normalization_alignments::char::is_combining_mark;

struct Name {
    original: ByteSpan,
    detection: Detection,
    title_start: usize,
    title: Option<GivenNameGender>,
    eligible: bool,
    outside_anchor: bool,
}

fn name(text: &str, item: &Detection) -> Option<Name> {
    let original = item.span;
    let raw = original.slice(text).ok()?;
    let mut detection = item.clone();
    if let Some(prefix) = title_prefix(raw).filter(|title| !title.wrapped && title.gender.is_some())
    {
        detection.span.start += prefix.name_start;
    }
    let surface = detection.span.slice(text).ok()?;
    if surface.trim() != surface {
        return None;
    }
    let parts = person_name(surface)?;
    let geometry = title_before(text, detection.span.start);
    let civil = geometry.filter(|title| !title.wrapped);
    let title = civil.and_then(|title| title.gender);
    let title_start = civil.map_or(detection.span.start, |title| title.span[0]);
    // Restrict automatic anchors to a given name and a complete surname.
    // Initials, prose, middle names and vertically separated tokens are not anchors.
    let eligible = parts.middle.is_empty()
        && geometry.is_none_or(|title| !title.wrapped)
        && bounded_surname(parts.surname)
        && surface
            .chars()
            .all(|ch| !ch.is_whitespace() || horizontal(ch))
        && surface.split_whitespace().all(|word| {
            surname_particle(word)
                || (word.starts_with(char::is_uppercase)
                    && word.chars().filter(|c| c.is_alphabetic()).count() >= 2
                    && word.chars().all(|c| {
                        c.is_alphabetic()
                            || is_combining_mark(c)
                            || name_hyphen(c)
                            || matches!(c, '\'' | '’')
                    }))
        })
        && restoration_boundary(text, detection.span.start, detection.span.end)
        && generator_accepts(Category::Person, surface);
    Some(Name {
        original,
        detection,
        title_start,
        title,
        eligible,
        outside_anchor: false,
    })
}

pub(super) fn documentary_distinctness_gap(gap: &str) -> bool {
    matches!(
        canonical(gap.trim()).as_str(),
        "et" | "ou"
            | "&"
            | ","
            | ";"
            | ", distinct de"
            | ", distincte de"
            | "n'est pas la même personne que"
            | "n'était pas la même personne que"
    )
}

fn bounded_surname(surface: &str) -> bool {
    let parts: Vec<_> = surface.split_whitespace().collect();
    (1..=5).contains(&parts.len())
        && surface.trim() == surface
        && surface
            .chars()
            .all(|ch| !ch.is_whitespace() || horizontal(ch))
        && parts.iter().all(|part| {
            name_component(part)
                && (surname_particle(part)
                    || (part.starts_with(char::is_uppercase)
                        && part.chars().filter(|ch| ch.is_alphabetic()).count() >= 2))
        })
        && parts.last().is_some_and(|part| {
            let head = part.starts_with(char::is_uppercase) && !surname_particle(part);
            let attached_particle = part.split_once(['\'', '’']).is_some_and(|(first, tail)| {
                first.eq_ignore_ascii_case("d")
                    && tail.starts_with(char::is_uppercase)
                    && tail.chars().filter(|ch| ch.is_alphabetic()).count() >= 2
            });
            head || attached_particle
        })
}

fn structured_field_before(text: &str, phrase_start: usize) -> Option<String> {
    let prefix = text.get(..phrase_start)?;
    let start = prefix.ceil_char_boundary(prefix.len().saturating_sub(96));
    let recent = &prefix[start..];
    let line = match recent.rsplit_once(['\r', '\n']) {
        Some((_, line)) => line,
        None if start == 0 => recent,
        None => return None,
    };
    let field = line.trim_end_matches(horizontal).strip_suffix(':')?;
    // Only a named standalone field supplies positive role evidence.
    Some(canonical(field.trim_matches(horizontal)))
}

fn structured_component_form(text: &str, phrase_start: usize) -> Option<Form> {
    match structured_field_before(text, phrase_start)?.as_str() {
        "prénom" => Some(Form::Given),
        "nom de famille" | "patronyme" => Some(Form::Surname),
        _ => None,
    }
}

pub(super) fn structured_full_name_field(text: &str, title_start: usize) -> bool {
    structured_field_before(text, title_start).is_some_and(|field| {
        matches!(
            field.as_str(),
            "nom complet" | "identité complète" | "prénom et nom"
        )
    })
}

fn document_given_marker(text: &str, span: ByteSpan) -> bool {
    let Some(left) = text.get(..span.start) else {
        return false;
    };
    let Some(right) = text.get(span.end..) else {
        return false;
    };
    let bounded = &left[left.ceil_char_boundary(left.len().saturating_sub(128))..];
    let line = bounded.rsplit(['\r', '\n']).next().unwrap_or_default();
    let mut previous = line.trim_end_matches(horizontal).split_whitespace().rev();
    let marker = previous.next();
    let noun = previous.next();
    let determiner = previous.next();
    // Require a direct positive noun phrase, not "n’est pas prénommée".
    matches!(
        marker.map(canonical).as_deref(),
        Some("prénommé" | "prénommée")
    ) && noun.is_some_and(|word| word.chars().all(char::is_lowercase))
        && matches!(
            determiner.map(canonical).as_deref(),
            Some("la" | "le" | "une" | "un")
        )
        && line.chars().next_back().is_some_and(horizontal)
        && (right.is_empty()
            || right
                .trim_start_matches(horizontal)
                .starts_with(['.', ',', ';', ')', '\r', '\n']))
}

fn component_key(surface: &str) -> String {
    canonical(surface)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn adjacent_distinct(text: &str, left: &Name, right: &Name) -> bool {
    text.get(left.original.end..right.title_start)
        .is_some_and(documentary_distinctness_gap)
}

pub(super) fn short_or_full_title(
    text: &str,
    span: ByteSpan,
) -> (Option<GivenNameGender>, usize, bool) {
    title_before(text, span.start).map_or((None, span.start, false), |title| {
        (title.gender, title.span[0], title.wrapped)
    })
}

/// Surface-free, local compatibility result for one candidate occurrence.
/// Counts describe observed documentary candidates, not an exhaustive roster.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyCompatibility {
    pub compatible: usize,
    pub incompatible: usize,
    pub indeterminate: usize,
    pub established_compatible: usize,
    pub explicit_civil_title: bool,
    pub explicit_family_role: bool,
    pub role_corroborated: bool,
    pub family_role_indeterminate: bool,
    pub family_role_conflict: bool,
    pub nominal_component_conflict: bool,
    pub anchor_conflict: bool,
}

impl FamilyCompatibility {
    pub(super) fn blocks_collective_surname_confirmation(self) -> bool {
        self.anchor_conflict
            || self.nominal_component_conflict
            || self.compatible > 1
            || (self.indeterminate != 0
                && self.compatible + self.incompatible + self.indeterminate > 1)
    }
}

/// A positive edge actually used for a shared-surname automatic assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyAttributionProof {
    pub span: ByteSpan,
    pub anchor: ByteSpan,
    pub compatibility: FamilyCompatibility,
}

#[derive(Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
enum FamilyField {
    Father,
    Mother,
    Son,
    Daughter,
    Brother,
    Sister,
}

impl FamilyField {
    fn parse(value: &str) -> Option<Self> {
        match canonical(value).as_str() {
            "père" | "le père" | "père de l'enfant" => Some(Self::Father),
            "mère" | "la mère" | "mère de l'enfant" => Some(Self::Mother),
            "fils" | "le fils" => Some(Self::Son),
            "fille" | "la fille" => Some(Self::Daughter),
            "frère" | "le frère" => Some(Self::Brother),
            "sœur" | "soeur" | "la sœur" | "la soeur" => Some(Self::Sister),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum LocalFamilyRole {
    Written(FamilyField),
    // A reference without known possessor, or an adjacent line whose
    // structure is insufficient for automatic attribution.
    Unresolved,
}

fn family_heading(line: &str) -> Option<FamilyField> {
    let line = line.trim_end_matches(horizontal).strip_suffix(':')?;
    let field = line
        .rsplit([';', '|', ','])
        .next()?
        .trim_matches(horizontal);
    let field = match field.chars().next() {
        Some(bullet @ ('-' | '–' | '—' | '•')) => {
            let rest = &field[bullet.len_utf8()..];
            if !rest.starts_with(horizontal) {
                return None;
            }
            rest.trim_start_matches(horizontal)
        }
        _ => field,
    };
    FamilyField::parse(field)
}

fn has_implicit_family_reference(line: &str) -> bool {
    let phrase = line.trim_end_matches(horizontal);
    let phrase = phrase
        .strip_suffix([',', ':', '(', '–', '—'])
        .unwrap_or(phrase);
    let mut words = phrase.rsplit(horizontal).filter(|word| !word.is_empty());
    if words.next().and_then(FamilyField::parse).is_none() {
        return false;
    }
    let Some(possessor) = words.next().map(canonical) else {
        return false;
    };
    matches!(possessor.as_str(), "son" | "sa" | "leur")
}

// A role-like suffix without an explicit field separator, e.g. after
// another field on the same line, is a warning rather than a proof.
fn has_unscoped_family_heading(line: &str) -> bool {
    line.trim_end_matches(horizontal)
        .strip_suffix(':')
        .and_then(|phrase| {
            phrase
                .trim_end_matches(horizontal)
                .rsplit(horizontal)
                .next()
        })
        .and_then(FamilyField::parse)
        .is_some()
}

fn local_family_role(text: &str, phrase_start: usize) -> Option<LocalFamilyRole> {
    let prefix = &text[..phrase_start];
    let start = prefix.ceil_char_boundary(prefix.len().saturating_sub(160));
    let recent = &prefix[start..];
    let (previous, line) = match recent.rfind(['\r', '\n']) {
        Some(offset) => recent.split_at(offset + 1),
        None if start == 0 => ("", recent),
        None => {
            // We cannot identify a standalone heading from a truncated line,
            // but an immediate bounded possessive remains a local warning.
            return (has_implicit_family_reference(recent) || has_unscoped_family_heading(recent))
                .then_some(LocalFamilyRole::Unresolved);
        }
    };
    if has_implicit_family_reference(line) {
        return Some(LocalFamilyRole::Unresolved);
    }
    if let Some(role) = family_heading(line) {
        return Some(LocalFamilyRole::Written(role));
    }
    if has_unscoped_family_heading(line) {
        return Some(LocalFamilyRole::Unresolved);
    }
    // A standalone layout bullet can continue the previous named
    // role field, but still does not determine the referenced holder.
    if matches!(line.trim_matches(horizontal), "" | "-" | "–" | "—" | "•") {
        let previous = previous
            .strip_suffix("\r\n")
            .or_else(|| previous.strip_suffix(['\r', '\n']))?;
        let (before, previous_line) = previous
            .rsplit_once(['\r', '\n'])
            .map_or(("", previous), |(before, line)| (before, line));
        // With only a suffix of the previous line available, do not treat it
        // as a structural heading. A wrapped title is never positive proof.
        if (start == 0 || !before.is_empty())
            && (family_heading(previous_line).is_some()
                || has_implicit_family_reference(previous_line)
                || has_unscoped_family_heading(previous_line))
        {
            return Some(LocalFamilyRole::Unresolved);
        }
    }
    None
}

fn family_field(text: &str, phrase_start: usize) -> Option<FamilyField> {
    match local_family_role(text, phrase_start)? {
        LocalFamilyRole::Written(role) => Some(role),
        LocalFamilyRole::Unresolved => None,
    }
}

fn unresolved_local_family_role(text: &str, phrase_start: usize) -> bool {
    matches!(
        local_family_role(text, phrase_start),
        Some(LocalFamilyRole::Unresolved)
    )
}

/// A shared given name cannot identify the holder of a written family role.
/// The surname path has scoped anchor proof; the given-name path does not.
pub(super) fn unresolved_given_family_context(text: &str, span: ByteSpan) -> bool {
    let (_, phrase_start, _) = short_or_full_title(text, span);
    local_family_role(text, phrase_start).is_some()
}

// Only standalone explicit headings open a family frame. Heading byte
// offsets (not their labels) distinguish repeated sections with the same title.
fn written_family_frames(text: &str) -> Vec<usize> {
    let mut offset = 0;
    let mut frames = Vec::new();
    for line in text.split_inclusive(['\r', '\n']) {
        let surface = line.trim_end_matches(['\r', '\n']).trim_matches(horizontal);
        if surface.len() <= 96
            && let Some((heading, label)) = surface.split_once(':')
            && matches!(
                canonical(heading.trim_end_matches(horizontal)).as_str(),
                "foyer" | "relation"
            )
            && !label.trim_matches(horizontal).is_empty()
            && !label.contains(':')
        {
            frames.push(offset);
        }
        offset += line.len();
    }
    frames
}

type FamilyFrame = Option<usize>;
type ScopedFamilyField = (FamilyFrame, FamilyField);

#[derive(Default)]
struct FamilyAnchor {
    spans: Vec<(usize, usize)>,
    titles: BTreeSet<GivenNameGender>,
    fields: BTreeMap<FamilyFrame, BTreeSet<FamilyField>>,
    established: bool,
    proof_span: Option<ByteSpan>,
    role_proof_spans: BTreeMap<ScopedFamilyField, ByteSpan>,
    contradicted: bool,
}

/// An index shared by initial product attribution and review grouping.
/// IDs/strings stay only in the source-bound calculation.
#[derive(Default)]
pub(super) struct FamilyOwners {
    surnames: BTreeMap<String, BTreeMap<String, FamilyAnchor>>,
    frames: Vec<usize>,
    given_names: BTreeSet<String>,
}

impl FamilyOwners {
    pub(super) fn build(
        text: &str,
        report: &DetectionReport,
        assigned: &BTreeMap<ByteSpan, Detection>,
        typed_surnames: &BTreeSet<ByteSpan>,
    ) -> Self {
        let mut index = Self {
            frames: written_family_frames(text),
            ..Self::default()
        };
        let name_rows = product_name_rows(text, report);
        for candidate in report.identifier_reviews.iter().chain(&report.entities) {
            if candidate.category != Category::Person || typed_surnames.contains(&candidate.span) {
                continue;
            }
            let item = assigned.get(&candidate.span).unwrap_or(candidate);
            if item
                .identity
                .as_ref()
                .is_some_and(|id| id.form != Form::Full)
                || (item.identity.is_none()
                    && name_rows
                        .get(&candidate.span)
                        .is_some_and(|(_, _, label)| *label != "person_name"))
            {
                continue;
            }
            let Some(name) = name(text, item) else {
                continue;
            };
            let Ok(surface) = name.detection.span.slice(text) else {
                continue;
            };
            let Some(parts) = person_name(surface) else {
                continue;
            };
            let owner = item
                .identity
                .as_ref()
                .map(|id| id.canonical.clone())
                .unwrap_or_else(|| canonical(surface));
            if item.identity.is_some()
                || (parts.given.starts_with(char::is_uppercase) && bounded_surname(parts.surname))
            {
                index.given_names.insert(component_key(parts.given));
            }
            let frame = index.frame_at(name.title_start);
            let slot = index
                .surnames
                .entry(component_key(parts.surname))
                .or_default()
                .entry(owner)
                .or_default();
            slot.spans.push((name.title_start, candidate.span.end));
            slot.titles.extend(name.title);
            let field = family_field(text, name.title_start);
            if let Some(field) = field {
                slot.fields.entry(frame).or_default().insert(field);
            }
            slot.established |= item.identity.is_some();
            if name.title.is_some() && item.identity.is_some() {
                let proof = name.detection.span;
                slot.proof_span = Some(
                    slot.proof_span
                        .map_or(proof, |existing| proof.min(existing)),
                );
                if let Some(field) = field {
                    slot.role_proof_spans
                        .entry((frame, field))
                        .and_modify(|existing| *existing = proof.min(*existing))
                        .or_insert(proof);
                }
            }
            slot.contradicted |= report.homonym_reviews.contains(&candidate.span);
        }
        for same_surname in index.surnames.values_mut() {
            for anchor in same_surname.values_mut() {
                anchor.spans.sort_unstable();
                anchor.spans.dedup();
                anchor.contradicted |= anchor.spans.windows(2).any(|p| {
                    text.get(p[0].1..p[1].0)
                        .is_some_and(documentary_distinctness_gap)
                });
            }
        }
        index
    }

    pub(super) fn contains_owner(&self, surname: &str, owner: &str) -> bool {
        self.surnames
            .get(surname)
            .is_some_and(|owners| owners.contains_key(owner))
    }

    /// Whether this *established* document owner can be offered for this short
    /// surname. Another owner failing the test is not proved absent. This is
    /// an explicit review suggestion check, not an automatic decision.
    pub(super) fn candidate_owner_compatibility(
        &self,
        text: &str,
        spelling: &str,
        title: Option<GivenNameGender>,
        title_start: usize,
        owner: &str,
    ) -> bool {
        let Some(anchor) = self
            .surnames
            .get(&component_key(spelling))
            .and_then(|owners| owners.get(owner))
        else {
            return false;
        };
        if !anchor.established
            || anchor.contradicted
            || anchor.titles.len() > 1
            || title.is_some_and(|title| anchor.titles.first() != Some(&title))
        {
            return false;
        }
        match local_family_role(text, title_start) {
            None => true,
            Some(LocalFamilyRole::Unresolved) => false,
            Some(LocalFamilyRole::Written(role)) => {
                let frame = self.frame_at(title_start);
                anchor
                    .fields
                    .get(&frame)
                    .is_some_and(|fields| fields.len() == 1 && fields.contains(&role))
                    && anchor.role_proof_spans.contains_key(&(frame, role))
            }
        }
    }

    fn frame_at(&self, phrase_start: usize) -> FamilyFrame {
        self.frames
            .partition_point(|offset| *offset < phrase_start)
            .checked_sub(1)
            .map(|index| self.frames[index])
    }

    fn proof_anchor(
        &self,
        surname: &str,
        owner: &str,
        role: Option<FamilyField>,
        title_start: usize,
    ) -> Option<ByteSpan> {
        let anchor = self.surnames.get(surname)?.get(owner)?;
        match role {
            Some(role) => anchor
                .role_proof_spans
                .get(&(self.frame_at(title_start), role))
                .copied(),
            None => anchor.proof_span,
        }
    }

    #[cfg(feature = "identity-diagnostics")]
    pub(super) fn known_surname(&self, spelling: &str) -> bool {
        self.surnames.contains_key(&component_key(spelling))
    }

    pub(super) fn assess(
        &self,
        text: &str,
        spelling: &str,
        title: Option<GivenNameGender>,
        title_start: usize,
    ) -> (FamilyCompatibility, Option<&str>) {
        let key = component_key(spelling);
        let role = family_field(text, title_start);
        let unresolved_possessor = unresolved_local_family_role(text, title_start);
        let frame = self.frame_at(title_start);
        let mut evidence = FamilyCompatibility {
            explicit_civil_title: title.is_some(),
            explicit_family_role: role.is_some() || unresolved_possessor,
            family_role_indeterminate: unresolved_possessor,
            nominal_component_conflict: self.given_names.contains(&key),
            ..FamilyCompatibility::default()
        };
        let mut unique = None;
        for (owner, anchor) in self.surnames.get(&key).into_iter().flatten() {
            match (
                title,
                anchor.titles.first().filter(|_| anchor.titles.len() == 1),
            ) {
                // Both gender values are from written civil titles, never a
                // lexical inference from the given name. A same-title homonym
                // cannot identify a holder, even if a different title can
                // explicitly exclude the whole (contradicted) bucket.
                (Some(local), Some(remote)) if local != *remote => evidence.incompatible += 1,
                (Some(_), Some(_)) if !anchor.contradicted => {
                    evidence.compatible += 1;
                    // Roles are relations, not intrinsic personal properties.
                    // A second/missing role does not eliminate a holder: it
                    // leaves this occurrence unscoped for auto attribution.
                    let role_matches = role.is_some_and(|role| {
                        anchor
                            .fields
                            .get(&frame)
                            .is_some_and(|fields| fields.len() == 1 && fields.contains(&role))
                    });
                    evidence.role_corroborated |= role_matches;
                    if let Some(role) = role {
                        let conflicting = frame.is_some()
                            && anchor.fields.get(&frame).is_some_and(|fields| {
                                fields.len() == 1
                                    && fields.iter().any(|field| {
                                        *field != role
                                            && anchor
                                                .role_proof_spans
                                                .contains_key(&(frame, *field))
                                    })
                            });
                        evidence.family_role_conflict |= conflicting;
                        evidence.family_role_indeterminate |= !conflicting
                            && (!role_matches
                                || !anchor.role_proof_spans.contains_key(&(frame, role)));
                    }
                    if anchor.established {
                        evidence.established_compatible += 1;
                        unique = Some(owner.as_str());
                    }
                }
                _ => {
                    evidence.indeterminate += 1;
                    evidence.anchor_conflict |= anchor.contradicted || anchor.titles.len() > 1;
                }
            }
        }
        evidence.family_role_indeterminate |=
            role.is_some() && !evidence.role_corroborated && !evidence.family_role_conflict;
        if evidence.compatible != 1
            || evidence.indeterminate != 0
            || evidence.established_compatible != 1
            || evidence.nominal_component_conflict
            || evidence.family_role_indeterminate
            || evidence.family_role_conflict
        {
            unique = None;
        }
        (evidence, unique)
    }
}

type ProductNameRows<'a> = BTreeMap<ByteSpan, (bool, ByteSpan, &'a str)>;

pub(super) fn product_name_rows<'a>(
    text: &str,
    report: &'a DetectionReport,
) -> ProductNameRows<'a> {
    report
        .nemo_product_observations
        .iter()
        .filter(|row| {
            matches!(
                row.raw.label.as_str(),
                "person_name" | "last_name" | "first_name"
            ) && row.mapped_category == Some(Category::Person)
        })
        .filter_map(|row| {
            let raw = ByteSpan {
                start: row.raw.start,
                end: row.raw.end,
            };
            match row.disposition {
                NemoDisposition::ReviewRequired => Some((raw, (true, raw, row.raw.label.as_str()))),
                NemoDisposition::CivilTitleReview => {
                    let prefix = title_prefix(raw.slice(text).ok()?)?.name_start;
                    let exact_name = ByteSpan {
                        start: raw.start + prefix,
                        end: raw.end,
                    };
                    Some((exact_name, (false, raw, row.raw.label.as_str())))
                }
                _ => None,
            }
        })
        .collect()
}

/// Full-name roles, identity owners and weak local predictions are deliberately
/// separate. Duplicate labels cannot turn a hypothesis into documentary proof.
#[derive(Default)]
pub(super) struct DocumentNominalEvidence<'a> {
    native: Option<&'a NominalEvidence>,
    owners: BTreeMap<(Form, String), BTreeSet<Option<String>>>,
    documented_roles: BTreeSet<(Form, String)>,
    uncertain_document_roles: BTreeSet<(Form, String)>,
    declared_given: BTreeMap<String, BTreeSet<(String, time::Date)>>,
    declared_surnames: BTreeSet<String>,
}

impl<'a> DocumentNominalEvidence<'a> {
    pub(super) fn from_report(text: &str, report: &'a DetectionReport) -> Self {
        Self::with_assignments(
            text,
            report,
            &BTreeMap::new(),
            &product_name_rows(text, report),
        )
    }

    fn with_assignments(
        text: &str,
        report: &'a DetectionReport,
        assigned: &BTreeMap<ByteSpan, Detection>,
        rows: &ProductNameRows<'_>,
    ) -> Self {
        let native = report.c11_functional_nominal();
        let mut evidence = Self {
            native: native.is_available().then_some(native),
            ..Self::default()
        };
        evidence.note_birth_declarations(text);
        for item in report.identifier_reviews.iter().chain(&report.entities) {
            if item.category != Category::Person {
                continue;
            }
            let identity = assigned
                .get(&item.span)
                .unwrap_or(item)
                .identity
                .as_ref()
                .filter(|id| id.form == Form::Full);
            // A component label cannot turn a two-token surface into an anchor.
            // A validated, still-pending full-name row contributes documentary
            // role and may be a competitor, but it does not supply an owner.
            if identity.is_none()
                && rows
                    .get(&item.span)
                    .is_none_or(|(_, _, label)| *label != "person_name")
            {
                continue;
            }
            let Some(name) = name(text, item) else {
                continue;
            };
            if let Ok(surface) = name.detection.span.slice(text) {
                evidence.note_full_name(surface, identity.map(|id| id.canonical.as_str()));
            }
        }
        evidence
    }

    // A list entry containing an explicitly written birth date provides an
    // ordering of nominal components independent of the model's label on
    // later short references. It supplies a review hypothesis only.
    fn note_birth_declarations(&mut self, text: &str) {
        let Some(native) = self.native else { return };
        static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?m)^[\p{Zs}\t]*[-•][\p{Zs}\t]+(?P<name>[^\r\n]{3,100}?)[\p{Zs}]+née?[\p{Zs}]+le[\p{Zs}]+(?P<birth>",
                super::date::date_value_pattern!(), r")(?:[\p{Zs}]+à[\p{Zs}]|[,;.\r\n]|$)"
            )).unwrap()
        });
        for captures in ENTRY.captures_iter(text) {
            let Some(name) = captures.name("name") else {
                continue;
            };
            let Some(date) = captures
                .name("birth")
                .and_then(|m| super::date::ParsedDate::parse(m.as_str()))
            else {
                continue;
            };
            let surface = name.as_str();
            let normalized = surface.replace(',', " ");
            let Some(parts) = person_name(&normalized) else {
                continue;
            };
            let given = parts.given;
            let surname = parts.surname;
            if !given.starts_with(char::is_uppercase)
                || !bounded_surname(surname)
                || !normalized.split_whitespace().all(|word| {
                    surname_particle(word)
                        || (word.starts_with(char::is_uppercase) && name_component(word))
                })
                || !surface.starts_with(given)
                || !surface.ends_with(surname)
            {
                continue;
            }
            let given_end = name.start() + given.len();
            let surname_start = name.end() - surname.len();
            let nominal = |start, end| {
                native.roles_at(start, end).iter().any(|row| {
                    matches!(
                        row.role,
                        NominalRole::Person
                            | NominalRole::FullName
                            | NominalRole::FirstName
                            | NominalRole::LastName
                    )
                })
            };
            if !nominal(surname_start, name.end())
                || !(nominal(name.start(), given_end) || nominal(name.start(), name.end()))
            {
                continue;
            }
            self.declared_given
                .entry(component_key(given))
                .or_default()
                .insert((component_key(surname), date.date));
            self.declared_surnames.insert(component_key(surname));
        }
    }

    /// An exact short reference compatible with a unique written birth
    /// declaration can be offered for collective review despite weak role
    /// conflicts elsewhere. A local title, an explicit opposite field or a
    /// real competing surname keeps the occurrence outside this proposal.
    pub(super) fn declared_given_for_review(&self, text: &str, span: ByteSpan) -> bool {
        let Ok(surface) = span.slice(text) else {
            return false;
        };
        let spelling = component_key(surface);
        let (title, start, wrapped) = short_or_full_title(text, span);
        title.is_none()
            && !wrapped
            && surface.starts_with(char::is_uppercase)
            && name_component(surface)
            && structured_component_form(text, start) != Some(Form::Surname)
            && self
                .declared_given
                .get(&spelling)
                .is_some_and(|holders| holders.len() == 1)
            && !self.declared_surnames.contains(&spelling)
            && self
                .established_component_owners(Form::Surname, surface)
                .next()
                .is_none()
            && self.native.is_some_and(|native| {
                native.roles_at(span.start, span.end).iter().any(|row| {
                    matches!(
                        row.role,
                        NominalRole::Person | NominalRole::FullName | NominalRole::FirstName
                    )
                })
            })
    }

    /// A declaration can support a possible complete-name continuation, and
    /// a reversed ordering only when the occurrence repeats the written birth
    /// date. The result is a role hypothesis for explicit mapping.
    pub(super) fn declared_name_for_review(
        &self,
        text: &str,
        span: ByteSpan,
    ) -> Option<((String, String), Form)> {
        let surface = span.slice(text).ok()?;
        if self.declared_given_for_review(text, span) {
            let given = component_key(surface);
            let (surname, _) = self.declared_given.get(&given)?.first()?;
            return Some(((given, surname.clone()), Form::Given));
        }
        let native = self.native?;
        let parsed = person_name(surface)?;
        if !parsed.middle.is_empty()
            || !parsed.given.starts_with(char::is_uppercase)
            || !bounded_surname(parsed.surname)
            || title_before(text, span.start).is_some()
            || !restoration_boundary(text, span.start, span.end)
            || !native
                .roles_at(span.start, span.end)
                .iter()
                .any(|row| matches!(row.role, NominalRole::Person | NominalRole::FullName))
        {
            return None;
        }
        let first = component_key(parsed.given);
        let last = component_key(parsed.surname);
        let declared = |given: &str, surname: &str| {
            self.declared_given
                .get(given)
                .filter(|holders| holders.len() == 1)?
                .first()
                .filter(|(known, _)| known == surname)
                .map(|(_, date)| *date)
        };
        if declared(&first, &last).is_some() {
            return Some(((first, last), Form::Full));
        }
        let birth = declared(&last, &first)?;
        static BIRTH: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"^[\p{Zs}]+née?[\p{Zs}]+le[\p{Zs}]+(?P<birth>",
                super::date::date_value_pattern!(),
                r")(?:[\p{Zs},;.\r\n]|$)"
            ))
            .unwrap()
        });
        let tail = text.get(span.end..)?;
        let actual = BIRTH
            .captures(&tail[..tail.floor_char_boundary(tail.len().min(128))])?
            .name("birth")?;
        (super::date::ParsedDate::parse(actual.as_str())?.date == birth)
            .then_some(((last, first), Form::Reversed))
    }

    /// Review-only role proof for continuing a manually created full name.
    /// The field/title establishes the local role, not the identity itself.
    pub(super) fn draft_full_component(
        &self,
        text: &str,
        anchor: ByteSpan,
        member: ByteSpan,
    ) -> Option<Form> {
        let native = self.native?;
        let source = anchor.slice(text).ok()?;
        let parts = person_name(source)?;
        let value = member.slice(text).ok()?;
        if !parts.middle.is_empty()
            || !bounded_surname(parts.surname)
            || !parts.given.starts_with(char::is_uppercase)
            || !native
                .roles_at(anchor.start, anchor.end)
                .iter()
                .any(|row| matches!(row.role, NominalRole::Person | NominalRole::FullName))
            || self.has_possible_role_conflict(value)
            || unresolved_given_family_context(text, anchor)
            || unresolved_given_family_context(text, member)
        {
            return None;
        }
        let role = |role| {
            native
                .roles_at(member.start, member.end)
                .iter()
                .any(|row| row.role == role)
        };
        let (title, title_start, wrapped) = short_or_full_title(text, member);
        let tail = text.get(member.end..)?.split(['\r', '\n']).next()?;
        let field = tail
            .trim_matches(horizontal)
            .is_empty()
            .then(|| structured_component_form(text, title_start))
            .flatten();
        let same = |part| component_key(value) == component_key(part);
        if wrapped {
            return None;
        }
        if title.is_none()
            && same(parts.given)
            && role(NominalRole::FirstName)
            && !role(NominalRole::LastName)
            && (field == Some(Form::Given) || document_given_marker(text, member))
        {
            return Some(Form::Given);
        }
        let anchor_title = short_or_full_title(text, anchor).0;
        if same(parts.surname)
            && role(NominalRole::LastName)
            && !role(NominalRole::FirstName)
            && !(title.is_some() && anchor_title.is_some() && title != anchor_title)
            && (field == Some(Form::Surname) || (title.is_some() && title == anchor_title))
            && structured_component_form(text, title_start).is_none_or(|form| form == Form::Surname)
        {
            return Some(Form::Surname);
        }
        None
    }

    fn note_document_role(&mut self, form: Form, surface: &str) {
        self.uncertain_document_roles
            .insert((form, component_key(surface)));
    }

    fn note_full_name(&mut self, surface: &str, owner: Option<&str>) {
        if let Some(parts) = person_name(surface) {
            // An unqualified full-name row (e.g. weak casing) has no
            // authority, but it can still be a credible competing holder.
            let structural_role = owner.is_some()
                || (parts.given.starts_with(char::is_uppercase) && bounded_surname(parts.surname));
            for (form, component) in [(Form::Given, parts.given), (Form::Surname, parts.surname)] {
                let key = (form, component_key(component));
                if structural_role {
                    self.documented_roles.insert(key.clone());
                }
                self.owners
                    .entry(key)
                    .or_default()
                    .insert(owner.map(str::to_owned));
            }
            // A genuine middle component is not a safely substitutable given
            // or surname slot in the reversible mapping.
            if structural_role {
                for middle in parts.middle.split_whitespace() {
                    self.note_document_role(Form::Given, middle);
                    self.note_document_role(Form::Surname, middle);
                }
            }
        }
    }

    fn has_role(&self, form: Form, spelling: &str) -> bool {
        let key = (form, spelling.to_owned());
        self.documented_roles.contains(&key) || self.uncertain_document_roles.contains(&key)
    }

    /// Two assigned full-name anchors really use this spelling in different
    /// roles. A plausible parse or middle component is not a second anchor.
    pub(super) fn has_strong_conflict(&self, surface: &str) -> bool {
        self.established_component_owners(Form::Given, surface)
            .next()
            .is_some()
            && self
                .established_component_owners(Form::Surname, surface)
                .next()
                .is_some()
    }

    pub(super) fn has_possible_role_conflict(&self, surface: &str) -> bool {
        let spelling = component_key(surface);
        self.has_role(Form::Given, &spelling) && self.has_role(Form::Surname, &spelling)
    }

    pub(super) fn established_component_owners(
        &self,
        form: Form,
        surface: &str,
    ) -> impl Iterator<Item = &str> {
        self.owners
            .get(&(form, component_key(surface)))
            .into_iter()
            .flatten()
            .filter_map(Option::as_deref)
    }

    fn unique_owner(&self, form: Form, spelling: &str) -> Option<&str> {
        self.owners
            .get(&(form, spelling.to_owned()))
            .filter(|owners| owners.len() == 1)?
            .first()?
            .as_deref()
    }

    fn explicit_component_role(&self, text: &str, span: ByteSpan) -> Option<Form> {
        let surface = span.slice(text).ok()?;
        let (title, title_start, wrapped) = short_or_full_title(text, span);
        if wrapped {
            return None;
        }
        let form = structured_component_form(text, title_start)?;
        match form {
            Form::Given
                if title.is_none()
                    && surface.starts_with(char::is_uppercase)
                    && name_component(surface) =>
            {
                Some(form)
            }
            Form::Surname if bounded_surname(surface) => Some(form),
            _ => None,
        }
    }

    /// The proof of the local role may resolve an *unconfirmed* different
    /// parse, but not a second established role. Holder rules are independent.
    fn component_role_for_automatic(
        &self,
        text: &str,
        span: ByteSpan,
        model_label: &str,
    ) -> Option<Form> {
        self.component_role(text, span, model_label).or_else(|| {
            if self.native.is_none()
                || !matches!(model_label, "person_name" | "first_name" | "last_name")
            {
                return None;
            }
            let surface = span.slice(text).ok()?;
            if !self.has_possible_role_conflict(surface) || self.has_strong_conflict(surface) {
                return None;
            }
            let form = self.explicit_component_role(text, span)?;
            // For an automatic override, require the entire explicit value
            // on this line. Do not treat a clipped field / adjacent token as
            // documentary proof.
            let tail = text.get(span.end..)?.split(['\r', '\n']).next()?;
            if !tail.trim_matches(horizontal).is_empty() {
                return None;
            }
            self.unique_owner(form, &component_key(surface))
                .map(|_| form)
        })
    }

    /// Review options can use a plausible local role. A title alone never
    /// promotes an alias automatically, and a field cannot create an owner.
    pub(super) fn component_role_for_review(
        &self,
        text: &str,
        span: ByteSpan,
        model_label: &str,
    ) -> Option<Form> {
        if !matches!(model_label, "person_name" | "first_name" | "last_name") {
            return None;
        }
        let surface = span.slice(text).ok()?;
        let (title, title_start, wrapped) = short_or_full_title(text, span);
        if !wrapped && structured_component_form(text, title_start).is_some() {
            return self.explicit_component_role(text, span);
        }
        // A direct grammatical marker in running prose identifies a
        // role, not the bearer. This is intentionally a review-only proof.
        if self.native.is_some()
            && title.is_none()
            && !wrapped
            && surface.starts_with(char::is_uppercase)
            && name_component(surface)
            && document_given_marker(text, span)
            && self
                .established_component_owners(Form::Given, surface)
                .next()
                .is_some()
        {
            return Some(Form::Given);
        }
        if self.native.is_some() && title.is_some() && self.has_possible_role_conflict(surface) {
            // A title + credible surname shape can recover a local review
            // option even if the spelling is a first name elsewhere.
            // Family, actual candidate titles and dictionary still veto it.
            return (bounded_surname(surface)
                && self
                    .established_component_owners(Form::Surname, surface)
                    .next()
                    .is_some())
            .then_some(Form::Surname);
        }
        self.component_role(text, span, model_label)
    }

    /// The weak local label is only the fallback for a review hypothesis.
    /// Automatic attribution separately requires a unique established owner,
    /// compatible local context, unchanged protection and reversible geometry.
    pub(super) fn component_role(
        &self,
        text: &str,
        span: ByteSpan,
        model_label: &str,
    ) -> Option<Form> {
        if !matches!(model_label, "person_name" | "first_name" | "last_name") {
            return None;
        }
        let surface = span.slice(text).ok()?;
        let given_shape = surface.starts_with(char::is_uppercase) && name_component(surface);
        let surname_shape = bounded_surname(surface);
        let spelling = component_key(surface);
        if self.has_possible_role_conflict(surface) {
            return None;
        }
        let (title, _, _) = short_or_full_title(text, span);
        if title.is_some() {
            if self.has_role(Form::Given, &spelling) || !surname_shape {
                return None;
            }
            return (model_label == "last_name"
                || person_name(surface).is_none()
                || self.has_role(Form::Surname, &spelling))
            .then_some(Form::Surname);
        }
        if given_shape && self.has_role(Form::Given, &spelling) {
            return Some(Form::Given);
        }
        if surname_shape && self.has_role(Form::Surname, &spelling) {
            return Some(Form::Surname);
        }
        match model_label {
            "first_name" if given_shape => Some(Form::Given),
            "last_name" if surname_shape => Some(Form::Surname),
            "person_name" => {
                let hints = self.native?.roles_at(span.start, span.end);
                let given = hints.iter().any(|row| row.role == NominalRole::FirstName);
                let surname = hints.iter().any(|row| row.role == NominalRole::LastName);
                let middle = hints.iter().any(|row| row.role == NominalRole::MiddleName);
                // Only an exact, unopposed role hint supplies a possible
                // interpretation for review, never a new documentary owner.
                match (given, surname, middle) {
                    (true, false, false) if given_shape => Some(Form::Given),
                    (false, true, false) if surname_shape => Some(Form::Surname),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

pub(super) fn assign_established_people(
    text: &str,
    protected: &ProtectedRanges,
    history: Option<&Dictionary>,
    report: &mut DetectionReport,
) {
    let rows = product_name_rows(text, report);
    let mut upper_end = 0;
    let mut isolated = BTreeSet::new();
    // The adapter leaves these sorted. A span involved in another pending
    // decision cannot be promoted on the strength of its name alone.
    for (index, item) in report.identifier_reviews.iter().enumerate() {
        let next = report.identifier_reviews.get(index + 1);
        if upper_end <= item.span.start && next.is_none_or(|next| item.span.end <= next.span.start)
        {
            isolated.insert(item.span);
        }
        upper_end = upper_end.max(item.span.end);
    }
    let mut groups = BTreeMap::<_, Vec<Name>>::new();
    for item in report
        .identifier_reviews
        .iter()
        .chain(&report.entities)
        .filter(|item| item.category == Category::Person)
    {
        let Some(mut name) = name(text, item) else {
            continue;
        };
        name.eligible &= item.source == DetectionSource::Nemo
            && rows
                .get(&item.span)
                .is_some_and(|(_, _, label)| *label == "person_name")
            && isolated.contains(&item.span)
            && !report.homonym_reviews.contains(&item.span)
            && !protected.overlaps(item.span);
        name.outside_anchor = name.title.is_some()
            && rows
                .get(&item.span)
                .is_some_and(|(ordinary, _, _)| *ordinary);
        let surface = &text[name.detection.span.start..name.detection.span.end];
        groups
            .entry(remove_accents(&person_spelling(surface)))
            .or_default()
            .push(name);
    }
    let mut assigned = BTreeMap::new();
    let mut established = BTreeMap::new();
    let lists = std::cell::OnceCell::new();
    let mut saved = BTreeMap::<_, BTreeSet<_>>::new();
    if let Some(history) = history {
        for (_, surface, owner, _) in
            history
                .identity_surfaces()
                .filter(|(category, _, _, form)| {
                    *category == Category::Person && *form == Some(Form::Full)
                })
        {
            saved.entry(canonical(surface)).or_default().insert(owner);
        }
    }
    for (spelling, mut group) in groups {
        group.sort_by_key(|name| name.original);
        let titles: BTreeSet<_> = group.iter().filter_map(|name| name.title).collect();
        if titles.len() != 1
            || group
                .iter()
                .any(|name| report.homonym_reviews.contains(&name.original))
            || group
                .windows(2)
                .any(|pair| adjacent_distinct(text, &pair[0], &pair[1]))
        {
            continue;
        }
        let surface = |name: &Name| &text[name.detection.span.start..name.detection.span.end];
        let all_surfaces: Vec<_> = group.iter().map(surface).collect();
        let eligible: Vec<_> = group.iter().filter(|name| name.eligible).collect();
        let Some(first_eligible) = eligible.first() else {
            continue;
        };
        let first = canonical(surface(first_eligible));
        // A trimmed title does not establish an owner by repetition alone.
        // Require independent document structure plus another exact, compatible
        // full-name occurrence in a separate clause. Until then the review can
        // offer a candidate group, but not apply any automatic substitution.
        let corroborated_trimmed = eligible.windows(2).any(|pair| {
            let [earlier, name] = pair else {
                unreachable!()
            };
            name.title.is_some()
                && earlier.title == name.title
                && canonical(surface(name)) == first
                && canonical(surface(earlier)) == first
                && (structured_full_name_field(text, name.title_start)
                    || structured_full_name_field(text, earlier.title_start))
                && text
                    .get(earlier.original.end..name.title_start)
                    .is_some_and(|gap| gap.contains(['.', '\r', '\n']))
        });
        if !eligible.iter().any(|name| name.outside_anchor) && !corroborated_trimmed {
            continue;
        }
        let surfaces: Vec<_> = eligible.iter().map(|name| surface(name)).collect();
        let mut owner = if surfaces.iter().all(|surface| canonical(surface) == first) {
            first
        } else {
            // Reuse the historical spelling evidence (including its confidence
            // requirement and competing-spelling checks), without propagating
            // new detections or inventing short-name aliases.
            let seeds: Vec<_> = eligible.iter().map(|name| name.detection.clone()).collect();
            let owners = person_owners(text, &seeds, lists.get_or_init(|| AliasLists::find(text)));
            let Some(owner) = owners.get(&first) else {
                continue;
            };
            if surfaces
                .iter()
                .any(|surface| owners.get(&canonical(surface)) != Some(owner))
            {
                continue;
            }
            owner.clone()
        };
        let known: BTreeSet<_> = all_surfaces
            .iter()
            .filter_map(|surface| saved.get(&canonical(surface)))
            .flat_map(|owners| owners.iter().copied())
            .collect();
        if !known.is_empty() {
            let Some(&known_owner) = known.first().filter(|_| known.len() == 1) else {
                continue;
            };
            if remove_accents(&person_spelling(known_owner)) != spelling {
                continue;
            }
            owner = known_owner.to_owned();
        }
        let identity = Identity {
            canonical: owner,
            form: Form::Full,
        };
        if group.iter().any(|name| {
            name.detection.identity.as_ref().is_some_and(|known| {
                known.canonical != identity.canonical || known.form != Form::Full
            })
        }) || history.is_some_and(|history| {
            all_surfaces
                .iter()
                .any(|surface| history.identity_conflict(Category::Person, surface, &identity))
        }) {
            continue;
        }
        established.insert(
            identity.canonical.clone(),
            (
                *titles.first().unwrap(),
                eligible
                    .iter()
                    .map(|name| (name.title_start, name.original.end))
                    .collect::<Vec<_>>(),
            ),
        );
        for name in eligible {
            let mut detection = name.detection.clone();
            detection.identity = Some(identity.clone());
            assigned.insert(name.original, detection);
        }
    }
    if assigned.is_empty() {
        return;
    }
    let mut components = DocumentNominalEvidence::with_assignments(text, report, &assigned, &rows);
    let mut historical_surname_competition = BTreeSet::new();
    let typed_surnames = rows
        .iter()
        .filter(|(_, (_, _, label))| *label == "last_name")
        .map(|(span, _)| *span)
        .collect();
    let family = FamilyOwners::build(text, report, &assigned, &typed_surnames);
    if let Some(history) = history {
        for surface in history.separated_person_surfaces() {
            if let Some(parts) = person_name(surface) {
                historical_surname_competition.insert(component_key(parts.surname));
            }
            components.note_full_name(surface, None);
        }
        for (_, surface, owner, form) in history
            .identity_surfaces()
            .filter(|(category, _, _, _)| *category == Category::Person)
        {
            match form {
                Some(Form::Full) => {
                    if let Some(parts) = person_name(surface) {
                        let surname = component_key(parts.surname);
                        if !family.contains_owner(&surname, owner) {
                            historical_surname_competition.insert(surname);
                        }
                    }
                    components.note_full_name(surface, Some(owner));
                }
                Some(form @ (Form::Given | Form::Surname)) => {
                    components.note_document_role(form, surface)
                }
                _ => {}
            }
        }
    }
    let mut short = BTreeMap::<_, Vec<_>>::new();
    for item in report
        .identifier_reviews
        .iter()
        .filter(|item| item.category == Category::Person && !assigned.contains_key(&item.span))
    {
        let surface = item.span.slice(text).expect("validated review span");
        let Some((_, _, label)) = rows.get(&item.span) else {
            continue;
        };
        let (title, title_start, wrapped) = short_or_full_title(text, item.span);
        let Some(form) = components.component_role_for_automatic(text, item.span, label) else {
            continue;
        };
        // A written role is a local veto, never an automatic grant. Its
        // conflict says nothing about another occurrence of this spelling.
        if structured_component_form(text, title_start).is_some_and(|written| written != form) {
            continue;
        }
        // A unique given-name anchor is not proof of the holder of an
        // explicitly written or unresolved family role at this occurrence.
        if form == Form::Given && unresolved_given_family_context(text, item.span) {
            continue;
        }
        // Keep the existing safety criterion for a bare surname. Repairing a
        // weak role changes a review hypothesis; without a local written title
        // it must not newly activate a non-surname-labelled single token.
        if form == Form::Surname && title.is_none() && *label != "last_name" {
            continue;
        }
        short
            .entry((form, component_key(surface)))
            .or_default()
            .push((item, surface, title, title_start, wrapped));
    }
    let mut family_attribution_proofs = Vec::new();
    for ((form, spelling), members) in short {
        let legacy_owner = components.unique_owner(form, &spelling);
        let written_titles: BTreeSet<_> = members.iter().filter_map(|row| row.2).collect();
        let mut candidates = BTreeMap::<&str, Vec<_>>::new();
        for (item, surface, title, title_start, wrapped) in &members {
            // A wrapped title is only a possible association for review,
            // even if this surname occurs elsewhere with a confirmed owner.
            if *wrapped {
                continue;
            }
            let local_role = (form == Form::Surname)
                .then(|| family_field(text, *title_start))
                .flatten();
            let (owner, used_compatibility) = if form == Form::Surname
                && title.is_some()
                && !historical_surname_competition.contains(&spelling)
            {
                let (proof, compatible) = family.assess(text, surface, *title, *title_start);
                if proof.explicit_family_role
                    || proof.compatible + proof.incompatible + proof.indeterminate > 1
                {
                    (compatible, Some(proof))
                } else {
                    (legacy_owner, None)
                }
            } else if form == Form::Surname
                && (local_role.is_some() || unresolved_local_family_role(text, *title_start))
            {
                // A short explicit relation without documentary proof (or
                // with a historical competitor) cannot use the legacy path.
                (None, None)
            } else {
                (legacy_owner, None)
            };
            let Some(owner) = owner else {
                continue;
            };
            let Some((gender, _)) = established.get(owner) else {
                continue;
            };
            // A wrapped title is evidence for review only. The local auto
            // title accessor supplies only independently bounded same-line titles.
            if (form == Form::Given && title.is_some())
                || title.is_some_and(|title| title != *gender)
                || (title.is_none() && written_titles.iter().any(|title| title != gender))
            {
                continue;
            }
            let edge = match used_compatibility {
                Some(compatibility) => {
                    let Some(anchor) =
                        family.proof_anchor(&spelling, owner, local_role, *title_start)
                    else {
                        continue;
                    };
                    Some(FamilyAttributionProof {
                        span: item.span,
                        anchor,
                        compatibility,
                    })
                }
                None => None,
            };
            candidates
                .entry(owner)
                .or_default()
                .push((*item, *surface, edge));
        }
        // The reversible dictionary keys a component by its surface. Do not
        // choose one of several established holders by score or frequency;
        // review must handle partitions where exact short strings would collide.
        if candidates.len() != 1 {
            continue;
        }
        let (owner, rows) = candidates.into_iter().next().unwrap();
        let (_, full_spans) = established.get(owner).unwrap();
        let identity = Identity {
            canonical: owner.to_owned(),
            form,
        };
        // Include all proposed and unqualified short occurrences in the
        // documentary contradiction check, even cases excluded from promotion.
        let mut spans = full_spans.clone();
        spans.extend(
            members
                .iter()
                .map(|(item, _, _, start, _)| (*start, item.span.end)),
        );
        spans.sort_unstable();
        if spans.windows(2).any(|pair| {
            text.get(pair[0].1..pair[1].0)
                .is_some_and(documentary_distinctness_gap)
        }) {
            continue;
        }
        let mut exact = BTreeMap::<&str, Vec<(&Detection, Option<FamilyAttributionProof>)>>::new();
        for (item, surface, edge) in rows {
            if (form == Form::Given && !surface.starts_with(char::is_uppercase))
                || surface.chars().filter(|ch| ch.is_alphabetic()).count() < 2
                || item.source != DetectionSource::Nemo
                || !isolated.contains(&item.span)
                || report.homonym_reviews.contains(&item.span)
                || protected.overlaps(item.span)
                || !restoration_boundary(text, item.span.start, item.span.end)
                || history.is_some_and(|history| {
                    history.identity_conflict(Category::Person, surface, &identity)
                })
            {
                continue;
            }
            exact.entry(surface).or_default().push((item, edge));
        }
        let Some((_, eligible)) = exact
            .into_iter()
            .max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(a.0)))
        else {
            continue;
        };
        for (item, edge) in eligible {
            family_attribution_proofs.extend(edge);
            let mut item = item.clone();
            item.identity = Some(identity.clone());
            assigned.insert(item.span, item);
        }
    }

    let promoted_raw: BTreeSet<_> = assigned
        .keys()
        .filter_map(|span| rows.get(span).map(|(_, raw, _)| *raw))
        .collect();
    for row in Arc::make_mut(&mut report.nemo_product_observations) {
        let span = ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        };
        if matches!(
            row.disposition,
            NemoDisposition::ReviewRequired | NemoDisposition::CivilTitleReview
        ) && promoted_raw.contains(&span)
        {
            row.disposition = NemoDisposition::Accepted;
        }
    }
    report.identifier_reviews.retain(|item| {
        if item.category == Category::Person
            && let Some(detection) = assigned.remove(&item.span)
        {
            report.entities.push(detection);
            return false;
        }
        true
    });
    family_attribution_proofs.sort_by_key(|row| row.span);
    report.family_attribution_proofs = family_attribution_proofs.into();
    report.entities.sort_by_key(Detection::span);
}

#[cfg(test)]
mod tests {
    use crate::{
        inference::{
            EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
            NemoProfile,
        },
        txt::{Category, DetectionReport, ReviewDecision, TxtSession},
    };

    #[derive(Default)]
    struct Fixture {
        text: String,
        rows: Vec<NemoEntity>,
    }

    impl Fixture {
        fn push(&mut self, before: &str, surface: &str, after: &str, label: &str) {
            self.text.push_str(before);
            let start = self.text.len();
            self.text.push_str(surface);
            self.rows.push(NemoEntity {
                start,
                end: self.text.len(),
                label: label.to_owned(),
                source: "fallback".to_owned(),
                score: Some(0.97),
            });
            self.text.push_str(after);
        }

        fn inspect(&mut self) -> (TxtSession, DetectionReport) {
            let session = TxtSession::with_seed([42; 32]);
            let report = session
                .detect(
                    self.text.as_bytes(),
                    &mut Replay(Some(NemoOutput {
                        profile: NemoProfile::ExperimentalS2,
                        llm_enabled: false,
                        entities: std::mem::take(&mut self.rows),
                        evidence: Default::default(),
                    })),
                )
                .unwrap();
            (session, report)
        }
    }

    fn inspect_with_c11_pool(fixture: &Fixture) -> (TxtSession, DetectionReport) {
        use crate::inference::nominal_evidence::{NominalEvidence, NominalHypothesis, NominalRole};
        struct ReplayC11(Replay, NominalEvidence);
        impl InferenceEngine for ReplayC11 {
            fn infer(
                &mut self,
                input: InferenceInput<'_>,
            ) -> Result<Vec<EntitySpan>, InferenceError> {
                self.0.infer(input)
            }
            fn final_nemo_entities(
                &mut self,
                source: &str,
            ) -> Result<Option<NemoOutput>, InferenceError> {
                self.0.final_nemo_entities(source)
            }
            fn take_c11_functional_nominal(&mut self) -> NominalEvidence {
                std::mem::take(&mut self.1)
            }
        }
        let pool = NominalEvidence::from_source(
            &fixture.text,
            fixture.rows.iter().map(|row| NominalHypothesis {
                start: row.start,
                end: row.end,
                role: match row.label.as_str() {
                    "first_name" => NominalRole::FirstName,
                    "last_name" => NominalRole::LastName,
                    _ => NominalRole::Person,
                },
                score: row.score.unwrap() as f32,
            }),
        )
        .unwrap();
        let mut engine = ReplayC11(
            Replay(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                entities: fixture.rows.clone(),
                evidence: Default::default(),
            })),
            pool,
        );
        let session = TxtSession::with_seed([42; 32]);
        let report = session
            .detect(fixture.text.as_bytes(), &mut engine)
            .unwrap();
        assert!(report.c11_functional_nominal().is_available());
        (session, report)
    }

    struct Replay(Option<NemoOutput>);
    impl InferenceEngine for Replay {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("model-free resolver witness should use only exact injected spans")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }

    fn assert_round_trip(fixture: &Fixture, session: &mut TxtSession, mut report: DetectionReport) {
        let bytes = fixture.text.as_bytes();
        let plan = session.prepare_review(bytes, &mut report).unwrap();
        let original = report.clone();
        let decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
        report
            .resolve_export_review(bytes, &plan, &decisions, &original)
            .unwrap();
        let result = session.rewrite(bytes, report).unwrap();
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert_eq!(result.restore(output).plain_text.as_bytes(), bytes);
    }

    fn count_automatic(report: &DetectionReport) -> usize {
        report
            .entities
            .iter()
            .filter(|item| item.category() == Category::Person)
            .count()
    }

    #[test]
    fn one_established_given_name_survives_three_noisy_labels_across_109_occurrences() {
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Alice Varmont", ".\r\n", "person_name");
        for (label, count) in [("person_name", 70), ("last_name", 24), ("first_name", 15)] {
            for _ in 0..count {
                fixture.push("", "Alice", " témoigne.\r\n", label);
            }
        }
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 110);
        assert!(report.identifier_reviews().is_empty());
        let index = super::DocumentNominalEvidence::from_report(&fixture.text, &report);
        assert_eq!(
            index
                .established_component_owners(super::Form::Given, "Alice")
                .collect::<Vec<_>>(),
            ["alice varmont"]
        );
        assert!(report.entities[1..].iter().all(|row| {
            row.identity.as_ref().is_some_and(|identity| {
                identity.form == super::Form::Given && identity.canonical == "alice varmont"
            })
        }));
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn titled_person_name_and_mislabeled_first_name_share_documented_surname_not_given_name() {
        let mut fixture = Fixture::default();
        fixture.push("Monsieur ", "Abel Varmont", ".\r\n", "person_name");
        fixture.push("Mme ", "Léonie Varmont", ".\r\n", "person_name");
        for (label, count) in [("person_name", 55), ("last_name", 47), ("first_name", 4)] {
            for i in 0..count {
                fixture.push(
                    ["Monsieur ", "M.\u{202f}", "Mr "][i % 3],
                    "Varmont",
                    " répond.\r\n",
                    label,
                );
            }
        }
        fixture.push("", "Varmont", " attend.\r\n", "person_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 108);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_eq!(report.family_attribution_proofs().len(), 106);
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn lower_case_full_name_is_preserved_as_a_possible_competing_holder() {
        for female_holder in [false, true] {
            let mut fixture = Fixture::default();
            fixture.push("M. ", "Abel Varmont", ".\n", "person_name");
            fixture.push("M. ", "hugo Varmont", ".\n", "person_name");
            if female_holder {
                fixture.push("Mme ", "Léonie Varmont", ".\n", "person_name");
            }
            fixture.push("M. ", "Varmont", " téléphone.\n", "last_name");
            let (mut session, report) = fixture.inspect();
            assert_eq!(count_automatic(&report), 1 + usize::from(female_holder));
            assert_eq!(report.identifier_reviews().len(), 2);
            assert!(report.family_attribution_proofs().is_empty());
            assert_round_trip(&fixture, &mut session, report);
        }
    }

    #[test]
    fn no_number_of_noisy_mononyms_creates_documentary_ownership() {
        let mut fixture = Fixture::default();
        for index in 0..109 {
            fixture.push(
                "",
                "Alice",
                " témoigne.\n",
                ["person_name", "first_name", "last_name"][index % 3],
            );
        }
        let (_session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 0);
        assert_eq!(report.identifier_reviews().len(), 109);
    }

    #[test]
    fn exact_uncapped_pool_supports_local_review_without_inventing_an_owner() {
        use crate::inference::nominal_evidence::{NominalEvidence, NominalHypothesis, NominalRole};
        struct NativeReplay(Replay, NominalEvidence);
        impl InferenceEngine for NativeReplay {
            fn infer(
                &mut self,
                input: InferenceInput<'_>,
            ) -> Result<Vec<EntitySpan>, InferenceError> {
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

        let mut fixture = Fixture::default();
        fixture.push("", "Alice", " témoigne.\n", "person_name");
        fixture.push("", "Claire", " répond.\n", "person_name");
        let hypothesis = |index: usize, role| NominalHypothesis {
            start: fixture.rows[index].start,
            end: fixture.rows[index].end,
            role,
            score: 0.9,
        };
        let pool = NominalEvidence::from_source(
            &fixture.text,
            [
                hypothesis(0, NominalRole::FirstName),
                hypothesis(1, NominalRole::FirstName),
                hypothesis(1, NominalRole::LastName),
            ],
        )
        .unwrap();
        let session = TxtSession::with_seed([42; 32]);
        let make_output = || {
            Replay(Some(NemoOutput {
                profile: NemoProfile::ExperimentalS2,
                llm_enabled: false,
                entities: fixture.rows.clone(),
                evidence: Default::default(),
            }))
        };
        let original = session
            .detect(fixture.text.as_bytes(), &mut make_output())
            .unwrap();
        let enriched = session
            .detect(
                fixture.text.as_bytes(),
                &mut NativeReplay(make_output(), pool),
            )
            .unwrap();
        let pending = enriched.identifier_reviews();
        assert_eq!(count_automatic(&enriched), 0);
        assert_eq!(pending.len(), original.identifier_reviews().len());
        let index = super::DocumentNominalEvidence::from_report(&fixture.text, &enriched);
        assert_eq!(
            index.component_role(&fixture.text, pending[0].span, "person_name"),
            Some(super::Form::Given)
        );
        assert_eq!(
            index.component_role(&fixture.text, pending[1].span, "person_name"),
            None
        );
        assert_eq!(
            index
                .established_component_owners(super::Form::Given, "Alice")
                .count(),
            0
        );
    }

    #[test]
    fn one_locally_unqualified_occurrence_does_not_veto_one_hundred_anchored_full_names() {
        let mut fixture = Fixture::default();
        for index in 0..100 {
            if index == 52 {
                // Incompatible local geometry/role: a full-name surface was
                // observed as one first_name, not established as a full name.
                fixture.push(
                    "",
                    "Éloane Terval",
                    " présente un mémoire.\r\n",
                    "first_name",
                );
            }
            fixture.push(
                if index % 2 == 0 {
                    "Mme\u{a0}"
                } else {
                    "Madame "
                },
                "Éloane Terval",
                " répond.\r\n",
                "person_name",
            );
        }
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 100);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn one_conflicting_full_title_vetoes_the_entire_anchor_not_only_that_row() {
        let mut fixture = Fixture::default();
        for index in 0..101 {
            fixture.push(
                if index == 52 { "M. " } else { "Mme " },
                "Claude Terval",
                " répond.\n",
                "person_name",
            );
        }
        let (_, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 0);
        assert_eq!(report.identifier_reviews().len(), 101);
    }

    #[test]
    fn exact_repeated_full_name_can_anchor_across_two_preserved_civil_title_forms() {
        let mut fixture = Fixture::default();
        fixture.push("Nom complet : ", "Mme Éloane Terval", "\r\n", "person_name");
        fixture.push(
            "",
            "Madame\u{202f}Éloane Terval",
            " précise son propos.\r\n",
            "person_name",
        );
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert!(report.identifier_reviews().is_empty());
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn exact_full_homonyms_explicitly_distinguished_keep_every_protection_in_review() {
        let mut fixture = Fixture::default();
        fixture.push(
            "Mme ",
            "Claude Terval",
            " n’est pas la même personne que Mme ",
            "person_name",
        );
        fixture.push("", "Claude Terval", ".\n", "person_name");
        let (_, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 0);
        assert_eq!(report.identifier_reviews().len(), 2);
    }

    #[test]
    fn compound_titled_surnames_use_an_established_unique_full_owner_not_the_surname_alone() {
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Éloane Le Gall", " parle.\r\n", "person_name");
        for index in 0..50 {
            fixture.push(
                if index % 2 == 0 {
                    "Mme\u{a0}"
                } else {
                    "Madame "
                },
                "Le Gall",
                " répond.\r\n",
                "last_name",
            );
        }
        fixture.push("M. ", "Le Gall", " donne un autre avis.\r\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 51);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn surname_only_does_not_establish_a_holder_even_after_forty_occurrences() {
        let mut fixture = Fixture::default();
        for _ in 0..40 {
            fixture.push("Monsieur ", "Terval", " répond.\n", "last_name");
        }
        let (_, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 0);
        assert_eq!(report.identifier_reviews().len(), 40);
    }

    #[test]
    fn parent_and_child_same_surname_both_keep_their_full_identity_without_short_auto_link() {
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Éloane Le Gall", " parle.\n", "person_name");
        fixture.push(
            "Mme ",
            "Amandine Le Gall",
            ", sa fille, répond.\n",
            "person_name",
        );
        fixture.push("Mme ", "Le Gall", " précise son propos.\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_round_trip(&fixture, &mut session, report);
    }
    #[test]
    fn father_and_two_daughters_allocate_only_the_explicitly_disambiguated_hundred() {
        let mut fixture = Fixture::default();
        fixture.push("Père : Monsieur ", "Abel Varmont", ".\r\n", "person_name");
        fixture.push(
            "Fille : Mademoiselle ",
            "Anaïs Varmont",
            ".\r\n",
            "person_name",
        );
        fixture.push(
            "Fille : Mademoiselle ",
            "Léonie Varmont",
            ".\r\n",
            "person_name",
        );
        for i in 0..100 {
            fixture.push(
                if i % 2 == 0 {
                    "Monsieur "
                } else {
                    "M.\u{202f}"
                },
                "Varmont",
                " confirme.\r\n",
                "last_name",
            );
        }
        for i in 0..5 {
            fixture.push(
                if i % 2 == 0 { "" } else { "Mme " },
                "Varmont",
                " répond.\r\n",
                "last_name",
            );
        }
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 103);
        assert_eq!(report.identifier_reviews().len(), 5);
        let proofs = report.family_attribution_proofs();
        assert_eq!(proofs.len(), 100);
        for proof in proofs {
            assert_eq!(proof.anchor.slice(&fixture.text).unwrap(), "Abel Varmont");
            assert_eq!(proof.span.slice(&fixture.text).unwrap(), "Varmont");
            let evidence = proof.compatibility;
            assert_eq!(
                (
                    evidence.compatible,
                    evidence.incompatible,
                    evidence.indeterminate
                ),
                (1, 2, 0)
            );
        }
        let short_owners = report
            .entities
            .iter()
            .filter_map(|row| row.identity.as_ref())
            .filter(|id| id.form == super::Form::Surname)
            .map(|id| id.canonical.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(short_owners, ["abel varmont"].into_iter().collect());
        // The actual automatic proof (not merely the protection itself)
        // survives the protected snapshot DTO. No detector runs on restore.
        let basis = super::super::ReviewBasis::capture(&report).unwrap();
        let sealed_shape = serde_json::to_vec(&basis).unwrap();
        let basis: super::super::ReviewBasis = serde_json::from_slice(&sealed_shape).unwrap();
        let reopened = basis
            .restore(fixture.text.as_bytes(), &session, &session)
            .unwrap();
        assert_eq!(
            reopened.family_attribution_proofs(),
            report.family_attribution_proofs()
        );

        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn one_unproven_family_role_does_not_veto_one_hundred_compatible_surname_occurrences() {
        let mut fixture = Fixture::default();
        fixture.push("Père : Monsieur ", "Abel Varmont", ".\r\n", "person_name");
        fixture.push("Fille : Madame ", "Léonie Varmont", ".\r\n", "person_name");
        for _ in 0..100 {
            fixture.push("Père : M. ", "Varmont", ".\r\n", "last_name");
        }
        fixture.push("Fils : Monsieur ", "Varmont", ".\r\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 102);
        assert_eq!(report.identifier_reviews().len(), 1);
        assert_eq!(report.family_attribution_proofs().len(), 100);
        for proof in report.family_attribution_proofs() {
            assert!(proof.compatibility.role_corroborated);
            assert_eq!(proof.anchor.slice(&fixture.text).unwrap(), "Abel Varmont");
        }
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn written_role_without_qualification_cannot_fall_back_to_the_sole_legacy_owner() {
        for anchor_prefix in ["Monsieur ", "Père : Monsieur "] {
            let mut fixture = Fixture::default();
            fixture.push(anchor_prefix, "Abel Varmont", ".\n", "person_name");
            fixture.push("Fils : M. ", "Varmont", ".\n", "last_name");
            fixture.push("M. ", "Varmont", " confirme.\n", "last_name");
            let (mut session, report) = fixture.inspect();
            assert_eq!(count_automatic(&report), 2);
            assert_eq!(report.identifier_reviews().len(), 1);
            assert_round_trip(&fixture, &mut session, report);
        }
    }

    #[test]
    fn separate_family_roles_keep_the_full_identity_and_leave_the_short_owner_unresolved() {
        let mut fixture = Fixture::default();
        fixture.push("Père : Monsieur ", "Abel Varmont", ".\n", "person_name");
        fixture.push("Fils : M. ", "Abel Varmont", ".\n", "person_name");
        fixture.push("Père : M. ", "Varmont", ".\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert!(report.entities.iter().all(|row| {
            row.identity.as_ref().is_some_and(|identity| {
                identity.canonical == "abel varmont" && identity.form == super::Form::Full
            })
        }));
        assert_eq!(report.identifier_reviews().len(), 1);
        assert!(report.family_attribution_proofs().is_empty());
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn identical_family_headings_do_not_reuse_the_owner_in_the_next_frame() {
        let mut fixture = Fixture::default();
        fixture.push(
            "Foyer : A\r\nPère : Monsieur ",
            "Abel Varmont",
            ".\r\n",
            "person_name",
        );
        fixture.push("Père : M. ", "Varmont", ".\r\n", "last_name");
        fixture.push("Foyer : A\r\nPère : M. ", "Varmont", ".\r\n", "last_name");
        fixture.push("Relation : B\nPère : M. ", "Varmont", ".\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert_eq!(report.identifier_reviews().len(), 2);
        let proofs = report.family_attribution_proofs();
        assert_eq!(proofs.len(), 1);
        assert!(proofs[0].compatibility.role_corroborated);
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn immediately_possessed_family_role_is_unresolved_but_other_occurrences_stay_automatic() {
        let mut fixture = Fixture::default();
        fixture.push("Père : Monsieur ", "Abel Varmont", ".\n", "person_name");
        fixture.push("Son fils, M. ", "Varmont", " téléphone.\n", "last_name");
        fixture.push("M. ", "Varmont", " répond.\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        let pending = report.identifier_reviews();
        assert_eq!(pending.len(), 1);
        assert!(fixture.text[..pending[0].span.start].ends_with("Son fils, M. "));
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn diagnostic_distinguishes_shared_frame_conflict_from_unknown_frame() {
        let mut fixture = Fixture::default();
        fixture.push(
            "Foyer : A\nPère : Monsieur ",
            "Abel Varmont",
            ".\n",
            "person_name",
        );
        fixture.push("Fils : M. ", "Varmont", ".\n", "last_name");
        fixture.push("Foyer : B\nFils : M. ", "Varmont", ".\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 1);
        assert_eq!(report.identifier_reviews().len(), 2);
        let family = super::FamilyOwners::build(
            &fixture.text,
            &report,
            &Default::default(),
            &Default::default(),
        );
        for (index, item) in report.identifier_reviews().iter().enumerate() {
            let (title, title_start, _) = super::short_or_full_title(&fixture.text, item.span);
            let (proof, owner) = family.assess(&fixture.text, "Varmont", title, title_start);
            assert!(owner.is_none());
            assert_eq!(proof.compatible, 1, "role never excludes an owner");
            assert_eq!(proof.family_role_conflict, index == 0);
            assert_eq!(proof.family_role_indeterminate, index == 1);
            assert!(!proof.nominal_component_conflict);
        }
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn short_given_name_cannot_borrow_a_parent_owner_through_a_family_role() {
        for before in ["Fils : ", "Son fils : ", "Son fils (", "Fils :\r\n- "] {
            for label in ["person_name", "first_name", "last_name"] {
                let mut fixture = Fixture::default();
                fixture.push("Père : Monsieur ", "Abel Varmont", ".\r\n", "person_name");
                let suffix = if before.ends_with('(') {
                    ") téléphone.\r\n"
                } else {
                    " téléphone.\r\n"
                };
                for _ in 0..2 {
                    fixture.push(before, "Abel", suffix, label);
                }
                fixture.push("", "Abel", " répond à son avocat.\r\n", "person_name");
                let span = |i: usize| super::ByteSpan {
                    start: fixture.rows[i].start,
                    end: fixture.rows[i].end,
                };
                let ambiguous = [span(1), span(2)];
                let ordinary = span(3);
                let (mut session, mut report) = fixture.inspect();
                assert_eq!(count_automatic(&report), 2, "{before:?}, {label}");
                assert_eq!(
                    report
                        .identifier_reviews()
                        .iter()
                        .map(|row| row.span)
                        .collect::<Vec<_>>(),
                    ambiguous,
                    "{before:?}, {label}",
                );
                let plan = session
                    .prepare_review(fixture.text.as_bytes(), &mut report)
                    .unwrap();
                assert_eq!(plan.pending.len(), 2);
                for (row, span) in plan.pending.iter().zip(ambiguous) {
                    assert_eq!(row.span, span);
                    assert!(row.candidates.is_empty(), "{before:?}, {label}");
                }
                #[cfg(feature = "identity-diagnostics")]
                {
                    use super::super::nemo_exact_group_research::{
                        ExactPersonGroupVeto, exact_person_groups_in_prepared_review,
                    };
                    let groups =
                        exact_person_groups_in_prepared_review(&fixture.text, &report, &plan)
                            .unwrap();
                    for span in ambiguous {
                        assert!(
                            groups
                                .iter()
                                .any(|group| group.members.iter().any(|member| member.span
                                    == span
                                    && member
                                        .vetoes
                                        .contains(&ExactPersonGroupVeto::UnresolvedFamilyRole))),
                            "{before:?}, {label}"
                        );
                    }
                }
                let original = report.clone();
                assert!(matches!(
                    session.rewrite(fixture.text.as_bytes(), original.clone()),
                    Err(crate::txt::TxtError::ReviewRequired),
                ));
                report
                    .resolve_export_review(
                        fixture.text.as_bytes(),
                        &plan,
                        &[ReviewDecision::Mask; 2],
                        &original,
                    )
                    .unwrap();
                let result = session.rewrite(fixture.text.as_bytes(), report).unwrap();
                let exported = std::str::from_utf8(&result.bytes).unwrap();
                let replacement = |span| {
                    result
                        .replacement_spans()
                        .iter()
                        .find(|row| row.source == span)
                        .unwrap()
                        .output
                        .slice(exported)
                        .unwrap()
                };
                for span in ambiguous {
                    assert_ne!(replacement(span), "Abel");
                    assert_ne!(replacement(span), replacement(ordinary));
                }
                assert_eq!(
                    result.restore(exported).plain_text.as_bytes(),
                    fixture.text.as_bytes()
                );
            }
        }
    }

    #[test]
    fn bounded_family_role_grammar_covers_lists_possessives_lf_crlf_and_multiple_fields() {
        for before in [
            "Son fils : M. ",
            "Son fils M. ",
            "Sa mère : M. ",
            "- Fils : M. ",
            "Fils :\nM. ",
            "Fils :\r\nM. ",
            "Son fils :\r\nM. ",
            "Père : premier intervenant; Fils : M. ",
            "Père : premier intervenant Fils : M. ",
            "Frère : M. ",
        ] {
            let mut fixture = Fixture::default();
            fixture.push("Père : Monsieur ", "Abel Varmont", ".\r\n", "person_name");
            fixture.push(before, "Varmont", " téléphone.\r\n", "last_name");
            fixture.push("M. ", "Varmont", " répond.\r\n", "person_name");
            let (mut session, report) = fixture.inspect();
            assert_eq!(count_automatic(&report), 2, "{before:?}");
            assert_eq!(report.identifier_reviews().len(), 1, "{before:?}");
            assert_round_trip(&fixture, &mut session, report);
        }
    }

    #[test]
    fn parenthetical_roles_and_wrapped_role_lists_do_not_borrow_legacy_owner() {
        for (before, after) in [
            ("Son fils (M. ", ") téléphone.\n"),
            ("Son fils — M. ", " — téléphone.\n"),
            ("Fils :\r\n  - M. ", " téléphone.\n"),
            ("Fils :\n• Monsieur ", " téléphone.\n"),
        ] {
            let mut fixture = Fixture::default();
            fixture.push("Père : Monsieur ", "Abel Varmont", ".\n", "person_name");
            fixture.push(before, "Varmont", after, "last_name");
            fixture.push("M. ", "Varmont", " confirme.\n", "person_name");
            let (mut session, report) = fixture.inspect();
            assert_eq!(count_automatic(&report), 2, "{before:?}");
            assert_eq!(report.identifier_reviews().len(), 1, "{before:?}");
            assert_round_trip(&fixture, &mut session, report);
        }
    }

    #[test]
    fn unrelated_parenthesis_or_list_does_not_invent_family_context() {
        let mut fixture = Fixture::default();
        fixture.push("Père : Monsieur ", "Abel Varmont", ".\n", "person_name");
        fixture.push(
            "Annexe : pour mémoire (M. ",
            "Varmont",
            ").\n",
            "person_name",
        );
        fixture.push("Liste :\n- M. ", "Varmont", ".\n", "person_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 3);
        assert!(report.identifier_reviews().is_empty());
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn structured_sibling_role_can_corroborate_only_with_a_matching_local_anchor() {
        let mut fixture = Fixture::default();
        fixture.push("Frère : Monsieur ", "Abel Varmont", ".\n", "person_name");
        fixture.push("- Frère : M. ", "Varmont", ".\n", "last_name");
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert!(report.identifier_reviews().is_empty());
        assert_eq!(report.family_attribution_proofs().len(), 1);
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn candidate_family_owner_requires_the_specific_established_compatible_anchor() {
        let mut fixture = Fixture::default();
        fixture.push(
            "Foyer : A\nPère : M. ",
            "Abel Varmont",
            ".\n",
            "person_name",
        );
        fixture.push("Mère : Mme ", "Léonie Varmont", ".\n", "person_name");
        fixture.push("Père : M. ", "Varmont", ".\n", "last_name");
        fixture.push("Foyer : B\nPère : M. ", "Varmont", ".\n", "last_name");
        fixture.push("", "Varmont", " téléphone.\n", "last_name");
        let spans = fixture.rows[2..]
            .iter()
            .map(|row| super::ByteSpan {
                start: row.start,
                end: row.end,
            })
            .collect::<Vec<_>>();
        let (_session, report) = fixture.inspect();
        let family = super::FamilyOwners::build(
            &fixture.text,
            &report,
            &Default::default(),
            &Default::default(),
        );
        let eligible = |index: usize, owner| {
            let (title, start, _) = super::short_or_full_title(&fixture.text, spans[index]);
            family.candidate_owner_compatibility(&fixture.text, "Varmont", title, start, owner)
        };
        assert!(eligible(0, "abel varmont"));
        assert!(!eligible(0, "léonie varmont"));
        assert!(!eligible(1, "abel varmont"));
        assert!(!eligible(1, "léonie varmont"));
        assert!(eligible(2, "abel varmont"));
        assert!(eligible(2, "léonie varmont"));
        assert!(!eligible(2, "hugo varmont"));
    }

    #[test]
    fn named_local_field_blocks_an_incompatible_automatic_role_only_at_that_occurrence() {
        for (
            disputed,
            wrong_prefix,
            wrong_label,
            confirmed_prefix,
            confirmed_label,
            ordinary_prefix,
        ) in [
            (
                "Alice",
                "Nom de famille : ",
                "first_name",
                "Prénom : ",
                "last_name",
                "",
            ),
            (
                "Varmont",
                "Prénom : ",
                "last_name",
                "Nom de famille : Mme ",
                "first_name",
                "Mme ",
            ),
        ] {
            let mut fixture = Fixture::default();
            fixture.push("Mme ", "Alice Varmont", ".\n", "person_name");
            fixture.push(wrong_prefix, disputed, ".\n", wrong_label);
            fixture.push(confirmed_prefix, disputed, ".\n", confirmed_label);
            fixture.push(ordinary_prefix, disputed, " téléphone.\n", "person_name");
            let (mut session, report) = fixture.inspect();
            assert_eq!(count_automatic(&report), 3);
            assert_eq!(report.identifier_reviews().len(), 1);
            assert!(
                fixture.text[..report.identifier_reviews()[0].span.start].ends_with(wrong_prefix)
            );
            assert_round_trip(&fixture, &mut session, report);
        }
    }

    #[test]
    fn direct_named_fields_scope_local_choices_without_assigning_dual_role_spelling() {
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Claire Varmont", ".\n", "person_name");
        fixture.push("Mme ", "Aline Claire", ".\n", "person_name");
        fixture.push("Prénom : ", "Claire", ".\n", "last_name");
        fixture.push("Nom de famille : M. ", "Claire", ".\n", "first_name");
        fixture.push("", "Claire", " parle.\n", "person_name");
        let (_session, report) = fixture.inspect();
        let pending = report.identifier_reviews();
        assert_eq!(count_automatic(&report), 2);
        assert_eq!(pending.len(), 3);
        let index = super::DocumentNominalEvidence::from_report(&fixture.text, &report);
        assert!(index.has_strong_conflict("Claire"));
        assert_eq!(
            index.component_role_for_review(&fixture.text, pending[0].span, "last_name"),
            Some(super::Form::Given)
        );
        assert_eq!(
            index.component_role_for_review(&fixture.text, pending[1].span, "first_name"),
            Some(super::Form::Surname)
        );
        assert_eq!(
            index.component_role_for_review(&fixture.text, pending[2].span, "person_name"),
            None
        );
    }

    #[test]
    fn exact_written_given_field_resolves_a_plausible_but_unconfirmed_opposite_role() {
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Claire Varmont", ".\n", "person_name");
        fixture.push("", "Aline Claire", ".\n", "person_name");
        fixture.push("Prénom : ", "Claire", "\r\n", "last_name");
        fixture.push("", "Claire", " parle.\n", "person_name");
        let written = super::ByteSpan {
            start: fixture.rows[2].start,
            end: fixture.rows[2].end,
        };
        let ambiguous = super::ByteSpan {
            start: fixture.rows[3].start,
            end: fixture.rows[3].end,
        };
        let (mut session, report) = inspect_with_c11_pool(&fixture);
        let (_, without_c11_pool) = fixture.inspect();
        assert!(
            without_c11_pool
                .identifier_reviews()
                .iter()
                .any(|row| row.span == written)
        );
        let resolved = report
            .entities
            .iter()
            .find(|row| row.span == written)
            .expect("an exact documented role with an established owner");
        assert!(resolved.identity.as_ref().is_some_and(|id|
            id.form == super::Form::Given && id.canonical == "claire varmont"
        ));
        assert!(
            report
                .identifier_reviews()
                .iter()
                .any(|row| row.span == ambiguous)
        );
        let index = super::DocumentNominalEvidence::from_report(&fixture.text, &report);
        assert!(index.has_possible_role_conflict("Claire"));
        assert!(!index.has_strong_conflict("Claire"));
        assert_round_trip(&fixture, &mut session, report);
    }

    #[test]
    fn title_geometry_and_competing_roles_offer_only_a_local_review_candidate() {
        let mut fixture = Fixture::default();
        fixture.push("M. ", "Abel Varmont", ".\r\n", "person_name");
        fixture.push("Mme ", "Léonie Varmont", ".\r\n", "person_name");
        fixture.push("M. ", "Varmont Dorval", ".\r\n", "person_name");
        fixture.push("", "Monsieur Varmont", " téléphone.\r\n", "person_name");
        fixture.push("M. ", "Varmont", " s’exprime.\r\n", "last_name");
        fixture.push("Fils : M. ", "Varmont", " a téléphoné.\r\n", "last_name");
        let (mut session, mut report) = inspect_with_c11_pool(&fixture);
        let (legacy, mut report_without_c11) = fixture.inspect();
        let legacy_plan = legacy
            .prepare_review(fixture.text.as_bytes(), &mut report_without_c11)
            .unwrap();
        assert!(
            legacy_plan
                .pending
                .iter()
                .all(|row| row.candidates.is_empty())
        );
        assert_eq!(count_automatic(&report), 3);
        assert_eq!(report.identifier_reviews().len(), 3);
        let plan = session
            .prepare_review(fixture.text.as_bytes(), &mut report)
            .unwrap();
        for row in &plan.pending[..2] {
            assert_eq!(row.span.slice(&fixture.text).unwrap(), "Varmont");
            assert_eq!(row.candidates.len(), 1);
            let option = &row.candidates[0];
            assert_eq!(option.original, "Abel Varmont");
            assert!(option.compatible);
            assert!(option.individual_only);
        }
        assert!(plan.pending[2].candidates.is_empty());
        assert!(matches!(
            session.rewrite(fixture.text.as_bytes(), report.clone()),
            Err(crate::txt::TxtError::ReviewRequired)
        ));
        let before = report.clone();
        report
            .resolve_export_review(
                fixture.text.as_bytes(),
                &plan,
                &[
                    ReviewDecision::Link { candidate: 0 },
                    ReviewDecision::Mask,
                    ReviewDecision::Mask,
                ],
                &before,
            )
            .unwrap();
        let output = session.rewrite(fixture.text.as_bytes(), report).unwrap();
        let rendered = std::str::from_utf8(&output.bytes).unwrap();
        assert!(rendered.contains("Monsieur "));
        assert_eq!(
            output.restore(rendered).plain_text.as_bytes(),
            fixture.text.as_bytes()
        );
    }

    #[cfg(feature = "identity-diagnostics")]
    #[test]
    fn v4_offers_a_confirmable_subset_without_assigning_the_unresolved_family_member() {
        use crate::txt::nemo_exact_group_research::{
            exact_person_groups_in_prepared_review, existing_owner_groups,
        };
        for repetitions in [3, 100] {
            let mut fixture = Fixture::default();
            fixture.push("M. ", "Abel Varmont", ".\r\n", "person_name");
            fixture.push("Mme ", "Léonie Varmont", ".\r\n", "person_name");
            fixture.push("", "Varmont Dorval", ".\r\n", "person_name");
            for i in 0..repetitions {
                let title = if i % 2 == 0 {
                    "Monsieur Varmont"
                } else {
                    "M. Varmont"
                };
                fixture.push("", title, " s’exprime.\r\n", "person_name");
            }
            fixture.push("Fils : M. ", "Varmont", " téléphone.\r\n", "last_name");
            let (mut session, mut report) = inspect_with_c11_pool(&fixture);
            let plan = session
                .prepare_review(fixture.text.as_bytes(), &mut report)
                .unwrap();
            let scoped = |n: usize| super::ByteSpan {
                start: fixture.rows[n].start,
                end: fixture.rows[n].end,
            };
            let ambiguous = scoped(3 + repetitions);
            let defaults = vec![ReviewDecision::Automatic; plan.pending.len()];
            let groups = existing_owner_groups(
                &fixture.text,
                &report,
                &plan,
                &defaults,
                &Default::default(),
            )
            .unwrap();
            let selected = groups
                .iter()
                .find(|group| group.len() == repetitions)
                .expect("same compatible owner, explicitly confirmable");
            let initially =
                exact_person_groups_in_prepared_review(&fixture.text, &report, &plan).unwrap();
            assert!(
                !initially
                    .iter()
                    .any(|g| g.vetoes.is_empty() && g.members.len() >= repetitions)
            );
            eprintln!(
                "C11_ITER synthetic=surname pending={} automatic={} old_usable={} new_usable={} selected={} confirmations=1",
                plan.pending.len(),
                count_automatic(&report),
                initially.iter().filter(|g| g.vetoes.is_empty()).count(),
                groups.len(),
                selected.len()
            );
            assert!(
                groups
                    .iter()
                    .flatten()
                    .all(|member| member.span != ambiguous)
            );
            let proposed = initially
                .iter()
                .flat_map(|group| group.members.iter().map(|member| member.span))
                .chain(groups.iter().flatten().map(|member| member.span))
                .collect::<std::collections::BTreeSet<_>>();
            let omissions = crate::txt::nemo_exact_group_research::exact_group_entry_census(
                &fixture.text,
                &report,
                &plan,
                &proposed,
            )
            .unwrap();
            assert_eq!(
                omissions.values().sum::<usize>() + proposed.len(),
                plan.pending.len()
            );
            assert!(matches!(
                session.rewrite(fixture.text.as_bytes(), report.clone()),
                Err(crate::txt::TxtError::ReviewRequired)
            ));

            let mut decisions = defaults.clone();
            let index = plan
                .pending
                .iter()
                .position(|row| row.span == selected[0].span)
                .unwrap();
            decisions[index] = ReviewDecision::Link {
                candidate: selected[0].candidate,
            };
            let after_one = existing_owner_groups(
                &fixture.text,
                &report,
                &plan,
                &decisions,
                &Default::default(),
            )
            .unwrap();
            assert!(after_one.iter().any(|group| group.len() == repetitions - 1));
            assert_eq!(
                groups,
                existing_owner_groups(
                    &fixture.text,
                    &report,
                    &plan,
                    &defaults,
                    &Default::default()
                )
                .unwrap()
            );

            let mut approved = report.clone();
            let choices = plan
                .pending
                .iter()
                .map(|row| {
                    selected
                        .iter()
                        .find(|member| member.span == row.span)
                        .map_or(ReviewDecision::Mask, |member| ReviewDecision::Link {
                            candidate: member.candidate,
                        })
                })
                .collect::<Vec<_>>();
            approved
                .resolve_export_review(fixture.text.as_bytes(), &plan, &choices, &report)
                .unwrap();
            let exported = session.rewrite(fixture.text.as_bytes(), approved).unwrap();
            let rendered = std::str::from_utf8(&exported.bytes).unwrap();
            assert!(!rendered.contains("Varmont"));
            assert_eq!(
                exported.restore(rendered).plain_text.as_bytes(),
                fixture.text.as_bytes()
            );
        }
    }

    #[cfg(feature = "identity-diagnostics")]
    #[test]
    fn v4_confirmed_given_role_unlocks_a_second_review_round_and_undo_retracts_it() {
        use crate::txt::nemo_exact_group_research::existing_owner_groups;
        let mut fixture = Fixture::default();
        fixture.push("Mme ", "Claire Varmont", ".\r\n", "person_name");
        fixture.push("", "Aline Claire", ".\r\n", "person_name");
        for _ in 0..3 {
            fixture.push("La personne prénommée ", "Claire", ".\r\n", "person_name");
        }
        fixture.push("", "Claire", " parle.\r\n", "person_name");
        fixture.push(
            "La personne n’est pas prénommée ",
            "Claire",
            ".\r\n",
            "person_name",
        );
        let (session, mut report) = inspect_with_c11_pool(&fixture);
        let plan = session
            .prepare_review(fixture.text.as_bytes(), &mut report)
            .unwrap();
        let indices: Vec<_> = (2..5)
            .map(|row| {
                plan.pending
                    .iter()
                    .position(|p| p.span.start == fixture.rows[row].start)
                    .unwrap()
            })
            .collect();
        assert!(
            indices
                .iter()
                .all(|i| plan.pending[*i].candidates.len() == 1)
        );
        for row in &fixture.rows[5..=6] {
            assert!(
                plan.pending
                    .iter()
                    .find(|p| p.span.start == row.start)
                    .unwrap()
                    .candidates
                    .is_empty()
            );
        }
        let initial = vec![ReviewDecision::Automatic; plan.pending.len()];
        let groups = |decisions: &[ReviewDecision]| {
            existing_owner_groups(
                &fixture.text,
                &report,
                &plan,
                decisions,
                &Default::default(),
            )
            .unwrap()
        };
        assert!(groups(&initial).is_empty());
        let mut chosen = initial.clone();
        chosen[indices[0]] = ReviewDecision::Link { candidate: 0 };
        let proposals = groups(&chosen);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].len(), 2);
        for member in &proposals[0] {
            chosen[plan
                .pending
                .iter()
                .position(|p| p.span == member.span)
                .unwrap()] = ReviewDecision::Link {
                candidate: member.candidate,
            };
        }
        assert!(
            groups(&chosen).is_empty(),
            "fixed point after explicit confirmations"
        );
        assert!(
            groups(&initial).is_empty(),
            "undo discards all dependent proposals"
        );
        assert!(
            plan.pending
                .iter()
                .all(|p| p.span != proposals[0][0].span || p.candidates[0].compatible)
        );
        eprintln!(
            "C11_ITER synthetic=given pending={} automatic={} before_groups=0 after_groups={} selected={} confirmations=2",
            plan.pending.len(),
            count_automatic(&report),
            proposals.len(),
            proposals[0].len()
        );
    }

    #[cfg(feature = "identity-diagnostics")]
    #[test]
    fn birth_list_role_is_review_only_and_scoped_to_compatible_short_references() {
        use super::{ByteSpan, DocumentNominalEvidence};
        use crate::txt::nemo_exact_group_research::exact_person_groups_in_prepared_review;
        let mut fixture = Fixture::default();
        fixture.push("- ", "Claire", ", Jeanne ", "person_name");
        fixture.push(
            "",
            "Varmont",
            " née le 12 janvier 2007 à Lyon.\r\n",
            "last_name",
        );
        fixture.push("", "Varmont Claire", ".\r\n", "person_name");
        for _ in 0..3 {
            fixture.push(
                "Le dossier de ",
                "Claire",
                " est arrivé.\r\n",
                "person_name",
            );
        }
        fixture.push("Mme ", "Claire", " témoigne.\r\n", "person_name");
        fixture.push("Nom de famille : ", "Claire", "\r\n", "last_name");
        fixture.push("Courrier de ", "Claire Varmont", ".\r\n", "person_name");
        fixture.push(
            "Identité : ",
            "Varmont Claire",
            " née le 12 janvier 2007.\r\n",
            "person_name",
        );
        let (mut session, mut report) = inspect_with_c11_pool(&fixture);
        let plan = session
            .prepare_review(fixture.text.as_bytes(), &mut report)
            .unwrap();
        let evidence = DocumentNominalEvidence::from_report(&fixture.text, &report);
        let span = |i: usize| ByteSpan {
            start: fixture.rows[i].start,
            end: fixture.rows[i].end,
        };
        for i in 3..6 {
            assert!(evidence.declared_given_for_review(&fixture.text, span(i)));
        }
        for i in 6..8 {
            assert!(!evidence.declared_given_for_review(&fixture.text, span(i)));
        }
        let groups = exact_person_groups_in_prepared_review(&fixture.text, &report, &plan).unwrap();
        assert!(groups.iter().any(|group| group.vetoes.is_empty()
            && group.explicit_selection
            && (3..6).all(|i| {
                group
                    .members
                    .iter()
                    .any(|member| member.span == span(i) && member.vetoes.is_empty())
            })));
        assert!((3..6).all(|i| plan.pending.iter().any(|row| row.span == span(i))));

        use crate::txt::nemo_exact_group_research::{
            draft_identity_groups, validate_draft_identity_links,
        };
        use crate::txt::{MappingEdit, MappingTarget, ReviewDecision};
        let anchor = span(3);
        let index = plan
            .pending
            .iter()
            .position(|row| row.span == anchor)
            .unwrap();
        let mut decisions = vec![ReviewDecision::Automatic; plan.pending.len()];
        decisions[index] = ReviewDecision::Separate;
        let target = MappingTarget::New { anchor };
        let manual = vec![MappingEdit {
            span: anchor,
            target: target.clone(),
        }];
        let groups = draft_identity_groups(
            &fixture.text,
            &report,
            &plan,
            &decisions,
            &manual,
            &Default::default(),
        )
        .unwrap();
        let group = groups.iter().find(|group| group.target == target).unwrap();
        assert!(group.members.contains(&span(4)) && group.members.contains(&span(5)));
        assert!(group.members.contains(&span(8)) && group.members.contains(&span(9)));
        assert!(
            !group.members.contains(&span(2)),
            "unconfirmed reversal without the birth date"
        );
        let selected = [span(4), span(8), span(9)];
        let links: Vec<_> = selected
            .iter()
            .map(|&span| MappingEdit {
                span,
                target: target.clone(),
            })
            .collect();
        let mut choices = decisions.clone();
        for selected in selected {
            choices[plan
                .pending
                .iter()
                .position(|row| row.span == selected)
                .unwrap()] = ReviewDecision::Separate;
        }
        validate_draft_identity_links(
            &fixture.text,
            &report,
            &plan,
            &choices,
            &manual,
            &links,
            &Default::default(),
        )
        .unwrap();
        let mut approved = report.clone();
        approved
            .resolve_export_review(fixture.text.as_bytes(), &plan, &choices, &report)
            .unwrap();
        let mapping: Vec<_> = manual.iter().chain(&links).cloned().collect();
        approved.apply_mapping(&plan, &mapping).unwrap();
        approved
            .apply_c11_declared_name_forms(&fixture.text, &report, &links)
            .unwrap();
        use super::Form;
        assert_eq!(
            approved.review_choices[&span(3)].owner_and_form().1,
            Form::Given
        );
        assert_eq!(
            approved.review_choices[&span(8)].owner_and_form().1,
            Form::Full
        );
        assert_eq!(
            approved.review_choices[&span(9)].owner_and_form().1,
            Form::Reversed
        );
        let result = session.rewrite(fixture.text.as_bytes(), approved).unwrap();
        let restored = TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(std::str::from_utf8(&result.bytes).unwrap());
        assert_eq!(restored.plain_text.as_bytes(), fixture.text.as_bytes());
        let edit = MappingEdit {
            span: span(4),
            target,
        };
        decisions[plan
            .pending
            .iter()
            .position(|row| row.span == span(4))
            .unwrap()] = ReviewDecision::Separate;
        assert!(
            validate_draft_identity_links(
                &fixture.text,
                &report,
                &plan,
                &decisions,
                &manual,
                std::slice::from_ref(&edit),
                &Default::default()
            )
            .is_ok()
        );
        assert!(
            validate_draft_identity_links(
                &fixture.text,
                &report,
                &plan,
                &decisions,
                &[],
                &[edit],
                &Default::default()
            )
            .is_err()
        );

        // A second written declaration of a different holder with the same
        // given name invalidates the collective role hypothesis.
        let short = span(3);
        fixture.push("- ", "Claire", " ", "first_name");
        fixture.push(
            "",
            "Morval",
            " née le 8 mars 2009 à Lille.\r\n",
            "last_name",
        );
        let (_, report) = inspect_with_c11_pool(&fixture);
        let evidence = DocumentNominalEvidence::from_report(&fixture.text, &report);
        assert!(!evidence.declared_given_for_review(&fixture.text, short));
    }

    #[cfg(feature = "identity-diagnostics")]
    #[test]
    fn vnext_newly_created_anchor_supplies_candidates_and_revocation_is_fail_closed() {
        use crate::txt::nemo_exact_group_research::{
            draft_identity_groups, validate_draft_identity_links,
        };
        use crate::txt::{MappingEdit, MappingTarget};
        let mut fixture = Fixture::default();
        for tail in [" comparaît.\r\n", " témoigne.\r\n", " répond.\r\n"] {
            fixture.push("", "Éloane Morval", tail, "person_name");
        }
        let (mut session, mut report) = inspect_with_c11_pool(&fixture);
        let source = fixture.text.as_bytes();
        let plan = session.prepare_review(source, &mut report).unwrap();
        assert_eq!(plan.pending.len(), 3);
        assert!(plan.pending.iter().all(|row| row.candidates.is_empty()));
        let mut decisions = [ReviewDecision::Automatic; 3];
        let none = Default::default();
        let groups = |decisions: &[ReviewDecision], mapping: &[MappingEdit]| {
            draft_identity_groups(&fixture.text, &report, &plan, decisions, mapping, &none).unwrap()
        };
        assert!(groups(&decisions, &[]).is_empty());
        let target = MappingTarget::New {
            anchor: plan.pending[0].span,
        };
        let manual = [MappingEdit {
            span: plan.pending[0].span,
            target: target.clone(),
        }];
        decisions[0] = ReviewDecision::Separate;
        let found = groups(&decisions, &manual);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].members,
            vec![plan.pending[1].span, plan.pending[2].span]
        );
        let proof: Vec<_> = found[0]
            .members
            .iter()
            .map(|span| MappingEdit {
                span: *span,
                target: target.clone(),
            })
            .collect();

        decisions[1] = ReviewDecision::Separate;
        let after_one = draft_identity_groups(
            &fixture.text,
            &report,
            &plan,
            &decisions,
            &manual,
            &std::collections::BTreeSet::from([plan.pending[1].span]),
        )
        .unwrap();
        assert_eq!(after_one[0].members, vec![plan.pending[2].span]);
        decisions[2] = ReviewDecision::Separate;
        assert!(
            groups(&decisions, &manual).is_empty(),
            "selected links leave no extra suggestion"
        );
        let validate =
            |decisions: &[ReviewDecision],
             anchors: &[MappingEdit],
             links: &[MappingEdit],
             unavailable: &std::collections::BTreeSet<super::ByteSpan>| {
                validate_draft_identity_links(
                    &fixture.text,
                    &report,
                    &plan,
                    decisions,
                    anchors,
                    links,
                    unavailable,
                )
            };
        validate(&decisions, &manual, &proof, &none).unwrap();
        assert!(
            validate(&decisions, &[], &proof, &none).is_err(),
            "anchor revoked"
        );
        assert!(
            validate(
                &decisions,
                &manual,
                &proof,
                &std::collections::BTreeSet::from([plan.pending[0].span])
            )
            .is_err()
        );
        let wrong = [MappingEdit {
            span: plan.pending[0].span,
            target: MappingTarget::Replacement {
                anchor: plan.pending[0].span,
                generation: 1,
                alias: Some("Camille Durand".into()),
            },
        }];
        assert!(
            validate(&decisions, &wrong, &proof, &none).is_err(),
            "anchor edited"
        );
        let mut reviewed = report.clone();
        reviewed
            .resolve_export_review(source, &plan, &decisions, &report)
            .unwrap();
        let all: Vec<_> = manual.iter().chain(&proof).cloned().collect();
        reviewed.apply_mapping(&plan, &all).unwrap();
        let exported = session.rewrite(source, reviewed).unwrap();
        let rendering = std::str::from_utf8(&exported.bytes).unwrap();
        assert!(!rendering.contains("Éloane Morval"));
        assert_eq!(exported.restore(rendering).plain_text.as_bytes(), source);
    }

    #[cfg(feature = "identity-diagnostics")]
    #[test]
    fn vnext_documentary_homonyms_and_explicit_split_suspend_new_draft_candidates() {
        use crate::txt::nemo_exact_group_research::draft_identity_groups;
        use crate::txt::{MappingEdit, MappingTarget};
        for explicit in [false, true] {
            let mut fixture = Fixture::default();
            fixture.push(
                "",
                "Éloane Morval",
                if explicit {
                    ", distincte de "
                } else {
                    " arrive.\r\n"
                },
                "person_name",
            );
            fixture.push("", "Éloane Morval", ".\r\n", "person_name");
            fixture.push("", "Éloane Morval", " revient.\r\n", "person_name");
            let (session, mut report) = inspect_with_c11_pool(&fixture);
            let plan = session
                .prepare_review(fixture.text.as_bytes(), &mut report)
                .unwrap();
            assert_eq!(plan.pending.len(), 3);
            let span = plan.pending[0].span;
            let manual = [MappingEdit {
                span,
                target: MappingTarget::New { anchor: span },
            }];
            let mut decisions = [
                ReviewDecision::Separate,
                ReviewDecision::Automatic,
                ReviewDecision::Automatic,
            ];
            if !explicit {
                decisions[1] = ReviewDecision::Separate;
            }
            assert!(
                draft_identity_groups(
                    &fixture.text,
                    &report,
                    &plan,
                    &decisions,
                    &manual,
                    &Default::default()
                )
                .unwrap()
                .is_empty()
            );
        }
    }

    #[test]
    fn same_title_father_and_son_or_unknown_title_owner_remain_actual_competitors() {
        for (other_title, role) in [("M. ", "Fils : "), ("", "Autre personne : ")] {
            let mut fixture = Fixture::default();
            fixture.push("Père : Monsieur ", "Abel Varmont", ".\n", "person_name");
            fixture.push(
                &format!("{role}{other_title}"),
                "Hugo Varmont",
                ".\n",
                "person_name",
            );
            for _ in 0..2 {
                fixture.push("Père : M. ", "Varmont", ".\n", "last_name");
            }
            let (_, report) = fixture.inspect();
            assert!(report.entities.iter().all(|row| {
                row.identity
                    .as_ref()
                    .is_none_or(|id| id.form != super::Form::Surname)
            }));
            assert_eq!(
                report.identifier_reviews().len(),
                if other_title.is_empty() { 3 } else { 2 }
            );
        }
    }

    #[test]
    fn first_and_last_role_conflict_cannot_be_removed_by_shared_surname_title() {
        let mut fixture = Fixture::default();
        fixture.push("Monsieur ", "Abel Martin", " s’exprime.\n", "person_name");
        fixture.push("Madame ", "Léonie Martin", " confirme.\n", "person_name");
        fixture.push("Monsieur ", "Martin Dorval", " répond.\n", "person_name");
        fixture.push("Monsieur ", "Martin", " signe.\n", "last_name");
        fixture.push("", "Martin", " ajoute un mot.\n", "first_name");
        let (_, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 3);
        assert_eq!(report.identifier_reviews().len(), 2);
    }
    #[test]
    fn separate_line_title_does_not_authorize_automatic_short_link() {
        let mut fixture = Fixture::default();
        fixture.push("Monsieur ", "Abel Varmont", ".\r\n", "person_name");
        fixture.push("Monsieur ", "Varmont", " confirme.\r\n", "last_name");
        for prefix in ["Mme\n", "Monsieur\r\n", "M.\n"] {
            fixture.push(prefix, "Varmont", " répond.\r\n", "last_name");
        }
        let (mut session, report) = fixture.inspect();
        assert_eq!(count_automatic(&report), 2);
        assert_eq!(report.identifier_reviews().len(), 3);
        assert_round_trip(&fixture, &mut session, report);
    }
}
