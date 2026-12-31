use super::{
    ByteSpan, Category, Detection, DetectionReport, GuardAddition, TxtError, decode,
    identity::{person_name, person_title_end, surname_particle},
    observations::{Admission, Evidence},
    protected::ProtectedRanges,
    review::{ReviewDecision, ReviewPlan, identity_category},
    rules,
    surface::restoration_boundary,
};
use aho_corasick::AhoCorasick;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};
use unicode_segmentation::UnicodeSegmentation;

impl Category {
    /// This category cannot be left in clear text in a guarded desktop export.
    pub fn requires_masking(self) -> bool {
        matches!(
            self,
            Category::Iban
                | Category::Nir
                | Category::CreditCard
                | Category::BankAccount
                | Category::PhoneNumber
                | Category::Email
                | Category::Passport
                | Category::StudentId
                | Category::DrivingLicence
                | Category::IdentityCard
                | Category::EmployeeId
                | Category::LicensePlate
                | Category::SensitiveData
        )
    }
}

fn folded(part: &str) -> impl Iterator<Item = char> + '_ {
    part.nfd()
        .filter_map(|(c, _)| (!is_combining_mark(c)).then_some(c))
        .flat_map(|c| {
            match c {
                '’' => '\'',
                '\u{2010}' | '\u{2011}' => '-',
                c if c.is_whitespace() && c != '\t' && !matches!(c, '\r' | '\n') => ' ',
                c => c,
            }
            .to_lowercase()
        })
}

fn key(surface: &str) -> String {
    folded(surface).collect()
}

fn covers(items: &[Detection], required: ByteSpan) -> bool {
    let index = items.partition_point(|item| item.span().end <= required.start);
    items
        .get(index)
        .is_some_and(|item| item.span().start <= required.start && required.end <= item.span().end)
}

fn overlaps(items: &[Detection], span: ByteSpan) -> bool {
    items
        .get(items.partition_point(|item| item.span().end <= span.start))
        .is_some_and(|item| item.span().start < span.end)
}

pub(super) fn confirmed_clear(confirmed: &[ByteSpan], span: ByteSpan) -> bool {
    confirmed
        .iter()
        .any(|c| c.start <= span.start && span.end <= c.end)
}

/// Whether part of `span` was confirmed as visible, and every other letter and
/// digit of it is replaced.
fn confirmed_or_replaced(
    text: &str,
    span: ByteSpan,
    confirmed: &[ByteSpan],
    replaced: &[Detection],
) -> bool {
    confirmed
        .iter()
        .any(|c| c.start < span.end && span.start < c.end)
        && text[span.start..span.end]
            .char_indices()
            .filter(|(_, c)| c.is_alphanumeric())
            .all(|(at, c)| {
                let one = ByteSpan {
                    start: span.start + at,
                    end: span.start + at + c.len_utf8(),
                };
                confirmed_clear(confirmed, one) || covers(replaced, one)
            })
}

/// Only geometry is carried beyond key matching.
struct NameKey {
    first_anchor: ByteSpan,
    full_anchor: Option<ByteSpan>,
}

fn name_keys(
    text: &str,
    known: &[Detection],
    contextual_role_proof: bool,
) -> Result<BTreeMap<String, NameKey>, TxtError> {
    let mut keys = BTreeMap::<String, NameKey>::new();
    let people = || {
        known
            .iter()
            .filter(|item| item.category() == Category::Person)
    };
    let bare_name_starts: BTreeSet<_> = people()
        .filter_map(|item| {
            let span = item.span();
            let value = span.slice(text).ok()?;
            (value.starts_with(char::is_uppercase)
                && person_title_end(value).is_none()
                && person_name(value).is_some()
                && restoration_boundary(text, span.start, span.end))
            .then_some(span.start)
        })
        .collect();
    for item in people() {
        let span = item.span();
        let surface = span.slice(text)?;
        // A standalone spelling is ambiguous unless the exact civil prefix
        // ends at an independently known complete name after horizontal space.
        // This only affects propagation; the original observation stays intact.
        let after = &text[span.end..];
        let tail = after.trim_start_matches([' ', '\u{00a0}', '\u{202f}']);
        let name_start = span.end + after.len() - tail.len();
        if name_start > span.end
            && bare_name_starts.contains(&name_start)
            && person_title_end(&text[span.start..name_start]) == Some(name_start - span.start)
        {
            continue;
        }
        let mut add = |value: &str, full: bool| {
            if !value.contains(['\n', '\r', '\t'])
                && value.chars().filter(|c| c.is_alphabetic()).count() >= 3
                && value.chars().all(|c| {
                    c.is_alphabetic()
                        || is_combining_mark(c)
                        || c == ' '
                        || c == '\u{a0}'
                        || matches!(c, '\'' | '’' | '-' | '\u{2010}' | '\u{2011}')
                })
                && !surname_particle(value)
            {
                let entry = keys.entry(key(value)).or_insert(NameKey {
                    first_anchor: span,
                    full_anchor: None,
                });
                entry.first_anchor = entry.first_anchor.min(span);
                if full {
                    entry.full_anchor =
                        Some(entry.full_anchor.map_or(span, |other| span.min(other)));
                }
            }
        };
        if contextual_role_proof
            && item.source() == super::DetectionSource::Nemo
            && super::nemo_adapter::certified_judicial_role(text, span)
        {
            // Keep the entire required range and its residual key. A proven
            // role's first and last words do not identify people by themselves.
            add(surface, true);
            continue;
        }
        let nominal = person_title_end(surface).map_or(surface, |end| &surface[end..]);
        // Keep the historical whole-range search, including case-insensitive
        // coverage of a title plus surname. Only the name contributes keys
        // that may match on their own.
        if nominal != surface {
            add(surface, person_name(surface).is_some());
        }
        if let Some(parts) = person_name(nominal) {
            add(nominal, true);
            add(parts.given, false);
            add(parts.surname, false);
        } else {
            add(nominal, false);
        }
    }
    Ok(keys)
}

pub(super) fn name_hits(text: &str, known: &[Detection]) -> Result<Vec<ByteSpan>, TxtError> {
    Ok(name_hits_with_role_proof(text, known, false)?
        .into_iter()
        .map(|(span, _)| span)
        .collect())
}

fn name_hits_with_role_proof(
    text: &str,
    known: &[Detection],
    contextual_role_proof: bool,
) -> Result<Vec<(ByteSpan, ByteSpan)>, TxtError> {
    let keys = name_keys(text, known, contextual_role_proof)?;
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let matcher = AhoCorasick::new(keys.keys()).map_err(|_| TxtError::Integrity)?;
    let anchors: Vec<_> = keys.values().collect();
    let mut normalized = String::new();
    let mut offsets = vec![0];
    for (offset, g) in text.grapheme_indices(true) {
        // Both limits must land on source grapheme boundaries even after folding.
        normalized.extend(folded(g));
        offsets.resize(normalized.len() + 1, usize::MAX);
        offsets[normalized.len()] = offset + g.len();
    }
    let mut spans = Vec::new();
    for found in matcher.find_overlapping_iter(&normalized) {
        let (start, end) = (offsets[found.start()], offsets[found.end()]);
        if start == usize::MAX
            || end == usize::MAX
            || start >= end
            || !restoration_boundary(text, start, end)
        {
            continue;
        }
        // One-word matches are weak evidence. Do not mask ordinary lowercase
        // prose just because it matches a first name or surname.
        let key = anchors[found.pattern().as_usize()];
        if key.full_anchor.is_some() || text[start..end].starts_with(char::is_uppercase) {
            if spans.len() == 100_000 {
                return Err(crate::inference::InferenceError::InputLimit.into());
            }
            spans.push((
                ByteSpan { start, end },
                key.full_anchor.unwrap_or(key.first_anchor),
            ));
        }
    }
    spans.sort_unstable_by_key(|(s, anchor)| (s.start, std::cmp::Reverse(s.end), *anchor));
    Ok(spans)
}

impl DetectionReport {
    /// Resolve missing choices without attributing ambiguous names to a person.
    /// Returns counts for the preview; the source and resulting plan stay bound
    /// to the same revision and are revalidated in the actual rewrite.
    pub fn resolve_export_review(
        &mut self,
        input: &[u8],
        plan: &ReviewPlan,
        decisions: &[ReviewDecision],
        known: &DetectionReport,
    ) -> Result<usize, TxtError> {
        self.resolve_export_review_confirmed(input, plan, decisions, known, &[])
    }

    /// `confirmed` holds the sensitive values the user saw and confirmed as
    /// visible. They alone may stay in clear.
    pub(super) fn resolve_export_review_confirmed(
        &mut self,
        input: &[u8],
        plan: &ReviewPlan,
        decisions: &[ReviewDecision],
        known: &DetectionReport,
        confirmed: &[ByteSpan],
    ) -> Result<usize, TxtError> {
        let (text, _) = decode(input)?;
        let digest: [u8; 32] = Sha256::digest(input).into();
        if self.source_digest != digest
            || known.source_digest != digest
            || !self.review_prepared
            || self.dictionary_digest != known.dictionary_digest
        {
            return Err(TxtError::StaleReport);
        }
        if decisions.len() != self.identifier_reviews.len() {
            return Err(TxtError::ReviewRequired);
        }
        let mut staged = self.clone();
        let mut kept = BTreeSet::new();
        let mut masks = 0;
        let decisions: Vec<_> = self
            .identifier_reviews
            .iter()
            .zip(decisions)
            .map(|(item, choice)| {
                if matches!(
                    choice,
                    ReviewDecision::Keep | ReviewDecision::ExcludeFalsePositive
                ) {
                    kept.insert(item.span());
                }
                if matches!(choice, ReviewDecision::Automatic) {
                    if identity_category(item.category()) {
                        masks += 1;
                        ReviewDecision::Mask
                    } else {
                        ReviewDecision::Substitute
                    }
                } else {
                    *choice
                }
            })
            .collect();
        staged.resolve_review(plan, &decisions)?;
        // An explicitly excluded name is a manual decision about this occurrence
        // only. A critical range cannot be excluded from this export mode.
        for item in &known.entities {
            if !item.category().requires_masking() && !overlaps(&staged.entities, item.span()) {
                kept.insert(item.span());
            }
        }
        let iban = rules::iban_amount_boundaries(text)?;
        let (verified, suspicious) = rules::account_identifiers(text, &iban);
        let protected = ProtectedRanges::find_with_iban_splits(text, &iban.splits);
        if iban.malformed.iter().any(|&span| {
            !confirmed_clear(confirmed, span)
                && (protected.overlaps(span)
                    || !staged
                        .entities
                        .iter()
                        .any(|d| d.category() == Category::SensitiveData && d.span() == span))
        }) {
            return Err(TxtError::UnmaskedCritical);
        }
        let mut required: Vec<_> = verified
            .iter()
            .chain(&suspicious)
            .chain(&known.entities)
            .chain(&known.identifier_reviews)
            .filter(|item| {
                item.category().requires_masking()
                    // An amount never makes room for a social security number.
                    && (item.category() == Category::Nir || !protected.overlaps(item.span()))
            })
            .map(Detection::span)
            .collect();
        // Only the model's ordinary words left of a cut line, and only when
        // the user kept them. No rule's own finding is concerned.
        let ruled: BTreeSet<_> = verified
            .iter()
            .chain(&suspicious)
            .map(Detection::span)
            .collect();
        required.retain(|span| {
            !(self.keepable_remainders.contains(span)
                && kept.contains(span)
                && !ruled.contains(span))
        });
        // What was confirmed is owed no replacement; what surrounds it still is.
        required.retain(|&span| !confirmed_or_replaced(text, span, confirmed, &staged.entities));
        if required.iter().any(|&span| !covers(&staged.entities, span)) {
            return Err(TxtError::UnmaskedCritical);
        }
        let anchors: Vec<_> = known
            .entities
            .iter()
            .chain(&staged.entities)
            .cloned()
            .collect();
        let contextual_rejections: BTreeSet<_> = known
            .observations()
            .iter()
            .filter(|item| {
                item.admission == Admission::Rejected(Evidence::ExplicitNonNominativeRole)
            })
            .map(|item| item.evaluated.0)
            .collect();
        staged.guard_context_conflicts.clear();
        staged.guard_additions.clear();
        staged.guard_additions_count = 0;
        let mut additions = Vec::new();
        let mut added_end = 0;
        let role_proof = self.nemo_profile() == Some(crate::inference::NemoProfile::ExperimentalS2)
            && self.nemo_llm_enabled() == Some(false);
        // A lexical residual hit is weaker than an exact, recomputed
        // grammatical preservation at that occurrence. Only exempt identical
        // ranges already certified by S2; never waive independent/required
        // masking or a mixed/partial protection.
        let certified_prose: BTreeSet<_> = if role_proof {
            known
                .nemo_product_observations()
                .iter()
                .filter_map(|row| {
                    let span = ByteSpan {
                        start: row.raw.start,
                        end: row.raw.end,
                    };
                    (row.disposition == super::NemoDisposition::PreservedGenericNominalRole
                        && row.mapped_category == Some(Category::Person)
                        && row.raw.label == "person_name"
                        && row.raw.source == "fallback"
                        && super::nemo_adapter::contextual_prose_fragment(text, span))
                    .then_some(span)
                })
                .collect()
        } else {
            BTreeSet::new()
        };
        // A note of the review is no writing of a name, whatever it holds.
        let notes = super::note_ranges(text);
        for (span, representative_anchor) in name_hits_with_role_proof(text, &anchors, role_proof)?
        {
            // Search literal source ranges only. A hit crossing a replacement
            // boundary is not a literal residual. Its wholly retained name
            // components are still checked as independent matches.
            if span.start < added_end
                || notes
                    .iter()
                    .any(|n| n.start < span.end && span.start < n.end)
                || protected.overlaps(span)
                || overlaps(&staged.entities, span)
                || kept
                    .range(
                        ..=ByteSpan {
                            start: span.start,
                            end: usize::MAX,
                        },
                    )
                    .next_back()
                    .is_some_and(|&s| s.start <= span.start && span.end <= s.end)
            {
                continue;
            }
            let certified_article_and_role = certified_prose
                .range(
                    ByteSpan {
                        start: span.start,
                        end: 0,
                    }..,
                )
                .take_while(|r| r.start < span.end)
                .any(|r| r.end <= span.end)
                && super::nemo_adapter::institutional_prose_fragment(text, span);
            if (certified_prose.contains(&span) || certified_article_and_role)
                && !required
                    .iter()
                    .any(|r| r.start < span.end && span.start < r.end)
            {
                continue;
            }
            added_end = span.end;
            let contextual_conflict = contextual_rejections.contains(&span);
            if contextual_conflict {
                staged.guard_context_conflicts.push(span);
            }
            staged.guard_additions_count += 1;
            if staged.guard_additions.len() < 8_192 {
                staged.guard_additions.push(GuardAddition {
                    span,
                    representative_anchor,
                    contextual_conflict,
                });
            }
            required.push(span);
            additions.push(Detection::manual(span, Category::Person));
            staged
                .review_choices
                .insert(span, staged.mask_choice(span)?);
            masks += 1;
        }
        staged.entities.extend(additions);
        staged.entities.sort_by_key(Detection::span);
        staged.export_guard = required;
        *self = staged;
        Ok(masks)
    }

    pub(super) fn verify_export_coverage(&self) -> Result<(), TxtError> {
        if self
            .export_guard
            .iter()
            .any(|&span| !covers(&self.entities, span))
        {
            return Err(TxtError::UnmaskedSensitive);
        }
        Ok(())
    }
}

/// Every occurrence of an exported nominal key must lie inside a replaced
/// range. Pseudonym ranges are excluded by comparing source spans.
#[cfg(feature = "nominal-dictionary")]
pub(super) fn verify_name_residual(
    text: &str,
    replaced: &[Detection],
    keys: &BTreeMap<String, super::nominal_dictionary::Status>,
) -> Result<(), TxtError> {
    #[cfg(test)]
    if PRIMARY_RESIDUAL_DISABLED.get() {
        return Ok(());
    }
    let occurrences = super::nominal_dictionary::find(text, keys, &[])?;
    if occurrences
        .iter()
        .flat_map(|occurrence| &occurrence.parts)
        .any(|part| !covers(replaced, part.span))
    {
        return Err(TxtError::NameResidual);
    }
    Ok(())
}

/// Last control of the replaced informations, on the emitted text. It reads
/// it with its own folding and date forms, and ignores what was emitted or left
/// to a question.
#[cfg(feature = "nominal-dictionary")]
pub(super) fn verify_value_residual(
    source: &str,
    output: &str,
    replacements: &[(ByteSpan, ByteSpan)],
    values: &[super::nominal_dictionary::ValueSlot],
    asked: &[ByteSpan],
) -> Result<(), TxtError> {
    use super::nominal_dictionary::ValueKind;
    if values.is_empty() {
        return Ok(());
    }
    // Source offset of an output offset lying outside every replacement.
    let origin = |at: usize| -> Option<usize> {
        let index = replacements.partition_point(|(_, after)| after.end <= at);
        if replacements
            .get(index)
            .is_some_and(|(_, after)| after.start <= at)
        {
            return None;
        }
        Some(match index.checked_sub(1) {
            Some(previous) => {
                let (before, after) = replacements[previous];
                before.end + (at - after.end)
            }
            None => at,
        })
    };
    let left = |at: usize| {
        origin(at)
            .is_some_and(|s| !asked.iter().any(|a| a.start <= s && s < a.end) && s < source.len())
    };
    let words: Vec<(usize, usize, String)> = residual_words(output);
    let mut seen = BTreeSet::new();
    for value in values {
        if !seen.insert((value.kind, value.key.as_str())) {
            continue;
        }
        let found = match value.kind {
            ValueKind::Place
            | ValueKind::Department
            | ValueKind::Organization
            | ValueKind::PersonAlias
            | ValueKind::AddressAlias
            | ValueKind::Street => {
                let wanted: Vec<&str> = value.key.split(' ').collect();
                words.windows(wanted.len()).any(|window| {
                    window
                        .iter()
                        .map(|w| w.2.as_str())
                        .eq(wanted.iter().copied())
                        && left(window[0].0)
                        && (value.kind == ValueKind::Street
                            || output[window[0].0..].starts_with(char::is_uppercase))
                })
            }
            ValueKind::PostalCode => words.iter().any(|w| w.2 == value.key && left(w.0)),
            ValueKind::CaseId => {
                let wanted: Vec<String> = value
                    .key
                    .split('/')
                    .map(|part| part.to_lowercase())
                    .collect();
                words.windows(wanted.len()).any(|window| {
                    window.iter().map(|w| &w.2).eq(wanted.iter()) && left(window[0].0)
                })
            }
            ValueKind::BirthDate | ValueKind::Date => residual_dates(output)
                .into_iter()
                .any(|(at, date)| date == value.key && left(at)),
            // A code is only protected beside its place, checked by coverage.
            ValueKind::DepartmentCode => false,
            // A CEDEX number alone names no one.
            ValueKind::Cedex | ValueKind::AddressLine => false,
        };
        if found {
            return Err(TxtError::ValueResidual);
        }
    }
    Ok(())
}

/// Words of the emitted text, folded without the replacement finder.
#[cfg(feature = "nominal-dictionary")]
pub(super) fn residual_words(text: &str) -> Vec<(usize, usize, String)> {
    use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};
    let mut words = Vec::new();
    let mut start = None;
    let inside = |c: char| c.is_alphanumeric() || c == '&' || is_combining_mark(c);
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if inside(c) {
            start.get_or_insert(at);
        } else if let Some(from) = start.take() {
            let folded: String = text[from..at]
                .to_lowercase()
                .nfd()
                .filter_map(|(c, _)| (!is_combining_mark(c)).then_some(c))
                .collect();
            let folded = match folded.as_str() {
                "st" => "saint".to_owned(),
                "ste" => "sainte".to_owned(),
                "&" => "et".to_owned(),
                _ => folded,
            };
            words.push((from, at, folded));
        }
    }
    words
}

/// Every full date written in `text`, as `YYYY-MM-DD`.
#[cfg(feature = "nominal-dictionary")]
fn residual_dates(text: &str) -> Vec<(usize, String)> {
    static FULL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)(?:(?P<y>[0-9]{4})-(?P<m>[0-9]{2})-(?P<d>[0-9]{2})|(?P<day>[0-9]{1,2})(?:",
            r"[\p{Zs}]{0,8}[/.\-][\p{Zs}]{0,8}(?P<month>[0-9]{1,2})[\p{Zs}]{0,8}[/.\-][\p{Zs}]{0,8}|",
            r"(?:er|ᵉʳ)?[\p{Zs}]+(?P<name>[a-zéûô]+)\.?[\p{Zs}]+|",
            r"[\p{Zs}](?P<spaced>[0-9]{2})[\p{Zs}])(?P<year>[0-9]{4}))",
        ))
        .expect("fixed pattern")
    });
    const MONTHS: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    FULL.captures_iter(text)
        .filter_map(|c| {
            let number = |name: &str| c.name(name).and_then(|v| v.as_str().parse::<u32>().ok());
            let month = number("m")
                .or_else(|| number("month"))
                .or_else(|| number("spaced"))
                .or_else(|| {
                    let name = c.name("name")?.as_str().to_lowercase();
                    let name = match name.as_str() {
                        "fevrier" | "févr" | "fevr" => "février",
                        "janv" => "janvier",
                        "avr" => "avril",
                        "juil" => "juillet",
                        "sept" => "septembre",
                        "oct" => "octobre",
                        "nov" => "novembre",
                        "déc" | "dec" => "décembre",
                        "aout" => "août",
                        "decembre" => "décembre",
                        other => other,
                    };
                    MONTHS.iter().position(|m| *m == name).map(|i| i as u32 + 1)
                })?;
            let day = number("d").or_else(|| number("day"))?;
            let year = number("y").or_else(|| number("year"))?;
            Some((c.get(0)?.start(), format!("{year:04}-{month:02}-{day:02}")))
        })
        .collect()
}

// Lets a test prove that the second control stands on its own.
#[cfg(all(test, feature = "nominal-dictionary"))]
std::thread_local! {
    pub(super) static PRIMARY_RESIDUAL_DISABLED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Second, independent control of the same rule. It reads the emitted text
/// word by word and shares neither the matcher, the tokens nor the folding of
/// the replacement finder. A key found inside a replacement counts only when
/// the replaced source already held that word, that is, when it was kept.
#[cfg(feature = "nominal-dictionary")]
pub(super) fn verify_residual_scan(
    source: &str,
    output: &str,
    replacements: &[(ByteSpan, ByteSpan)],
    keys: &BTreeMap<String, super::nominal_dictionary::Status>,
) -> Result<(), TxtError> {
    for (at, word) in scanned_words(output) {
        let folded = casefold(word);
        let lowercase = !word.chars().next().is_some_and(char::is_uppercase);
        if !keys.contains_key(&folded)
            || (lowercase && super::nominal_dictionary::lexicon::is_common_word(&folded))
        {
            continue;
        }
        let introduced = replacements.iter().any(|&(before, after)| {
            after.start <= at
                && at + word.len() <= after.end
                && !scanned_words(&source[before.start..before.end])
                    .any(|(_, kept)| casefold(kept) == folded)
        });
        if !introduced {
            return Err(TxtError::NameResidual);
        }
    }
    Ok(())
}

#[cfg(feature = "nominal-dictionary")]
pub(in crate::txt) fn casefold(word: &str) -> String {
    unicode_normalization_alignments::UnicodeNormalization::nfc(word)
        .map(|(c, _)| if c == '’' { '\'' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Runs of letters, digits and apostrophes, elisions removed. Hyphens separate.
/// A word with a trailing apostrophe part also yields its head, as in "X's".
#[cfg(feature = "nominal-dictionary")]
pub(in crate::txt) fn scanned_words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    const ELIDED: [&str; 8] = [
        "d", "l", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu", "presqu",
    ];
    let apostrophe = |c: char| c == '\'' || c == '’';
    text.split(move |c: char| {
        !(c.is_alphanumeric() || is_combining_mark(c) || c == '_' || apostrophe(c))
    })
    .flat_map(move |run| {
        let mut word = run.trim_matches(apostrophe);
        while let Some((head, tail)) = word.split_once(apostrophe) {
            if !ELIDED.contains(&casefold(head).as_str()) {
                break;
            }
            word = tail.trim_start_matches(apostrophe);
        }
        let head = word.split_once(apostrophe).map(|(head, _)| head);
        std::iter::once(word).chain(head)
    })
    .filter(|word| !word.is_empty())
    .map(move |word| (word.as_ptr() as usize - text.as_ptr() as usize, word))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(source: &str, surface: &str) -> ByteSpan {
        let start = source.find(surface).unwrap();
        ByteSpan {
            start,
            end: start + surface.len(),
        }
    }

    #[cfg(feature = "nominal-dictionary")]
    #[test]
    fn the_word_scan_reads_elisions_compounds_case_and_kept_parts() {
        use crate::txt::nominal_dictionary::Status;
        let keys: BTreeMap<String, Status> = ["xyzor", "rose"]
            .map(|k| (k.to_owned(), Status::Auto))
            .into();
        let scan = |text: &str| verify_residual_scan(text, text, &[], &keys);
        for text in [
            "d'Xyzor",
            "qu’XYZOR",
            "Jean-Xyzor",
            "Xyzor's",
            "voici xyzor.",
            "Mme Rose",
        ] {
            assert_eq!(scan(text), Err(TxtError::NameResidual), "{text}");
        }
        for text in ["une rose", "O'Xyzor", "Xyzorine", "Xyzor_2"] {
            assert_eq!(scan(text), Ok(()), "{text}");
        }
        // A pseudonym spelled like a key is introduced; a kept part is not.
        let span = |text: &str| ByteSpan {
            start: 0,
            end: text.len(),
        };
        let check = |source: &str, output: &str| {
            verify_residual_scan(source, output, &[(span(source), span(output))], &keys)
        };
        assert_eq!(check("Zorv", "Xyzor"), Ok(()));
        assert_eq!(check("Zorv-Xyzor", "Qa-Xyzor"), Err(TxtError::NameResidual));
    }

    #[test]
    fn a_right_key_left_untreated_stops_the_export() {
        use crate::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
        struct Nothing;
        impl InferenceEngine for Nothing {
            fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
                Ok(Vec::new())
            }
        }
        // Invented. Beside a currency mark, an amount makes no room for it.
        for source in [
            "Lot 184127512345640 €\n",
            "Matricule 184127512345640 12345\n",
        ] {
            let session = super::super::TxtSession::with_seed([43; 32]);
            let mut report = session.detect(source.as_bytes(), &mut Nothing).unwrap();
            assert!(
                report
                    .entities
                    .iter()
                    .any(|d| d.category() == Category::Nir)
            );
            report.entities.retain(|d| d.category() != Category::Nir);
            let known = report.clone();
            let plan = session
                .prepare_review(source.as_bytes(), &mut report)
                .unwrap();
            let decisions = vec![ReviewDecision::Automatic; report.identifier_reviews.len()];
            assert_eq!(
                report.resolve_export_review(source.as_bytes(), &plan, &decisions, &known),
                Err(TxtError::UnmaskedCritical),
                "{source}"
            );
        }
    }

    #[test]
    fn residual_trace_names_geometry_without_changing_the_protection() {
        use crate::inference::{
            EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput,
            NemoProfile,
        };

        struct Injected(NemoOutput);
        impl InferenceEngine for Injected {
            fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
                unreachable!("test uses injected NeMo output")
            }

            fn final_nemo_entities(
                &mut self,
                _: &str,
            ) -> Result<Option<NemoOutput>, InferenceError> {
                Ok(Some(NemoOutput {
                    profile: self.0.profile,
                    llm_enabled: self.0.llm_enabled,
                    evidence: Default::default(),
                    entities: self.0.entities.clone(),
                }))
            }
        }

        let source = "Alixe Terval confirme. Alixe a répondu.\r\n";
        let anchor = span(source, "Alixe Terval");
        let residue = ByteSpan {
            start: source.rfind("Alixe").unwrap(),
            end: source.rfind("Alixe").unwrap() + "Alixe".len(),
        };
        let mut engine = Injected(NemoOutput {
            profile: NemoProfile::ExperimentalS2,
            llm_enabled: false,
            evidence: Default::default(),
            entities: vec![NemoEntity {
                start: anchor.start,
                end: anchor.end,
                label: "person_name".into(),
                score: Some(0.94),
                source: "fallback".into(),
            }],
        });
        let mut session = super::super::TxtSession::with_seed([42; 32]);
        let mut report = session.detect(source.as_bytes(), &mut engine).unwrap();
        let known = report.clone();
        let plan = session
            .prepare_review(source.as_bytes(), &mut report)
            .unwrap();
        report
            .resolve_export_review(
                source.as_bytes(),
                &plan,
                &[ReviewDecision::Automatic],
                &known,
            )
            .unwrap();
        assert_eq!(
            report.guard_additions(),
            (
                &[GuardAddition {
                    span: residue,
                    representative_anchor: anchor,
                    contextual_conflict: false,
                }][..],
                1
            )
        );
        assert!(report.is_prepared_neutral_mask(residue));
        let result = session.rewrite(source.as_bytes(), report).unwrap();
        let bytes = std::str::from_utf8(&result.bytes).unwrap();
        assert!(!bytes.contains("Alixe"));
        assert_eq!(
            result.restore(bytes).plain_text.as_bytes(),
            source.as_bytes()
        );
    }

    #[test]
    fn nominal_title_is_not_an_independent_residual_key() {
        let source = "Monsieur Léon Brissot salue Madame Léonie Galvin. Madame reste. Léonie signe. Galvin approuve. léonie galvin écrit.";
        let known = [
            Detection::manual(span(source, "Monsieur"), Category::Person),
            Detection::manual(span(source, "Léon Brissot"), Category::Person),
            Detection::manual(span(source, "Madame Léonie Galvin"), Category::Person),
        ];
        let keys = name_keys(source, &known, false).unwrap();
        assert!(!keys.contains_key("monsieur"));
        assert!(!keys.contains_key("madame"));
        for expected in ["madame léonie galvin", "léonie galvin", "léonie", "galvin"] {
            assert!(keys.contains_key(&key(expected)));
        }
        let hits = name_hits(source, &known).unwrap();
        assert!(
            hits.iter()
                .all(|hit| { !matches!(hit.slice(source).unwrap(), "Monsieur" | "Madame") })
        );
        assert!(hits.contains(&span(source, "léonie galvin")));
        for wanted in ["Léonie signe", "Galvin approuve"] {
            let at = source.find(wanted).unwrap();
            assert!(hits.iter().any(|hit| hit.start == at));
        }
    }

    #[test]
    fn ambiguous_standalone_title_spelling_retains_residual_coverage() {
        let source = "Madame répond. Madame signe.";
        let known = [Detection::manual(span(source, "Madame"), Category::Person)];
        let hits = name_hits(source, &known).unwrap();
        assert!(
            hits.iter()
                .any(|hit| hit.start == source.rfind("Madame").unwrap())
        );
    }

    #[test]
    fn certified_role_keeps_full_key_but_cannot_seed_isolated_words() {
        let source = "Le Juge aux Affaires Familiales rend son avis. Familiales a écrit. Juge aux Affaires Familiales a répondu.";
        let mut known = Detection::manual(
            span(source, "Juge aux Affaires Familiales"),
            Category::Person,
        );
        known.source = super::super::DetectionSource::Nemo;
        let keys = name_keys(source, &[known], true).unwrap();
        assert!(keys.contains_key("juge aux affaires familiales"));
        assert!(!keys.contains_key("juge"));
        assert!(!keys.contains_key("familiales"));
    }

    #[test]
    fn genuine_title_spelling_in_a_surname_still_has_residual_coverage() {
        let source = "Noémie Madame répond. Madame signe.";
        let known = [Detection::manual(
            span(source, "Noémie Madame"),
            Category::Person,
        )];
        let hits = name_hits(source, &known).unwrap();
        assert!(
            hits.iter()
                .any(|hit| hit.start == source.rfind("Madame").unwrap())
        );
    }
}
