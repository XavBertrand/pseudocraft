use super::{
    ByteSpan, Category, Detection, DetectionReport, TxtError, decode,
    identity::{person_name, surname_particle},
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

fn name_keys(text: &str, known: &[Detection]) -> Result<BTreeMap<String, bool>, TxtError> {
    let mut keys = BTreeMap::<String, bool>::new();
    for item in known
        .iter()
        .filter(|item| item.category() == Category::Person)
    {
        let surface = item.span().slice(text)?;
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
                *keys.entry(key(value)).or_default() |= full;
            }
        };
        if let Some(parts) = person_name(surface) {
            add(surface, true);
            add(parts.given, false);
            add(parts.surname, false);
        } else {
            add(surface, false);
        }
    }
    Ok(keys)
}

pub(super) fn name_hits(text: &str, known: &[Detection]) -> Result<Vec<ByteSpan>, TxtError> {
    let keys = name_keys(text, known)?;
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let matcher = AhoCorasick::new(keys.keys()).map_err(|_| TxtError::Integrity)?;
    let full: Vec<_> = keys.values().copied().collect();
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
        if full[found.pattern().as_usize()] || text[start..end].starts_with(char::is_uppercase) {
            if spans.len() == 100_000 {
                return Err(crate::inference::InferenceError::InputLimit.into());
            }
            spans.push(ByteSpan { start, end });
        }
    }
    spans.sort_unstable_by_key(|s| (s.start, std::cmp::Reverse(s.end)));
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
            protected.overlaps(span)
                || !staged
                    .entities
                    .iter()
                    .any(|d| d.category() == Category::SensitiveData && d.span() == span)
        }) {
            return Err(TxtError::UnmaskedCritical);
        }
        let mut required: Vec<_> = verified
            .iter()
            .chain(&suspicious)
            .chain(&known.entities)
            .chain(&known.identifier_reviews)
            .filter(|item| item.category().requires_masking() && !protected.overlaps(item.span()))
            .map(Detection::span)
            .collect();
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
        let mut additions = Vec::new();
        let mut added_end = 0;
        for span in name_hits(text, &anchors)? {
            // Search literal source ranges only. A hit crossing a replacement
            // boundary is not a literal residual. Its wholly retained name
            // components are still checked as independent matches.
            if span.start < added_end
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
            added_end = span.end;
            if contextual_rejections.contains(&span) {
                staged.guard_context_conflicts.push(span);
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
