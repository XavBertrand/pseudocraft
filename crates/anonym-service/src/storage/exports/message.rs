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
use anonym_core::txt::{Category, ReviewDecision, TxtSession};
use std::collections::{BTreeMap, BTreeSet};

mod cues;
mod inside;
mod values;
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
    /// `file`: a file name which holds what the case hides.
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
    /// File names, web addresses and mails of `text` which hold a value.
    held: Vec<inside::Held>,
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
        // A question of the review is not a replacement.
        let replaced = replaced(&review.map, &review.standard);
        let inside = |spans: &[ByteSpan], span: ByteSpan| {
            spans
                .iter()
                .any(|s| s.start <= span.start && span.end <= s.end)
        };
        // A value inside a file name or an address: hidden as one block when
        // the user says so, or when the engine was to replace it and did not.
        // Asked and not yet answered, the message cannot be copied.
        let asked: Vec<_> = review
            .standard
            .identifier_reviews()
            .iter()
            .map(|item| item.span())
            .collect();
        let due: Vec<ByteSpan> = message
            .held
            .iter()
            .filter(|held| held.answer.unwrap_or(!held.file))
            .map(|held| held.span)
            .filter(|&span| !inside(&replaced, span) && !inside(&asked, span))
            .collect();
        // The extension of a file name may stay readable once its name is
        // hidden: nothing else of a passage to hide.
        let named = |span: ByteSpan| named_part(&message.text, span);
        let mut wanted: Vec<(ByteSpan, Category)> = message
            .must
            .iter()
            .copied()
            .filter(|&(span, category)| {
                let hidden = category == Category::SensitiveData && inside(&replaced, named(span));
                !hidden && !inside(&replaced, span)
            })
            .chain(due.iter().map(|&span| (span, Category::SensitiveData)))
            .collect();
        // Whole passages last: a value hidden afterwards would take its own
        // writing back out of the block.
        wanted.sort_by_key(|&(_, category)| category == Category::SensitiveData);
        let mut actions = Vec::new();
        for &(span, category) in &wanted {
            self.hide(draft, &mut actions, span, category)?;
        }
        // A file name hidden as a block and the same value written alone may
        // undo each other: the value alone is then hidden with every writing
        // of it, the block's included.
        if !actions.is_empty() {
            let review = self.names_review(draft, &actions)?;
            let done = self::replaced(&review.map, &review.standard);
            for &(span, category) in &wanted {
                if matches!(category, Category::Person | Category::SensitiveData)
                    || inside(&done, span)
                {
                    continue;
                }
                let ByteSpan { start, end } = span;
                let mut every = actions.clone();
                every.retain(|action| {
                    !matches!(action, NameAction::Recategorize { start: a, end: b, .. }
                        if (*a, *b) == (start, end))
                });
                every.push(NameAction::HidePassage { start, end });
                if self.names_review(draft, &every).is_ok() {
                    actions = every;
                }
            }
        }
        self.confirm_known(draft, message, &mut actions)?;
        if !actions.is_empty() {
            let after = self.names_review(draft, &actions)?;
            let replaced = self::replaced(&after.map, &after.standard);
            // Never silently: a known value which stays readable blocks.
            let mut known = message
                .must
                .iter()
                .copied()
                .chain(due.iter().map(|&span| (span, Category::SensitiveData)));
            if known.any(|(span, category)| {
                !(inside(&replaced, span)
                    || category == Category::SensitiveData && inside(&replaced, named(span)))
            }) {
                return Err(TxtError::UnmaskedSensitive.into());
            }
        }
        self.leave_declined(draft, message, &mut actions)?;
        self.never_stuck(draft, message, &mut actions)?;
        Ok(actions)
    }

    /// The choice of the review which replaces `span` as what it is.
    fn hide(
        &self,
        draft: &TxtDraft,
        actions: &mut Vec<NameAction>,
        span: ByteSpan,
        category: Category,
    ) -> Result<(), ExportError> {
        let ByteSpan { start, end } = span;
        actions.push(match category {
            Category::SensitiveData => return self.hide_passage(draft, actions, span),
            Category::Person | Category::Location | Category::Organization | Category::Address => {
                NameAction::HideAs {
                    start,
                    end,
                    category: category_kind(category),
                }
            }
            other => NameAction::Recategorize {
                start,
                end,
                category: category_kind(other),
            },
        });
        Ok(())
    }

    /// Hide `span` as one block. The exact passage first: hiding every
    /// writing of its words would keep a name among them from being hidden
    /// where it stands alone. Where that does not cover it, the whole words.
    fn hide_passage(
        &self,
        draft: &TxtDraft,
        actions: &mut Vec<NameAction>,
        span: ByteSpan,
    ) -> Result<(), ExportError> {
        let part = named_part(draft.text(), span);
        let hidden = |actions: &[NameAction]| -> Result<bool, ExportError> {
            let review = self.names_review(draft, actions)?;
            Ok(replaced(&review.map, &review.standard)
                .iter()
                .any(|s| s.start <= part.start && part.end <= s.end))
        };
        // What is already hidden cannot be hidden again.
        if !actions.is_empty() && hidden(actions)? {
            return Ok(());
        }
        let ByteSpan { start, end } = span;
        actions.push(NameAction::Recategorize {
            start,
            end,
            category: WordKind::Other,
        });
        if !matches!(hidden(actions), Ok(true)) {
            actions.pop();
            actions.push(NameAction::HidePassage { start, end });
        }
        Ok(())
    }

    /// A name the case knows takes its replacement without a question, also
    /// where the review would ask it: "CLAIRE'S".
    fn confirm_known(
        &self,
        draft: &TxtDraft,
        message: &Message,
        actions: &mut Vec<NameAction>,
    ) -> Result<(), ExportError> {
        let known: Vec<ByteSpan> = message
            .must
            .iter()
            .filter(|(_, category)| *category == Category::Person)
            .map(|&(span, _)| span)
            .collect();
        if known.is_empty() {
            return Ok(());
        }
        let review = self.names_review(draft, actions)?;
        for name in review.map.names.iter().filter(|name| name.status == "ask") {
            let is_known = name.occurrences.iter().any(|found| {
                known
                    .iter()
                    .any(|k| found.start <= k.start && k.end <= found.end)
            });
            if is_known {
                actions.push(NameAction::IsName {
                    key: name.key.clone(),
                });
                // Refused, it stays a question.
                if self.names_review(draft, actions).is_err() {
                    actions.pop();
                }
            }
        }
        Ok(())
    }

    /// "No" to a file name leaves it: what the engine would replace in it by
    /// itself, and nowhere else, is taken back.
    fn leave_declined(
        &self,
        draft: &TxtDraft,
        message: &Message,
        actions: &mut Vec<NameAction>,
    ) -> Result<(), ExportError> {
        let declined: Vec<ByteSpan> = message
            .held
            .iter()
            .filter(|held| held.answer == Some(false))
            .map(|held| held.span)
            .collect();
        if declined.is_empty() {
            return Ok(());
        }
        let only_there = |spans: &[ByteSpan]| {
            !spans.is_empty()
                && spans.iter().all(|span| {
                    declined
                        .iter()
                        .any(|d| d.start <= span.start && span.end <= d.end)
                })
        };
        let review = self.names_review(draft, actions)?;
        let names = review
            .map
            .names
            .iter()
            .filter(|name| only_there(&name.occurrences))
            .map(|name| NameAction::NotAName {
                key: name.key.clone(),
            });
        let values = review
            .map
            .replaced
            .iter()
            .filter(|value| only_there(&value.occurrences))
            .map(|value| {
                let ByteSpan { start, end } = value.occurrences[0];
                if value.can_keep {
                    NameAction::KeepValue { start, end }
                } else {
                    NameAction::LeaveSensitive { start, end }
                }
            });
        for action in names.chain(values).collect::<Vec<_>>() {
            actions.push(action);
            // What the review cannot take back stays replaced.
            if self.names_review(draft, actions).is_err() {
                actions.pop();
            }
        }
        Ok(())
    }

    /// A "no" the engine cannot keep would make the copy impossible: the same
    /// date, say, is replaced elsewhere and may not stay readable here. The
    /// file name is then hidden as a block, which is always safe.
    fn never_stuck(
        &self,
        draft: &TxtDraft,
        message: &Message,
        actions: &mut Vec<NameAction>,
    ) -> Result<(), ExportError> {
        for held in message.held.iter().filter(|h| h.answer == Some(false)) {
            match self.dry_run(draft, actions) {
                Err(ExportError::Txt(TxtError::ValueResidual)) => {
                    self.hide_passage(draft, actions, held.span)?;
                }
                _ => break,
            }
        }
        Ok(())
    }

    /// The rewrite of `actions` with the protective answers, shown to nobody.
    fn dry_run(&self, draft: &TxtDraft, actions: &[NameAction]) -> Result<(), ExportError> {
        // The open questions about names, answered "it is a name".
        let open = self.names_review(draft, actions)?.map.names;
        let actions: Vec<NameAction> =
            actions
                .iter()
                .cloned()
                .chain(open.iter().filter(|name| name.status == "ask").map(|name| {
                    NameAction::IsName {
                        key: name.key.clone(),
                    }
                }))
                .collect();
        let actions = actions.as_slice();
        let review = self.names_review(draft, actions)?;
        let answers: Vec<_> = review
            .standard
            .identifier_reviews()
            .iter()
            .map(|item| match item.category() {
                Category::Person | Category::Organization => ReviewDecision::Mask,
                _ => ReviewDecision::Substitute,
            })
            .collect();
        let mut trial = draft.clone();
        *trial.report_mut() = self.prepare_names_actions(draft, actions, &answers)?;
        let dictionary =
            self.inspected_txt_dictionary(&draft.case_id, &draft.revision_id, &trial)?;
        trial.rewrite_txt_at(dictionary, &mut None)?;
        Ok(())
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
        let mut dictionary = dictionary;
        dictionary.return_lent_forms()?;
        self.commit_dictionary(case_id, expected, &dictionary)?;
        Ok(())
    }
}

/// `span` without the extension of a file name. A mail or an address keeps
/// its whole writing.
fn named_part(text: &str, span: ByteSpan) -> ByteSpan {
    let written = text.get(span.start..span.end).unwrap_or_default();
    let stem = written
        .rsplit_once('.')
        .filter(|(stem, extension)| !stem.is_empty() && inside::extension(extension))
        .filter(|_| !inside::address(written));
    ByteSpan {
        start: span.start,
        end: stem.map_or(span.end, |(stem, _)| span.start + stem.len()),
    }
}

/// Everything the review replaces, or asks about as a name.
fn replaced(map: &NameMap, standard: &DetectionReport) -> Vec<ByteSpan> {
    map.names
        .iter()
        .flat_map(|name| name.occurrences.iter().copied())
        .chain(
            map.replaced
                .iter()
                .flat_map(|value| value.occurrences.iter().copied()),
        )
        .chain(standard.entities.iter().map(|item| item.span()))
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
