//! From a sealed C11 report to an export plan: the model's person rows are
//! replaced by dictionary occurrences, every other row keeps its standard
//! review, and the result is bound to a new seal.
use super::{
    super::{
        ByteSpan, Category, Confidence, Detection, DetectionReport, DetectionSource,
        ReviewDecision, ReviewPlan, TxtError, TxtSession, decode,
        staging::{ExportStaging, seal as export_state_seal, standard_unprepared},
    },
    admission::{Status, admit},
    correction,
    decisions::{Applied, Decision, KeyId, NameDecision, Recategory, resolve},
    lexicon,
    occurrences::{self, Occurrence, find},
    places,
    roles::{Role, roles},
    seeds,
    standard_policy::{self, MONTHS, Policy, ValueKind, ValueSlot},
    tokens, variants, wrapped, wraps,
};
use crate::txt::Origin;
pub(super) mod establishments;
mod second_reading;

use crate::txt::case_memory::CaseMemory;
use crate::txt::{
    rules,
    surface::{name_hyphen, unbroken},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// Everything besides the report that shapes the output.
#[derive(Clone, Serialize)]
pub(in crate::txt) struct NominalStaging {
    /// Each replaced occurrence with its `(part, key)` pairs.
    pub slots: Vec<(ByteSpan, Vec<(ByteSpan, String)>)>,
    pub roles: BTreeMap<String, Role>,
    pub attached: BTreeMap<String, String>,
    /// Keys that must not remain anywhere in the output.
    pub residual: BTreeMap<String, Status>,
    pub decisions: Vec<Decision>,
    /// Replaced informations which are not names, one key per value.
    pub values: Vec<ValueSlot>,
    /// Source ranges left to a question, which may repeat a replaced value.
    pub asked: Vec<ByteSpan>,
    /// The initials inside an occurrence, by the start of that occurrence.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub initials: BTreeMap<usize, ByteSpan>,
    /// Sensitive values the user confirmed as left in clear.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub confirmed: Vec<ByteSpan>,
    /// The decisions are ones an earlier engine refuses.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub newer: bool,
}

pub(in crate::txt) fn staging_seal(
    report: &DetectionReport,
    plan: &NominalStaging,
) -> Result<[u8; 32], TxtError> {
    let mut sha = Sha256::new();
    sha.update(export_state_seal(report)?);
    serde_json::to_writer(&mut sha, plan).map_err(|_| TxtError::IntegrityAt(Origin::Seal))?;
    Ok(sha.finalize().into())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum CandidateReason {
    /// A capitalized word outside every list, seen by neither model nor rule.
    Unlisted,
    ModelPersonNotAdmitted,
    /// One edit away from another key, not attached to it.
    NearVariant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Candidate {
    pub span: ByteSpan,
    pub reason: CandidateReason,
}

#[derive(Clone, Serialize)]
pub struct PlanKey {
    pub key: String,
    /// Its most frequent written form, for local display only.
    pub original: String,
    /// `given`, `surname` or `ambivalent`: the reservoir it draws from.
    pub role: &'static str,
    /// "Is this a person's name here?" must be answered before export.
    pub question: bool,
    pub occurrences: Vec<ByteSpan>,
    /// Where this word itself is written; an occurrence may be a whole compound.
    #[serde(skip)]
    pub parts: Vec<ByteSpan>,
    /// Which kinds of seed proposed the key.
    pub origins: Vec<&'static str>,
    pub common_word: bool,
    pub listed_given_name: bool,
    /// What else the user may say this word is.
    #[serde(skip)]
    pub corrections: Vec<Recategory>,
    /// The key whose pseudonym this spelling shares.
    pub attached_to: Option<KeyId>,
    pub attached_automatically: bool,
}

/// The inspected plan. It holds document text: never log or persist it.
#[derive(Clone)]
pub struct NominalPlan {
    pub revision: [u8; 32],
    pub keys: Vec<PlanKey>,
    pub candidates: Vec<Candidate>,
    /// `(variant, base)` pairs the user may attach.
    pub near_variants: Vec<(KeyId, KeyId)>,
    /// Occurrences replaced without any question.
    pub automatic: Vec<ByteSpan>,
    /// Occurrences waiting for an answer.
    pub pending: Vec<ByteSpan>,
    /// The non-nominal report and the review it still requires.
    pub standard: DetectionReport,
    pub review: ReviewPlan,
    /// Model-only rows cut around a name; `standard` holds their remainders.
    pub split: Vec<ByteSpan>,
    /// Model-proposed keys refused by the lists.
    pub filtered: usize,
}

#[derive(Clone)]
pub(super) struct Computed {
    pub(super) policy: Policy,
    originals: BTreeMap<String, String>,
    pub(super) attached: BTreeMap<String, String>,
    automatic_attachments: BTreeSet<String>,
    near: Vec<(String, String)>,
    origins: BTreeMap<String, BTreeSet<&'static str>>,
    pub(super) statuses: BTreeMap<String, Status>,
    /// Keys written nowhere but inside a question the user may leave.
    questioned: BTreeSet<String>,
    pub(super) occurrences: Vec<Occurrence>,
    roles: BTreeMap<String, Role>,
    pub(super) standard: DetectionReport,
    split: Vec<ByteSpan>,
    /// Keys now replaced as something else than a name, or only inside a
    /// passage the user hid.
    pub(super) relabeled: BTreeSet<String>,
    /// Replaced ranges whose nature the user changed.
    pub(super) corrected: Vec<ByteSpan>,
    /// The category chosen for what a correction the review did not offer
    /// replaces, neutral masks included.
    pub(super) chosen: Vec<(ByteSpan, Recategory)>,
    /// Sensitive values left in clear at the user's confirmation.
    pub(super) confirmed: Vec<ByteSpan>,
    /// Each of them again, with the start of each confirmation which shows it.
    pub(super) left_by: Vec<(ByteSpan, usize)>,
    /// The decisions are ones an earlier engine refuses.
    pub(super) newer: bool,
    pub(super) candidates: Vec<Candidate>,
    filtered: usize,
}

/// The address lines which are no street and no postcode, replaced like a
/// value the user may leave. A choice which names none of them names nothing.
fn hide_address_lines(
    text: &str,
    policy: &mut standard_policy::Policy,
    lines: &[ByteSpan],
    keep: &[ByteSpan],
) -> Result<(), TxtError> {
    if policy.unmatched || policy.to_leave.iter().any(|span| !lines.contains(span)) {
        return Err(TxtError::InvalidSpan);
    }
    for &span in lines {
        if keep.contains(&span) {
            policy
                .kept
                .push((span, super::clear::ClearReason::UserKept));
            policy.user_kept.push((span, ValueKind::AddressLine));
        } else {
            policy.slots.push(ValueSlot {
                span,
                kind: ValueKind::AddressLine,
                key: text[span.start..span.end].to_lowercase(),
            });
        }
    }
    if !lines.is_empty() {
        policy.slots.sort_by_key(|s| s.span);
        policy.kept.sort_by_key(|k| k.0);
        policy.user_kept.sort_by_key(|k| k.0);
    }
    Ok(())
}

/// The other writings of a replaced postcode or organization, which the last
/// control would refuse: each is asked, with whatever is glued to it.
fn other_writings(
    text: &str,
    values: &[ValueSlot],
    covered: &[ByteSpan],
) -> Vec<(Category, ByteSpan)> {
    let words = crate::txt::export_guard::residual_words(text);
    let glued = |c: char| c.is_alphanumeric() || c == '-';
    let mut found = BTreeMap::new();
    for value in values {
        let category = match value.kind {
            // A bare number may be no code at all: a neutral mask.
            ValueKind::PostalCode => Category::SensitiveData,
            ValueKind::Organization => Category::Organization,
            _ => continue,
        };
        let wanted: Vec<&str> = value.key.split(' ').collect();
        for window in words.windows(wanted.len()) {
            let (start, end) = (window[0].0, window[window.len() - 1].1);
            if !window
                .iter()
                .map(|w| w.2.as_str())
                .eq(wanted.iter().copied())
                || (category == Category::Organization
                    && !text[start..].starts_with(char::is_uppercase))
            {
                continue;
            }
            let span = ByteSpan {
                start: text[..start].trim_end_matches(glued).len(),
                end: text.len() - text[end..].trim_start_matches(glued).len(),
            };
            let surface = text[span.start..span.end].trim_matches('-');
            let start = span.start + text[span.start..span.end].find(surface).unwrap_or(0);
            let span = ByteSpan {
                start,
                end: start + surface.len(),
            };
            if !covered.iter().any(|&other| overlaps(other, span)) {
                found.insert(span, category);
            }
        }
    }
    let mut end = 0;
    found
        .into_iter()
        .filter(|(span, _)| {
            let free = span.start >= end;
            if free {
                end = span.end;
            }
            free
        })
        .map(|(span, category)| (category, span))
        .collect()
}

/// A name written inside a replaced street belongs to the address. What of a
/// name goes beyond the street is still replaced on its own. Returns the keys
/// which are no longer written as a name anywhere.
fn leave_streets_their_names(
    occurrences: &mut Vec<Occurrence>,
    slots: &[ValueSlot],
) -> BTreeSet<String> {
    let streets = || slots.iter().filter(|s| s.kind == ValueKind::Street);
    let inside =
        |span: ByteSpan| streets().any(|s| s.span.start <= span.start && span.end <= s.span.end);
    let mut left = BTreeSet::new();
    occurrences.retain_mut(|occurrence| {
        if !streets().any(|s| overlaps(s.span, occurrence.span)) {
            return true;
        }
        occurrence.parts.retain(|part| {
            let taken = inside(part.span);
            if taken {
                left.insert(part.key.clone());
            }
            !taken
        });
        let (Some(first), Some(last)) = (occurrence.parts.first(), occurrence.parts.last()) else {
            return false;
        };
        // Beside a street, what is left starts or ends with its own words.
        let street_before =
            streets().any(|s| overlaps(s.span, occurrence.span) && s.span.start < first.span.start);
        let street_after =
            streets().any(|s| overlaps(s.span, occurrence.span) && s.span.end > last.span.end);
        let start = if street_before {
            first.span.start
        } else {
            occurrence.span.start
        };
        let end = if street_after {
            last.span.end
        } else {
            occurrence.span.end
        };
        occurrence.span = ByteSpan { start, end };
        occurrence.initials = occurrence.initials.filter(|&i| !inside(i));
        true
    });
    for part in occurrences.iter().flat_map(|o| &o.parts) {
        left.remove(&part.key);
    }
    left
}

/// The keys whose every writing lies in a question which may stay in clear:
/// leaving it leaves them, and nothing else is to be checked for them.
fn only_questioned(
    text: &str,
    keys: &BTreeMap<String, Status>,
    standard: &DetectionReport,
) -> BTreeSet<String> {
    let questions: Vec<ByteSpan> = standard
        .identifier_reviews
        .iter()
        .map(|d| d.span)
        .filter(|span| standard.keepable_remainders.contains(span))
        .collect();
    if questions.is_empty() {
        return BTreeSet::new();
    }
    let mut inside = BTreeMap::<String, bool>::new();
    // Both ways a leftover name is looked for read words.
    let read = super::tokens::words(text)
        .into_iter()
        .map(|w| (w.start, w.end, super::tokens::key(&text[w.start..w.end])))
        .chain(
            crate::txt::export_guard::scanned_words(text)
                .map(|(at, w)| (at, at + w.len(), crate::txt::export_guard::casefold(w))),
        );
    for (start, end, key) in read {
        // A common word in small letters is no writing of a name.
        let small = !text[start..end].starts_with(char::is_uppercase);
        if keys.contains_key(&key) && !(small && super::lexicon::is_common_word(&key)) {
            let within = questions.iter().any(|q| q.start <= start && end <= q.end);
            *inside.entry(key).or_insert(true) &= within;
        }
    }
    inside
        .into_iter()
        .filter_map(|(key, within)| within.then_some(key))
        .collect()
}

/// Whether the line holding `at` is running text rather than a heading.
fn lowercase_line(text: &str, at: usize) -> bool {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    text[start..end]
        .split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_lowercase()).count() > 1)
        .count()
        >= 2
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

/// Ranges found by rules that do not depend on the model.
fn independent_spans(text: &str, standard: &DetectionReport) -> Result<Vec<ByteSpan>, TxtError> {
    Ok(independent_rows(text, standard)?
        .into_iter()
        .map(|(_, span)| span)
        .collect())
}

/// What the rules and the account readings find, whatever the model says.
fn independent_rows(
    text: &str,
    standard: &DetectionReport,
) -> Result<Vec<(Category, ByteSpan)>, TxtError> {
    let iban = rules::iban_amount_boundaries(text)?;
    let (verified, suspicious) = rules::account_identifiers(text, &iban);
    Ok(rules::detections_observed(text, None)
        .iter()
        .chain(&verified)
        .chain(&suspicious)
        .chain(
            standard
                .entities
                .iter()
                .chain(&standard.identifier_reviews)
                .filter(|d| d.source == DetectionSource::Rule),
        )
        .filter(|d| d.category != Category::Person)
        .map(|d| (d.category, d.span))
        .collect())
}

/// Digits, an address sign or a domain make an identifier, never split.
fn identifier_shaped(surface: &str) -> bool {
    let domain = || {
        !surface.contains(char::is_whitespace)
            && surface.split('.').collect::<Vec<_>>().windows(2).any(|w| {
                w[0].ends_with(char::is_alphanumeric) && w[1].starts_with(char::is_lowercase)
            })
    };
    surface.chars().any(|c| c.is_numeric() || c == '@')
        || surface.contains("://")
        || surface.starts_with("www.")
        || domain()
}

/// A proposal of the model which holds a name and the date written after it
/// is two proposals: the name is a name everywhere, and the date is judged
/// alone. A street named after a date stays whole.
fn part_names_from_dates(text: &str, standard: &mut DetectionReport) {
    static DATE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)\b(?:\d{1,2}[/.]\d{1,2}[/.](?:\d{4}|\d{2})|\d{1,2}(?:er)?\s+(?:janvier|f[eé]vrier|mars|avril|mai|juin|juillet|ao[uû]t|septembre|octobre|novembre|d[eé]cembre)\s+\d{4})\b",
        )
        .expect("static date pattern")
    });
    const STREET: [&str; 12] = [
        "rue",
        "avenue",
        "av",
        "place",
        "boulevard",
        "bd",
        "chemin",
        "impasse",
        "route",
        "allée",
        "cours",
        "quai",
    ];
    let parts = |row: &Detection| -> Option<[ByteSpan; 2]> {
        if row.source != DetectionSource::Nemo || row.category == Category::Address {
            return None;
        }
        let written = &text[row.span.start..row.span.end];
        let date = DATE.find(written)?;
        let mut head = &written[..date.start()];
        // The words which lead to the date, as "né le", are of neither part.
        loop {
            head = head.trim_end_matches(|c: char| !c.is_alphanumeric());
            let last = head
                .rsplit(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or_default();
            if last.is_empty() || !last.starts_with(char::is_lowercase) {
                break;
            }
            head = &head[..head.len() - last.len()];
        }
        let words: Vec<&str> = head
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let name = !words.is_empty()
            && words.iter().all(|w| {
                !w.chars().any(char::is_numeric) && !STREET.contains(&tokens::key(w).as_str())
            })
            && words
                .iter()
                .any(|w| tokens::upper_initial(w) && !lexicon::is_particle(&tokens::key(w)));
        name.then_some([
            ByteSpan {
                start: row.span.start,
                end: row.span.start + head.len(),
            },
            ByteSpan {
                start: row.span.start + date.start(),
                end: row.span.end,
            },
        ])
    };
    for list in [&mut standard.entities, &mut standard.identifier_reviews] {
        let mut split = Vec::new();
        for row in std::mem::take(list) {
            match parts(&row) {
                Some(spans) => split.extend(spans.map(|span| Detection {
                    span,
                    ..row.clone()
                })),
                None => split.push(row),
            }
        }
        split.sort_by_key(Detection::span);
        *list = split;
    }
}

/// The labels of a proposal which names a person or a company.
const NAMES: [&str; 10] = [
    "person",
    "person_name",
    "full_name",
    "first_name",
    "middle_name",
    "last_name",
    "name",
    "organization_name",
    "organization",
    "company_name",
];

/// The labels whose values have a written form: digits, an "@", an address.
const SHAPED: [&str; 28] = [
    "email",
    "phone_number",
    "government_id",
    "national_id_number",
    "passport_number",
    "drivers_license_number",
    "license_number",
    "tax_id",
    "tax_number",
    "bank_account",
    "account_number",
    "routing_number",
    "iban",
    "payment_card",
    "card_number",
    "card_expiry",
    "card_cvv",
    "ip_address",
    "account_id",
    "sensitive_account_id",
    "employee_id",
    "license_plate",
    "swift_bic",
    "url",
    "mac_address",
    "medical_record_number",
    "health_plan_beneficiary_number",
    "postal_code",
];

/// Any sign of such a form, however badly it was read: a digit, what stands for
/// an "@", a dot inside a word, an underscore or a web prefix. The year of a
/// month is a date, no such sign. Without one the proposal is not a value of its
/// label, and is read as words.
fn has_a_shape(seen: &str) -> bool {
    static MONTH_YEAR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)\b(?:janvier|f[eé]vrier|mars|avril|mai|juin|juillet|ao[uû]t|septembre",
            r"|octobre|novembre|d[eé]cembre)[\p{Zs}\r\n]+(?:19|20)[0-9]{2}\b",
        ))
        .expect("static month and year")
    });
    let chars: Vec<char> = MONTH_YEAR.replace_all(seen, " ").chars().collect();
    let lower = seen.to_lowercase();
    chars
        .iter()
        .any(|c| c.is_ascii_digit() || matches!(c, '@' | '(' | '[' | '{' | '_'))
        || chars
            .windows(3)
            .any(|w| w[1] == '.' && w[0].is_alphanumeric() && w[2].is_alphanumeric())
        || ["arobase", "www", "http"]
            .iter()
            .any(|mark| lower.contains(mark))
}

/// A proposal of a name or a company which names nobody is neither asked nor
/// replaced: it is listed with what stays in clear, where the user may hide it.
/// A proposal under any other label, as a health or a religion, is unchanged.
fn set_non_names_aside(
    text: &str,
    report: &DetectionReport,
    standard: &mut DetectionReport,
    policy: &mut standard_policy::Policy,
) {
    let named = |span: ByteSpan| {
        let mut labels = report
            .nemo_product_observations()
            .iter()
            .filter(|row| row.raw.start < span.end && span.start < row.raw.end)
            .map(|row| (row.raw.label.as_str(), &text[row.raw.start..row.raw.end]))
            .peekable();
        labels.peek().is_some()
            && labels.all(|(label, seen)| {
                NAMES.contains(&label) || SHAPED.contains(&label) && !has_a_shape(seen)
            })
    };
    let mut aside = Vec::new();
    for list in [&mut standard.entities, &mut standard.identifier_reviews] {
        list.retain(|row| {
            let out = row.source == DetectionSource::Nemo
                && named(row.span)
                && super::clear::never_a_name(text, row.span.start, row.span.end);
            if out {
                aside.push(row.span);
            }
            !out
        });
    }
    for span in aside {
        standard.keepable_remainders.remove(&span);
        standard.identity_claims.remove(&span);
        policy
            .kept
            .push((span, super::clear::ClearReason::OrdinaryWords));
    }
    policy.kept.sort_unstable_by_key(|k| k.0);
    policy.kept.dedup_by_key(|k| k.0);
}

/// What is left of a split row around the names, as neutral rows. A mask is
/// never glued to a name: punctuation beside one stays as written, and so do
/// the particles written against one.
fn remainder(text: &str, row: &Detection, occurrences: &[Occurrence]) -> Vec<Detection> {
    let mut gaps = Vec::new();
    let mut at = row.span.start;
    let mut after_name = false;
    for occurrence in occurrences.iter().filter(|o| overlaps(o.span, row.span)) {
        gaps.push((at, occurrence.span.start, after_name, true));
        at = occurrence.span.end;
        after_name = true;
    }
    gaps.push((at, row.span.end, after_name, false));
    gaps.into_iter()
        .filter(|(start, end, ..)| start < end)
        .filter_map(|(start, end, name_before, name_after)| {
            let gap = &text[start..end];
            let mark = |c: char| !c.is_alphanumeric();
            let mut kept = gap.trim();
            let touches_before = name_before && gap.starts_with(kept);
            let touches_after = name_after && gap.ends_with(kept);
            let particles = kept
                .split(mark)
                .filter(|word| !word.is_empty())
                // An elided "d’" or "l’" is one too.
                .map(tokens::key)
                .all(|key| super::lexicon::is_particle(&key) || matches!(key.as_str(), "d" | "l"));
            if (touches_before || touches_after) && particles {
                return None;
            }
            if touches_before {
                kept = kept.trim_start_matches(mark);
            }
            if touches_after {
                kept = kept.trim_end_matches(mark);
            }
            kept = kept.trim();
            if !kept.chars().any(char::is_alphanumeric) {
                return None;
            }
            // `kept` is a part of `gap`.
            let start = start + (kept.as_ptr() as usize - gap.as_ptr() as usize);
            Some(Detection {
                span: ByteSpan {
                    start,
                    end: start + kept.len(),
                },
                category: Category::SensitiveData,
                confidence: row.confidence,
                source: row.source,
                identity: None,
            })
        })
        .collect()
}

/// Written words of `span` that could name someone.
fn name_words(text: &str, words: &[ByteSpan], span: ByteSpan) -> Vec<ByteSpan> {
    let from = words.partition_point(|w| w.end <= span.start);
    words[from..]
        .iter()
        .take_while(|w| w.start < span.end)
        .copied()
        .filter(|&w| {
            !super::lexicon::is_particle(&tokens::key(&text[w.start..w.end]))
                && tokens::title_end(text, w).is_none()
        })
        .collect()
}

fn replaced(occurrences: &[Occurrence], word: ByteSpan) -> bool {
    let parts = occurrences
        .iter()
        .flat_map(|o| &o.parts)
        .filter(|p| overlaps(p.span, word));
    parts.map(|p| p.span.end - p.span.start).sum::<usize>() > 0
}

/// Lists the dates the model saw which stay in clear: those a temporal
/// certificate covers, and the incomplete ones the profile preserves.
fn list_dates_left_in_clear(
    text: &str,
    report: &DetectionReport,
    standard: &DetectionReport,
    policy: &mut standard_policy::Policy,
) {
    use super::clear::ClearReason;
    use crate::txt::NemoDisposition;
    for row in report.nemo_product_observations() {
        let span = ByteSpan {
            start: row.raw.start,
            end: row.raw.end,
        };
        // A proposal which cuts a number says nothing of it.
        if text.get(span.start..span.end).is_none() || whole_groups(text, span) != span {
            continue;
        }
        let born = row.raw.label == "date_of_birth";
        if born
            && let Some(listed) = policy
                .kept
                .iter_mut()
                .find(|k| k.0 == span && k.1 == ClearReason::Temporal)
        {
            listed.1 = ClearReason::ModelBirthLabel;
        }
        let dated = born
            || matches!(
                row.raw.label.as_str(),
                "sensitive_date"
                    | "document_date"
                    | "expiration_date"
                    | "transaction_date"
                    | "date"
                    | "date_time"
                    | "time"
            );
        let left = row.disposition == NemoDisposition::PreservedHybridTemporal
            || dated && row.disposition == NemoDisposition::PreservedByProfile;
        let listed = policy
            .slots
            .iter()
            .map(|s| s.span)
            .chain(policy.uncertified.iter().copied())
            .chain(policy.kept.iter().map(|k| k.0))
            .any(|other| overlaps(other, span))
            || standard
                .entities
                .iter()
                .chain(&standard.identifier_reviews)
                .any(|d| overlaps(d.span, span));
        let dated_shape = text
            .get(span.start..span.end)
            .is_some_and(super::clear::dated_numbers);
        if left && !listed && dated_shape {
            let reason = if born {
                ClearReason::ModelBirthLabel
            } else {
                ClearReason::Temporal
            };
            policy.kept.push((span, reason));
        }
    }
}

/// Each line which holds something.
fn written_lines(text: &str) -> Vec<ByteSpan> {
    let mut start = 0;
    text.split_inclusive('\n')
        .filter_map(|line| {
            let at = start;
            start += line.len();
            let end = at + line.trim_end().len();
            (end > at).then_some(ByteSpan { start: at, end })
        })
        .collect()
}

/// The numbers a temporal label covers without the shape of a date, a time or a
/// duration, each to be asked about.
fn numbers_taken_for_dates(text: &str, report: &DetectionReport) -> Vec<Detection> {
    use crate::txt::NemoDisposition::PreservedByProfile;
    report
        .nemo_product_observations()
        .iter()
        .filter(|row| {
            row.disposition == PreservedByProfile
                && matches!(
                    row.raw.label.as_str(),
                    "sensitive_date"
                        | "document_date"
                        | "expiration_date"
                        | "transaction_date"
                        | "date"
                        | "date_time"
                        | "time"
                )
        })
        .filter_map(|row| {
            let span = ByteSpan {
                start: row.raw.start,
                end: row.raw.end,
            };
            text.get(span.start..span.end)?;
            let span = whole_groups(text, span);
            let written = &text[span.start..span.end];
            (!super::clear::dated_numbers(written)).then_some(Detection {
                span,
                category: Category::SensitiveData,
                confidence: Confidence(1.0),
                source: DetectionSource::Nemo,
                identity: None,
            })
        })
        .collect()
}

/// Replaces every writing of what the user no longer wants in clear: a date
/// which can be read becomes another date, the rest a neutral mask.
fn replace_kept(
    text: &str,
    standard: &mut DetectionReport,
    policy: &mut standard_policy::Policy,
    requested: &[ByteSpan],
) {
    for &span in requested {
        let Some(written) = policy
            .kept
            .iter()
            .find(|k| k.0 == span && k.1 != super::clear::ClearReason::UserKept)
            .map(|k| &text[k.0.start..k.0.end])
        else {
            policy.unmatched = true;
            continue;
        };
        if let Some(date) = standard_policy::day_written(written) {
            for span in standard_policy::writings(text, date) {
                let taken = standard
                    .entities
                    .iter()
                    .chain(&standard.identifier_reviews)
                    .map(|d| d.span)
                    .chain(policy.slots.iter().map(|v| v.span))
                    .chain(
                        policy
                            .kept
                            .iter()
                            .filter(|k| k.1 == super::clear::ClearReason::UserKept)
                            .map(|k| k.0),
                    )
                    .any(|other| overlaps(other, span));
                if !taken {
                    policy.kept.retain(|k| !overlaps(k.0, span));
                    policy.uncertified.push(span);
                    policy.slots.push(ValueSlot {
                        span,
                        kind: ValueKind::Date,
                        key: date.to_string(),
                    });
                }
            }
            policy.slots.sort_by_key(|s| s.span);
            continue;
        }
        // Every writing of it, listed or not, outside what is already decided.
        let chosen: Vec<ByteSpan> = text
            .match_indices(written)
            .map(|(start, found)| ByteSpan {
                start,
                end: start + found.len(),
            })
            .filter(|s| {
                let glued = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                !glued(text[..s.start].chars().next_back())
                    && !glued(text[s.end..].chars().next())
                    && !standard
                        .entities
                        .iter()
                        .chain(&standard.identifier_reviews)
                        .map(|d| d.span)
                        .chain(policy.slots.iter().map(|v| v.span))
                        .any(|other| overlaps(other, *s))
            })
            .collect();
        policy
            .kept
            .retain(|k| !chosen.iter().any(|&s| overlaps(s, k.0)));
        for span in chosen {
            policy.uncertified.push(span);
            policy.masked.push(span);
            standard.entities.push(Detection {
                span,
                category: Category::SensitiveData,
                confidence: Confidence(1.0),
                source: DetectionSource::Nemo,
                identity: None,
            });
        }
    }
    standard.entities.sort_by_key(Detection::span);
}

/// `span`, taken on to the ends of the groups of digits it cuts.
fn whole_groups(text: &str, span: ByteSpan) -> ByteSpan {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let written = &text[span.start..span.end];
    let (head, tail) = (&text[..span.start], &text[span.end..]);
    let mut whole = span;
    if digit(written.chars().next()) && digit(head.chars().next_back()) {
        whole.start = head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    }
    if digit(written.chars().next_back()) && digit(tail.chars().next()) {
        whole.end = text.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    }
    whole
}

/// A company is written with letters, and nothing stops in the middle of a
/// group of digits. Such a proposal of the model is set aside, so that the
/// number is read as without it: by its label and the rules. Returns where they
/// stood, whole groups, to ask about those nothing else reads.
fn set_broken_proposals_aside(text: &str, report: &mut DetectionReport) -> Vec<ByteSpan> {
    let mut found = Vec::new();
    for rows in [&mut report.entities, &mut report.identifier_reviews] {
        rows.retain(|row| {
            if row.source != DetectionSource::Nemo {
                return true;
            }
            let written = &text[row.span.start..row.span.end];
            let number =
                row.category == Category::Organization && !written.contains(char::is_alphabetic);
            let whole = whole_groups(text, row.span);
            let broken = number || whole != row.span;
            if broken {
                found.push(whole);
            }
            !broken
        });
    }
    found
}

pub(super) fn review_row(span: ByteSpan) -> Detection {
    Detection {
        span,
        category: Category::SensitiveData,
        confidence: Confidence(1.0),
        source: DetectionSource::Nemo,
        identity: None,
    }
}

/// Masks what a line break cut from a known name or town. What another rule
/// already covers stays as that rule says.
fn hide_cut_names(
    standard: &mut DetectionReport,
    policy: &mut standard_policy::Policy,
    masked: &[ByteSpan],
) {
    for &span in masked {
        let covered = standard
            .entities
            .iter()
            .chain(&standard.identifier_reviews)
            .map(|d| d.span)
            .chain(policy.slots.iter().map(|s| s.span))
            .any(|s| s.start <= span.start && span.end <= s.end);
        if covered {
            continue;
        }
        standard.entities.retain(|d| !overlaps(d.span, span));
        standard
            .identifier_reviews
            .retain(|d| !overlaps(d.span, span));
        policy.slots.retain(|s| !overlaps(s.span, span));
        policy.kept.retain(|k| !overlaps(k.0, span));
        standard.entities.push(review_row(span));
    }
    standard.entities.sort_by_key(Detection::span);
}

/// The two halves of a word cut by a hyphen are one word: when one is
/// replaced, the other never stays readable without a question. A replaced
/// town, street or organization takes the whole word. Returns the questions.
fn finish_cut_words(
    text: &str,
    standard: &mut DetectionReport,
    policy: &mut standard_policy::Policy,
    occurrences: &[Occurrence],
    cuts: &[(ByteSpan, ByteSpan)],
) -> Vec<ByteSpan> {
    let mut asked = Vec::new();
    for &(left, right) in cuts {
        let covered = |half: ByteSpan| {
            occurrences
                .iter()
                .flat_map(|o| &o.parts)
                .map(|p| p.span)
                .chain(policy.slots.iter().map(|s| s.span))
                .chain(
                    standard
                        .entities
                        .iter()
                        .chain(&standard.identifier_reviews)
                        .map(|d| d.span),
                )
                .any(|s| overlaps(s, half))
        };
        let (before, after) = (covered(left), covered(right));
        if before == after {
            continue;
        }
        let (hidden, clear) = if before { (left, right) } else { (right, left) };
        let whole = |span: ByteSpan| ByteSpan {
            start: span.start.min(clear.start),
            end: span.end.max(clear.end),
        };
        if let Some(slot) = policy.slots.iter_mut().find(|s| {
            overlaps(s.span, hidden)
                && matches!(
                    s.kind,
                    ValueKind::Place
                        | ValueKind::Department
                        | ValueKind::Street
                        | ValueKind::Organization
                )
        }) {
            slot.span = whole(slot.span);
            if slot.kind != ValueKind::Street {
                // One word again, whether or not the hyphen is its own.
                let written = &text[slot.span.start..slot.span.end];
                let head = &text[slot.span.start..left.end];
                let tail = &text[right.start..slot.span.end];
                slot.key = if tail.chars().next().is_some_and(char::is_lowercase) {
                    standard_policy::place_key(&format!("{head}{tail}"))
                } else {
                    standard_policy::place_key(written)
                };
            }
            policy.kept.retain(|k| !overlaps(k.0, clear));
            continue;
        }
        policy.kept.retain(|k| !overlaps(k.0, clear));
        // Leaving it is the user's answer; no rule found it.
        standard.keepable_remainders.insert(clear);
        standard.identifier_reviews.push(review_row(clear));
        asked.push(clear);
    }
    standard.identifier_reviews.sort_by_key(Detection::span);
    asked
}

/// A name another document of the case replaced is one here too: replaced when
/// nothing else can be meant, asked when the word is also an ordinary one.
fn remember(text: &str, memory: &CaseMemory, keys: &mut BTreeMap<String, Status>) {
    if memory.names.is_empty() {
        return;
    }
    let remembered = |span: ByteSpan| {
        let surface = &text[span.start..span.end];
        tokens::upper_initial(surface) && memory.names.contains(&tokens::key(surface))
    };
    let mut admit = |span: ByteSpan| {
        let key = tokens::key(&text[span.start..span.end]);
        if super::lexicon::is_hagiographic(&key) && !super::admission::titled_alone(text, &key) {
            return;
        }
        let status = if super::lexicon::is_common_word_as_written(&key) {
            Status::Ask
        } else {
            Status::Auto
        };
        keys.entry(key).or_insert(status);
    };
    for word in tokens::words(text) {
        let parts = tokens::parts(text, word);
        // A composed name written again as a whole holds all its halves.
        if !parts.is_empty() && remembered(word) {
            admit(word);
            for &part in &parts {
                let key = tokens::key(&text[part.start..part.end]);
                if !super::admission::refused(&key) {
                    admit(part);
                }
            }
        }
        for part in std::iter::once(word).chain(parts) {
            if remembered(part) {
                admit(part);
            }
        }
    }
}

/// What the rules of values read a text with, besides the text itself.
#[derive(Clone, Copy)]
struct Values<'a> {
    report: &'a DetectionReport,
    independent: &'a [ByteSpan],
    occurrences: &'a [Occurrence],
    split_rows: &'a [ByteSpan],
    towns: &'a [(ByteSpan, bool)],
    cut: &'a wraps::Wraps,
    ill_formed: &'a [ByteSpan],
    applied: &'a Applied,
    /// The passages no value may run across, in a second reading.
    limits: &'a [ByteSpan],
    /// Nothing the model alone would leave in clear holds the rules back.
    rules_only: bool,
}

impl Values<'_> {
    /// The rules of values over `text`: what they replace, ask and leave.
    fn read(
        &self,
        text: &str,
        standard: &mut DetectionReport,
    ) -> Result<(Policy, wrapped::Hidden, Vec<ByteSpan>), TxtError> {
        let Values {
            report,
            independent,
            occurrences,
            split_rows,
            towns,
            cut,
            ill_formed,
            applied,
            limits,
            rules_only,
        } = *self;
        let mut policy = standard_policy::apply(
            &report.case_memory,
            text,
            standard,
            independent,
            occurrences,
            (split_rows, towns),
            &applied.values,
        );
        standard
            .keepable_remainders
            .extend(ill_formed.iter().copied());
        if !rules_only {
            // What a temporal certificate leaves in clear is listed too.
            list_dates_left_in_clear(text, report, standard, &mut policy);
        } else {
            use super::clear::ClearReason::{NotABirthDate, UserKept};
            policy
                .kept
                .retain(|k| matches!(k.1, UserKept | NotABirthDate));
        }
        set_non_names_aside(text, report, standard, &mut policy);
        replace_kept(text, standard, &mut policy, &applied.values.replace);
        hide_cut_names(standard, &mut policy, &cut.masked);
        let rest = finish_cut_words(text, standard, &mut policy, occurrences, &cut.cuts);
        let wrapped = wrapped::hidden(
            &report.case_memory,
            text,
            standard,
            &policy,
            occurrences,
            &applied.values,
            limits,
        );
        Ok((policy, wrapped, rest))
    }
}

/// Removes the rows of the review which `shown` names.
/// "PELVOZAN - DRUSSET": on a line of capitalised words alone, joined as the
/// names of a firm are, once one of them is a name the others may be names
/// too. Each unknown one is asked.
fn names_of_a_firm(text: &str, names: &[ByteSpan], covered: &[ByteSpan]) -> Vec<ByteSpan> {
    let mut found = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let line = line.trim_end();
        let words = tokens::words(line);
        let joined = [" - ", " – ", " — ", "/", "&"]
            .iter()
            .any(|c| line.contains(c));
        let alone = line.chars().all(|c| {
            c.is_alphabetic()
                || matches!(c, ' ' | '\u{a0}' | '-' | '–' | '—' | '/' | '&' | '\'' | '’')
        });
        if !joined
            || !alone
            || words
                .iter()
                .any(|w| !tokens::upper_initial(&line[w.start..w.end]))
        {
            continue;
        }
        let spans: Vec<ByteSpan> = words
            .iter()
            .map(|w| ByteSpan {
                start: start + w.start,
                end: start + w.end,
            })
            .collect();
        if !spans.iter().any(|&w| names.iter().any(|&n| overlaps(n, w))) {
            continue;
        }
        found.extend(spans.into_iter().filter(|&w| {
            let written = &text[w.start..w.end];
            let key = tokens::key(written);
            written.chars().count() > 1
                && !covered.iter().any(|&c| overlaps(c, w))
                && !lexicon::is_common_word(&key)
                && !lexicon::is_function_word(&key)
                && !lexicon::is_particle(&key)
                && !lexicon::is_civil_title(&key)
                && !lexicon::is_legal_stopword(&key)
                && !super::clear::is_general(&key)
                && !super::clear::never_a_name(text, w.start, w.end)
                && !super::places::known(&places::key(written)).is_some_and(|k| k.commune)
        }));
    }
    found
}

/// A surname which is also a month or a grammatical word, as "Le Du" or
/// "Mars", is never a key: written after a civil title, or after a given name
/// and its particle, it would stay readable. Each such writing is asked, and so
/// is every other writing of a name of several words. Nothing in `covered` is
/// asked twice.
fn stranded_names(text: &str, covered: &[ByteSpan]) -> Vec<ByteSpan> {
    let words = tokens::words(text);
    let surface = |w: ByteSpan| &text[w.start..w.end];
    // One line break may part a title, a particle and the name.
    let gap = |from: usize, to: usize| {
        let gap = &text[from..to];
        tokens::name_gap(gap)
            || (!gap.is_empty()
                && gap.chars().all(char::is_whitespace)
                && gap.matches('\n').count() <= 1)
    };
    let particle = |w: ByteSpan| {
        tokens::upper_initial(surface(w)) && lexicon::is_particle(&tokens::key(surface(w)))
    };
    let free = |w: ByteSpan| !covered.iter().any(|c| c.start < w.end && w.start < c.end);
    let mut found = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (i, &anchor) in words.iter().enumerate() {
        if magistrate(surface(anchor)) {
            // "le Président Mars": a surname which is also a word is asked.
            // Not "mars 2024", nor what stands after a comma.
            if let Some(&w) = words.get(i + 1)
                && tokens::name_gap(&text[anchor.end..w.start])
                && tokens::upper_initial(surface(w))
                && !dated(&text[w.end..])
                && free(w)
                && everyday(surface(w))
            {
                found.push(w);
            }
            continue;
        }
        let (mut end, titled) = match tokens::title_end(text, anchor) {
            Some(end) => (end, true),
            None if seeds::given_name(text, anchor) && tokens::upper_initial(surface(anchor)) => {
                (anchor.end, false)
            }
            None => continue,
        };
        let mut next = i + 1;
        let mut particles = Vec::new();
        while let Some(&word) = words.get(next)
            && word.start >= end
            && particle(word)
            && gap(end, word.start)
        {
            particles.push(word);
            end = word.end;
            next += 1;
        }
        let name = words.get(next).copied().filter(|&w| {
            let key = places::key(surface(w));
            tokens::upper_initial(surface(w))
                && gap(end, w.start)
                && (MONTHS.contains(&key.as_str())
                    || (!particles.is_empty()
                        && lexicon::is_function_word(&tokens::key(surface(w)))))
        });
        // "Du" and "Des" are a whole surname when no name follows them.
        let alone = particles.last().copied().filter(|&w| {
            matches!(tokens::key(surface(w)).as_str(), "du" | "des")
                && words
                    .get(next)
                    .is_none_or(|&n| !gap(end, n.start) || !tokens::upper_initial(surface(n)))
        });
        let Some(last) = name.or(alone) else { continue };
        if (!titled && particles.is_empty()) || !free(last) {
            continue;
        }
        let first = particles.first().copied().unwrap_or(last);
        let whole = ByteSpan {
            start: first.start,
            end: last.end,
        };
        if first.start < last.start {
            names.insert(&text[whole.start..whole.end]);
        }
        found.push(if free(whole) { whole } else { last });
    }
    for name in names {
        for (start, _) in text.match_indices(name) {
            let span = ByteSpan {
                start,
                end: start + name.len(),
            };
            let bounded = !text[..start].ends_with(char::is_alphanumeric)
                && !text[span.end..].starts_with(char::is_alphanumeric);
            if bounded && free(span) && !found.iter().any(|f| f.start < span.end && start < f.end) {
                found.push(span);
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// A title of a court, which a surname follows as it follows "M.".
fn magistrate(word: &str) -> bool {
    matches!(
        tokens::key(word).as_str(),
        "président"
            | "présidente"
            | "juge"
            | "conseiller"
            | "conseillère"
            | "procureur"
            | "procureure"
    )
}

/// French surnames which are also everyday words. A list, so that the
/// adjectives of a court, "Président Social", are never asked.
const WORD_SURNAMES: [&str; 60] = [
    "barbier",
    "berger",
    "blanc",
    "bon",
    "bonnet",
    "bouvier",
    "boucher",
    "boulanger",
    "bourgeois",
    "brun",
    "carpentier",
    "chevalier",
    "clerc",
    "colin",
    "comte",
    "coq",
    "couturier",
    "duc",
    "fabre",
    "faure",
    "fleur",
    "fontaine",
    "forestier",
    "gay",
    "grand",
    "gros",
    "guerrier",
    "jardin",
    "joly",
    "lamy",
    "lebon",
    "leroy",
    "loup",
    "marchal",
    "marchand",
    "masson",
    "mercier",
    "meunier",
    "moulin",
    "noir",
    "pape",
    "pasteur",
    "pelletier",
    "perrier",
    "petit",
    "poisson",
    "potier",
    "prince",
    "renard",
    "rivière",
    "roche",
    "roger",
    "rose",
    "rousseau",
    "roux",
    "roy",
    "sauvage",
    "tessier",
    "vasseur",
    "verdier",
];

/// A month, or a surname which is also an everyday word.
fn everyday(word: &str) -> bool {
    MONTHS.contains(&places::key(word).as_str())
        || WORD_SURNAMES.contains(&tokens::key(word).as_str())
}

/// Whether a year follows: "Mars 2024" is a date.
fn dated(after: &str) -> bool {
    let after = after.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
    after.chars().take_while(char::is_ascii_digit).count() == 4
}

fn without(standard: &mut DetectionReport, shown: &impl Fn(ByteSpan) -> bool) {
    standard.entities.retain(|d| !shown(d.span));
    standard.identifier_reviews.retain(|d| !shown(d.span));
    standard.identity_claims.retain(|&span, _| !shown(span));
}

pub(super) fn compute(
    input: &[u8],
    report: &DetectionReport,
    applied: &Applied,
) -> Result<Computed, TxtError> {
    let (text, _) = decode(input)?;
    // Everything below reads the report as this route does; the guard then
    // requires what is left of it.
    let independent = independent_spans(text, &standard_unprepared(report))?;
    let (mut known, ill_formed) = super::amounts::read(text, report, &independent);
    let set_aside = set_broken_proposals_aside(text, &mut known);
    let report = &known;
    let evidence = report.c11_functional_nominal();
    if !evidence.is_available() {
        return Err(crate::inference::InferenceError::IncompleteAnalysis.into());
    }
    let mut admission = admit(text, evidence, &applied.added)?;
    remember(text, &report.case_memory, &mut admission.keys);
    // Before the user's answers, which apply to what a break made us ask.
    let mut cut = wraps::apply(text, &mut admission.keys, &report.case_memory.names);
    cut.masked
        .extend(super::admission::office_surnames(text, &admission.seeds));
    admission.keys.retain(|k, _| !applied.rejected.contains(k));
    for (k, status) in &mut admission.keys {
        if *status == Status::Ask && applied.accepted.contains(k) {
            *status = Status::AutoHomograph;
        }
    }

    // A range only the model proposed is no identifier: a name found in it
    // gets its dictionary pseudonym and the rest keeps a neutral mask.
    let mut standard = standard_unprepared(report);
    let independent = independent_spans(text, &standard)?;
    // What the user leaves in clear is no row any more: a name inside is read.
    let shown = |span: ByteSpan| super::leave::within(&applied.left, span);
    without(&mut standard, &shown);
    part_names_from_dates(text, &mut standard);
    let splittable = |d: &Detection| {
        d.source == DetectionSource::Nemo
            && !identifier_shaped(&text[d.span.start..d.span.end])
            && !independent.iter().any(|&s| overlaps(s, d.span))
    };
    let rows = || standard.entities.iter().chain(&standard.identifier_reviews);
    let mut protected: Vec<ByteSpan> = rows().filter(|d| !splittable(d)).map(|d| d.span).collect();
    // Other writings of a name are looked for in the whole text: never in a
    // note of the review.
    protected.extend(crate::txt::note_ranges(text));
    let mut held = protected.clone();
    held.extend(&applied.held);
    held.extend(&cut.masked);
    held.extend(cut.names.iter().map(|n| n.0));
    // An employer the model proposed nothing on is asked as a company.
    let companies: Vec<ByteSpan> = standard_policy::company_headers(text)
        .into_iter()
        .filter(|&company| !rows().any(|d| overlaps(d.span, company)))
        .collect();
    held.extend(&companies);
    // Where the words around it announce a place, a word which is only maybe a
    // name, as one written under a name in a table, is that place.
    let words = super::tokens::words(text);
    held.extend(
        super::place_contexts::announced(text, &words, &[])
            .hidden
            .into_iter()
            .filter(|place| {
                super::tokens::words(&text[place.start..place.end])
                    .into_iter()
                    .all(|word| {
                        let written = &text[place.start + word.start..place.start + word.end];
                        matches!(
                            admission.keys.get(&super::tokens::key(written)),
                            None | Some(Status::Ask)
                        )
                    })
            }),
    );
    let mut occurrences = find(text, &admission.keys, &held)?;
    admission.keys.retain(|key, _| {
        !companies.iter().any(|&company| {
            super::places::key(&text[company.start..company.end])
                .split(' ')
                .any(|word| word == super::places::key(key))
        }) || occurrences
            .iter()
            .flat_map(|o| &o.parts)
            .any(|p| p.key == *key)
    });
    occurrences::add_cut(
        text,
        &mut occurrences,
        &cut.names,
        &admission.keys,
        &protected,
    );
    // After a postcode, what a proposal says of a part of the town is said of
    // its whole name: a place is replaced, anything else is asked.
    let proposed = |d: &&Detection, town: ByteSpan| {
        d.source == DetectionSource::Nemo && overlaps(d.span, town)
    };
    let towns: Vec<(ByteSpan, bool)> =
        standard_policy::towns_after_codes(text, &super::tokens::words(text))
            .into_iter()
            .filter(|&town| {
                !independent.iter().any(|&s| overlaps(s, town))
                    && !applied.held.iter().any(|&s| overlaps(s, town))
            })
            .filter_map(|town| {
                let mut touching = rows().filter(|d| proposed(d, town)).peekable();
                let named = occurrences.iter().any(|o| overlaps(o.span, town));
                if touching.peek().is_none() && !named {
                    return None;
                }
                let place = !named
                    && touching
                        .all(|d| matches!(d.category, Category::Location | Category::Address));
                Some((town, !place))
            })
            .collect();
    if !towns.is_empty() {
        // Neither a name nor a row of its own is left inside such a town.
        held.extend(towns.iter().map(|t| t.0));
        occurrences = find(text, &admission.keys, &held)?;
        // The names cut at a line end are not found again by that reading.
        let apart: Vec<ByteSpan> = protected
            .iter()
            .copied()
            .chain(towns.iter().map(|t| t.0))
            .collect();
        occurrences::add_cut(text, &mut occurrences, &cut.names, &admission.keys, &apart);
        admission.keys.retain(|key, _| {
            !towns.iter().any(|&(town, _)| {
                super::places::key(&text[town.start..town.end])
                    .split(' ')
                    .any(|word| word == super::places::key(key))
            }) || occurrences
                .iter()
                .flat_map(|o| &o.parts)
                .any(|p| p.key == *key)
        });
        let cuts: Vec<ByteSpan> = towns.iter().map(|t| t.0).collect();
        for list in [&mut standard.entities, &mut standard.identifier_reviews] {
            *list = list
                .iter()
                .flat_map(|d| {
                    if d.source == DetectionSource::Nemo
                        && cuts.iter().any(|&c| overlaps(c, d.span))
                    {
                        standard_policy::around(text, d.span, &cuts)
                            .into_iter()
                            // What is left of a code is read on its own.
                            .filter(|s| text[s.start..s.end].chars().any(char::is_alphabetic))
                            .map(|span| Detection { span, ..d.clone() })
                            .collect()
                    } else {
                        vec![d.clone()]
                    }
                })
                .collect();
        }
    }
    let rows = || standard.entities.iter().chain(&standard.identifier_reviews);
    let split: BTreeSet<ByteSpan> = rows()
        .filter(|d| splittable(d) && occurrences.iter().any(|o| overlaps(o.span, d.span)))
        .map(|d| d.span)
        .collect();
    for list in [&mut standard.entities, &mut standard.identifier_reviews] {
        *list = list
            .iter()
            .flat_map(|d| {
                if split.contains(&d.span) {
                    remainder(text, d, &occurrences)
                } else {
                    vec![d.clone()]
                }
            })
            .collect();
        list.sort_by_key(Detection::span);
        list.dedup_by_key(|d| d.span);
    }
    standard
        .identity_claims
        .retain(|span, _| !split.contains(span));

    let split_rows: Vec<ByteSpan> = split.iter().copied().collect();
    let values = Values {
        report,
        independent: &independent,
        occurrences: &occurrences,
        split_rows: &split_rows,
        towns: &towns,
        cut: &cut,
        ill_formed: &ill_formed,
        applied,
        limits: &[],
        rules_only: false,
    };
    // A Word text is read again over its passages, from the same rows.
    let before = (!report.passages.is_empty()).then(|| standard.clone());
    let (mut policy, mut wrapped, rest) = values.read(text, &mut standard)?;
    if let Some(before) = before {
        second_reading::add(
            &values,
            text,
            before,
            &mut standard,
            &mut policy,
            &mut wrapped,
        )?;
    }
    hide_cut_names(&mut standard, &mut policy, &wrapped.pieces);
    hide_address_lines(text, &mut policy, &wrapped.lines, &applied.values.keep)?;
    without(&mut standard, &shown);
    policy.slots.retain(|s| !shown(s.span));
    policy.masked.retain(|&s| !shown(s));
    policy.uncertified.extend(&applied.left);
    let in_streets = leave_streets_their_names(&mut occurrences, &policy.slots);
    admission.keys.retain(|key, _| !in_streets.contains(key));
    let replaced_whole: Vec<ByteSpan> = wrapped.whole.iter().map(|d| d.span).collect();
    standard.entities.extend(wrapped.whole);
    standard.entities.sort_by_key(Detection::span);
    // Without passages, the written lines stand for them: an employee number
    // alone under its label is asked, as in a Word text.
    if report.passages.is_empty() {
        for span in second_reading::numbers_under_a_label(text, &written_lines(text)) {
            let decided = standard
                .entities
                .iter()
                .chain(&standard.identifier_reviews)
                .map(|d| d.span)
                .chain(policy.slots.iter().map(|v| v.span))
                .chain(occurrences.iter().map(|o| o.span))
                .chain(policy.user_kept.iter().map(|k| k.0))
                .any(|other| overlaps(other, span));
            if decided {
                continue;
            }
            // The label holds, whatever the model takes the number for.
            policy.kept.retain(|k| !overlaps(k.0, span));
            policy.uncertified.push(span);
            standard.keepable_remainders.insert(span);
            standard.identifier_reviews.push(Detection {
                span,
                category: Category::EmployeeId,
                confidence: Confidence(1.0),
                source: DetectionSource::Rule,
                identity: None,
            });
        }
    }
    // What only has the shape of an identifier is the user's to decide, where
    // neither a rule nor the model reads anything already.
    let taken: Vec<Detection> = standard
        .entities
        .iter()
        .chain(&standard.identifier_reviews)
        .cloned()
        .collect();
    for row in rules::doubtful_identifiers(text, &taken) {
        if !policy
            .slots
            .iter()
            .any(|slot| overlaps(slot.span, row.span))
        {
            standard.keepable_remainders.insert(row.span);
            standard.identifier_reviews.push(row);
        }
    }
    // So is a line which may go on an address.
    for &span in &wrapped.asked {
        standard.keepable_remainders.insert(span);
        standard.identifier_reviews.push(Detection {
            span,
            category: Category::SensitiveData,
            confidence: Confidence(1.0),
            source: DetectionSource::Nemo,
            identity: None,
        });
    }
    // A number the model calls a date and which has not the shape of one, where
    // nothing else decided of it.
    // So is what a broken proposal of the model stood on.
    let broken = set_aside.into_iter().map(review_row);
    for row in numbers_taken_for_dates(text, report)
        .into_iter()
        .chain(broken)
    {
        let decided = standard
            .entities
            .iter()
            .chain(&standard.identifier_reviews)
            .map(|d| d.span)
            .chain(policy.slots.iter().map(|v| v.span))
            .chain(policy.kept.iter().map(|k| k.0))
            .chain(occurrences.iter().map(|o| o.span))
            .any(|other| overlaps(other, row.span));
        if !decided {
            standard.keepable_remainders.insert(row.span);
            standard.identifier_reviews.push(row);
        }
    }
    // What the model alone asks about is the user's to decide: no rule, no
    // checked key and no account reading proves an identifier there. Where
    // there is no digit, a rule which reads an address or a name proves none.
    let proofs = independent_rows(text, &standard_unprepared(report))?;
    for row in &standard.identifier_reviews {
        let numbered = text[row.span.start..row.span.end].contains(|c: char| c.is_ascii_digit());
        let proven = proofs.iter().any(|&(category, span)| {
            overlaps(span, row.span)
                && (numbered
                    || !matches!(
                        category,
                        Category::Address | Category::Organization | Category::Location
                    ))
        });
        if row.source == DetectionSource::Nemo
            && !proven
            && !rules::keyed(&text[row.span.start..row.span.end])
        {
            standard.keepable_remainders.insert(row.span);
        }
    }
    let covered: Vec<ByteSpan> = occurrences
        .iter()
        .map(|o| o.span)
        .chain(policy.slots.iter().map(|s| s.span))
        // What the reading of the words alone left in clear does not settle
        // a surname: only the user's answer does.
        .chain(
            policy
                .kept
                .iter()
                .filter(|k| k.1 == super::clear::ClearReason::UserKept)
                .map(|k| k.0),
        )
        .chain(applied.left.iter().copied())
        .chain(
            standard
                .entities
                .iter()
                .chain(&standard.identifier_reviews)
                .map(Detection::span),
        )
        .collect();
    for (category, span) in other_writings(text, &policy.slots, &covered) {
        standard.keepable_remainders.insert(span);
        standard.identifier_reviews.push(Detection {
            category,
            ..review_row(span)
        });
    }
    let covered: Vec<ByteSpan> = covered
        .into_iter()
        .chain(standard.identifier_reviews.iter().map(Detection::span))
        .collect();
    let names: Vec<ByteSpan> = occurrences
        .iter()
        .map(|o| o.span)
        .chain(
            standard
                .entities
                .iter()
                .chain(&standard.identifier_reviews)
                .filter(|d| d.category == Category::Person)
                .map(Detection::span),
        )
        .collect();
    let firm = names_of_a_firm(text, &names, &covered);
    let mut stranded = stranded_names(text, &covered);
    stranded.extend(firm.iter().copied());
    stranded.sort_unstable();
    stranded.dedup();
    for span in stranded {
        policy.kept.retain(|k| !overlaps(k.0, span));
        standard.keepable_remainders.insert(span);
        standard.identifier_reviews.push(Detection {
            category: Category::Person,
            ..review_row(span)
        });
    }
    let covered: Vec<ByteSpan> = covered
        .into_iter()
        .chain(standard.identifier_reviews.iter().map(Detection::span))
        .collect();
    // A proposal which only reads the type of an establishment, or words of
    // that kind after it, is answered by the question on its name.
    let only_the_kind = |d: &Detection, n: &establishments::Named| {
        let read = n.name.start.max(n.type_words.end);
        // "du 41ème" is what a proposal cut after "CSA" leaves of it.
        let linked = |from: usize| {
            text.get(from..n.type_words.start).is_some_and(|before| {
                before.split_whitespace().all(|w| {
                    matches!(w.to_lowercase().as_str(), "de" | "du" | "au" | "à")
                        || super::clear::is_body(w)
                })
            })
        };
        d.source == DetectionSource::Nemo
            && (n.type_words.start <= d.span.start || linked(d.span.start))
            && d.span.start <= n.name.start
            && (d.span.end <= read || super::clear::never_a_name(text, read, d.span.end))
    };
    let rows = || standard.entities.iter().chain(&standard.identifier_reviews);
    let proposed: Vec<ByteSpan> = rows()
        .filter(|d| d.source == DetectionSource::Nemo)
        .map(Detection::span)
        .collect();
    let settled: Vec<ByteSpan> = covered
        .iter()
        .copied()
        .filter(|span| !proposed.contains(span))
        .collect();
    let mut named = establishments::named(text, &settled);
    named.retain(|n| rows().all(|d| !overlaps(n.name, d.span) || only_the_kind(d, n)));
    for list in [&mut standard.entities, &mut standard.identifier_reviews] {
        list.retain(|d| !named.iter().any(|n| only_the_kind(d, n)));
    }
    for span in named.iter().map(|n| n.name) {
        policy.kept.retain(|k| !overlaps(k.0, span));
        standard.keepable_remainders.insert(span);
        standard.identifier_reviews.push(Detection {
            category: Category::Organization,
            ..review_row(span)
        });
    }
    standard.identifier_reviews.sort_by_key(Detection::span);
    without(&mut standard, &shown);

    let mut written = BTreeMap::<String, Vec<ByteSpan>>::new();
    for part in occurrences.iter().flat_map(|o| &o.parts) {
        written.entry(part.key.clone()).or_default().push(part.span);
    }
    let roles = roles(text, &admission, &written);
    let originals = written
        .iter()
        .filter_map(|(key, spans)| {
            let mut forms = BTreeMap::<Cow<'_, str>, usize>::new();
            for span in spans {
                *forms
                    .entry(unbroken(&text[span.start..span.end]))
                    .or_default() += 1;
            }
            // The smallest of the most frequent forms, for a stable display.
            let best = forms
                .iter()
                .max_by_key(|&(form, n)| (*n, std::cmp::Reverse(form.clone())));
            best.map(|(form, _)| (key.clone(), form.to_string()))
        })
        .collect();

    let counts: BTreeMap<String, usize> = written
        .iter()
        .filter(|(k, _)| admission.keys.get(*k) != Some(&Status::Ask))
        .map(|(k, spans)| (k.clone(), spans.len()))
        .collect();
    let families = variants::families(&counts);
    let mut attached = families.automatic;
    attached.retain(|variant, _| !applied.detached.contains(variant));
    let mut automatic_attachments: BTreeSet<String> = attached.keys().cloned().collect();
    for (variant, base) in &applied.attached {
        let root = attached.get(base).unwrap_or(base).clone();
        if root == *variant {
            return Err(TxtError::InvalidSpan);
        }
        for other in attached.values_mut() {
            if other == variant {
                other.clone_from(&root);
            }
        }
        attached.insert(variant.clone(), root);
        automatic_attachments.remove(variant);
    }
    let near: Vec<_> = families
        .near
        .into_iter()
        .filter(|(variant, base)| attached.get(variant) != Some(base))
        .collect();

    // Nothing the model called a person disappears without a trace.
    let words = tokens::words(text);
    let mut candidates = BTreeMap::new();
    let decided: Vec<ByteSpan> = policy
        .slots
        .iter()
        .map(|s| s.span)
        .chain(policy.kept.iter().map(|k| k.0))
        .chain(policy.towns_asked.iter().copied())
        .chain(
            cut.masked
                .iter()
                .chain(&rest)
                .chain(&wrapped.pieces)
                .copied(),
        )
        .chain(replaced_whole)
        .chain(applied.left.iter().copied())
        // Already asked: not listed a second time as an unknown word.
        .chain(firm.iter().copied())
        .collect();
    // The initials of a name are written with it: never a lone letter left.
    let initial = |word: ByteSpan| {
        occurrences
            .iter()
            .any(|o| o.initials.is_some_and(|i| overlaps(i, word)))
    };
    let outside = |word: ByteSpan| {
        !replaced(&occurrences, word)
            && !initial(word)
            && !protected.iter().any(|&p| overlaps(p, word))
            && !decided.iter().any(|&d| overlaps(d, word))
    };
    // An unknown proper name is shown, never missed in silence: it may be an
    // organization or a place written without any announcing word.
    for &word in &words {
        let surface = &text[word.start..word.end];
        let key = tokens::key(surface);
        if tokens::upper_initial(surface)
            && surface.chars().count() > 1
            && surface.chars().any(char::is_alphabetic)
            && !super::lexicon::is_common_word(&key)
            && !super::lexicon::is_function_word(&key)
            && !super::lexicon::is_civil_title(&key)
            && !super::lexicon::is_legal_stopword(&key)
            && super::lexicon::female_share(&key).is_none()
            && !super::clear::is_general(&key)
            && !super::clear::is_body(surface)
            && !establishments::is_unit_acronym(text, word.start, surface)
            && !admission.keys.contains_key(&key)
            && outside(word)
        {
            candidates.insert(word, CandidateReason::Unlisted);
        }
    }
    // A word in capitals inside a lowercase sentence may name something,
    // common word or not.
    for &word in &words {
        let surface = &text[word.start..word.end];
        let key = tokens::key(surface);
        if surface.chars().filter(|c| c.is_alphabetic()).count() > 1
            && !surface.chars().any(char::is_lowercase)
            && !super::admission::sentence_initial(text, word.start)
            && lowercase_line(text, word.start)
            && !super::lexicon::is_function_word(&key)
            && !super::lexicon::is_civil_title(&key)
            && !super::lexicon::is_legal_stopword(&key)
            && super::lexicon::female_share(&key).is_none()
            && !super::clear::is_general(&key)
            && !super::clear::is_body(surface)
            && !establishments::is_unit_acronym(text, word.start, surface)
            && !admission.keys.contains_key(&key)
            && outside(word)
        {
            candidates.insert(word, CandidateReason::Unlisted);
        }
    }
    for &span in &policy.unwritten {
        if outside(span) {
            candidates.insert(span, CandidateReason::Unlisted);
        }
    }
    for &span in &admission.candidates {
        if outside(span) {
            candidates.insert(span, CandidateReason::Unlisted);
        }
    }
    for person in report
        .entities
        .iter()
        .chain(&report.identifier_reviews)
        .filter(|d| d.category == Category::Person)
    {
        for word in name_words(text, &words, person.span) {
            if outside(word) {
                candidates.insert(word, CandidateReason::ModelPersonNotAdmitted);
            }
        }
    }
    for (variant, _) in &near {
        if let Some(&span) = written.get(variant).and_then(|spans| spans.first()) {
            candidates.insert(span, CandidateReason::NearVariant);
        }
    }
    let mut origins = BTreeMap::<String, BTreeSet<&'static str>>::new();
    for seed in &admission.seeds {
        for &word in &seed.words {
            for span in std::iter::once(word).chain(tokens::parts(text, word)) {
                origins
                    .entry(tokens::key(&text[span.start..span.end]))
                    .or_default()
                    .insert(seed.source.name());
            }
        }
    }
    // The rules read the text themselves: nothing of theirs stays on a note.
    let notes = crate::txt::note_ranges(text);
    if !notes.is_empty() {
        let noted = |s: ByteSpan| notes.iter().any(|&n| overlaps(n, s));
        policy.slots = policy
            .slots
            .drain(..)
            .flat_map(|slot| {
                let left = crate::txt::outside_notes(text, slot.span, &notes);
                let whole = left == [slot.span];
                left.into_iter().map(move |span| {
                    let piece = &text[span.start..span.end];
                    // A part of a date, or of a street without its way word,
                    // has no replacement of its own kind: it is masked.
                    let shapeless = !whole
                        && match slot.kind {
                            ValueKind::BirthDate | ValueKind::Date => true,
                            ValueKind::Street => standard_policy::way_end(piece).is_none(),
                            _ => false,
                        };
                    ValueSlot {
                        span,
                        kind: if shapeless {
                            ValueKind::AddressLine
                        } else {
                            slot.kind
                        },
                        key: if whole {
                            slot.key.clone()
                        } else {
                            super::places::key(piece)
                        },
                    }
                })
            })
            .collect();
        policy.kept.retain(|k| !noted(k.0));
        policy.user_kept.retain(|k| !noted(k.0));
        policy.masked = policy
            .masked
            .iter()
            .flat_map(|&s| crate::txt::outside_notes(text, s, &notes))
            .collect();
        candidates.retain(|&s, _| !noted(s));
        standard.cut_around_notes(text);
    }
    let mut computed = Computed {
        originals,
        attached,
        automatic_attachments,
        near,
        origins,
        questioned: only_questioned(text, &admission.keys, &standard),
        statuses: admission.keys,
        occurrences,
        roles,
        standard,
        policy,
        split: split.into_iter().collect(),
        relabeled: BTreeSet::new(),
        corrected: Vec::new(),
        chosen: Vec::new(),
        confirmed: applied.left.clone(),
        left_by: Vec::new(),
        newer: false,
        candidates: candidates
            .into_iter()
            .map(|(span, reason)| Candidate { span, reason })
            .collect(),
        filtered: admission.filtered.len(),
    };
    super::correction::hide_cut_words(text, &mut computed);
    super::glued::hide_glued(text, &mut computed);
    Ok(computed)
}

impl Computed {
    pub(super) fn pending(&self, occurrence: &Occurrence) -> bool {
        !occurrence.proven_compound
            && occurrence
                .parts
                .iter()
                .any(|p| self.statuses.get(&p.key) == Some(&Status::Ask))
    }

    /// The keys a plan lists, in the order their ids follow.
    fn listed(&self) -> impl Iterator<Item = &String> {
        // A key has a pseudonym to show when it is written somewhere as a name,
        // or when a name attached to it is. One written only inside what is
        // replaced otherwise has none; it stays known to the guards.
        let written: BTreeSet<&String> = self
            .occurrences
            .iter()
            .flat_map(|o| &o.parts)
            .flat_map(|p| [Some(&p.key), self.attached.get(&p.key)])
            .flatten()
            .collect();
        self.statuses.keys().filter(move |k| {
            !k.chars().any(name_hyphen) && !self.relabeled.contains(*k) && written.contains(k)
        })
    }

    fn id(&self, key: &str) -> Option<KeyId> {
        self.listed().position(|k| k == key).map(KeyId)
    }

    fn near_ids(&self) -> Vec<(KeyId, KeyId)> {
        self.near
            .iter()
            .filter_map(|(v, b)| Some((self.id(v)?, self.id(b)?)))
            .collect()
    }

    fn keys(&self) -> Vec<PlanKey> {
        self.listed()
            .map(|k| {
                let holds = |o: &&Occurrence| o.parts.iter().any(|p| p.key == *k);
                PlanKey {
                    key: k.clone(),
                    original: self.originals.get(k).cloned().unwrap_or_else(|| k.clone()),
                    role: match self.roles.get(k) {
                        Some(Role::Given(_)) => "given",
                        Some(Role::Surname | Role::Bound(_)) => "surname",
                        Some(Role::Ambivalent(_)) | None => "ambivalent",
                    },
                    question: self.statuses[k] == Status::Ask
                        && self
                            .occurrences
                            .iter()
                            .filter(holds)
                            .any(|o| !o.proven_compound),
                    occurrences: self
                        .occurrences
                        .iter()
                        .filter(holds)
                        .map(|o| o.span)
                        .collect(),
                    parts: self
                        .occurrences
                        .iter()
                        .flat_map(|o| &o.parts)
                        .filter(|p| p.key == *k)
                        .map(|p| p.span)
                        .collect(),
                    origins: self.origins.get(k).into_iter().flatten().copied().collect(),
                    common_word: super::lexicon::is_common_word(k),
                    listed_given_name: super::lexicon::female_share(k).is_some(),
                    corrections: correction::of_name(self, k),
                    attached_to: self.attached.get(k).and_then(|root| self.id(root)),
                    attached_automatically: self.automatic_attachments.contains(k),
                }
            })
            .collect()
    }

    fn staging(&self, decisions: &[Decision]) -> NominalStaging {
        NominalStaging {
            initials: self
                .occurrences
                .iter()
                .filter_map(|o| Some((o.span.start, o.initials?)))
                .collect(),
            slots: self
                .occurrences
                .iter()
                .map(|o| {
                    let parts = o.parts.iter().map(|p| (p.span, p.key.clone())).collect();
                    (o.span, parts)
                })
                .collect(),
            roles: self.roles.clone(),
            attached: self.attached.clone(),
            residual: self
                .statuses
                .iter()
                .filter(|(key, _)| !self.questioned.contains(*key))
                .map(|(key, status)| (key.clone(), *status))
                .collect(),
            decisions: decisions.to_vec(),
            values: self.policy.slots.clone(),
            asked: self
                .standard
                .identifier_reviews
                .iter()
                .map(Detection::span)
                .chain(self.policy.unwritten.iter().copied())
                .collect(),
            confirmed: self.confirmed.clone(),
            newer: self.newer,
        }
    }

    fn revision(&self, report: &DetectionReport) -> Result<[u8; 32], TxtError> {
        staging_seal(report, &self.staging(&[]))
    }
}

/// What the user decides about names, without the standard review.
#[derive(Clone)]
pub struct NamePlan {
    pub revision: [u8; 32],
    pub keys: Vec<PlanKey>,
    pub candidates: Vec<Candidate>,
    pub near_variants: Vec<(KeyId, KeyId)>,
    /// Occurrences replaced without any question.
    pub automatic: Vec<ByteSpan>,
    /// Occurrences blocked until a name question is answered.
    pub pending: Vec<ByteSpan>,
    /// Replaced informations which are not names.
    pub values: Vec<ValueSlot>,
    /// Model rows left in clear without a question, with the reason.
    pub kept_clear: Vec<(ByteSpan, super::clear::ClearReason)>,
    /// What each value the user chose to keep in clear is.
    pub user_kept: Vec<(ByteSpan, ValueKind)>,
    /// Occurrences the user had replaced by a neutral mask.
    pub masked: Vec<ByteSpan>,
    /// Distinct non-name values asked by this policy.
    pub value_questions: usize,
    /// What else each replaced value may be said to be, by occurrence.
    pub value_corrections: BTreeMap<ByteSpan, Vec<Recategory>>,
    /// Replaced values the user recategorized: only undoing that shows them.
    pub corrected: Vec<ByteSpan>,
    /// The category chosen for what a correction which `value_corrections` and
    /// the keys did not offer replaces: it says nothing of the replacement.
    pub chosen: Vec<(ByteSpan, Recategory)>,
    /// Sensitive values the user confirmed as visible: always to be flagged.
    pub confirmed: Vec<ByteSpan>,
    /// For each of them, the start of every confirmation which shows it.
    pub confirmed_by: Vec<Vec<usize>>,
}

/// Only an untouched C11 inspection may be planned.
fn check_sealed(report: &DetectionReport) -> Result<(), TxtError> {
    let seal = export_state_seal(report)?;
    if !matches!(report.lexical_staging, Some(ExportStaging::Unprepared(state)) if state == seal) {
        return Err(TxtError::StaleReport);
    }
    Ok(())
}

/// The same, for the session which made it.
fn check(session: &TxtSession, report: &DetectionReport) -> Result<(), TxtError> {
    session.check_inspection(report)?;
    check_sealed(report)
}

fn names_a_key(decision: &NameDecision) -> bool {
    matches!(
        decision,
        NameDecision::IsName { .. }
            | NameDecision::NotAName { .. }
            | NameDecision::Attach { .. }
            | NameDecision::Detach { .. }
    )
}

/// The plan without decisions of one sealed report. A host may keep it while
/// the review is open, so that each choice is computed once: it holds document
/// text and stays in memory. An export never takes a kept one.
pub struct NamesAnalysis {
    input: [u8; 32],
    seal: [u8; 32],
    revision: [u8; 32],
    computed: Computed,
    plan: OnceLock<NamePlan>,
}

/// The review under some decisions, computed once.
pub struct NamesState<'a> {
    input: &'a [u8],
    report: &'a DetectionReport,
    decisions: &'a [Decision],
    revision: [u8; 32],
    computed: Cow<'a, Computed>,
}

pub fn analyze_names(input: &[u8], report: &DetectionReport) -> Result<NamesAnalysis, TxtError> {
    check_sealed(report)?;
    let computed = compute(input, report, &Applied::default())?;
    Ok(NamesAnalysis {
        input: Sha256::digest(input).into(),
        seal: export_state_seal(report)?,
        revision: computed.revision(report)?,
        computed,
        plan: OnceLock::new(),
    })
}

impl NamesAnalysis {
    /// The plan without decisions: `KeyId`s of decisions refer to it.
    pub fn base(&self, input: &[u8]) -> Result<&NamePlan, TxtError> {
        if let Some(plan) = self.plan.get() {
            return Ok(plan);
        }
        let plan = plan_of(input, &self.computed, self.revision)?;
        Ok(self.plan.get_or_init(|| plan))
    }

    /// The keys a decision may name: those of the plan without decisions, then
    /// those of the names which only show once a value is left in clear.
    pub fn keys_under<'a>(
        &'a self,
        input: &'a [u8],
        report: &'a DetectionReport,
        decisions: &[Decision],
    ) -> Result<Vec<PlanKey>, TxtError> {
        let mut keys = self.base(input)?.keys.clone();
        let leaves = |d: &Decision| matches!(d.name, NameDecision::LeaveSensitive { .. });
        if decisions.iter().any(leaves) {
            // Without the decisions about names, this does not come back here.
            let keyless: Vec<Decision> = decisions
                .iter()
                .filter(|d| !names_a_key(&d.name))
                .cloned()
                .collect();
            for found in self.under(input, report, &keyless)?.plan()?.keys {
                if !keys.iter().any(|k| k.key == found.key) {
                    keys.push(found);
                }
            }
        }
        Ok(keys)
    }

    /// The review under `decisions`, refused when they belong to another plan,
    /// or when the report is no longer the one analyzed.
    pub fn under<'a>(
        &'a self,
        input: &'a [u8],
        report: &'a DetectionReport,
        decisions: &'a [Decision],
    ) -> Result<NamesState<'a>, TxtError> {
        check_sealed(report)?;
        if export_state_seal(report)? != self.seal
            || <[u8; 32]>::from(Sha256::digest(input)) != self.input
        {
            return Err(TxtError::StaleReport);
        }
        let (text, _) = decode(input)?;
        let computed = if decisions.is_empty() {
            Cow::Borrowed(&self.computed)
        } else {
            let keys = if decisions.iter().any(|d| names_a_key(&d.name)) {
                self.keys_under(input, report, decisions)?
            } else {
                Vec::new()
            };
            let names: Vec<&str> = keys.iter().map(|k| k.key.as_str()).collect();
            let mut applied = resolve(decisions, self.revision, &names)?;
            for &span in &applied.added {
                span.slice(text)?;
            }
            // Corrections alone start from the plan already computed.
            let alone = decisions.iter().all(|d| {
                matches!(
                    d.name,
                    NameDecision::Recategorize { .. }
                        | NameDecision::HideAs { .. }
                        | NameDecision::HidePassage { .. }
                )
            });
            let under = |applied: &Applied| {
                if applied.recategorized.is_empty() && applied.passages.is_empty() {
                    compute(input, report, applied)
                } else {
                    correction::apply(input, report, applied, alone.then_some(&self.computed))
                }
            };
            let computed = if applied.leave.is_empty() {
                under(&applied)?
            } else {
                // A confirmed name may cut the value it is written in, and may
                // not exist before that value is left: it is said after.
                let mut values = applied.clone();
                values.accepted.clear();
                let left_by = super::leave::spans(text, &under(&values)?, &applied.leave)?;
                applied.left = left_by.iter().map(|l| l.0).collect();
                applied.left.dedup();
                // An earlier correction of what is now left gives way. A later
                // one has already set the confirmation aside.
                let left = applied.left.clone();
                let apart = |span: ByteSpan| !left.iter().any(|&shown| overlaps(shown, span));
                applied.recategorized.retain(|c| apart(c.0));
                applied.passages.retain(|&p| apart(p));
                let mut computed = under(&applied)?;
                super::leave::keep_hidden(text, &mut computed);
                computed.left_by = left_by;
                computed.newer = true;
                computed
            };
            let mut computed = computed;
            super::plurals::ask(text, &mut computed, &applied);
            Cow::Owned(computed)
        };
        Ok(NamesState {
            input,
            report,
            decisions,
            revision: self.revision,
            computed,
        })
    }
}

/// What "hide" does with a name typed for a voice, in ranges of `written`. A
/// title stays, and so does a number of one or two digits ("Témoin 2"); a word
/// which mixes digits takes the neutral label. `None` where no word takes a
/// fictitious name: it is then hidden as any other passage.
#[cfg(feature = "spoken")]
fn voice_words(written: &str) -> Option<(Vec<ByteSpan>, Vec<ByteSpan>)> {
    let title =
        |word: &ByteSpan| super::admission::title_key(&tokens::key(&written[word.start..word.end]));
    let mut words = tokens::words(written);
    // Alone, a title is the name.
    if !words.iter().all(title) {
        words.retain(|word| !title(word));
    }
    words.retain(|word| {
        let said = &written[word.start..word.end];
        let number = said.chars().count() <= 2 && said.chars().all(char::is_numeric);
        // The sign of a number, "n°".
        let sign = matches!(said, "n" | "N") && written[word.end..].starts_with(['°', 'º']);
        !(number || sign || matches!(said, "nº" | "Nº"))
    });
    let (masked, names): (Vec<_>, Vec<_>) = words
        .into_iter()
        .partition(|word| written[word.start..word.end].contains(char::is_numeric));
    (!names.is_empty()).then_some((names, masked))
}

/// The ranges of the voice name at `span` which stay written when it is hidden,
/// or `None` where it is hidden whole, as any other passage.
#[cfg(feature = "spoken")]
pub fn voice_stays(text: &str, span: ByteSpan) -> Option<Vec<ByteSpan>> {
    let written = span.slice(text).ok()?;
    let (names, masked) = voice_words(written)?;
    let mut stays: Vec<ByteSpan> = Vec::new();
    for (at, c) in written.char_indices() {
        let replaced = names
            .iter()
            .chain(&masked)
            .any(|w| w.start <= at && at < w.end);
        if replaced || !c.is_alphanumeric() {
            continue;
        }
        let (start, end) = (span.start + at, span.start + at + c.len_utf8());
        match stays.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => stays.push(ByteSpan { start, end }),
        }
    }
    Some(stays)
}

/// A voice name the user hides, by answering its question or by saying it is a
/// person, is a name of the dictionary like any other: it takes a fictitious
/// name, which later documents of the dossier share. Returns what is left to
/// answer with it.
#[cfg(feature = "spoken")]
fn voices<'a>(
    text: &str,
    report: &DetectionReport,
    computed: &'a Computed,
    answers: &[ReviewDecision],
) -> (Cow<'a, Computed>, Vec<ReviewDecision>) {
    let mut answers = answers.to_vec();
    let rows = &computed.standard.identifier_reviews;
    if report.voiced.is_empty() || answers.len() != rows.len() {
        return (Cow::Borrowed(computed), answers);
    }
    let named = |span: ByteSpan| {
        report.voiced.contains(&span) && span.slice(text).is_ok_and(|w| voice_words(w).is_some())
    };
    let mut hidden = BTreeSet::new();
    let asked: Vec<bool> = rows
        .iter()
        .zip(&answers)
        .map(|(row, answer)| {
            let hide = named(row.span)
                && !matches!(
                    answer,
                    ReviewDecision::Keep | ReviewDecision::ExcludeFalsePositive
                );
            if hide {
                hidden.insert(row.span);
            }
            !hide
        })
        .collect();
    hidden.extend(
        computed
            .chosen
            .iter()
            .filter(|&&(span, category)| category == Recategory::Person && named(span))
            .map(|&(span, _)| span),
    );
    let mut voiced = computed.clone();
    let mut kept = asked.iter();
    answers.retain(|_| *kept.next().unwrap_or(&true));
    for span in hidden {
        // Word by word, as the dictionary reads a name.
        let written = &text[span.start..span.end];
        let Some((words, masked)) = voice_words(written) else {
            continue;
        };
        let at = |word: ByteSpan| ByteSpan {
            start: span.start + word.start,
            end: span.start + word.end,
        };
        voiced
            .standard
            .identifier_reviews
            .retain(|d| d.span != span);
        voiced.standard.entities.retain(|d| d.span != span);
        voiced.standard.keepable_remainders.remove(&span);
        voiced.policy.masked.retain(|&masked| masked != span);
        // "Hide as a person" may have written it as a value of its own: it is
        // the same name as under "Hide".
        voiced
            .policy
            .slots
            .retain(|slot| !overlaps(slot.span, span));
        for word in masked {
            correction::mask(&mut voiced, at(word));
        }
        for word in words {
            let mut parts = tokens::parts(written, word);
            if parts.is_empty() {
                parts.push(word);
            }
            let parts: Vec<occurrences::Part> = parts
                .into_iter()
                .map(|part| occurrences::Part {
                    span: at(part),
                    key: tokens::key(&written[part.start..part.end]),
                })
                .collect();
            for part in &parts {
                // What is said in small letters elsewhere is no residue of it.
                voiced.questioned.insert(part.key.clone());
                voiced
                    .roles
                    .entry(part.key.clone())
                    .or_insert(Role::Surname);
            }
            voiced.occurrences.push(Occurrence {
                span: at(word),
                parts,
                proven_compound: true,
                initials: None,
            });
        }
    }
    voiced.occurrences.sort_by_key(|o| o.span);
    (Cow::Owned(voiced), answers)
}

fn plan_of(input: &[u8], computed: &Computed, revision: [u8; 32]) -> Result<NamePlan, TxtError> {
    let spans = |pending: bool| {
        computed
            .occurrences
            .iter()
            .filter(|o| computed.pending(o) == pending)
            .map(|o| o.span)
            .collect()
    };
    let (text, _) = decode(input)?;
    Ok(NamePlan {
        revision,
        keys: computed.keys(),
        value_corrections: correction::of_values(text, computed),
        corrected: computed.corrected.clone(),
        chosen: computed.chosen.clone(),
        confirmed: computed.confirmed.clone(),
        confirmed_by: computed
            .confirmed
            .iter()
            .map(|&span| {
                let left = computed.left_by.iter().filter(|l| l.0 == span);
                left.map(|l| l.1).collect()
            })
            .collect(),
        candidates: computed.candidates.clone(),
        near_variants: computed.near_ids(),
        automatic: spans(false),
        pending: spans(true),
        values: computed.policy.slots.clone(),
        kept_clear: computed.policy.kept.clone(),
        user_kept: computed.policy.user_kept.clone(),
        masked: computed.policy.masked.clone(),
        value_questions: computed.policy.questions,
    })
}

impl NamesState<'_> {
    pub fn plan(&self) -> Result<NamePlan, TxtError> {
        plan_of(self.input, &self.computed, self.revision)
    }

    /// The non-name review: rows are cut around the accepted names, so the list
    /// to answer depends on the decisions.
    pub fn standard_review(
        &self,
        session: &TxtSession,
    ) -> Result<(DetectionReport, ReviewPlan), TxtError> {
        session.check_inspection(self.report)?;
        let mut standard = self.computed.standard.clone();
        let review = session.prepare_review(self.input, &mut standard)?;
        Ok((standard, review))
    }

    /// The base pseudonym each name key would get now. Nothing is bound.
    pub fn pseudonyms(&self, session: &TxtSession) -> Result<BTreeMap<String, String>, TxtError> {
        session.check_inspection(self.report)?;
        let (text, _) = decode(self.input)?;
        session.nominal_preview(text, &self.computed.staging(self.decisions))
    }

    /// What the copy will carry for each voice name the user said is a person:
    /// the list of replaced values holds them as masked until then.
    #[cfg(feature = "spoken")]
    pub fn voiced_names(
        &self,
        session: &TxtSession,
    ) -> Result<BTreeMap<ByteSpan, String>, TxtError> {
        session.check_inspection(self.report)?;
        let (text, _) = decode(self.input)?;
        let keep = vec![ReviewDecision::Keep; self.computed.standard.identifier_reviews.len()];
        let (voiced, _) = voices(text, self.report, &self.computed, &keep);
        let mut found = BTreeMap::new();
        if matches!(voiced, Cow::Borrowed(_)) {
            return Ok(found);
        }
        let names = session.nominal_preview(text, &voiced.staging(self.decisions))?;
        for &(span, category) in &self.computed.chosen {
            if category != Recategory::Person || !self.report.voiced.contains(&span) {
                continue;
            }
            let mut written = text[span.start..span.end].to_owned();
            let Some((_, masked)) = voice_words(&written) else {
                continue;
            };
            let mut changes: Vec<(ByteSpan, &str)> = voiced
                .occurrences
                .iter()
                .filter(|o| span.start <= o.span.start && o.span.end <= span.end)
                .flat_map(|o| &o.parts)
                .filter_map(|part| {
                    let name = names.get(&part.key)?;
                    let at = ByteSpan {
                        start: part.span.start - span.start,
                        end: part.span.end - span.start,
                    };
                    Some((at, name.as_str()))
                })
                .chain(masked.into_iter().map(|at| (at, "[…]")))
                .collect();
            // From the end, so that what is left to write does not move.
            changes.sort_unstable_by_key(|change| change.0);
            for (at, name) in changes.into_iter().rev() {
                written.replace_range(at.start..at.end, name);
            }
            found.insert(span, written);
        }
        Ok(found)
    }

    /// The pseudonym each replaced value would get now.
    pub fn values(&self, session: &TxtSession) -> Result<BTreeMap<ByteSpan, String>, TxtError> {
        session.check_inspection(self.report)?;
        let (text, _) = decode(self.input)?;
        session.value_preview(text, &self.computed.staging(self.decisions))
    }
}

/// The name plan alone, under `decisions`. It approves nothing, and export
/// re-checks the session. `KeyId`s in decisions always refer to the plan
/// without decisions; `revision` is that plan's too.
pub fn inspect_names(
    input: &[u8],
    report: &DetectionReport,
    decisions: &[Decision],
) -> Result<NamePlan, TxtError> {
    analyze_names(input, report)?
        .under(input, report, decisions)?
        .plan()
}

/// The standard review of the inspection with no name plan: what a bench
/// compares protections against.
#[cfg(feature = "identity-diagnostics")]
pub fn reference_review(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
) -> Result<(DetectionReport, ReviewPlan), TxtError> {
    check(session, report)?;
    let mut standard = standard_unprepared(report);
    let review = session.prepare_review(input, &mut standard)?;
    Ok((standard, review))
}

/// The non-name review as it stands under the name `decisions`.
pub fn inspect_standard_review(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    decisions: &[Decision],
) -> Result<(DetectionReport, ReviewPlan), TxtError> {
    check(session, report)?;
    analyze_names(input, report)?
        .under(input, report, decisions)?
        .standard_review(session)
}

/// The base pseudonym each name key would get now, for a preview. Nothing is
/// bound in the session.
pub fn preview_pseudonyms(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    decisions: &[Decision],
) -> Result<BTreeMap<String, String>, TxtError> {
    check(session, report)?;
    analyze_names(input, report)?
        .under(input, report, decisions)?
        .pseudonyms(session)
}

/// The pseudonym each replaced value would get now, for a preview.
pub fn preview_values(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    decisions: &[Decision],
) -> Result<BTreeMap<ByteSpan, String>, TxtError> {
    check(session, report)?;
    analyze_names(input, report)?
        .under(input, report, decisions)?
        .values(session)
}

/// Displays the plan and its obligations; nothing is approved.
pub fn inspect(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
) -> Result<NominalPlan, TxtError> {
    check(session, report)?;
    let computed = compute(input, report, &Applied::default())?;
    let keys = computed.keys();
    let spans = |pending: bool| {
        computed
            .occurrences
            .iter()
            .filter(|o| computed.pending(o) == pending)
            .map(|o| o.span)
            .collect()
    };
    let mut standard = computed.standard.clone();
    let review = session.prepare_review(input, &mut standard)?;
    Ok(NominalPlan {
        revision: computed.revision(report)?,
        keys,
        candidates: computed.candidates.clone(),
        near_variants: computed.near_ids(),
        automatic: spans(false),
        pending: spans(true),
        standard,
        review,
        split: computed.split.clone(),
        filtered: computed.filtered,
    })
}

/// Recomputes the plan from the sealed report with `decisions`, applies the
/// standard decisions `other` and every existing guard, and seals the result
/// for `TxtSession::rewrite`.
pub fn prepare_export(
    session: &TxtSession,
    input: &[u8],
    report: &DetectionReport,
    decisions: &[Decision],
    other: &[ReviewDecision],
) -> Result<DetectionReport, TxtError> {
    check(session, report)?;
    analyze_names(input, report)?
        .under(input, report, decisions)?
        .export(session, other)
}

impl NamesState<'_> {
    /// Applies the standard decisions `other` and every existing guard, and
    /// seals the result for `TxtSession::rewrite`. A host calls it on an
    /// analysis it has just made from the sealed report, never on a kept one.
    pub fn export(
        &self,
        session: &TxtSession,
        other: &[ReviewDecision],
    ) -> Result<DetectionReport, TxtError> {
        session.check_inspection(self.report)?;
        let (input, report, decisions) = (self.input, self.report, self.decisions);
        let computed: &Computed = &self.computed;
        let (text, _) = decode(input)?;
        if computed.occurrences.iter().any(|o| computed.pending(o)) {
            return Err(TxtError::ReviewRequired);
        }
        #[cfg(feature = "spoken")]
        let (voiced, other) = voices(text, report, computed, other);
        #[cfg(feature = "spoken")]
        let (computed, other): (&Computed, &[ReviewDecision]) = (&voiced, &other);
        let slot = |span| Detection {
            span,
            category: Category::Person,
            confidence: Confidence(1.0),
            source: DetectionSource::Nemo,
            identity: None,
        };
        let mut staged = computed.standard.clone();
        let mut source = staged.clone();
        let normal_plan = session.prepare_review(input, &mut staged)?;
        let replaced: Vec<Detection> = computed
            .occurrences
            .iter()
            .map(|o| slot(o.span))
            .chain(computed.policy.slots.iter().map(|s| Detection {
                category: s.kind.category(),
                ..slot(s.span)
            }))
            .collect();
        for row in &replaced {
            if staged
                .entities
                .iter()
                .chain(&staged.identifier_reviews)
                .any(|r| overlaps(r.span, row.span))
            {
                return Err(TxtError::UnmaskedCritical);
            }
            source.entities.push(row.clone());
        }
        staged.entities.extend(replaced);
        staged.entities.sort_by_key(Detection::span);
        source.entities.sort_by_key(Detection::span);
        staged.resolve_export_review_confirmed(
            input,
            &normal_plan,
            other,
            &source,
            &computed.confirmed,
        )?;
        // A temporal certificate is not an export-guard exemption.
        for proof in report
            .nemo_product_observations()
            .iter()
            .filter(|row| row.disposition == crate::txt::NemoDisposition::PreservedHybridTemporal)
        {
            let span = ByteSpan {
                start: proof.raw.start,
                end: proof.raw.end,
            };
            // The certificate only covers dates left in clear: a birth date is
            // replaced whatever it says.
            if computed
                .policy
                .slots
                .iter()
                .any(|s| s.kind == ValueKind::BirthDate && overlaps(s.span, span))
                || computed
                    .policy
                    .uncertified
                    .iter()
                    .any(|&s| overlaps(s, span))
            {
                continue;
            }
            if !crate::txt::nemo_adapter::hybrid_temporal_proof(text, span, &proof.raw.label)
                || staged.entities.iter().any(|d| overlaps(span, d.span))
            {
                return Err(TxtError::UnmaskedCritical);
            }
        }
        let plan = computed.staging(decisions);
        let state = staging_seal(&staged, &plan)?;
        staged.lexical_staging = Some(ExportStaging::Nominal {
            plan: std::sync::Arc::new(plan),
            state,
        });
        Ok(staged)
    }
}

#[cfg(all(test, feature = "nemo-replay", feature = "identity-diagnostics"))]
mod tests {
    use super::*;
    use crate::nemo_replay::c11_archive::replay_c11_hybrid_before_s2;

    const TEXT: &str = "M. Xyzor Qorvex signe. Xyzor paie.";

    #[test]
    fn what_of_a_name_goes_beyond_a_street_is_still_replaced() {
        let text = "1 rue Xyzor Qorvex";
        let at = |word: &str| {
            let start = text.find(word).unwrap();
            ByteSpan {
                start,
                end: start + word.len(),
            }
        };
        let part = |word: &str| super::super::occurrences::Part {
            span: at(word),
            key: word.to_lowercase(),
        };
        let mut occurrences = vec![Occurrence {
            span: at("Xyzor Qorvex"),
            parts: vec![part("Xyzor"), part("Qorvex")],
            proven_compound: false,
            initials: None,
        }];
        let street = ValueSlot {
            span: at("1 rue Xyzor"),
            kind: ValueKind::Street,
            key: "xyzor".into(),
        };
        let left = leave_streets_their_names(&mut occurrences, &[street]);
        assert_eq!(left, BTreeSet::from(["xyzor".to_owned()]));
        assert_eq!(occurrences.len(), 1);
        assert_eq!(occurrences[0].span, at("Qorvex"));
        assert_eq!(occurrences[0].parts, [part("Qorvex")]);
    }

    fn prepared() -> (TxtSession, DetectionReport) {
        prepared_for(TEXT)
    }

    fn prepared_for(text: &str) -> (TxtSession, DetectionReport) {
        let archive = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
            "source_sha256": format!("{:x}", Sha256::digest(text)),
            "complete": true, "window_count": 1, "decoded_unique_rows": 0, "rows": [],
        }))
        .unwrap();
        let session = TxtSession::with_seed([7; 32]);
        let report = replay_c11_hybrid_before_s2(text.as_bytes(), &archive, &session, &[]).unwrap();
        let report = prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap();
        (session, report)
    }

    /// The particle stays, the surname after it reads with it, and the
    /// original comes back exactly.
    #[test]
    fn a_surname_bound_to_a_particle_is_replaced_by_one_which_reads_with_it() {
        const LE: &[&str] = &[
            "Goff", "Bihan", "Gall", "Floch", "Guen", "Moal", "Meur", "Gouil", "Henaff", "Quéré",
            "Dantec", "Flohic", "Guellec", "Tallec", "Saout", "Rouzic",
        ];
        for text in [
            "Mme Le Xzarvec signe. Mme Le Xzarvec conteste. Le juge statue.\n",
            "Mme LE XZARVEC signe. Mme Le Xzarvec conteste. Le juge statue.\n",
            // Not bound: the article stays an article, the plain reservoir serves.
            "Mme Xzarvec signe. Le juge statue. M. le Xzarvec répond.\n",
        ] {
            let (mut session, report) = prepared_for(text);
            let result = session.rewrite(text.as_bytes(), report).unwrap();
            let output = String::from_utf8(result.bytes.clone()).unwrap();
            assert!(!output.to_lowercase().contains("xzarvec"), "{text}");
            assert!(output.contains("Le juge statue."), "{text}");
            let bound = text.matches("Le Xzarvec").count() + text.matches("LE XZARVEC").count()
                > text.matches("Xzarvec").count() / 2;
            let after: Vec<&str> = output
                .split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .filter(|pair| {
                    pair[0].eq_ignore_ascii_case("le") && pair[0] != "le" && pair[1] != "juge"
                })
                .map(|pair| pair[1].trim_end_matches(['.', ',']))
                .collect();
            if bound {
                assert!(!after.is_empty(), "{text}");
                for word in &after {
                    assert!(
                        LE.iter().any(|n| n.eq_ignore_ascii_case(word)),
                        "{text}: {word}"
                    );
                }
            }
            assert_eq!(result.restore(&output).plain_text, text, "{text}");
        }
    }

    fn plan(report: &DetectionReport) -> NominalStaging {
        let Some(ExportStaging::Nominal { plan, .. }) = &report.lexical_staging else {
            panic!("a prepared nominal report")
        };
        plan.as_ref().clone()
    }

    #[test]
    fn a_plan_changed_after_its_seal_blocks_the_export() {
        type Change = fn(&mut NominalStaging);
        let changes: [Change; 4] = [
            |plan| drop(plan.slots.pop()),
            |plan| drop(plan.residual.pop_first()),
            |plan| {
                // Whatever the role was, the altered plan holds another one.
                plan.roles.values_mut().for_each(|r| {
                    *r = if *r == Role::Surname {
                        Role::Given(crate::txt::nominal_dictionary::Gender::Feminine)
                    } else {
                        Role::Surname
                    }
                })
            },
            |plan| {
                plan.attached.insert("xyzor".into(), "qorvex".into());
            },
        ];
        for change in changes {
            let (mut session, mut report) = prepared();
            let mut altered = plan(&report);
            change(&mut altered);
            let Some(ExportStaging::Nominal { plan, .. }) = &mut report.lexical_staging else {
                unreachable!()
            };
            *plan = std::sync::Arc::new(altered);
            assert_eq!(
                session.rewrite(TEXT.as_bytes(), report).map(|_| ()),
                Err(TxtError::UnmaskedSensitive)
            );
        }
    }

    /// Even a correctly sealed plan that forgot one occurrence is refused.
    #[test]
    fn a_name_left_in_clear_blocks_the_export() {
        let (mut session, mut report) = prepared();
        let mut altered = plan(&report);
        let (span, _) = altered.slots.pop().unwrap();
        report.entities.retain(|d| d.span != span);
        report.export_guard.retain(|&s| s != span);
        report.lexical_staging = None;
        let state = staging_seal(&report, &altered).unwrap();
        report.lexical_staging = Some(ExportStaging::Nominal {
            plan: std::sync::Arc::new(altered),
            state,
        });
        let error = session
            .rewrite(TEXT.as_bytes(), report)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error, TxtError::NameResidual);
        assert_eq!(error.code(), "name_residual");
    }

    /// The word scan of the output catches what a blind finder lets through.
    #[test]
    fn the_second_control_blocks_a_residual_the_finder_misses() {
        let (mut session, mut report) = prepared();
        let mut altered = plan(&report);
        let (span, _) = altered.slots.pop().unwrap();
        report.entities.retain(|d| d.span != span);
        report.export_guard.retain(|&s| s != span);
        report.lexical_staging = None;
        let state = staging_seal(&report, &altered).unwrap();
        report.lexical_staging = Some(ExportStaging::Nominal {
            plan: std::sync::Arc::new(altered),
            state,
        });
        crate::txt::export_guard::PRIMARY_RESIDUAL_DISABLED.set(true);
        let result = session.rewrite(TEXT.as_bytes(), report).map(|_| ());
        crate::txt::export_guard::PRIMARY_RESIDUAL_DISABLED.set(false);
        assert_eq!(result, Err(TxtError::NameResidual));
    }
}

#[cfg(test)]
mod label_tests {
    use super::{NAMES, SHAPED, has_a_shape};

    /// Every label asked of the model is known here when it names someone, and
    /// no shaped label is one it is never asked.
    #[test]
    fn every_label_which_names_is_a_name() {
        let labels: Vec<String> =
            serde_json::from_str(include_str!("../../nemo_s2_labels.json")).unwrap();
        for label in &labels {
            let names = label == "person" || label.ends_with("_name") && label != "court_name";
            if names && label != "username" {
                assert!(NAMES.contains(&label.as_str()), "{label}");
            }
        }
        for label in SHAPED {
            assert!(labels.iter().any(|l| l == label), "{label}");
        }
    }

    #[test]
    fn a_shape_is_kept_even_badly_read() {
        for shaped in [
            "jean.dupont(a)orange",
            "jean dupont[at]orange",
            "jean.dupont orange",
            "06 12",
            "www orange",
        ] {
            assert!(has_a_shape(shaped), "{shaped}");
        }
        for words in [
            "Lettre simple",
            "Lettre au Procureur.",
            "Courrier de Me\nVorzan",
        ] {
            assert!(!has_a_shape(words), "{words}");
        }
    }
}
