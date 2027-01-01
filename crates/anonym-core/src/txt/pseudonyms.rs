#[cfg(feature = "nominal-dictionary")]
use super::nominal_dictionary::{elision_rank, heard};
use super::{
    ByteSpan, Category, Detection, DetectionReport, OcrNirField, Origin, ProcessingResult,
    PseudonymMapping, ReplacementSpan, TxtError,
    date::ParsedDate,
    decode,
    detection::{Form, Identity, detect_with_history},
    identity::organization_name,
    review::{IdentityChoice, masked_owner_id, separate_owner},
    rules::{MONTHS, iso_date_fields, luhn, parse_date},
    surface::{canonical, restoration_boundary},
};
use crate::{DeanonymizeResult, DeanonymizeSegment, push_literal};
use aho_corasick::AhoCorasick;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock, OnceLock},
};
use time::Duration;
use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};

#[cfg(test)]
mod apostrophe_tests;
#[cfg(feature = "identity-diagnostics")]
mod identity_oracle;
mod markdown_forms;
mod places;
use places::{Folded, apostrophe};
pub use places::{RestorePlace, RestorePlaces, RestoreSearch};
mod reflow;
mod review_alias;
mod review_assignments;
mod snapshot;
#[cfg(feature = "identity-diagnostics")]
pub use identity_oracle::ExactIdentityMention;
use review_assignments::assign_reviewed;
#[cfg(feature = "nominal-dictionary")]
mod nominal_assignments;
#[cfg(feature = "nominal-dictionary")]
mod pools;
#[cfg(feature = "nominal-dictionary")]
mod value_assignments;
pub use snapshot::DictionarySnapshot;

pub(super) type Key = (Category, String);
type ReviewedKeys = BTreeMap<String, (Form, String)>;

#[derive(Clone, Default)]
pub(super) struct Dictionary {
    forward: BTreeMap<Key, String>,
    reverse: BTreeMap<String, Key>,
    names: BTreeMap<Key, String>,
    alias_owners: BTreeMap<Key, String>,
    identity_forms: BTreeMap<Key, Form>,
    reviewed: BTreeMap<Key, ReviewedKeys>,
    reserved_names: BTreeSet<String>,
    person_surnames: BTreeSet<String>,
    /// Person replacements written side by side, as a given name beside its
    /// surname. `None` when some were written before this was kept: a list
    /// with holes would make a guess look certain.
    pairs: Option<BTreeSet<(String, String)>>,
    /// Separate lexical namespace. No key is interpreted as a person.
    lexical_bases: BTreeMap<String, String>,
    /// Surfaces replaced by the names route's value dictionaries, and the
    /// pseudonym base of each of their keys.
    values: BTreeMap<Key, String>,
    value_bases: BTreeMap<String, String>,
    date_shift: Option<i64>,
    /// Set for a typed message only, and never saved: see `mask_known_values`.
    mask_known: bool,
    /// The possessives lent to one message, never saved.
    lent: Vec<Lent>,
}

/// "Dupont's" written as the replacement of "Dupont" followed by "'s".
#[derive(Clone)]
struct Lent {
    whole: Key,
    stem: Key,
    written: String,
    /// The word it is made from, when lent with it.
    lexical: Option<String>,
}

#[derive(Default)]
pub(super) struct Revision {
    dictionary: Dictionary,
    matcher: Option<AhoCorasick>,
    digest: OnceLock<[u8; 32]>,
}

impl Dictionary {
    fn organization_roots_in_use(&self) -> BTreeSet<String> {
        self.names
            .iter()
            .filter(|((category, _), _)| *category == Category::Organization)
            .filter_map(|(_, base)| base.split_whitespace().next().map(canonical))
            .collect()
    }

    pub(super) fn identity_surfaces(
        &self,
    ) -> impl Iterator<Item = (Category, &str, &str, Option<Form>)> {
        self.forward
            .keys()
            .filter_map(|key @ (category, original)| {
                if !matches!(category, Category::Person | Category::Organization) {
                    return None;
                }
                if let Some(owner) = self.alias_owners.get(key) {
                    let form = self.identity_forms.get(key).copied().or_else(|| {
                        (*category == Category::Organization)
                            .then(|| self.legacy_organization_form(key, owner))
                            .flatten()
                    });
                    return Some((*category, original.as_str(), owner.as_str(), form));
                }
                let ((_, owner), _) = self
                    .names
                    .get_key_value(&(*category, canonical(original)))?;
                Some((
                    *category,
                    original.as_str(),
                    owner.as_str(),
                    Some(Form::Full),
                ))
            })
            .chain(
                self.reviewed
                    .iter()
                    .flat_map(|((category, surface), owners)| {
                        owners.iter().filter_map(move |(owner, (form, _))| {
                            (!separate_owner(owner) && masked_owner_id(owner).is_none()).then_some(
                                (*category, surface.as_str(), owner.as_str(), Some(*form)),
                            )
                        })
                    }),
            )
    }

    pub(super) fn separated_person_surfaces(&self) -> impl Iterator<Item = &str> {
        self.reviewed
            .iter()
            .filter_map(|((category, surface), owners)| {
                (*category == Category::Person
                    && owners
                        .iter()
                        .any(|(owner, (form, _))| separate_owner(owner) && *form == Form::Full))
                .then_some(surface.as_str())
            })
    }

    fn legacy_organization_form(&self, key: &Key, owner: &str) -> Option<Form> {
        let surface = &key.1;
        let form = if (2..=8).contains(&surface.len())
            && surface.bytes().all(|ch| ch.is_ascii_uppercase())
        {
            Form::Acronym
        } else if organization_name(surface).has_uppercase_legal_form() {
            Form::OrganizationLegal
        } else {
            Form::OrganizationShort
        };
        let base = self.names.get(&(key.0, owner.to_owned()))?;
        let emitted = self.forward.get(key)?;
        explains_key(key.0, base, form, surface, emitted).then_some(form)
    }

    pub(super) fn identity_conflict(
        &self,
        category: Category,
        surface: &str,
        identity: &Identity,
    ) -> bool {
        let key = (category, surface.to_owned());
        if let Some(owners) = self.reviewed.get(&key)
            && owners.keys().any(|owner| masked_owner_id(owner).is_none())
        {
            return !owners.contains_key(&identity.canonical)
                && (!self.forward.contains_key(&key) || self.primary_conflict(&key, identity));
        }
        self.primary_conflict(&key, identity)
    }

    fn primary_conflict(&self, key: &Key, identity: &Identity) -> bool {
        let (category, surface) = (key.0, key.1.as_str());
        if let Some(owner) = self.alias_owners.get(key) {
            return *owner != identity.canonical;
        }
        let Some(existing) = self.forward.get(key) else {
            return false;
        };
        let canonical = canonical(surface);
        if self.names.contains_key(&(category, canonical.clone())) {
            return canonical != identity.canonical || identity.form != Form::Full;
        }
        // Older dictionaries could emit a full variant without recording its owner.
        // Match the exact rendering before accepting that historical assignment.
        let mut matches = self.names.iter().filter(|((kind, _), base)| {
            *kind == category && explains_key(category, base, identity.form, surface, existing)
        });
        matches
            .next()
            .is_none_or(|((_, owner), _)| *owner != identity.canonical)
            || matches.next().is_some()
    }

    pub(super) fn has_alias_owner(&self, category: Category, surface: &str) -> bool {
        let key = (category, surface.to_owned());
        self.alias_owners.contains_key(&key)
            || self
                .reviewed
                .get(&key)
                .is_some_and(|owners| owners.keys().any(|owner| masked_owner_id(owner).is_none()))
    }

    pub(super) fn has_separate_full_name(&self, item: &Detection, surface: &str) -> bool {
        item.identity
            .as_ref()
            .is_some_and(|identity| identity.form == Form::Full)
            && self
                .reviewed
                .get(&(item.category, surface.to_owned()))
                .is_some_and(|owners| owners.keys().any(|owner| separate_owner(owner)))
    }

    pub(super) fn has_identity_base(&self, category: Category, owner: &str) -> bool {
        self.names.contains_key(&(category, owner.to_owned()))
    }

    pub(super) fn identity_bases(&self) -> impl Iterator<Item = (Category, &str)> {
        self.names.keys().filter_map(|(category, owner)| {
            (matches!(category, Category::Person | Category::Organization)
                && !separate_owner(owner))
            .then_some((*category, owner.as_str()))
        })
    }
}

impl ProcessingResult {
    /// The names review behind this copy holds what a first version of that
    /// review would refuse.
    pub fn needs_newer_review(&self) -> bool {
        self.needs_newer_review
    }

    /// Exact substituted ranges, in source and output order.
    ///
    /// Offsets are relative to the UTF-8 body, after any BOM. The gaps
    /// between successive substitutions are copied byte for byte.
    pub fn replacement_spans(&self) -> &[ReplacementSpan] {
        &self.replacement_spans
    }

    /// Restore a response with the dictionary revision that produced this result.
    pub fn restore(&self, input: &str) -> DeanonymizeResult {
        self.revision.restore(input)
    }
}

impl Revision {
    fn restore(&self, input: &str) -> DeanonymizeResult {
        restore(input, &self.dictionary, self.matcher.as_ref())
    }
}

/// A working dictionary. Passing a different session selects a different reverse lookup.
pub struct TxtSession {
    seed: [u8; 32],
    revision: Arc<Revision>,
}

impl TxtSession {
    pub fn new() -> Result<Self, TxtError> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|_| TxtError::RandomnessUnavailable)?;
        Ok(Self::with_seed(seed))
    }

    /// Deterministic seed injection for synthetic tests and benchmarks.
    pub fn with_seed(seed: [u8; 32]) -> Self {
        Self {
            seed,
            revision: Arc::default(),
        }
    }

    /// For a message the user types, never for a document.
    ///
    /// A value which nothing around it says what it is, masked, takes the
    /// replacement the dictionary already has for these very characters: a
    /// message writes a number or a postcode without its context. And where
    /// the review replaces the English possessive of a known name as one word
    /// (`read`), it takes that name's replacement followed by the same "'s".
    pub fn read_as_message<'a>(&mut self, read: impl Iterator<Item = &'a str> + Clone, text: &str) {
        let Some(revision) = Arc::get_mut(&mut self.revision) else {
            return;
        };
        let dictionary = &mut revision.dictionary;
        dictionary.mask_known = true;
        let mut added = false;
        for word in read.clone() {
            let Some((name, suffix)) = possessive(word) else {
                continue;
            };
            // Read apart elsewhere, "Dupont" then "'s": lending the whole
            // would make that place restore as something else.
            let apart = read.clone().any(|other| {
                canonical(other) == canonical(name) && text.contains(&format!("{other}{suffix}"))
            });
            let person = Category::Person;
            let exact = dictionary.forward.get_key_value(&(person, name.to_owned()));
            let known = exact.or_else(|| {
                dictionary.forward.iter().find(|((category, original), _)| {
                    *category == person && canonical(original) == canonical(name)
                })
            });
            let Some(((_, original), known)) = known else {
                continue;
            };
            let shouted = |word: &str| !word.chars().any(char::is_lowercase);
            // "KERDRAON" for a case which wrote "Kerdraon".
            let known = if shouted(name) && !shouted(original) {
                known.to_uppercase()
            } else {
                known.clone()
            };
            let written = format!("{known}{suffix}");
            let whole = (person, word.to_owned());
            if apart
                || dictionary.forward.contains_key(&whole)
                || dictionary.reverse.contains_key(&written)
            {
                continue;
            }
            // The names route also wants the word it is made from.
            #[cfg(not(feature = "nominal-dictionary"))]
            let lexical = None::<String>;
            #[cfg(feature = "nominal-dictionary")]
            let lexical = {
                let of = super::surface::lexical_canonical;
                let base = dictionary.lexical_bases.get(&of(name)).cloned();
                let key = of(word);
                base.filter(|_| !dictionary.lexical_bases.contains_key(&key))
                    .map(|base| {
                        dictionary
                            .lexical_bases
                            .insert(key.clone(), format!("{base}{suffix}"));
                        key
                    })
            };
            dictionary.reverse.insert(written.clone(), whole.clone());
            dictionary.forward.insert(whole.clone(), written);
            dictionary.lent.push(Lent {
                whole,
                stem: (person, name.to_owned()),
                written: known,
                lexical,
            });
            added = true;
        }
        if added {
            // Without a matcher nothing is restored: keep the saved one if
            // this one cannot be built.
            if let Ok(matcher) = matcher(revision.dictionary.reverse.keys()) {
                revision.matcher = Some(matcher);
            }
        }
    }

    /// Before a message is saved: the possessives lent to it are not kept. The
    /// name and its replacement are, so an answer restores "'s" by itself.
    pub fn return_lent_forms(&mut self) -> Result<(), TxtError> {
        if self.revision.dictionary.lent.is_empty() {
            return Ok(());
        }
        let mut dictionary = self.revision.dictionary.clone();
        for lent in std::mem::take(&mut dictionary.lent) {
            if let Some(written) = dictionary.forward.remove(&lent.whole) {
                dictionary.reverse.remove(&written);
            }
            if let Some(key) = lent.lexical {
                dictionary.lexical_bases.remove(&key);
            }
            if !dictionary.reverse.contains_key(&lent.written) {
                dictionary
                    .forward
                    .entry(lent.stem.clone())
                    .or_insert_with(|| lent.written.clone());
                dictionary.reverse.insert(lent.written, lent.stem);
            }
        }
        let matcher = matcher(dictionary.reverse.keys()).map_err(|_| TxtError::Integrity)?;
        self.revision = Arc::new(Revision {
            dictionary,
            matcher: Some(matcher),
            digest: OnceLock::new(),
        });
        Ok(())
    }

    pub fn mappings(&self) -> impl Iterator<Item = PseudonymMapping> + '_ {
        self.revision
            .dictionary
            .reverse
            .iter()
            .map(|(pseudonym, (category, original))| PseudonymMapping {
                category: *category,
                original: original.clone(),
                pseudonym: pseudonym.clone(),
            })
    }

    /// Inspect against the identities in this dictionary revision.
    pub fn detect(
        &self,
        input: &[u8],
        model: &mut dyn super::InferenceEngine,
    ) -> Result<DetectionReport, TxtError> {
        self.detect_ocr_nir(input, model, &[])
    }

    /// Run inspection with optional exact, page-bound OCR field evidence.
    /// No source bytes or offsets are rewritten.
    pub fn detect_ocr_nir(
        &self,
        input: &[u8],
        model: &mut dyn super::InferenceEngine,
        fields: &[OcrNirField],
    ) -> Result<DetectionReport, TxtError> {
        let mut report =
            detect_with_history(input, model, Some(&self.revision.dictionary), fields)?;
        report.dictionary_digest = Some(self.dictionary_digest()?);
        Ok(report)
    }

    /// Explicit opt-in; C11 hybrid preserves independently certified temporal
    /// spans (including birthdays). No other profile takes this route.
    #[cfg(feature = "nominal-dictionary")]
    pub fn detect_c11_hybrid(
        &self,
        input: &[u8],
        model: &mut dyn super::InferenceEngine,
        fields: &[OcrNirField],
    ) -> Result<DetectionReport, TxtError> {
        self.detect_c11_lexical_with_temporal_policy(input, model, fields, true)
    }

    #[cfg(feature = "nominal-dictionary")]
    fn detect_c11_lexical_with_temporal_policy(
        &self,
        input: &[u8],
        model: &mut dyn super::InferenceEngine,
        fields: &[OcrNirField],
        hybrid_temporal: bool,
    ) -> Result<DetectionReport, TxtError> {
        let mut report = super::detection::detect_with_policy(
            input,
            model,
            Some(&self.revision.dictionary),
            fields,
            true,
            hybrid_temporal,
        )?;
        report.dictionary_digest = Some(self.dictionary_digest()?);
        report.case_memory = Arc::new(self.case_memory());
        report.lexical_staging = Some(super::staging::ExportStaging::Unprepared(
            super::staging::seal(&report)?,
        ));
        Ok(report)
    }

    #[cfg(feature = "nominal-dictionary")]
    pub(in crate::txt) fn case_memory(&self) -> super::case_memory::CaseMemory {
        let mut memory = super::case_memory::CaseMemory::default();
        let dictionary = &self.revision.dictionary;
        for (category, original) in dictionary.forward.keys().chain(dictionary.values.keys()) {
            memory.add(*category, original);
        }
        memory.settle();
        memory
    }

    /// The words of `visible` which this dictionary replaces and `then` did
    /// not know yet, as they are written.
    #[cfg(feature = "nominal-dictionary")]
    pub fn learned_since(&self, then: &Self, visible: &[&str]) -> Vec<String> {
        let mut learned = self.case_memory();
        learned.forget(&then.case_memory());
        super::nominal_dictionary::written(&learned, visible)
    }

    #[cfg(feature = "nominal-dictionary")]
    pub(in crate::txt) fn nominal_preview(
        &self,
        text: &str,
        plan: &super::nominal_dictionary::NominalStaging,
    ) -> Result<BTreeMap<String, String>, TxtError> {
        nominal_assignments::preview(
            &self.seed,
            &self.revision.dictionary,
            &canonical(text),
            plan,
        )
    }

    #[cfg(feature = "nominal-dictionary")]
    pub(in crate::txt) fn value_preview(
        &self,
        text: &str,
        plan: &super::nominal_dictionary::NominalStaging,
    ) -> Result<BTreeMap<ByteSpan, String>, TxtError> {
        value_assignments::assign(
            &self.seed,
            &mut self.revision.dictionary.clone(),
            text,
            &canonical(text),
            plan,
        )
    }

    /// Validate provenance when a host requires a revision-scoped inspection.
    pub fn check_inspection(&self, report: &DetectionReport) -> Result<(), TxtError> {
        if report.dictionary_digest != Some(self.dictionary_digest()?) {
            return Err(TxtError::StaleReport);
        }
        Ok(())
    }

    /// Apply an inspected or edited report to the exact input that produced it.
    /// Session changes become visible only after successful inverse verification.
    pub fn rewrite(
        &mut self,
        input: &[u8],
        report: DetectionReport,
    ) -> Result<ProcessingResult, TxtError> {
        self.rewrite_with_conflict(input, report, &mut None)
    }

    /// Like rewrite, with the offending source range for assignment conflicts.
    pub fn rewrite_with_conflict(
        &mut self,
        input: &[u8],
        mut report: DetectionReport,
        conflict: &mut Option<ByteSpan>,
    ) -> Result<ProcessingResult, TxtError> {
        *conflict = None;
        let (text, bom) = decode(input)?;
        let digest: [u8; 32] = Sha256::digest(input).into();
        if report.source_digest != digest {
            return Err(TxtError::StaleReport);
        }
        if report.dictionary_digest.is_some() {
            self.check_inspection(&report)?;
        }
        #[cfg(feature = "nominal-dictionary")]
        if matches!(
            report.lexical_staging.as_ref(),
            Some(super::staging::ExportStaging::Unprepared(_))
        ) {
            return Err(TxtError::ReviewRequired);
        }
        if !report.identifier_reviews().is_empty() {
            return Err(TxtError::ReviewRequired);
        }
        report.entities.sort_by_key(|detection| detection.span);
        let mut end = 0;
        for detection in &report.entities {
            let surface = detection.span.slice(text)?;
            if detection.span.start < end || surface.trim() != surface {
                return Err(TxtError::InvalidSpan);
            }
            end = detection.span.end;
        }

        #[cfg(feature = "nominal-dictionary")]
        if let Some(super::staging::ExportStaging::Nominal { plan, state }) =
            &report.lexical_staging
        {
            if *state != super::nominal_dictionary::staging_seal(&report, plan)?
                || plan.slots.iter().any(|(span, _)| {
                    !report.entities.iter().any(|entity| {
                        entity.span == *span
                            && entity.category == Category::Person
                            && entity.identity.is_none()
                            && !report.review_choices.contains_key(span)
                    })
                })
                || plan.values.iter().any(|value| {
                    !report.entities.iter().any(|entity| {
                        entity.span == value.span && entity.category == value.kind.category()
                    })
                })
            {
                return Err(TxtError::UnmaskedSensitive);
            }
            super::export_guard::verify_name_residual(text, &report.entities, &plan.residual)?;
        }

        report.verify_export_coverage()?;
        // Direct rewrite (including an old report) must not bypass the new
        // ambiguity guard or omit a checksum-proven independent IBAN.
        let iban = super::rules::iban_amount_boundaries(text)?;
        #[cfg(feature = "nominal-dictionary")]
        let confirmed: &[ByteSpan] = match &report.lexical_staging {
            Some(super::staging::ExportStaging::Nominal { plan, .. }) => &plan.confirmed,
            _ => &[],
        };
        #[cfg(not(feature = "nominal-dictionary"))]
        let confirmed: &[ByteSpan] = &[];
        for (span, category) in iban.splits.into_iter().map(|s| (s, Category::Iban)).chain(
            iban.malformed
                .into_iter()
                .map(|s| (s, Category::SensitiveData)),
        ) {
            if !super::export_guard::confirmed_clear(confirmed, span)
                && !report
                    .entities
                    .iter()
                    .any(|d| d.category() == category && d.span() == span)
            {
                return Err(TxtError::UnmaskedCritical);
            }
        }

        let dictionary = &self.revision.dictionary;
        if !report.reviewed_aliases.is_empty() {
            let mut surfaces = BTreeMap::<_, (usize, bool)>::new();
            for item in &report.entities {
                let surface = item.span.slice(text)?;
                let key = (item.category, canonical(surface));
                let reviewed = report
                    .reviewed_aliases
                    .binary_search(&(item.span, item.category))
                    .is_ok();
                if reviewed
                    && (dictionary.names.contains_key(&key)
                        || dictionary
                            .forward
                            .contains_key(&(item.category, surface.to_owned())))
                {
                    // A standalone substitution for a disputed occurrence
                    // must not reuse a historical assignment.
                    *conflict = Some(item.span);
                    return Err(TxtError::IdentityConflict);
                }
                let (count, any_reviewed) = surfaces.entry(key).or_default();
                *count += 1;
                *any_reviewed |= reviewed;
            }
            if let Some((key, _)) = surfaces
                .iter()
                .find(|(_, (count, reviewed))| *count > 1 && *reviewed)
            {
                // A manual substitute decision recognizes sensitivity. It does
                // not confirm that repeated ambiguous spellings share an owner.
                *conflict = report
                    .entities
                    .iter()
                    .find(|item| {
                        report
                            .reviewed_aliases
                            .binary_search(&(item.span, item.category))
                            .is_ok()
                            && item.category == key.0
                            && item
                                .span
                                .slice(text)
                                .is_ok_and(|surface| canonical(surface) == key.1)
                    })
                    .map(Detection::span);
                return Err(TxtError::IdentityConflict);
            }
        }

        let original = canonical(text);
        let reserved: BTreeSet<_> = dictionary
            .reverse
            .keys()
            .map(|key| canonical(key))
            .collect();
        let collides = if report.review_prepared {
            retained_key_collision(text, &report.entities, &reserved)?
        } else {
            reserved.iter().any(|key| original.contains(key))
        };
        if collides {
            return Err(TxtError::PseudonymCollision);
        }
        // A replaced birth date does not use the session date shift.
        #[cfg(feature = "nominal-dictionary")]
        let values: BTreeSet<ByteSpan> = match &report.lexical_staging {
            Some(super::staging::ExportStaging::Nominal { plan, .. }) => {
                plan.values.iter().map(|value| value.span).collect()
            }
            _ => BTreeSet::new(),
        };
        #[cfg(not(feature = "nominal-dictionary"))]
        let values: BTreeSet<ByteSpan> = BTreeSet::new();
        let has_dates = report
            .entities
            .iter()
            .any(|entity| entity.category == Category::Date && !values.contains(&entity.span));
        // Choose one session-wide offset. Retry it only before the first date is committed.
        let choices = if has_dates && dictionary.date_shift.is_none() {
            128
        } else {
            1
        };
        for attempt in 0..choices {
            let mut staged = dictionary.clone();
            set_date_shift(&self.seed, &mut staged, has_dates, attempt);
            let mut conflicts = AssignmentConflicts {
                review: report.review_prepared,
                s2_components: component_policy(&report),
                ..Default::default()
            };
            let result = assign_report(
                &self.seed,
                &mut staged,
                text,
                &original,
                &report,
                &mut conflicts,
            );
            *conflict = conflicts.spans.first().copied();
            match result {
                Ok(replacements) => {
                    let mut output = String::with_capacity(text.len());
                    let mut start = 0;
                    let mut replacement_spans = Vec::with_capacity(replacements.len());
                    for (entity, replacement) in report.entities.iter().zip(&replacements) {
                        output.push_str(&text[start..entity.span.start]);
                        let output_start = output.len();
                        output.push_str(replacement);
                        replacement_spans.push(ReplacementSpan {
                            source: entity.span,
                            output: ByteSpan {
                                start: output_start,
                                end: output.len(),
                            },
                        });
                        start = entity.span.end;
                    }
                    output.push_str(&text[start..]);
                    #[cfg(feature = "nominal-dictionary")]
                    if let Some(super::staging::ExportStaging::Nominal { plan, .. }) =
                        &report.lexical_staging
                    {
                        let spans: Vec<_> = replacement_spans
                            .iter()
                            .map(|r| (r.source, r.output))
                            .collect();
                        super::export_guard::verify_residual_scan(
                            text,
                            &output,
                            &spans,
                            &plan.residual,
                        )?;
                        super::export_guard::verify_value_residual(
                            text,
                            &output,
                            &spans,
                            &plan.values,
                            &plan.asked,
                        )?;
                    }
                    let matcher = if staged.reverse.is_empty() {
                        None
                    } else {
                        Some(
                            matcher(staged.reverse.keys())
                                .map_err(|_| TxtError::IntegrityAt(Origin::CopyMatcher))?,
                        )
                    };
                    keep_pairs(
                        &self.revision.dictionary,
                        &mut staged,
                        text,
                        &report.entities,
                        &replacements,
                    );
                    let revision = Arc::new(Revision {
                        dictionary: staged,
                        matcher,
                        digest: OnceLock::new(),
                    });
                    let restored = revision.restore(&output);
                    let mut keys = restored
                        .segments
                        .iter()
                        .filter_map(|segment| segment.original_pseudonym.as_deref());
                    let mismatch = replacements
                        .iter()
                        .position(|key| keys.next() != Some(key.as_str()));
                    if let Some(position) = mismatch {
                        *conflict = Some(report.entities[position].span);
                    }
                    if mismatch.is_some() || keys.next().is_some() || restored.plain_text != text {
                        return Err(TxtError::IntegrityAt(Origin::CopyReversal));
                    }
                    if !revision.dictionary.lexical_bases.is_empty() {
                        let check = Self {
                            seed: self.seed,
                            revision: revision.clone(),
                        };
                        let reopened = Self::from_snapshot(check.snapshot())
                            .map_err(|error| error.or_at(Origin::CopyReopened))?;
                        if reopened.restore(&output).plain_text != text {
                            return Err(TxtError::IntegrityAt(Origin::CopyReopened));
                        }
                    }
                    let mut bytes = Vec::with_capacity(output.len() + usize::from(bom) * 3);
                    if bom {
                        bytes.extend_from_slice(b"\xef\xbb\xbf");
                    }
                    bytes.extend_from_slice(output.as_bytes());
                    let substitution_count = replacements.len();
                    self.revision = Arc::clone(&revision);
                    let needs_newer_review = newer_review(&report, &replacements);
                    return Ok(ProcessingResult {
                        needs_newer_review,
                        bytes,
                        detections: report,
                        substitution_count,
                        replacement_spans,
                        revision,
                    });
                }
                Err(TxtError::PseudonymExhausted) if choices > 1 => {}
                Err(error) => return Err(error),
            }
        }
        Err(TxtError::PseudonymExhausted)
    }

    /// Exact, longest-first matches in the supplied text, without rescanning restored material.
    pub fn restore(&self, input: &str) -> DeanonymizeResult {
        self.revision.restore(input)
    }

    /// Restore pasted text. Unlike `restore`, which checks what is written,
    /// it also reads a replacement whose line break an answer did not keep.
    pub fn restore_pasted(&self, input: &str) -> DeanonymizeResult {
        restore_reflowed(
            input,
            &self.revision.dictionary,
            self.revision.matcher.as_ref(),
        )
    }

    /// `restore_pasted` for a case which has a Markdown copy of a Word
    /// document: an answer may also have rewritten its Markdown.
    pub fn restore_markdown(&self, input: &str) -> DeanonymizeResult {
        markdown_forms::restore_markdown(
            input,
            &self.revision.dictionary,
            self.revision.matcher.as_ref(),
        )
    }

    /// The search of `restore_pasted`, or of `restore_markdown`, which tells
    /// where each replacement stands: a document is edited in place.
    pub fn restore_search(&self, markdown: bool) -> RestoreSearch<'_> {
        RestoreSearch::new(
            &self.revision.dictionary,
            self.revision.matcher.as_ref(),
            markdown,
        )
    }
}

/// "Dupont's": the name and its ending.
fn possessive(word: &str) -> Option<(&str, &str)> {
    ["'s", "’s", "'S", "’S"].iter().find_map(|ending| {
        let name = word.strip_suffix(ending)?;
        (!name.is_empty()).then(|| (name, &word[name.len()..]))
    })
}

/// Adds to `staged` the person replacements of this document written side by
/// side, with nothing but spaces between.
fn keep_pairs(
    prior: &Dictionary,
    staged: &mut Dictionary,
    text: &str,
    detections: &[Detection],
    replacements: &[String],
) {
    let persons = |d: &Dictionary| {
        d.reverse
            .values()
            .any(|(category, _)| *category == Category::Person)
    };
    if persons(prior) && prior.pairs.is_none() || !persons(staged) {
        staged.pairs = None;
        return;
    }
    let mut pairs = prior.pairs.clone().unwrap_or_default();
    for (two, written) in detections.windows(2).zip(replacements.windows(2)) {
        let between = text.get(two[0].span.end..two[1].span.start);
        if two.iter().all(|d| d.category == Category::Person)
            && between.is_some_and(|gap| {
                !gap.is_empty() && gap.chars().all(|c| c == ' ' || c == '\u{a0}')
            })
        {
            pairs.insert((written[0].trim().to_owned(), written[1].trim().to_owned()));
        }
    }
    staged.pairs = Some(pairs);
}

/// Whether an engine which only knows the first names review would refuse to
/// make this copy again from the saved choices.
fn newer_review(report: &DetectionReport, replacements: &[String]) -> bool {
    #[cfg(feature = "nominal-dictionary")]
    if let Some(super::staging::ExportStaging::Nominal { plan, .. }) = &report.lexical_staging {
        // A label where none was written before: the word is part of the
        // usual one, or no writing of its shape was free.
        return plan.newer
            || report
                .entities
                .iter()
                .zip(replacements)
                .any(|(entity, written)| {
                    written.starts_with("SECRET-")
                        || written.starts_with(NEUTRAL)
                            && plan.values.iter().any(|value| {
                                value.span == entity.span
                                    && value.kind.category() != Category::SensitiveData
                            })
                });
    }
    let _ = (report, replacements);
    false
}

// A historical key in a passage being replaced cannot be mistaken for an
// emitted key. A historical key left in the output must still block export.
fn retained_key_collision(
    text: &str,
    detections: &[Detection],
    reserved: &BTreeSet<String>,
) -> Result<bool, TxtError> {
    if reserved.is_empty() {
        return Ok(false);
    }
    let matcher = AhoCorasick::new(reserved).map_err(|_| TxtError::Integrity)?;
    let mut start = 0;
    for (end, next) in detections
        .iter()
        .map(|item| (item.span.start, item.span.end))
        .chain([(text.len(), text.len())])
    {
        let gap = canonical(&text[start..end]);
        if matcher
            .find_overlapping_iter(&gap)
            .any(|item| restoration_boundary(&gap, item.start(), item.end()))
        {
            return Ok(true);
        }
        start = next;
    }
    Ok(false)
}

fn set_date_shift(seed: &[u8; 32], dictionary: &mut Dictionary, has_dates: bool, attempt: u32) {
    if has_dates && dictionary.date_shift.is_none() {
        let random = random(seed, Category::Date, "", attempt);
        let magnitude = 366 + (random % 3287) as i64;
        dictionary.date_shift = Some(if random & 1 == 0 {
            magnitude
        } else {
            -magnitude
        });
    }
}

#[derive(Default)]
struct AssignmentConflicts {
    collect: bool,
    review: bool,
    s2_components: bool,
    /// A names review: a new place or organization keeps the elisions written
    /// before the real one.
    families: bool,
    spans: Vec<ByteSpan>,
}

impl AssignmentConflicts {
    fn record(&mut self, item: &Detection) -> Result<(), TxtError> {
        self.spans.push(item.span);
        if self.collect {
            Ok(())
        } else {
            Err(TxtError::IdentityConflict)
        }
    }
}

fn assign_report(
    seed: &[u8; 32],
    dictionary: &mut Dictionary,
    text: &str,
    original: &str,
    report: &DetectionReport,
    conflicts: &mut AssignmentConflicts,
) -> Result<Vec<String>, TxtError> {
    #[cfg(feature = "nominal-dictionary")]
    let nominal = match report.lexical_staging.as_ref() {
        Some(super::staging::ExportStaging::Nominal { plan, .. }) => Some(plan),
        _ => None,
    };
    #[cfg(not(feature = "nominal-dictionary"))]
    let nominal: Option<()> = None;
    #[cfg(feature = "nominal-dictionary")]
    let nominal_spans: BTreeSet<super::ByteSpan> = nominal
        .iter()
        .flat_map(|plan| {
            plan.slots
                .iter()
                .map(|(span, _)| *span)
                .chain(plan.values.iter().map(|value| value.span))
        })
        .collect();
    #[cfg(not(feature = "nominal-dictionary"))]
    let nominal_spans: BTreeSet<super::ByteSpan> = BTreeSet::new();
    conflicts.families = nominal.is_some();
    if report.review_choices.is_empty() && nominal.is_none() {
        return assign(
            seed,
            dictionary,
            text,
            original,
            &report.entities,
            conflicts,
        );
    }
    let automatic: Vec<_> = report
        .entities
        .iter()
        .filter(|item| {
            !report.review_choices.contains_key(&item.span) && !nominal_spans.contains(&item.span)
        })
        .cloned()
        .collect();
    let replacements = assign(seed, dictionary, text, original, &automatic, conflicts)?;
    let mut automatic = replacements.into_iter();
    #[cfg(feature = "nominal-dictionary")]
    let mut lexical_emitted: BTreeMap<super::ByteSpan, String> = BTreeMap::new();
    #[cfg(feature = "nominal-dictionary")]
    if let Some(plan) = nominal {
        lexical_emitted.extend(nominal_assignments::assign(
            seed, dictionary, text, original, plan,
        )?);
        lexical_emitted.extend(value_assignments::assign(
            seed, dictionary, text, original, plan,
        )?);
    }
    let mut reserved: BTreeSet<_> = dictionary
        .reverse
        .keys()
        .map(|key| canonical(key))
        .collect();
    // A previous occurrence moved onto an explicitly named identity must
    // not consume its destination's already prepared reversible spelling.
    // Allocate that anchor just before its first member, and only if the
    // anchor is later in the source. Keep all other assignment order and
    // the exact reverse-key collision checks.
    let anchors: BTreeMap<_, _> = report
        .entities
        .iter()
        .filter_map(|item| match report.review_choices.get(&item.span) {
            Some(choice @ IdentityChoice::Custom { anchor: true, .. }) => {
                Some((choice.owner_and_form().0, (item, choice)))
            }
            _ => None,
        })
        .collect();
    let mut assign_choice = |item: &Detection, choice: &IdentityChoice| {
        assign_reviewed(
            seed,
            dictionary,
            text,
            original,
            item,
            choice,
            &mut reserved,
        )
        .inspect_err(|error| {
            if matches!(
                error,
                TxtError::PseudonymExhausted | TxtError::PseudonymCollision
            ) {
                conflicts.spans.push(item.span);
            }
        })
    };
    let mut prepared_anchors = BTreeMap::new();
    report
        .entities
        .iter()
        .map(|item| match report.review_choices.get(&item.span) {
            Some(choice) => {
                if let Some(emitted) = prepared_anchors.remove(&item.span) {
                    return Ok(emitted);
                }
                if let IdentityChoice::Custom { anchor: false, .. } = choice
                    && let Some(&(anchor, anchor_choice)) = anchors.get(choice.owner_and_form().0)
                    && anchor.span > item.span
                    && let std::collections::btree_map::Entry::Vacant(slot) =
                        prepared_anchors.entry(anchor.span)
                {
                    slot.insert(assign_choice(anchor, anchor_choice)?);
                }
                assign_choice(item, choice)
            }
            None => {
                #[cfg(feature = "nominal-dictionary")]
                if let Some(emitted) = lexical_emitted.get(&item.span) {
                    return Ok(emitted.clone());
                }
                Ok(automatic.next().expect("assigned automatic occurrence"))
            }
        })
        .collect()
}

// Only the explicitly experimental, no-Qwen report can opt in. These
// components never change the owner keys or the reverse-map format.
fn component_policy(report: &DetectionReport) -> bool {
    report.nemo_profile == Some(crate::inference::NemoProfile::ExperimentalS2)
        && report.nemo_llm_enabled == Some(false)
}

fn eligible_source_given(owner: &str) -> Option<&str> {
    let mut parts = owner.split(' ');
    let (first, last) = (parts.next()?, parts.next()?);
    (parts.next().is_none()
        && [first, last]
            .into_iter()
            .all(|part| part.chars().count() >= 2 && part.chars().all(char::is_alphabetic)))
    .then_some(first)
}

fn stable_given_cohorts<'a>(
    detections: &'a [Detection],
    genders: &BTreeMap<String, Option<GivenNameGender>>,
    dictionary: &Dictionary,
) -> BTreeMap<&'a str, Option<String>> {
    let mut cohorts = BTreeMap::<_, BTreeSet<_>>::new();
    for item in detections {
        if item.category == Category::Person
            && item.source == super::DetectionSource::Nemo
            && let Some(identity) = &item.identity
            && identity.form == Form::Full
            && let Some(first) = eligible_source_given(&identity.canonical)
        {
            cohorts
                .entry(first)
                .or_default()
                .insert(identity.canonical.as_str());
        }
    }
    cohorts
        .into_iter()
        .filter_map(|(first, owners)| {
            if owners.len() < 2 {
                return None;
            }
            let gender = genders.get(*owners.first()?)?.as_ref()?;
            if !owners
                .iter()
                .all(|owner| genders.get(*owner) == Some(&Some(*gender)))
            {
                return None;
            }
            let pool = match gender {
                GivenNameGender::Feminine => FEMININE_NAMES,
                GivenNameGender::Masculine => MASCULINE_NAMES,
            };
            let prior: BTreeSet<_> = owners
                .iter()
                .filter_map(|owner| {
                    dictionary
                        .names
                        .get(&(Category::Person, (*owner).to_owned()))
                })
                .filter_map(|base| base.split_whitespace().next())
                .collect();
            if prior.len() > 1 || prior.first().is_some_and(|alias| !pool.contains(alias)) {
                return None;
            }
            Some((first, prior.first().map(|alias| (*alias).to_owned())))
        })
        .collect()
}

fn assign(
    seed: &[u8; 32],
    dictionary: &mut Dictionary,
    text: &str,
    original: &str,
    detections: &[Detection],
    conflicts: &mut AssignmentConflicts,
) -> Result<Vec<String>, TxtError> {
    let mut emitted: BTreeMap<_, _> = dictionary
        .reverse
        .iter()
        .map(|(pseudonym, (category, original))| {
            (canonical(pseudonym), (*category, canonical(original)))
        })
        .collect();
    // Existing exact keys stay immutable. If the current document confirms an
    // identity that already has one base, continue using that base. A group
    // with conflicting historical bases cannot claim another reverse key.
    let mut historical_alias_owners = BTreeMap::<_, BTreeSet<_>>::new();
    for item in detections {
        if let Some(identity) = &item.identity
            && let Some(bound) = dictionary
                .alias_owners
                .get(&(item.category, item.span.slice(text)?.to_owned()))
        {
            historical_alias_owners
                .entry((item.category, identity.canonical.as_str()))
                .or_default()
                .insert(bound);
        }
    }
    let mut existing_owners = BTreeMap::<_, BTreeSet<_>>::new();
    for item in detections {
        if let Some(identity) = &item.identity
            && identity.form == Form::Full
        {
            let owners = existing_owners
                .entry((item.category, identity.canonical.as_str()))
                .or_default();
            let surface = item.span.slice(text)?;
            for key in [canonical(surface), identity.canonical.clone()] {
                if dictionary.names.contains_key(&(item.category, key.clone())) {
                    owners.insert(key);
                }
            }

            // An exact full-name spelling can already belong to this saved
            // base even when a different spelling represents the current group.
            if let Some(existing) = dictionary.forward.get(&(item.category, surface.to_owned()))
                && let Some(bound) =
                    historical_alias_owners.get(&(item.category, identity.canonical.as_str()))
            {
                for owner in bound {
                    let base = &dictionary.names[&(item.category, (*owner).clone())];
                    if (0..512).any(|attempt| {
                        render_name(item.category, base, Form::Full, surface, attempt, true)
                            == *existing
                    }) {
                        owners.insert((*owner).clone());
                    }
                }
            }
        }
    }
    let needs_surname: BTreeSet<_> = detections
        .iter()
        .filter_map(|item| item.identity.as_ref())
        .filter(|identity| {
            matches!(
                identity.form,
                Form::Surname | Form::Initial | Form::PartialSurnameInitial | Form::Reversed
            )
        })
        .map(|identity| identity.canonical.as_str())
        .collect();
    let person_titles = person_titles(text, detections)?;
    let mut given_cohorts = if conflicts.s2_components {
        stable_given_cohorts(detections, &person_titles, dictionary)
    } else {
        BTreeMap::new()
    };
    let needs_given: BTreeSet<_> = detections
        .iter()
        .filter_map(|item| item.identity.as_ref())
        .filter(|identity| identity.form == Form::Given)
        .map(|identity| identity.canonical.as_str())
        .collect();
    let reviewed_emitted: BTreeSet<_> = dictionary
        .reviewed
        .values()
        .flat_map(|owners| owners.values().map(|(_, key)| canonical(key)))
        .collect();
    let mut replacements = Vec::with_capacity(detections.len());
    for detection in detections {
        let surface = detection.span.slice(text)?;
        let key = (detection.category, surface.to_owned());
        let existing = dictionary.forward.get(&key).or_else(|| {
            (dictionary.mask_known && detection.category == Category::SensitiveData)
                .then(|| {
                    dictionary
                        .forward
                        .iter()
                        .chain(&dictionary.values)
                        .find(|((_, original), _)| original == surface)
                        .map(|(_, written)| written)
                })
                .flatten()
        });
        let identity = detection.identity.as_ref();
        let form = identity.map_or(Form::Full, |item| item.form);
        if identity.is_none() && dictionary.has_alias_owner(key.0, &key.1) {
            conflicts.record(detection)?;
            continue;
        }
        if let Some(existing) = existing
            && (identity.is_none() || !form.valid_for(detection.category))
        {
            replacements.push(existing.clone());
            continue;
        }
        if !generator_accepts(detection.category, surface) {
            conflicts.spans.push(detection.span);
            return Err(TxtError::InvalidPseudonymSurface);
        }
        let owner = if let Some(identity) = identity {
            match existing_owners.get(&(detection.category, identity.canonical.as_str())) {
                Some(owners) if owners.len() > 1 => {
                    conflicts.record(detection)?;
                    continue;
                }
                Some(owners) if owners.len() == 1 => owners.first().unwrap().clone(),
                _ => identity.canonical.clone(),
            }
        } else {
            canonical(surface)
        };
        let identity_key = (detection.category, owner);
        let given_cohort = (detection.category == Category::Person
            && form == Form::Full
            && detection.source == super::DetectionSource::Nemo)
            .then(|| eligible_source_given(&identity_key.1))
            .flatten()
            .filter(|first| given_cohorts.contains_key(first));
        let strict_given = conflicts.s2_components && form == Form::Given;
        if strict_given && let Some(base) = dictionary.names.get(&identity_key) {
            let expected = render_name(Category::Person, base, Form::Given, surface, 0, true);
            let folded = canonical(&expected);
            if existing.is_some_and(|previous| *previous != expected)
                || (existing.is_none()
                    && (original.contains(&folded)
                        || dictionary.reverse.contains_key(&expected)
                        || reviewed_emitted.contains(&folded)
                        || emitted
                            .get(&folded)
                            .is_some_and(|claim| claim != &(Category::Person, canonical(surface)))))
            {
                conflicts.record(detection)?;
                continue;
            }
        }
        let linked = form.valid_for(detection.category)
            && (form != Form::Full || canonical(surface) != identity_key.1);
        if let Some(owners) = dictionary.reviewed.get(&key)
            && owners.keys().any(|owner| masked_owner_id(owner).is_none())
        {
            if let Some((_, pseudonym)) = owners.get(&identity_key.1).filter(|_| identity.is_some())
            {
                replacements.push(pseudonym.clone());
                continue;
            }
            if existing.is_none() {
                conflicts.record(detection)?;
                continue;
            }
        }
        if let Some(existing) = existing {
            let selected = Identity {
                canonical: identity_key.1.clone(),
                form,
            };
            if dictionary.primary_conflict(&key, &selected) {
                conflicts.record(detection)?;
                continue;
            }
            replacements.push(existing.clone());
            if linked && !dictionary.alias_owners.contains_key(&key) {
                dictionary.alias_owners.insert(key.clone(), identity_key.1);
                dictionary.identity_forms.insert(key, form);
            }
            continue;
        }
        let (person_first, gender) = if detection.category == Category::Person {
            let first = given_name(&identity_key.1).map(fold_name);
            let gender = person_titles
                .get(&identity_key.1)
                .copied()
                .unwrap_or_else(|| first.as_deref().and_then(given_name_gender));
            (first, gender)
        } else {
            (None, None)
        };
        let phone = (detection.category == Category::PhoneNumber)
            .then(|| french_phone_key(surface))
            .flatten();
        let assignment_key = phone.as_deref().unwrap_or(&identity_key.1);
        let owner_start = random(seed, detection.category, assignment_key, 0);
        let organization_roots = (detection.category == Category::Organization
            && !dictionary.names.contains_key(&identity_key))
        .then(|| dictionary.organization_roots_in_use());
        let root_start = organization_roots
            .as_ref()
            .map(|_| random(seed, detection.category, assignment_key, 0));
        let mut accepted = None;
        for attempt in 0..512 {
            let number = random(seed, detection.category, assignment_key, attempt);
            let mut new_base = None;
            let candidate = match detection.category {
                Category::Person | Category::Organization | Category::Location => {
                    let existing = dictionary.names.get(&identity_key);
                    let base = match (existing, &organization_roots, root_start) {
                        (Some(base), _, _) => base.clone(),
                        (None, Some(roots), Some(start)) => {
                            let Some(base) =
                                organization_name_candidate(number, start, attempt, roots)
                            else {
                                continue;
                            };
                            base
                        }
                        (None, _, _) => {
                            let base =
                                name(detection.category, number, gender, owner_start, attempt);
                            if let Some(alias) = given_cohort
                                .and_then(|key| given_cohorts.get(key))
                                .and_then(Option::as_deref)
                                .filter(|alias| !repeats_a_word(alias, surface))
                            {
                                format!("{alias} {}", surname(&base))
                            } else {
                                base
                            }
                        }
                    };
                    // As long as the lists can: the other family of first
                    // letter beats a failure.
                    #[cfg(feature = "nominal-dictionary")]
                    if existing.is_none()
                        && conflicts.families
                        && attempt < 256
                        && matches!(
                            detection.category,
                            Category::Location | Category::Organization
                        )
                        && elision_rank(heard(original, surface), &base) > 0
                    {
                        continue;
                    }
                    if existing.is_none() {
                        let folded = canonical(&base);
                        if original.contains(&folded) || dictionary.reserved_names.contains(&folded)
                        {
                            continue;
                        }
                        if detection.category == Category::Person {
                            let surname = surname(&base);
                            if repeats_a_word(&base, surface)
                                || repeats_a_word(&base, &identity_key.1)
                                || given_name(&base).map(fold_name) == person_first
                                || (conflicts.s2_components
                                    && needs_given.contains(identity_key.1.as_str())
                                    && base.split_whitespace().next().is_some_and(|given| {
                                        let given = canonical(given);
                                        original.contains(&given)
                                            || emitted.contains_key(&given)
                                            || reviewed_emitted.contains(&given)
                                    }))
                                || dictionary.person_surnames.contains(&canonical(surname))
                                || (needs_surname.contains(identity_key.1.as_str())
                                    && original.contains(&canonical(surname)))
                            {
                                continue;
                            }
                        }
                        new_base = Some(base.clone());
                    }
                    let (attempt, allocated) = if strict_given {
                        (0, existing.is_some())
                    } else {
                        name_attempt(&base, form, attempt, existing.is_some(), conflicts.review)
                    };
                    render_name(detection.category, &base, form, surface, attempt, allocated)
                }
                Category::Date => {
                    shifted_date_surface(surface, dictionary.date_shift.expect("date shift"))
                        .ok_or_else(|| {
                            conflicts.spans.push(detection.span);
                            TxtError::PseudonymExhausted
                        })?
                }
                Category::Address => address(surface, number),
                _ => preserve_whitespace(surface, generate(detection.category, surface, number)),
            };
            let folded = canonical(&candidate);
            let owner = (detection.category, canonical(surface));
            if !candidate.is_empty()
                && !original.contains(&folded)
                && !holds(&candidate, surface)
                && !dictionary.reverse.contains_key(&candidate)
                && !reviewed_emitted.contains(&folded)
                && emitted.get(&folded).is_none_or(|claimed| *claimed == owner)
            {
                accepted = Some((candidate, folded, new_base));
                break;
            }
            if detection.category == Category::Date {
                break;
            }
        }
        let (candidate, folded, new_base) = accepted.ok_or_else(|| {
            conflicts.spans.push(detection.span);
            TxtError::PseudonymExhausted
        })?;
        if let Some(base) = new_base {
            if let Some(first) = given_cohort
                && let Some(alias @ None) = given_cohorts.get_mut(first)
            {
                *alias = base.split_whitespace().next().map(str::to_owned);
            }
            dictionary.reserved_names.insert(canonical(&base));
            if detection.category == Category::Person {
                dictionary.person_surnames.insert(canonical(surname(&base)));
            }
            dictionary.names.insert(identity_key.clone(), base);
        }
        emitted.insert(folded, (detection.category, canonical(surface)));
        dictionary.forward.insert(key.clone(), candidate.clone());
        if linked {
            dictionary.alias_owners.insert(key.clone(), identity_key.1);
            dictionary.identity_forms.insert(key.clone(), form);
        }
        dictionary.reverse.insert(candidate.clone(), key);
        replacements.push(candidate);
    }
    Ok(replacements)
}

fn random(seed: &[u8; 32], category: Category, key: &str, attempt: u32) -> u64 {
    let mut digest = Sha256::new();
    digest.update(seed);
    digest.update([category as u8]);
    digest.update(attempt.to_le_bytes());
    digest.update(key.as_bytes());
    u64::from_le_bytes(digest.finalize()[..8].try_into().expect("eight bytes"))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum GivenNameGender {
    Feminine,
    Masculine,
}

const FEMININE_NAMES: &[&str] = &[
    "Alice",
    "Amandine",
    "Anne",
    "Aurélie",
    "Catherine",
    "Céline",
    "Chantal",
    "Chloé",
    "Christine",
    "Claire",
    "Delphine",
    "Diane",
    "Élise",
    "Élodie",
    "Emma",
    "Françoise",
    "Hélène",
    "Inès",
    "Isabelle",
    "Jeanne",
    "Juliette",
    "Laura",
    "Léa",
    "Léonie",
    "Lucie",
    "Manon",
    "Marguerite",
    "Marie",
    "Marion",
    "Marine",
    "Micheline",
    "Nathalie",
    "Nora",
    "Patricia",
    "Pauline",
    "Sandrine",
    "Sarah",
    "Sophie",
    "Sylvie",
    "Zoé",
];
const MASCULINE_NAMES: &[&str] = &[
    "André",
    "Antoine",
    "Arthur",
    "Bastien",
    "Bernard",
    "Christophe",
    "Daniel",
    "David",
    "Éric",
    "Florian",
    "François",
    "Gustave",
    "Hugo",
    "Jacques",
    "Jean",
    "Julien",
    "Laurent",
    "Louis",
    "Lucas",
    "Marc",
    "Martin",
    "Mathieu",
    "Michel",
    "Nicolas",
    "Noé",
    "Olivier",
    "Paul",
    "Philippe",
    "Pierre",
    "Romain",
    "Sébastien",
    "Stéphane",
    "Thomas",
    "Vincent",
    "Xavier",
];
const UNISEX_NAMES: &[&str] = &[
    "Alix",
    "Ariel",
    "Camille",
    "Claude",
    "Dominique",
    "Morgan",
    "Sacha",
];

fn person_titles(
    text: &str,
    detections: &[Detection],
) -> Result<BTreeMap<String, Option<GivenNameGender>>, TxtError> {
    let mut titles = BTreeMap::new();
    for detection in detections
        .iter()
        .filter(|item| item.category == Category::Person)
    {
        let surface = detection.span.slice(text)?;
        let gender = explicit_person_gender(text, detection.span.start, surface);
        if let Some(gender) = gender {
            let key = detection
                .identity
                .as_ref()
                .map_or_else(|| canonical(surface), |identity| identity.canonical.clone());
            // Resolve all title cues before allocation so an earlier alias shares the same name.
            titles
                .entry(key)
                .and_modify(|previous| {
                    if *previous != Some(gender) {
                        *previous = None;
                    }
                })
                .or_insert(Some(gender));
        }
    }
    Ok(titles)
}

pub(super) fn explicit_person_gender(
    text: &str,
    start: usize,
    surface: &str,
) -> Option<GivenNameGender> {
    let prefix = &text[..start];
    let before = prefix.trim_end_matches(|c: char| c.is_whitespace() && !matches!(c, '\r' | '\n'));
    let outside = (before.len() < prefix.len())
        .then(|| {
            before
                .rsplit(|c: char| !c.is_alphabetic() && c != '.')
                .next()
        })
        .flatten();
    surface
        .split_whitespace()
        .next()
        .and_then(title_gender)
        .or_else(|| outside.and_then(title_gender))
}

fn title_gender(title: &str) -> Option<GivenNameGender> {
    match title.to_ascii_lowercase().as_str() {
        "mme" | "mme." | "madame" | "mlle" | "mlle." | "mademoiselle" => {
            Some(GivenNameGender::Feminine)
        }
        "m." | "mr" | "mr." | "monsieur" => Some(GivenNameGender::Masculine),
        _ => None,
    }
}

fn given_name(person: &str) -> Option<&str> {
    person
        .split_whitespace()
        .find(|token| {
            title_gender(token).is_none()
                && !matches!(
                    token.trim_end_matches('.'),
                    "me" | "maître" | "maitre" | "dr" | "docteur" | "docteure"
                )
        })?
        .split(['-', '\u{2010}', '\u{2011}'])
        .next()
}

pub(super) fn fold_name(name: &str) -> String {
    name.nfd()
        .map(|(character, _)| character)
        .filter(|&character| !is_combining_mark(character))
        .flat_map(char::to_lowercase)
        .collect()
}

const NEUTRAL: &str = "DONNEE-PROTEGEE-";

/// The label of what has no fictitious writing. A word which is read inside its
/// usual one ("né", "Donn") takes another, with no piece in common.
pub(super) fn neutral_label(real: &str, number: u64) -> String {
    let stem = if holds(NEUTRAL, real) {
        "SECRET-"
    } else {
        NEUTRAL
    };
    format!("{stem}{number:016X}")
}

/// Whether the real writing can still be read inside its replacement. A single
/// letter, as in an initial, is read inside almost any word.
pub(super) fn holds(replacement: &str, real: &str) -> bool {
    let real = fold_name(real);
    real.chars().count() > 1 && fold_name(replacement).contains(&real)
}

/// Whether a fictitious person name repeats a word of the name it replaces,
/// ignoring case and accents. A name detected alone would otherwise stay
/// readable inside its own pseudonym.
pub(super) fn repeats_a_word(fictitious: &str, replaced: &str) -> bool {
    let words = |value: &str| -> BTreeSet<String> {
        fold_name(value)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    !words(fictitious).is_disjoint(&words(replaced))
}

pub(super) fn given_name_gender(folded: &str) -> Option<GivenNameGender> {
    static GENDERS: LazyLock<BTreeMap<String, GivenNameGender>> = LazyLock::new(|| {
        [
            (FEMININE_NAMES, GivenNameGender::Feminine),
            (MASCULINE_NAMES, GivenNameGender::Masculine),
        ]
        .into_iter()
        .flat_map(|(names, gender)| names.iter().map(move |name| (fold_name(name), gender)))
        .collect()
    });
    GENDERS.get(folded).copied()
}

const PERSON_SURNAMES: &[&str] = &[
    "Bertrand",
    "Blanc",
    "Dupont",
    "Durand",
    "Fournier",
    "Gauthier",
    "Lefebvre",
    "Lemoine",
    "Moreau",
    "Morin",
    "Perrin",
    "Petit",
    "Renard",
    "Roux",
    "Simon",
    "Vasseur",
    "Mercier",
    "Rivière",
    "Lacroix",
    "Bérard",
    "Vallin",
    "Delmas",
    "Caron",
    "Leroux",
    "Martin",
    "Bernard",
    "Thomas",
    "Robert",
    "Richard",
    "Dubois",
    "Laurent",
    "Michel",
    "Garcia",
    "David",
    "Vincent",
    "François",
    "Legrand",
    "André",
    "Girard",
    "Bonnet",
    "Lambert",
    "Fontaine",
    "Rousseau",
    "Lopez",
    "Giraud",
    "Chevalier",
    "Robin",
    "Masson",
    "Marchand",
    "Duval",
    "Denis",
    "Dumont",
    "Marie",
    "Lemaire",
    "Renaud",
    "Barbier",
    "Aubert",
    "Colin",
    "Carpentier",
    "Gaillard",
    "Picard",
    "Roger",
    "Roy",
    "Charpentier",
    "Garnier",
    "Faure",
    "Payet",
    "Moulin",
    "Brun",
    "Guillet",
    "Martel",
    "Dumas",
    "Maillard",
    "Lacombe",
    "Roussel",
    "Rey",
    "Boucher",
    "Breton",
    "Bouvier",
    "Texier",
    "Granger",
    "Millet",
    "Noël",
    "Hubert",
    "Bigot",
    "Pasquier",
    "Joly",
    "Huguet",
    "Cousin",
    "Leclerc",
    "Lecomte",
    "Berger",
    "Benoît",
    "Adam",
    "Fleury",
    "Bourgeois",
    "Deschamps",
    "Renault",
    "Bailly",
    "Auvray",
];

fn name(
    category: Category,
    number: u64,
    gender: Option<GivenNameGender>,
    owner_start: u64,
    attempt: u32,
) -> String {
    const PLACE: &[&str] = &[
        "Aubeterre",
        "Bellecombe",
        "Bellerive",
        "Boisjoli",
        "Chanteciel",
        "Clairbois",
        "Clairval",
        "Fontelune",
        "Grandpré",
        "Montbrune",
        "Montfauve",
        "Rochebrune",
        "Rocherive",
        "Valbrume",
        "Valclaire",
        "Villeneuve",
    ];
    const QUALIFIER: &[&str] = &[
        "sur-Aulne",
        "aux-Ormes",
        "les-Prés",
        "du-Lys",
        "en-Vallée",
        "sous-Bois",
        "des-Dunes",
        "sur-Rive",
        "les-Tilleuls",
        "du-Ponant",
        "des-Sources",
        "sur-Lande",
    ];
    let pick = |items: &[&'static str], index: u64| items[(index % items.len() as u64) as usize];
    if category == Category::Person {
        let pool = match gender {
            Some(GivenNameGender::Feminine) => FEMININE_NAMES,
            Some(GivenNameGender::Masculine) => MASCULINE_NAMES,
            None => UNISEX_NAMES,
        };
        let first = pick(pool, number);
        let count = PERSON_SURNAMES.len();
        let rank = attempt as usize;
        let start = ((owner_start >> 24) % count as u64) as usize;
        let last = PERSON_SURNAMES[(start + rank % count) % count];
        if rank < count {
            return format!("{first} {last}");
        }
        // Try all simple surnames before cycling through distinct pairs.
        // The callers' existing attempt budget and collision guards still apply.
        let step = 1 + ((rank / count - 1) % (count - 1));
        let second = PERSON_SURNAMES[(start + rank % count + step) % count];
        return format!("{first} {last}-{second}");
    }
    format!("{}-{}", pick(PLACE, number), pick(QUALIFIER, number >> 24))
}

// Only unsaved organizations draw from these lists. Loaded bases and their
// reverse keys are used verbatim, including older vocabularies.
const ORGANIZATION_ROOTS: &[&str] = &[
    "Aurore",
    "Brunelle",
    "Cime",
    "Équinoxe",
    "Galène",
    "Iris",
    "Montfleury",
    "Nacrelle",
    "Odyssée",
    "Orion",
    "Prisme",
    "Rive",
    "Soline",
    "Valrose",
    "Véga",
    "Violette",
    "Alizé",
    "Alvéole",
    "Arpège",
    "Aubier",
    "Azuline",
    "Bellune",
    "Briseline",
    "Carmin",
    "Clairière",
    "Cléonie",
    "Cobalt",
    "Coraline",
    "Delphea",
    "Écume",
    "Églantine",
    "Estuaire",
    "Fougère",
    "Granite",
    "Hélianthe",
    "Laurine",
    "Limonelle",
    "Lumine",
    "Méridienne",
    "Myrtale",
    "Nériade",
    "Ollivine",
    "Ondeline",
    "Opaline",
    "Pétrel",
    "Santal",
    "Silvane",
    "Vermeil",
];
const ORGANIZATION_QUALIFIERS: &[&str] = &[
    "Conseil",
    "Services",
    "Industries",
    "Groupe",
    "Solutions",
    "Collectif",
    "Studio",
    "Expertise",
    "Partenaires",
    "Ateliers",
    "Distribution",
    "Ingénierie",
];

fn organization_name_candidate(
    number: u64,
    root_start: u64,
    attempt: u32,
    roots_in_use: &BTreeSet<String>,
) -> Option<String> {
    let count = ORGANIZATION_ROOTS.len() as u64;
    let root = ORGANIZATION_ROOTS[((root_start % count + u64::from(attempt)) % count) as usize];
    // Walk every root deterministically, trying different qualifiers on each pass.
    // Once half the usual attempt budget is spent, prefer a repeat over rejecting.
    if attempt < 256 && roots_in_use.contains(&canonical(root)) {
        return None;
    }
    let qualifier =
        ORGANIZATION_QUALIFIERS[((number >> 24) % ORGANIZATION_QUALIFIERS.len() as u64) as usize];
    Some(format!("{root} {qualifier}"))
}

fn surname(full_name: &str) -> &str {
    full_name
        .split_whitespace()
        .last()
        .expect("generated surname")
}

fn render_name(
    category: Category,
    base: &str,
    form: Form,
    surface: &str,
    attempt: u32,
    allocated: bool,
) -> String {
    if category == Category::Organization && matches!(form, Form::Full | Form::OrganizationLegal) {
        let name = super::identity::organization_name(surface);
        let styled = name_variant(base, form, name.body, attempt, allocated);
        format!(
            "{}{}{}",
            name.prefix,
            layout(name.body, &styled),
            name.suffix
        )
    } else {
        layout(
            surface,
            &name_variant(base, form, surface, attempt, allocated),
        )
    }
}

fn name_attempt(
    base: &str,
    form: Form,
    attempt: u32,
    allocated: bool,
    review: bool,
) -> (u32, bool) {
    // “M. <surname>” can also be a title followed by a substituted surname.
    // Use the existing marked rendering for new initials that look like titles.
    if review
        && matches!(form, Form::Initial | Form::PartialSurnameInitial)
        && base.starts_with('M')
    {
        (256 + attempt % 256, true)
    } else {
        (attempt, allocated)
    }
}

fn neutral_identity(owner: &str, surface: &str) -> Option<String> {
    let digest = masked_owner_id(owner)?;
    Some(layout(
        surface,
        &format!("[IDENTITE_A_VERIFIER_{}]", &digest[..16]),
    ))
}

fn explains_key(category: Category, base: &str, form: Form, source: &str, emitted: &str) -> bool {
    (0..512).any(|attempt| render_name(category, base, form, source, attempt, true) == emitted)
}

fn name_variant(
    base: &str,
    form: Form,
    original: &str,
    attempt: u32,
    already_allocated: bool,
) -> String {
    let first = base.split_whitespace().next().expect("name");
    let last = surname(base);
    let mut value = match form {
        Form::Full | Form::OrganizationLegal => base.to_owned(),
        Form::OrganizationShort => {
            if original.split_whitespace().count() == 1 {
                first.to_owned()
            } else {
                base.to_owned()
            }
        }
        Form::Surname => last.to_owned(),
        Form::Given => first.to_owned(),
        Form::Reversed => format!("{last} {first}"),
        Form::GivenSurnameInitial => {
            format!("{first} {}.", last.chars().next().expect("surname initial"))
        }
        Form::Initial | Form::PartialSurnameInitial => {
            format!("{}. {last}", first.chars().next().expect("first letter"))
        }
        Form::Acronym | Form::PersonInitialism => base
            .split_whitespace()
            .filter_map(|word| word.chars().next())
            .collect(),
    };
    match attempt {
        0 if already_allocated => style(original, &value),
        1 if already_allocated => value.to_uppercase(),
        2 if already_allocated => value.to_lowercase(),
        3 if already_allocated => value.clone(),
        // A linked source spelling can collide with an earlier exact reverse
        // key. Keep the identity's name components and add a distinct marker
        // instead of sharing the earlier key or changing what it restores to.
        4.. if already_allocated => {
            let index = ((attempt - 4) % 26) as u8;
            value.push('-');
            value.push(char::from(b'A' + index));
            if attempt >= 30 {
                value.push_str(&((attempt - 4) / 26).to_string());
            }
            style(original, &value)
        }
        _ => style(original, &value),
    }
}

fn style(original: &str, value: &str) -> String {
    if original.chars().any(char::is_uppercase) && !original.chars().any(char::is_lowercase) {
        value.to_uppercase()
    } else if original.chars().any(char::is_lowercase) && !original.chars().any(char::is_uppercase)
    {
        value.to_lowercase()
    } else {
        value.to_owned()
    }
}

// Preserve tabs, line breaks and non-ASCII whitespace. Ordinary spaces fill the
// remaining gaps. Surplus structural separators share the last gap, or follow
// a single-component replacement. Surplus components remain hyphenated.
fn layout(original: &str, value: &str) -> String {
    static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let structural = |gap: &str| gap.bytes().any(|byte| byte != b' ');
    let mut words = value.split_whitespace();
    let Some(first) = words.next() else {
        return String::new();
    };
    let gaps_needed = words.clone().count();
    let gaps: Vec<_> = SPACE.find_iter(original).map(|gap| gap.as_str()).collect();
    let mut ordinary_slots =
        gaps_needed.saturating_sub(gaps.iter().filter(|gap| structural(gap)).count());
    let mut gaps = gaps.into_iter().filter(|gap| {
        if structural(gap) {
            true
        } else if ordinary_slots > 0 {
            ordinary_slots -= 1;
            true
        } else {
            false
        }
    });

    let mut output = first.to_owned();
    for (index, word) in words.enumerate() {
        output.push_str(gaps.next().unwrap_or("-"));
        if index + 1 == gaps_needed {
            output.extend(gaps.by_ref());
        }
        output.push_str(word);
    }
    output.extend(gaps);
    output
}

fn preserve_whitespace(original: &str, value: String) -> String {
    if original
        .chars()
        .filter(|c| c.is_whitespace())
        .eq(value.chars().filter(|c| c.is_whitespace()))
    {
        value
    } else {
        layout(original, &value)
    }
}

// Preserve the exact output of previous dictionary versions for old surfaces.
// The validator in snapshot.rs uses this same deterministic derivation.
fn shifted_date_surface(surface: &str, days: i64) -> Option<String> {
    let shift = |date: time::Date| {
        date.checked_add(Duration::days(days))
            .filter(|date| (1..=9999).contains(&date.year()))
    };
    if let Some(legacy) = parse_date(surface) {
        return Some(date_surface(surface, shift(legacy)?));
    }
    let parsed = ParsedDate::parse(surface)?;
    Some(parsed.render(shift(parsed.date)?, style))
}

fn date_surface(surface: &str, date: time::Date) -> String {
    if iso_date_fields(surface).is_some() {
        return format!(
            "{:04}-{:02}-{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        );
    }
    static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{M}]+|[0-9]+").unwrap());
    let mut index = 0;
    FIELD
        .replace_all(surface, |captures: &regex::Captures<'_>| {
            let field = &captures[0];
            index += 1;
            match index {
                1 => format!("{:0width$}", date.day(), width = field.len()),
                2 if field.bytes().all(|b| b.is_ascii_digit()) => {
                    format!("{:0width$}", u8::from(date.month()), width = field.len())
                }
                2 => style(field, MONTHS[u8::from(date.month()) as usize - 1]),
                _ => format!("{:04}", date.year()),
            }
        })
        .into_owned()
}

/// Normalise French domestic and +33 spellings for seed selection only.
fn french_phone_key(text: &str) -> Option<String> {
    let digits: String = text
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(char::from)
        .collect();
    let international = text.trim_start().starts_with('+') || digits.starts_with("0033");
    let payload = if international {
        let rest = digits
            .strip_prefix("0033")
            .or_else(|| digits.strip_prefix("33"))?;
        if text.contains("(0)") {
            rest.strip_prefix('0')?
        } else {
            rest
        }
    } else {
        digits.strip_prefix('0')?
    };
    (payload.len() == 9 && !payload.starts_with('0')).then(|| payload.to_owned())
}

/// Check the input requirements of renderers that depend on source shape.
/// This is a technical check, independent of confidence and sensitivity.
pub(in crate::txt) fn generator_accepts(category: Category, surface: &str) -> bool {
    use Category::*;
    let digit = || surface.bytes().any(|byte| byte.is_ascii_digit());
    let digit_only_payload = || {
        surface
            .chars()
            .all(|ch| ch.is_ascii_digit() || !ch.is_alphanumeric())
    };
    match category {
        PhoneNumber => {
            let digits: String = surface.chars().filter(char::is_ascii_digit).collect();
            digits.len() > phone_prefix(surface, &digits).len() && digit_only_payload()
        }
        Siren | Siret | CreditCard => digit() && digit_only_payload(),
        Iban => surface.chars().any(char::is_alphanumeric),
        Username | CaseId | LicensePlate | Passport | Address => {
            digit() || surface.chars().any(char::is_alphabetic)
        }
        Date => parse_date(surface).is_some() || ParsedDate::parse(surface).is_some(),
        _ => true,
    }
}

fn phone_prefix(surface: &str, digits: &str) -> &'static str {
    match (
        surface.starts_with('+') && digits.starts_with("33"),
        digits.starts_with("0033") && digits.len() >= 13,
        surface.contains("(0)"),
    ) {
        (true, _, true) => "3300",
        (true, _, false) => "330",
        (_, true, true) => "003300",
        (_, true, false) => "00330",
        _ => "00",
    }
}

fn generate(category: Category, original: &str, number: u64) -> String {
    use Category::*;
    match category {
        Email => format!("contact.{:010}@courrier.invalid", number % 10_000_000_000),
        Url => format!(
            "https://espace.invalid/dossier/{:010}",
            number % 10_000_000_000
        ),
        Address => address(original, number),
        Username => shape(original, number),
        PhoneNumber => {
            let compact: String = original
                .bytes()
                .filter(u8::is_ascii_digit)
                .map(char::from)
                .collect();
            let mut digits = format!("{number:020}")[12..].to_owned();
            digits.insert_str(0, phone_prefix(original, &compact));
            digits_surface(original, &digits)
        }
        Iban => {
            // FR00 is an invalid IBAN check-digit pair.
            let token = format!("FR00{:023}", number);
            alphanumeric_surface(original, &token)
        }
        Siren | Siret | CreditCard => {
            let width = original.bytes().filter(u8::is_ascii_digit).count();
            let token: String = random_digits(number).take(width).collect();
            let mut digits = token.into_bytes();
            if luhn(digits.iter().copied())
                && let Some(last) = digits.last_mut()
            {
                *last = if *last == b'9' { b'0' } else { *last + 1 };
            }
            digits_surface(
                original,
                std::str::from_utf8(&digits).expect("ASCII digits"),
            )
        }
        SensitiveData => neutral_label(original, number),
        Nir => format!("NIR FICTIF-{:016X}", number),
        EmployeeId => format!("RH-FICTIF-{:016X}", number),
        StudentId => format!("ID-ELEVE-FICTIF-{:016X}", number),
        DrivingLicence => format!("PERMIS-FICTIF-{:016X}", number),
        IdentityCard => format!("CNI-FICTIVE-{:016X}", number),
        BankAccount => format!("RIB-FICTIF-{:010}", number % 10_000_000_000),
        Passport | LicensePlate => {
            let mut value = shape(original, number);
            // Replace a required numeric position with X. The resulting value cannot be issued.
            if let Some(index) = value.find(|c: char| c.is_ascii_digit()) {
                value.replace_range(index..index + 1, "X");
            }
            value
        }
        CaseId => {
            let mut value = shape(original, number);
            if let Some(index) = value.find(|c: char| c.is_ascii_digit()) {
                value.replace_range(index..index + 1, "X");
            }
            value
        }
        _ => unreachable!("categories handled by assign"),
    }
}

fn address(original: &str, number: u64) -> String {
    static PART: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{L}\p{M}]+(?:[-’'][\p{L}\p{M}]+)*|[0-9]+").unwrap());
    const WORDS: &[&str] = &[
        "Aulnes",
        "Brumes",
        "Cèdres",
        "Dunes",
        "Érables",
        "Fougères",
        "Genêts",
        "Hêtres",
        "Iris",
        "Jardins",
        "Lierres",
        "Mésanges",
        "Noyers",
        "Ormes",
        "Peupliers",
        "Saules",
        "Tilleuls",
    ];
    static POSTAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)\b(?<number>[0-9]{1,5})(?:[\p{Zs}]+(?:bis|ter|quater))?[\p{Zs}]+",
            r"(?:rue|avenue|boulevard|impasse|allée|chemin|route|place|quai|passage|cours)[\p{Zs}]+",
            r"(?<street>[\p{L}\p{M}][\p{L}\p{M}'’\- \r\n]{0,100}?)",
            r"(?:[\p{Zs}]*,[\p{Zs}]*|[\p{Zs}]*\r?\n[\p{Zs}]*|[\p{Zs}]+)",
            r"(?<zip>[0-9]{5})[\p{Zs}]+(?<city>[\p{L}\p{M}'’\- ]{1,100})$"
        )).unwrap()
    });
    if let Some(fields) = POSTAL.captures(original) {
        let n = fields.name("number").unwrap();
        let street = fields.name("street").unwrap();
        let zip = fields.name("zip").unwrap();
        let city = fields.name("city").unwrap();
        // Keep any building/estate prefix on the existing masking path. A
        // standalone street block can be rendered as one coherent address.
        if original[..n.start()].trim().is_empty() {
            return format!(
                "{}{}{}{}{}00000{}{}",
                &original[..n.start()],
                1 + number % 999,
                &original[n.end()..street.start()],
                layout(
                    street.as_str(),
                    &format!(
                        "des {}",
                        WORDS[((number >> 12) % WORDS.len() as u64) as usize]
                    )
                ),
                &original[street.end()..zip.start()],
                &original[zip.end()..city.start()],
                name(Category::Location, number.rotate_right(24), None, 0, 0)
            );
        }
    }
    let mut locality = false;
    let mut index = 0u32;
    let value = PART
        .replace_all(original, |captures: &regex::Captures<'_>| {
            let token = &captures[0];
            let pick = number.rotate_right(index % 64);
            index += 7;
            if token.bytes().all(|b| b.is_ascii_digit()) {
                if token.len() == 5 {
                    locality = true;
                    return "00000".into();
                }
                return (1 + pick % 999).to_string();
            }
            let normalized = token.to_lowercase();
            if matches!(
                normalized.as_str(),
                "rue"
                    | "avenue"
                    | "boulevard"
                    | "impasse"
                    | "allée"
                    | "chemin"
                    | "route"
                    | "place"
                    | "quai"
                    | "passage"
                    | "cours"
                    | "bis"
                    | "ter"
                    | "bâtiment"
            ) {
                return token.to_owned();
            }
            if locality {
                return style(token, &name(Category::Location, pick, None, 0, 0));
            }
            style(token, WORDS[(pick % WORDS.len() as u64) as usize])
        })
        .into_owned();
    if locality {
        value
    } else {
        format!("{value}-Fictif")
    }
}

fn random_digits(number: u64) -> impl Iterator<Item = char> {
    format!("{number:020}")
        .into_bytes()
        .into_iter()
        .rev()
        .cycle()
        .map(char::from)
}

fn shape(original: &str, number: u64) -> String {
    let mut digits = random_digits(number);
    let letters = number.to_le_bytes();
    let mut index = 0;
    original
        .chars()
        .map(|c| {
            if c.is_ascii_digit() {
                return digits.next().expect("digit");
            }
            if c.is_alphabetic() {
                let offset = letters[index % letters.len()] % 26;
                index += 1;
                return char::from(if c.is_uppercase() { b'A' } else { b'a' } + offset);
            }
            c
        })
        .collect()
}

fn digits_surface(original: &str, digits: &str) -> String {
    let mut replacement = digits.chars();
    original
        .chars()
        .map(|c| {
            if c.is_ascii_digit() {
                replacement.next().unwrap_or('0')
            } else {
                c
            }
        })
        .collect()
}

fn alphanumeric_surface(original: &str, token: &str) -> String {
    let mut replacement = token.chars();
    original
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                let next = replacement.next().unwrap_or('0');
                if c.is_lowercase() {
                    next.to_ascii_lowercase()
                } else {
                    next
                }
            } else {
                c
            }
        })
        .collect()
}

/// Where a replacement is written in pasted text, and what it stands for.
struct Found<'a> {
    start: usize,
    end: usize,
    pseudonym: String,
    category: Category,
    original: Cow<'a, str>,
}

/// A matcher which `occurrences` searches: any apostrophe stands for another.
fn matcher<'a>(
    names: impl IntoIterator<Item = &'a String>,
) -> Result<AhoCorasick, aho_corasick::BuildError> {
    AhoCorasick::new(
        names
            .into_iter()
            .map(|name| Folded::new(name, apostrophe).text),
    )
}

/// The whole-word matches in `input`, longest first at each place and apart
/// from each other, each with the pattern it is. Of patterns which differ only
/// by their apostrophes, the one written so is taken; written neither way, and
/// standing for different values, nothing is.
fn occurrences<'a>(
    input: &str,
    matcher: &AhoCorasick,
    pattern: impl Fn(usize) -> (&'a str, &'a str),
    skip: impl Fn(&std::ops::Range<usize>) -> bool,
) -> Vec<(std::ops::Range<usize>, usize)> {
    let folded = Folded::new(input, apostrophe);
    let mut matches: Vec<_> = matcher
        .find_overlapping_iter(&folded.text)
        .filter(|m| restoration_boundary(&folded.text, m.start(), m.end()))
        .map(|m| (folded.source(m.start()..m.end()), m.pattern().as_usize()))
        .filter(|(range, _)| !skip(range))
        .collect();
    matches.sort_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
    let mut cursor = 0;
    let mut found = Vec::new();
    for same in matches.chunk_by(|a, b| a.0 == b.0) {
        let range = same[0].0.clone();
        if range.start < cursor {
            continue;
        }
        cursor = range.end;
        let taken = same
            .iter()
            .find(|(_, at)| pattern(*at).0 == &input[range.clone()])
            .or_else(|| {
                let value = pattern(same[0].1).1;
                same.iter()
                    .all(|(_, at)| pattern(*at).1 == value)
                    .then_some(&same[0])
            });
        if let Some(&(_, at)) = taken {
            found.push((range, at));
        }
    }
    found
}

/// The replacements written exactly, longest first at each place.
fn exact<'a>(
    input: &str,
    dictionary: &'a Dictionary,
    matcher: Option<&AhoCorasick>,
) -> Vec<Found<'a>> {
    let Some(matcher) = matcher else {
        return Vec::new();
    };
    let patterns: Vec<_> = dictionary.reverse.iter().collect();
    let written = |at: usize| (patterns[at].0.as_str(), patterns[at].1.1.as_str());
    occurrences(input, matcher, written, |_| false)
        .into_iter()
        .map(|(range, at)| {
            let (pseudonym, (category, original)) = patterns[at];
            Found {
                start: range.start,
                end: range.end,
                pseudonym: pseudonym.clone(),
                category: *category,
                original: original.as_str().into(),
            }
        })
        .collect()
}

fn assemble(input: &str, found: Vec<Found<'_>>) -> DeanonymizeResult {
    let mut segments = Vec::new();
    let mut cursor = 0;
    let restored_count = found.len();
    for found in found {
        push_literal(&mut segments, &input[cursor..found.start]);
        segments.push(DeanonymizeSegment {
            text: found.original.into_owned(),
            is_restored: true,
            original_pseudonym: Some(found.pseudonym),
            category: Some(found.category),
        });
        cursor = found.end;
    }
    push_literal(&mut segments, &input[cursor..]);
    DeanonymizeResult {
        plain_text: segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect(),
        segments,
        restored_count,
    }
}

fn restore(
    input: &str,
    dictionary: &Dictionary,
    matcher: Option<&AhoCorasick>,
) -> DeanonymizeResult {
    assemble(input, exact(input, dictionary, matcher))
}

/// The exact form always comes first: a one-line form is only read where no
/// replacement is written exactly.
fn restore_reflowed(
    input: &str,
    dictionary: &Dictionary,
    matcher: Option<&AhoCorasick>,
) -> DeanonymizeResult {
    assemble(
        input,
        found_reflowed(input, dictionary, matcher, &Reflowed::new(dictionary)),
    )
}

/// The one-line forms of a dictionary, compiled once for every text read.
struct Reflowed {
    forms: Vec<(String, reflow::Joined)>,
    matcher: Option<AhoCorasick>,
}

impl Reflowed {
    fn new(dictionary: &Dictionary) -> Self {
        let forms: Vec<_> = reflow::forms(dictionary).into_iter().collect();
        // A dictionary too large to search this way keeps the exact reading.
        let matcher = (!forms.is_empty())
            .then(|| matcher(forms.iter().map(|(form, _)| form)).ok())
            .flatten();
        Self { forms, matcher }
    }
}

/// The replacements of pasted text, in text order.
fn found_reflowed<'a>(
    input: &str,
    dictionary: &'a Dictionary,
    matcher: Option<&AhoCorasick>,
    reflowed: &Reflowed,
) -> Vec<Found<'a>> {
    let mut found = exact(input, dictionary, matcher);
    if let Some(searched) = &reflowed.matcher {
        let written = |at: usize| {
            let (form, joined) = &reflowed.forms[at];
            (form.as_str(), joined.original.as_str())
        };
        let joined_forms = occurrences(input, searched, written, |range| {
            found
                .iter()
                .any(|f| f.start < range.end && range.start < f.end)
        });
        for (range, at) in joined_forms {
            let (form, joined) = &reflowed.forms[at];
            found.push(Found {
                start: range.start,
                end: range.end,
                pseudonym: form.clone(),
                category: joined.category,
                original: joined.original.clone().into(),
            });
        }
        found.sort_unstable_by_key(|f| f.start);
    }
    found
}

#[cfg(test)]
mod surname_allocator_tests {
    /// Every shift a session can hold changes the year, so no shifted date
    /// holds the real one.
    #[test]
    fn a_shifted_date_never_contains_the_real_one() {
        for surface in ["3 mars 1981", "1 mai 1950", "2/1/1977", "3/3/1981"] {
            for days in (366..=3652).flat_map(|days: i64| [days, -days]) {
                let value = super::shifted_date_surface(surface, days).unwrap();
                assert!(!value.contains(surface), "{days}: {surface} -> {value}");
            }
        }
    }

    use super::*;
    use crate::txt::{Confidence, DetectionSource};

    #[test]
    fn allocates_all_100_simple_surnames_then_compounds_and_restores_exactly() {
        assert_eq!(PERSON_SURNAMES.len(), 100);
        assert_eq!(
            PERSON_SURNAMES
                .iter()
                .map(|name| canonical(name))
                .collect::<BTreeSet<_>>()
                .len(),
            100
        );
        assert!(
            PERSON_SURNAMES
                .iter()
                .all(|word| word.chars().all(char::is_alphabetic))
        );
        let mut text = String::new();
        let mut detections = Vec::new();
        for index in 0..107 {
            if index != 0 {
                text.push_str("\r\n");
            }
            text.push_str("M. ");
            let start = text.len();
            let suffix = [b'a' + (index / 26) as u8, b'a' + (index % 26) as u8];
            let source = format!(
                "Synthose Identifiant{}",
                std::str::from_utf8(&suffix).unwrap()
            );
            text.push_str(&source);
            detections.push(Detection {
                span: ByteSpan {
                    start,
                    end: text.len(),
                },
                category: Category::Person,
                confidence: Confidence::new(1.0).unwrap(),
                source: DetectionSource::Manual,
                identity: Some(Identity {
                    canonical: canonical(&source),
                    form: Form::Full,
                }),
            });
        }
        let original = canonical(&text);
        for manual in [false, true] {
            let seed = [16; 32];
            let mut dictionary = Dictionary::default();
            let aliases = if manual {
                let mut reserved = BTreeSet::new();
                detections
                    .iter()
                    .map(|detection| {
                        assign_reviewed(
                            &seed,
                            &mut dictionary,
                            &text,
                            &original,
                            detection,
                            &IdentityChoice::Link(detection.identity.clone().unwrap()),
                            &mut reserved,
                        )
                        .unwrap()
                    })
                    .collect()
            } else {
                assign(
                    &seed,
                    &mut dictionary,
                    &text,
                    &original,
                    &detections,
                    &mut AssignmentConflicts::default(),
                )
                .unwrap()
            };
            assert_eq!(
                aliases
                    .iter()
                    .map(|alias| canonical(surname(alias)))
                    .collect::<BTreeSet<_>>()
                    .len(),
                107
            );
            assert!(
                aliases[..100]
                    .iter()
                    .all(|alias| !surname(alias).contains('-'))
            );
            assert!(
                aliases[100..]
                    .iter()
                    .all(|alias| surname(alias).contains('-'))
            );
            let output = aliases
                .iter()
                .map(|alias| format!("M. {alias}"))
                .collect::<Vec<_>>()
                .join("\r\n");
            let matcher = AhoCorasick::new(dictionary.reverse.keys()).unwrap();
            assert_eq!(
                restore(&output, &dictionary, Some(&matcher)).plain_text,
                text
            );
        }
    }
}

#[cfg(test)]
mod pseudonym_original_word_tests {
    use super::*;
    use crate::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
    use crate::txt::{TxtSession, process};

    struct Alone(&'static str);

    impl InferenceEngine for Alone {
        fn infer(&mut self, input: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            let start = input.text.find(self.0).expect("fixture name");
            Ok(vec![EntitySpan {
                start,
                end: start + self.0.len(),
                label: "person".into(),
                score: 0.9,
            }])
        }
    }

    fn words(value: &str) -> Vec<String> {
        fold_name(value)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_name_detected_alone_never_appears_in_its_pseudonym() {
        let names: BTreeSet<_> = [PERSON_SURNAMES, FEMININE_NAMES, MASCULINE_NAMES]
            .concat()
            .into_iter()
            .collect();
        let mut leaks = Vec::new();
        for name in names {
            let source = format!("La note cite {name} ce jour.");
            for seed in 0..8 {
                let mut session = TxtSession::with_seed([seed; 32]);
                let result = process(source.as_bytes(), &mut Alone(name), &mut session).unwrap();
                let output = std::str::from_utf8(&result.bytes).unwrap();
                let original = words(name);
                for mapping in session.mappings() {
                    if words(&mapping.pseudonym)
                        .iter()
                        .any(|word| original.contains(word))
                    {
                        leaks.push(format!("{name} -> {}", mapping.pseudonym));
                    }
                }
                assert_ne!(output, source, "{name} stayed clear");
                assert_eq!(result.restore(output).plain_text, source);
            }
        }
        assert!(leaks.is_empty(), "{} leaks: {leaks:?}", leaks.len());
    }

    #[test]
    fn a_reviewed_name_never_appears_in_its_pseudonym() {
        let names: BTreeSet<_> = [PERSON_SURNAMES, FEMININE_NAMES, MASCULINE_NAMES]
            .concat()
            .into_iter()
            .collect();
        let mut leaks = Vec::new();
        for name in names {
            let source = format!("La note cite {name} ce jour.");
            let start = source.find(name).unwrap();
            let detection = Detection {
                span: ByteSpan {
                    start,
                    end: start + name.len(),
                },
                category: Category::Person,
                confidence: crate::txt::Confidence::new(1.0).unwrap(),
                source: crate::txt::DetectionSource::Manual,
                identity: Some(Identity {
                    canonical: canonical(name),
                    form: Form::Full,
                }),
            };
            for seed in 0..8 {
                let pseudonym = assign_reviewed(
                    &[seed; 32],
                    &mut Dictionary::default(),
                    &source,
                    &canonical(&source),
                    &detection,
                    &IdentityChoice::Link(detection.identity.clone().unwrap()),
                    &mut BTreeSet::new(),
                )
                .unwrap();
                if repeats_a_word(&pseudonym, name) {
                    leaks.push(format!("{name} -> {pseudonym}"));
                }
            }
        }
        assert!(leaks.is_empty(), "{} leaks: {leaks:?}", leaks.len());
    }
}
