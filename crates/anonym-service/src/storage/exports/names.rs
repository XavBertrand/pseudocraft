//! What a host shows and sends for a names review. Decisions travel by key
//! text, never by index, and are always re-applied to the sealed inspection.
use super::*;
use anonym_core::txt::Origin;
#[cfg(feature = "audio")]
use anonym_core::txt::nominal_dictionary::voice_stays;
use anonym_core::txt::nominal_dictionary::{
    CandidateReason, ClearReason, Decision, KeyId, NameDecision, NamePlan, NamesAnalysis, PlanKey,
    Recategory, ValueKind, addable_occurrence, analyze_names, lexicon, name_key,
};
use anonym_core::txt::{Category, around_page_notes};
use std::collections::BTreeMap;

/// One explicit choice of the user about names.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum NameAction {
    IsName {
        key: String,
    },
    NotAName {
        key: String,
    },
    AddName {
        start: usize,
        end: usize,
    },
    Attach {
        variant: String,
        base: String,
    },
    Detach {
        key: String,
    },
    /// Every writing of the replaced value at this range stays in clear.
    KeepValue {
        start: usize,
        end: usize,
    },
    /// Every writing of what stayed in clear at this range is replaced.
    ReplaceKept {
        start: usize,
        end: usize,
    },
    DeclarePlace {
        start: usize,
        end: usize,
    },
    DeclareOrganization {
        start: usize,
        end: usize,
    },
    /// The word replaced at this range is something else.
    Recategorize {
        start: usize,
        end: usize,
        category: WordKind,
    },
    /// The word at this range is something else, and takes a fictitious
    /// writing of it however it is written. Saved choices without it keep the
    /// replacement they had.
    HideAs {
        start: usize,
        end: usize,
        category: WordKind,
    },
    /// Masks this passage and every other writing of the same words.
    HidePassage {
        start: usize,
        end: usize,
    },
    /// Every writing of the sensitive value at this range stays in clear: the
    /// user has confirmed it.
    LeaveSensitive {
        start: usize,
        end: usize,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WordKind {
    Person,
    Place,
    Organization,
    Address,
    Date,
    Phone,
    Email,
    Reference,
    OfficialNumber,
    Other,
}

impl From<WordKind> for Recategory {
    fn from(kind: WordKind) -> Self {
        match kind {
            WordKind::Person => Self::Person,
            WordKind::Place => Self::Place,
            WordKind::Organization => Self::Organization,
            WordKind::Address => Self::Address,
            WordKind::Date => Self::Date,
            WordKind::Phone => Self::Phone,
            WordKind::Email => Self::Email,
            WordKind::Reference => Self::Reference,
            WordKind::OfficialNumber => Self::OfficialNumber,
            WordKind::Other => Self::Other,
        }
    }
}

impl From<Recategory> for WordKind {
    fn from(category: Recategory) -> Self {
        match category {
            Recategory::Person => Self::Person,
            Recategory::Place => Self::Place,
            Recategory::Organization => Self::Organization,
            Recategory::Address => Self::Address,
            Recategory::Date => Self::Date,
            Recategory::Phone => Self::Phone,
            Recategory::Email => Self::Email,
            Recategory::Reference => Self::Reference,
            Recategory::OfficialNumber => Self::OfficialNumber,
            Recategory::Other => Self::Other,
        }
    }
}

fn word_kinds(offers: &[Recategory]) -> Vec<WordKind> {
    offers
        .iter()
        // The screen only offers these yet; any category is accepted.
        .filter(|offer| {
            matches!(
                offer,
                Recategory::Person | Recategory::Place | Recategory::Organization
            )
        })
        .map(|&offer| offer.into())
        .collect()
}

/// A value confirmed as visible.
#[derive(Clone, Debug, Serialize)]
pub struct ConfirmedValue {
    #[serde(flatten)]
    pub span: ByteSpan,
    /// The start of every confirmation which shows it: one covers every
    /// writing of a value.
    pub by: Vec<usize>,
}

/// Holds document text: for local display, never to be logged or stored.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameMap {
    pub names: Vec<NameEntry>,
    pub candidates: Vec<NameCandidate>,
    /// Informations other than names which the export replaces.
    pub replaced: Vec<ReplacedValue>,
    /// What stays in clear without a question, birth labels first.
    pub kept: Vec<KeptValue>,
    /// Every name the user rejected, listed elsewhere or not.
    pub rejected: Vec<RejectedName>,
    /// Indices of standard questions about one same value: one answer each.
    pub question_groups: Vec<Vec<usize>>,
    /// The names typed for voices which are asked, or said to be a person:
    /// each is a person's, and hiding it leaves what `stays` says.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub voices: Vec<VoiceName>,
    /// The category the user chose where the replacement does not say it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chosen: Vec<ChosenCategory>,
    /// What the model took a word for where the review names no category, a
    /// question about sensitive data or a possible miss. It is only offered
    /// when the user hides the word.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggested: Vec<ChosenCategory>,
    /// Sensitive values confirmed as visible, to be flagged as such.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub confirmed: Vec<ConfirmedValue>,
    /// Changes with every accepted set of decisions.
    pub revision: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct VoiceName {
    pub start: usize,
    pub end: usize,
    /// What the copy keeps written by construction: a title, a short number.
    pub stays: Vec<ByteSpan>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ChosenCategory {
    pub span: ByteSpan,
    pub category: WordKind,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplacedValue {
    pub kind: &'static str,
    pub original: String,
    /// Preview; the export allocates it.
    pub replacement: String,
    pub occurrences: Vec<ByteSpan>,
    pub can_keep: bool,
    /// What else this value may be said to be.
    pub corrections: Vec<WordKind>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptValue {
    pub original: String,
    pub reason: &'static str,
    pub occurrences: Vec<ByteSpan>,
    /// The user's own choice is undone instead.
    pub can_replace: bool,
    /// What the value is, for one the user chose to keep.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
}

#[derive(Clone, Serialize)]
pub struct RejectedName {
    pub key: String,
    /// Its most frequent written form before it was rejected.
    pub original: String,
    /// Where the word is written and nothing else of the review covers it.
    pub occurrences: Vec<ByteSpan>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameEntry {
    pub key: String,
    pub original: String,
    /// Preview of the pseudonym base; the export allocates it.
    pub pseudonym: String,
    pub role: &'static str,
    /// `auto`, or `ask` while the question is open.
    pub status: &'static str,
    pub occurrences: Vec<ByteSpan>,
    /// Where this word itself is written, inside `occurrences`.
    pub parts: Vec<ByteSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<String>,
    pub attached_automatically: bool,
    /// Added by the user: no per-name decision applies, only undo.
    pub added: bool,
    /// What else this word may be said to be.
    pub corrections: Vec<WordKind>,
}

#[derive(Clone, Serialize)]
pub struct NameCandidate {
    pub key: String,
    pub surface: String,
    pub reason: &'static str,
    /// The key a near variant resembles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub near: Option<String>,
    pub occurrences: Vec<ByteSpan>,
    /// A common word which is not a listed given name. Informs the screen only:
    /// no candidate is added, removed or reclassified because of it.
    #[serde(rename = "commonWord")]
    pub common_word: bool,
    /// Whether "it is a name" and "attach" apply to the key itself.
    pub attach: bool,
    /// The occurrence "add as a name" accepts; none when no addition can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add: Option<ByteSpan>,
}

/// Everything a confirmation shows before a sensitive value is left in clear.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LeftValue {
    /// Every writing of the value which would be left.
    pub left: Vec<ByteSpan>,
    /// What stays replaced inside them: a name keeps its own decision.
    pub hidden: Vec<ByteSpan>,
}

/// The name map and the review of everything else, computed together.
pub struct NamesReview {
    pub map: NameMap,
    pub standard: DetectionReport,
    pub plan: ReviewPlan,
}

/// One action as the engine takes it; `id` gives the index of a name key.
fn decision(
    action: &NameAction,
    id: impl Fn(&str) -> Result<KeyId, ExportError>,
) -> Result<NameDecision, ExportError> {
    Ok(match action {
        NameAction::IsName { key } => NameDecision::IsName { key: id(key)? },
        NameAction::NotAName { key } => NameDecision::NotAName { key: id(key)? },
        &NameAction::AddName { start, end } => NameDecision::AddName {
            span: ByteSpan { start, end },
        },
        NameAction::Attach { variant, base } => NameDecision::Attach {
            variant: id(variant)?,
            base: id(base)?,
        },
        NameAction::Detach { key } => NameDecision::Detach { key: id(key)? },
        &NameAction::KeepValue { start, end } => NameDecision::KeepValue {
            span: ByteSpan { start, end },
        },
        &NameAction::ReplaceKept { start, end } => NameDecision::ReplaceKept {
            span: ByteSpan { start, end },
        },
        &NameAction::DeclarePlace { start, end } => NameDecision::DeclarePlace {
            span: ByteSpan { start, end },
        },
        &NameAction::DeclareOrganization { start, end } => NameDecision::DeclareOrganization {
            span: ByteSpan { start, end },
        },
        &NameAction::Recategorize {
            start,
            end,
            category,
        } => NameDecision::Recategorize {
            span: ByteSpan { start, end },
            category: category.into(),
        },
        &NameAction::HideAs {
            start,
            end,
            category,
        } => NameDecision::HideAs {
            span: ByteSpan { start, end },
            category: category.into(),
        },
        &NameAction::HidePassage { start, end } => NameDecision::HidePassage {
            span: ByteSpan { start, end },
        },
        &NameAction::LeaveSensitive { start, end } => NameDecision::LeaveSensitive {
            span: ByteSpan { start, end },
        },
    })
}

/// Bind key texts to the engine's indices, and say which keys these are: a
/// name which only shows once a value is left in clear takes a decision too.
/// A range the user selected across a note of the review is what stands on
/// each side of it.
fn around_notes(text: &str, actions: &[NameAction]) -> Vec<NameAction> {
    use NameAction as A;
    let mut cut = Vec::with_capacity(actions.len());
    for action in actions {
        let mut placed = action.clone();
        let span = match &mut placed {
            A::AddName { start, end }
            | A::KeepValue { start, end }
            | A::ReplaceKept { start, end }
            | A::DeclarePlace { start, end }
            | A::DeclareOrganization { start, end }
            | A::HidePassage { start, end }
            | A::LeaveSensitive { start, end }
            | A::Recategorize { start, end, .. }
            | A::HideAs { start, end, .. } => Some(ByteSpan {
                start: *start,
                end: *end,
            }),
            A::IsName { .. } | A::NotAName { .. } | A::Attach { .. } | A::Detach { .. } => None,
        };
        // A range outside the text is left for the engine to refuse.
        let Some(span) = span.filter(|s| text.get(s.start..s.end).is_some()) else {
            cut.push(placed);
            continue;
        };
        for piece in around_page_notes(text, span) {
            let mut part = placed.clone();
            if let A::AddName { start, end }
            | A::KeepValue { start, end }
            | A::ReplaceKept { start, end }
            | A::DeclarePlace { start, end }
            | A::DeclareOrganization { start, end }
            | A::HidePassage { start, end }
            | A::LeaveSensitive { start, end }
            | A::Recategorize { start, end, .. }
            | A::HideAs { start, end, .. } = &mut part
            {
                (*start, *end) = (piece.start, piece.end);
            }
            cut.push(part);
        }
    }
    cut
}

pub(super) fn decisions(
    analysis: &NamesAnalysis,
    draft: &TxtDraft,
    actions: &[NameAction],
) -> Result<(Vec<Decision>, Vec<PlanKey>), ExportError> {
    let actions = around_notes(draft.text(), actions);
    let actions = actions.as_slice();
    let base = analysis.base(&draft.input)?;
    let bound = |name| Decision {
        revision: base.revision,
        name,
    };
    use NameAction as A;
    let keyless = actions
        .iter()
        .filter(|a| {
            !matches!(
                a,
                A::IsName { .. } | A::NotAName { .. } | A::Attach { .. } | A::Detach { .. }
            )
        })
        .map(|action| decision(action, |_| Err(TxtError::InvalidSpan.into())).map(bound))
        .collect::<Result<Vec<_>, _>>()?;
    let keys = analysis.keys_under(&draft.input, &draft.report, &keyless)?;
    let id = |key: &str| {
        keys.iter()
            .position(|k| k.key == key)
            .map(KeyId)
            .ok_or(ExportError::from(TxtError::InvalidSpan))
    };
    let decisions = actions
        .iter()
        .map(|action| decision(action, id).map(bound))
        .collect::<Result<_, ExportError>>()?;
    Ok((decisions, keys))
}

fn revision(base: &NamePlan, actions: &[NameAction]) -> Result<String, ExportError> {
    let mut digest = Sha256::new();
    digest.update(base.revision);
    digest.update(serde_json::to_vec(actions).map_err(|_| TxtError::Integrity)?);
    Ok(format!("{:x}", digest.finalize()))
}

fn written(text: &str, span: ByteSpan) -> Result<&str, ExportError> {
    text.get(span.start..span.end)
        .ok_or_else(|| TxtError::InvalidSpan.into())
}

fn kind_code(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::BirthDate => "birth_date",
        ValueKind::Date => "date",
        ValueKind::CaseId => "case_number",
        ValueKind::PostalCode => "postal_code",
        ValueKind::Street => "street",
        ValueKind::Place => "place",
        ValueKind::Department => "department",
        ValueKind::DepartmentCode => "department_code",
        ValueKind::Organization => "organization",
        ValueKind::Cedex => "cedex",
        ValueKind::AddressLine => "address_line",
        ValueKind::PersonAlias => "person",
        ValueKind::AddressAlias => "address",
    }
}

fn reason_code(reason: ClearReason) -> &'static str {
    match reason {
        ClearReason::ModelBirthLabel => "model_birth_label",
        ClearReason::NotABirthDate => "not_a_birth_date",
        ClearReason::Temporal => "temporal",
        ClearReason::OrdinaryWords => "ordinary_words",
        ClearReason::PublicNumber => "public_number",
        ClearReason::Geography => "geography",
        ClearReason::UserKept => "user_kept",
    }
}

fn replaced_values(
    text: &str,
    plan: &NamePlan,
    previews: &BTreeMap<ByteSpan, String>,
) -> Result<Vec<ReplacedValue>, ExportError> {
    let mut grouped = BTreeMap::<(ValueKind, &str), Vec<ByteSpan>>::new();
    for slot in &plan.values {
        grouped
            .entry((slot.kind, slot.key.as_str()))
            .or_default()
            .push(slot.span);
    }
    let mut values = grouped
        .into_iter()
        .map(|((kind, _), occurrences)| {
            Ok(ReplacedValue {
                kind: kind_code(kind),
                original: written(text, occurrences[0])?.to_owned(),
                replacement: previews
                    .get(&occurrences[0])
                    .cloned()
                    .ok_or(TxtError::Integrity)?,
                // A corrected value is shown again by undoing the correction.
                can_keep: kind.keepable()
                    && !occurrences.iter().any(|s| plan.corrected.contains(s)),
                corrections: plan
                    .value_corrections
                    .get(&occurrences[0])
                    .map_or_else(Vec::new, |offers| word_kinds(offers)),
                occurrences,
            })
        })
        .collect::<Result<Vec<_>, ExportError>>()?;
    // One entry for every capitalization of a word: a choice about it is one.
    let mut masked = BTreeMap::<String, (&str, Vec<ByteSpan>)>::new();
    for &span in &plan.masked {
        let original = written(text, span)?;
        masked
            .entry(original.to_lowercase())
            .or_insert_with(|| (original, Vec::new()))
            .1
            .push(span);
    }
    values.extend(
        masked
            .into_values()
            .map(|(original, occurrences)| ReplacedValue {
                kind: "masked",
                original: original.to_owned(),
                // The token depends on the session: the list only says it is neutral.
                replacement: String::new(),
                can_keep: false,
                corrections: Vec::new(),
                occurrences,
            }),
    );
    values.sort_by_key(|v| v.occurrences[0]);
    Ok(values)
}

/// `base` is the plan without decisions: it knows which value a kept writing is.
fn kept_values(
    text: &str,
    base: &NamePlan,
    plan: &NamePlan,
) -> Result<Vec<KeptValue>, ExportError> {
    let mut grouped = BTreeMap::<(bool, String, &'static str), Vec<ByteSpan>>::new();
    for &(span, reason) in &plan.kept_clear {
        let first = reason != ClearReason::ModelBirthLabel;
        let value = match base.values.iter().find(|v| v.span == span) {
            Some(v) if reason == ClearReason::UserKept => format!("{:?}:{}", v.kind, v.key),
            _ => written(text, span)?.to_owned(),
        };
        grouped
            .entry((first, value, reason_code(reason)))
            .or_default()
            .push(span);
    }
    let mut values: Vec<(bool, KeptValue)> = grouped
        .into_iter()
        .map(|((other, _, reason), occurrences)| {
            Ok((
                other,
                KeptValue {
                    original: written(text, occurrences[0])?.to_owned(),
                    reason,
                    can_replace: reason != "user_kept",
                    kind: plan
                        .user_kept
                        .iter()
                        .find(|k| reason == "user_kept" && k.0 == occurrences[0])
                        .map(|k| kind_code(k.1)),
                    occurrences,
                },
            ))
        })
        .collect::<Result<_, ExportError>>()?;
    values.sort_by_key(|(other, v)| (*other, v.occurrences[0]));
    Ok(values.into_iter().map(|(_, v)| v).collect())
}

/// The rejected names, from the plan without decisions: their written form and
/// the places which the current review leaves to nothing else.
fn rejected_names(
    keys: &[PlanKey],
    plan: &NamePlan,
    standard: &DetectionReport,
    actions: &[NameAction],
) -> Vec<RejectedName> {
    let covered: Vec<ByteSpan> = plan
        .keys
        .iter()
        .flat_map(|k| k.parts.iter().copied())
        .chain(plan.values.iter().map(|v| v.span))
        .chain(plan.masked.iter().copied())
        .chain(standard.entities.iter().map(|d| d.span()))
        .chain(standard.identifier_reviews().iter().map(|d| d.span()))
        .collect();
    actions
        .iter()
        .filter_map(|action| match action {
            NameAction::NotAName { key } => keys.iter().find(|k| k.key == *key),
            _ => None,
        })
        .map(|name| RejectedName {
            key: name.key.clone(),
            original: name.original.clone(),
            occurrences: name
                .parts
                .iter()
                .copied()
                .filter(|s| !covered.iter().any(|c| c.start < s.end && s.start < c.end))
                .collect(),
        })
        .collect()
}

fn suggested(
    inspected: &DetectionReport,
    candidates: &[NameCandidate],
    standard: &DetectionReport,
) -> Vec<ChosenCategory> {
    let unnamed: Vec<ByteSpan> = standard
        .identifier_reviews()
        .iter()
        .filter(|row| row.category() == Category::SensitiveData)
        .map(|row| row.span())
        .chain(
            candidates
                .iter()
                .flat_map(|c| c.occurrences.iter().copied()),
        )
        .collect();
    let mut found: Vec<ChosenCategory> = inspected
        .entities
        .iter()
        .chain(inspected.identifier_reviews())
        .filter_map(|row| {
            let category = match row.category() {
                Category::Person => WordKind::Person,
                Category::Organization => WordKind::Organization,
                Category::Location => WordKind::Place,
                Category::Address => WordKind::Address,
                _ => return None,
            };
            let span = row.span();
            unnamed
                .iter()
                .any(|u| u.start < span.end && span.start < u.end)
                .then_some(ChosenCategory { span, category })
        })
        .collect();
    found.sort_by_key(|c| c.span);
    found.dedup_by_key(|c| c.span);
    found
}

/// Questions about one same place, organization or date.
fn question_groups(
    text: &str,
    standard: &DetectionReport,
    // A transcript asks about a voice name once, wherever it is written.
    people: bool,
) -> Result<Vec<Vec<usize>>, ExportError> {
    let mut grouped = BTreeMap::<(String, &str), Vec<usize>>::new();
    for (at, row) in standard.identifier_reviews().iter().enumerate() {
        let category = row.category();
        if matches!(
            category,
            Category::Location | Category::Organization | Category::Date
        ) || (people && matches!(category, Category::Person | Category::SensitiveData))
        {
            grouped
                .entry((format!("{category:?}"), written(text, row.span())?))
                .or_default()
                .push(at);
        }
    }
    let mut groups: Vec<_> = grouped.into_values().filter(|g| g.len() > 1).collect();
    groups.sort();
    Ok(groups)
}

fn map(
    text: &str,
    base: &NamePlan,
    keys: &[PlanKey],
    plan: &NamePlan,
    pseudonyms: &BTreeMap<String, String>,
    revision: String,
) -> Result<NameMap, ExportError> {
    let key = |id: KeyId| plan.keys.get(id.0).map(|k| k.key.clone());
    // Decisions on a key are bound to the plan without decisions.
    let known = |name: &str| keys.iter().any(|k| k.key == name);
    let names = plan
        .keys
        .iter()
        .map(|k| {
            Ok(NameEntry {
                key: k.key.clone(),
                original: k.original.clone(),
                pseudonym: pseudonyms
                    .get(&k.key)
                    .cloned()
                    .ok_or(TxtError::IntegrityAt(Origin::DisplayedPseudonym))?,
                role: k.role,
                status: if k.question { "ask" } else { "auto" },
                occurrences: k.occurrences.clone(),
                parts: k.parts.clone(),
                attached_to: k.attached_to.and_then(key),
                attached_automatically: k.attached_automatically,
                added: !known(&k.key),
                corrections: word_kinds(&k.corrections),
            })
        })
        .collect::<Result<_, ExportError>>()?;
    let mut grouped = BTreeMap::<(String, &'static str), Vec<ByteSpan>>::new();
    for candidate in &plan.candidates {
        let reason = match candidate.reason {
            CandidateReason::Unlisted => "capitalized_unknown",
            CandidateReason::ModelPersonNotAdmitted => "model_person_not_admitted",
            CandidateReason::NearVariant => "near_variant",
        };
        grouped
            .entry((name_key(written(text, candidate.span)?), reason))
            .or_default()
            .push(candidate.span);
    }
    let candidates = grouped
        .into_iter()
        .map(|((name, reason), occurrences)| {
            let near = plan
                .near_variants
                .iter()
                .find(|(variant, _)| key(*variant).as_deref() == Some(name.as_str()))
                .and_then(|&(_, base)| key(base));
            let common_word =
                lexicon::is_common_word(&name) && lexicon::female_share(&name).is_none();
            let attach = known(&name);
            let add = match attach {
                true => None,
                false => addable_occurrence(text, &occurrences)?,
            };
            Ok(NameCandidate {
                attach,
                add,
                common_word,
                surface: written(text, occurrences[0])?.to_owned(),
                near: near.filter(|_| reason == "near_variant"),
                key: name,
                reason,
                occurrences,
            })
        })
        .collect::<Result<_, ExportError>>()?;
    Ok(NameMap {
        names,
        candidates,
        replaced: Vec::new(),
        kept: kept_values(text, base, plan)?,
        rejected: Vec::new(),
        question_groups: Vec::new(),
        voices: Vec::new(),
        chosen: plan
            .chosen
            .iter()
            .map(|&(span, category)| ChosenCategory {
                span,
                category: category.into(),
            })
            .collect(),
        suggested: Vec::new(),
        confirmed: plan
            .confirmed
            .iter()
            .zip(&plan.confirmed_by)
            .map(|(&span, by)| ConfirmedValue {
                span,
                by: by.clone(),
            })
            .collect(),
        revision,
    })
}

/// Says which step of the review failed an integrity check.
fn at<T, E: Into<ExportError>>(origin: Origin, result: Result<T, E>) -> Result<T, ExportError> {
    result.map_err(|error| match error.into() {
        ExportError::Txt(error) => error.or_at(origin).into(),
        other => other,
    })
}

impl Store {
    /// Recompute the name map and the standard review under `actions`, with
    /// the same checks as an export. Nothing is written or approved.
    pub fn names_review(
        &self,
        draft: &TxtDraft,
        actions: &[NameAction],
    ) -> Result<NamesReview, ExportError> {
        let dictionary = at(Origin::DictionaryStep, self.names_dictionary(draft))?;
        within_passages(draft, actions)?;
        let analysis = at(Origin::AnalysisStep, draft.analysis())?;
        let base = at(Origin::AnalysisStep, analysis.base(&draft.input))?;
        let (decisions, keys) = at(Origin::DecisionsStep, decisions(analysis, draft, actions))?;
        let state = at(
            Origin::PlanStep,
            analysis.under(&draft.input, &draft.report, &decisions),
        )?;
        let plan = at(Origin::PlanStep, state.plan())?;
        let pseudonyms = at(Origin::PseudonymsStep, state.pseudonyms(&dictionary))?;
        let (standard, review) = at(Origin::StandardStep, state.standard_review(&dictionary))?;
        let previews = at(Origin::ValuesStep, state.values(&dictionary))?;
        let mut names = at(
            Origin::MapStep,
            revision(base, actions)
                .and_then(|revision| map(draft.text(), base, &keys, &plan, &pseudonyms, revision)),
        )?;
        names.replaced = at(
            Origin::MapStep,
            replaced_values(draft.text(), &plan, &previews),
        )?;
        #[cfg(feature = "audio")]
        {
            let voiced = at(Origin::ValuesStep, state.voiced_names(&dictionary))?;
            for value in &mut names.replaced {
                if let Some(name) = value.occurrences.first().and_then(|span| voiced.get(span)) {
                    value.replacement.clone_from(name);
                }
            }
        }
        names.question_groups = at(
            Origin::MapStep,
            question_groups(draft.text(), &standard, draft.is_audio()),
        )?;
        names.rejected = rejected_names(&keys, &plan, &standard, actions);
        names.suggested = suggested(&draft.report, &names.candidates, &standard);
        #[cfg(feature = "audio")]
        {
            names.voices = voice_names(draft, &names.chosen, &standard);
        }
        Ok(NamesReview {
            map: names,
            standard,
            plan: review,
        })
    }

    /// The passages which hiding this selection would mask beyond the current
    /// choices: it grows to whole words and takes every identical writing.
    /// Read only, so that the screen never applies this rule itself.
    pub fn names_hidden_passage(
        &self,
        draft: &TxtDraft,
        actions: &[NameAction],
        start: usize,
        end: usize,
    ) -> Result<Vec<ByteSpan>, ExportError> {
        self.names_dictionary(draft)?;
        within_passages(draft, actions)?;
        let selected = ByteSpan { start, end };
        if draft.across_passages([selected]).is_some() {
            return Err(ExportError::AcrossPassages);
        }
        let analysis = draft.analysis()?;
        let (mut chosen, _) = decisions(analysis, draft, actions)?;
        let masked = |chosen: &[Decision]| -> Result<Vec<ByteSpan>, ExportError> {
            Ok(analysis
                .under(&draft.input, &draft.report, chosen)?
                .plan()?
                .masked)
        };
        let before = masked(&chosen)?;
        chosen.extend(decisions(analysis, draft, &[NameAction::HidePassage { start, end }])?.0);
        let mut after = masked(&chosen)?;
        after.retain(|span| !before.contains(span));
        // Another writing of the same words may run over a paragraph end.
        if draft.across_passages(after.iter().copied()).is_some() {
            return Err(ExportError::AcrossPassages);
        }
        Ok(after)
    }

    /// What leaving the sensitive value at these bytes would show, for the user
    /// to confirm. Read only.
    pub fn names_left_value(
        &self,
        draft: &TxtDraft,
        actions: &[NameAction],
        start: usize,
        end: usize,
    ) -> Result<LeftValue, ExportError> {
        let spans = |found: &[ConfirmedValue]| found.iter().map(|c| c.span).collect::<Vec<_>>();
        let before = spans(&self.names_review(draft, actions)?.map.confirmed);
        let mut chosen = actions.to_vec();
        chosen.push(NameAction::LeaveSensitive { start, end });
        let after = self.names_review(draft, &chosen)?;
        let mut left = spans(&after.map.confirmed);
        left.retain(|span| !before.contains(span));
        let inside = |span: &ByteSpan| {
            left.iter()
                .any(|l| l.start <= span.start && span.end <= l.end)
        };
        let mut hidden: Vec<ByteSpan> = after
            .map
            .names
            .iter()
            .flat_map(|name| name.parts.iter().copied())
            .chain(
                after
                    .map
                    .replaced
                    .iter()
                    .flat_map(|value| value.occurrences.iter().copied()),
            )
            .filter(inside)
            .collect();
        hidden.sort_unstable();
        hidden.dedup();
        Ok(LeftValue { left, hidden })
    }

    pub fn prepare_names_actions(
        &self,
        draft: &TxtDraft,
        actions: &[NameAction],
        standard: &[ReviewDecision],
    ) -> Result<DetectionReport, ExportError> {
        // Made again from the sealed report: what the open review keeps is
        // never exported.
        within_passages(draft, actions)?;
        let analysis = analyze_names(&draft.input, &draft.report)?;
        let (decisions, _) = decisions(&analysis, draft, actions)?;
        if standard
            .iter()
            .any(|d| matches!(d, ReviewDecision::Automatic))
        {
            return Err(TxtError::ReviewRequired.into());
        }
        let dictionary = self.names_dictionary(draft)?;
        Ok(analysis
            .under(&draft.input, &draft.report, &decisions)?
            .export(&dictionary, standard)?)
    }
}

/// Every range the user selected, in a Word document, is inside one passage.
fn within_passages(draft: &TxtDraft, actions: &[NameAction]) -> Result<(), ExportError> {
    use NameAction as A;
    let selected = actions.iter().filter_map(|action| match *action {
        A::AddName { start, end }
        | A::KeepValue { start, end }
        | A::ReplaceKept { start, end }
        | A::DeclarePlace { start, end }
        | A::DeclareOrganization { start, end }
        | A::HidePassage { start, end }
        | A::LeaveSensitive { start, end }
        | A::Recategorize { start, end, .. }
        | A::HideAs { start, end, .. } => Some(ByteSpan { start, end }),
        A::IsName { .. } | A::NotAName { .. } | A::Attach { .. } | A::Detach { .. } => None,
    });
    match draft.across_passages(selected) {
        Some(_) => Err(ExportError::AcrossPassages),
        None => Ok(()),
    }
}

/// Where a voice name is shown in the review: asked about, or said to be a
/// person. Said to be anything else, it is replaced whole.
#[cfg(feature = "audio")]
fn voice_names(
    draft: &TxtDraft,
    chosen: &[ChosenCategory],
    standard: &DetectionReport,
) -> Vec<VoiceName> {
    let typed: std::collections::BTreeSet<ByteSpan> = draft.report.voiced().collect();
    let mut spans: Vec<ByteSpan> = standard
        .identifier_reviews()
        .iter()
        .map(|row| row.span())
        .chain(
            chosen
                .iter()
                .filter(|choice| choice.category == WordKind::Person)
                .map(|choice| choice.span),
        )
        .filter(|span| typed.contains(span))
        .collect();
    spans.sort_unstable();
    spans.dedup();
    spans
        .into_iter()
        .filter_map(|span| {
            Some(VoiceName {
                start: span.start,
                end: span.end,
                stays: voice_stays(draft.text(), span)?,
            })
        })
        .collect()
}

/// Keep the standard answers whose question is unchanged in the new review.
/// Returns them aligned on it, and how many given answers were dropped.
pub fn carry_decisions(
    (old_report, old_plan): (&DetectionReport, &ReviewPlan),
    answers: &[ReviewDecision],
    (new_report, new_plan): (&DetectionReport, &ReviewPlan),
) -> Result<(Vec<ReviewDecision>, usize), ExportError> {
    let questions = |report: &DetectionReport, plan: &ReviewPlan| {
        if report.identifier_reviews().len() != plan.pending.len() {
            return Err(TxtError::Integrity);
        }
        report
            .identifier_reviews()
            .iter()
            .zip(&plan.pending)
            .map(|(item, pending)| {
                let pending = serde_json::to_string(pending).map_err(|_| TxtError::Integrity)?;
                Ok((item.span(), item.category(), pending))
            })
            .collect::<Result<Vec<_>, TxtError>>()
    };
    let old = questions(old_report, old_plan)?;
    if !answers.is_empty() && answers.len() != old.len() {
        return Err(TxtError::InvalidSpan.into());
    }
    let new = questions(new_report, new_plan)?;
    let mut carried = vec![ReviewDecision::Automatic; new.len()];
    let mut dropped = 0;
    for (question, &answer) in old.iter().zip(answers) {
        if matches!(answer, ReviewDecision::Automatic) {
            continue;
        }
        match new.iter().position(|other| other == question) {
            Some(at) => carried[at] = answer,
            None => dropped += 1,
        }
    }
    Ok((carried, dropped))
}
