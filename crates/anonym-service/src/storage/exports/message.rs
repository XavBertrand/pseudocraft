//! "Écrire à l'IA": a message the user types with the real names. It is read
//! as a text document held in memory: same names review, same export guards,
//! same exact reversal. Only its new correspondences are saved; the text is
//! never written anywhere.
//!
//! Before the engine reads it, what the case already knows is written the way
//! the case knows it: a replacement typed back gets its real value again (so it
//! is never replaced twice), and "dupont" is read as "Dupont". Every doubt is a
//! question for the user, never a guess.
use super::names::{NameAction, NameMap, WordKind};
use super::*;
use anonym_core::txt::nominal_dictionary::lexicon;
use anonym_core::txt::{Category, TxtSession};
use std::collections::{BTreeMap, BTreeSet};

mod words;

/// The reply of the user to one question.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MessageAnswer {
    pub id: String,
    pub yes: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MessageQuestion {
    pub id: String,
    /// `near`: almost a known name. `taken`: a replacement of the case which
    /// may be someone's real name. `lower`: a name without its capital.
    pub kind: &'static str,
    pub typed: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known: Option<String>,
}

/// The message as the engine reads it. Holds text: never to be logged.
pub struct Message {
    pub text: Zeroizing<String>,
    pub questions: Vec<MessageQuestion>,
    /// Replacement names of the case which were typed: kept as written.
    pub kept: Vec<String>,
    /// What must be replaced, where it stands in `text`.
    must: Vec<(ByteSpan, Category)>,
    /// Words, in small letters, not to be asked a second time.
    pub settled: BTreeSet<String>,
}

fn category_kind(category: Category) -> WordKind {
    match category {
        Category::Person => WordKind::Person,
        Category::Organization => WordKind::Organization,
        Category::Location => WordKind::Place,
        Category::Address => WordKind::Address,
        Category::Date => WordKind::Date,
        Category::PhoneNumber => WordKind::Phone,
        Category::Email => WordKind::Email,
        Category::CaseId => WordKind::Reference,
        _ => WordKind::OfficialNumber,
    }
}

impl TxtInspection {
    /// Inspect a prepared message with the name route. Nothing is read from or
    /// written to disk.
    pub fn inspect_message(
        self,
        message: &Message,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        let bytes = message.text.as_bytes().to_vec();
        let digest = Sha256::digest(&bytes).into();
        let mut draft = self.inspect_projection_mode(
            files::Source::in_memory(),
            digest,
            bytes,
            None,
            model,
            Route::Names,
        )?;
        draft.message = true;
        Ok(draft)
    }
}

impl TxtDraft {
    /// A message typed by the user: it can be copied, never exported.
    pub fn is_message(&self) -> bool {
        self.message
    }
}

impl Store {
    /// Read `typed` against the dictionary of the case. Nothing is written.
    pub fn message_text(
        &self,
        case_id: &str,
        expected: &str,
        typed: &str,
        answers: &[MessageAnswer],
    ) -> Result<Message, ExportError> {
        if typed.len() > files::MAX_INPUT {
            return Err(files::Error::FileTooLarge.into());
        }
        if typed.trim().is_empty() {
            return Err(TxtError::InvalidEncoding.into());
        }
        let dictionary = self.active_txt_revision(case_id, expected)?.dictionary;
        Ok(words::read(&dictionary, typed, answers))
    }

    /// What the engine left readable although the case replaces it, as choices
    /// of the names review. The user can still take each one back.
    pub fn message_actions(
        &self,
        draft: &TxtDraft,
        message: &Message,
    ) -> Result<Vec<NameAction>, ExportError> {
        let review = self.names_review(draft, &[])?;
        let covered = covered(&review.map, &review.standard);
        let mut actions = Vec::new();
        for &(span, category) in &message.must {
            if covered
                .iter()
                .any(|s| s.start <= span.start && span.end <= s.end)
            {
                continue;
            }
            let (start, end) = (span.start, span.end);
            actions.push(match category {
                Category::Person => NameAction::AddName { start, end },
                Category::Location => NameAction::DeclarePlace { start, end },
                Category::Organization => NameAction::DeclareOrganization { start, end },
                other => NameAction::Recategorize {
                    start,
                    end,
                    category: category_kind(other),
                },
            });
        }
        if !actions.is_empty() {
            let after = self.names_review(draft, &actions)?;
            let covered = self::covered(&after.map, &after.standard);
            // Never silently: a known value which stays readable blocks.
            if message.must.iter().any(|&(span, _)| {
                !covered
                    .iter()
                    .any(|s| s.start <= span.start && span.end <= s.end)
            }) {
                return Err(TxtError::UnmaskedSensitive.into());
            }
        }
        Ok(actions)
    }

    /// Save what the approved message learned. The same rewrite as the one
    /// which was verified and shown, or nothing.
    pub fn commit_message(
        &mut self,
        case_id: &str,
        expected: &str,
        draft: &TxtDraft,
    ) -> Result<(), ExportError> {
        if !draft.message || draft.preview_digest.is_none() {
            return Err(TxtError::ReviewRequired.into());
        }
        let dictionary = self.inspected_txt_dictionary(case_id, expected, draft)?;
        let (dictionary, output) = draft.rewrite_txt_at(dictionary, &mut None)?;
        if draft.preview_digest != Some(Sha256::digest(&output.bytes).into()) {
            return Err(TxtError::Integrity.into());
        }
        self.commit_dictionary(case_id, expected, &dictionary)?;
        Ok(())
    }
}

/// Everything the review replaces or asks about.
fn covered(map: &NameMap, standard: &DetectionReport) -> Vec<ByteSpan> {
    map.names
        .iter()
        .flat_map(|name| name.occurrences.iter().copied())
        .chain(
            map.replaced
                .iter()
                .flat_map(|value| value.occurrences.iter().copied()),
        )
        .chain(standard.entities.iter().map(|item| item.span()))
        .chain(standard.identifier_reviews().iter().map(|item| item.span()))
        .collect()
}

/// Words the review leaves readable without asking, which a message must ask
/// about: a name the model saw, or a capitalized word no list knows.
pub fn message_suspects(map: &NameMap, settled: &BTreeSet<String>) -> Vec<String> {
    let mut found = BTreeMap::<&str, &str>::new();
    for candidate in &map.candidates {
        // "à", "et": a word of grammar in small letters is nobody.
        let grammar = candidate.surface.chars().all(char::is_lowercase)
            && (lexicon::is_function_word(&candidate.surface)
                || lexicon::is_particle(&candidate.surface));
        if grammar || settled.contains(&candidate.surface.to_lowercase()) {
            continue;
        }
        if candidate.reason == "model_person_not_admitted" || !candidate.common_word {
            found
                .entry(candidate.key.as_str())
                .or_insert(candidate.surface.as_str());
        }
    }
    for name in &map.rejected {
        found.remove(name.key.as_str());
    }
    found.values().map(|&v| v.to_owned()).collect()
}

#[cfg(all(test, feature = "neural-replay"))]
mod tests;
