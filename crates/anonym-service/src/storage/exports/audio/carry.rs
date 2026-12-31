//! The choices of a review by name, carried onto a corrected transcript. A
//! choice follows its word, never its position; a word which was hidden and no
//! longer is comes back as a question; an answer which leaves a word visible
//! never reaches a new one.

use super::super::names::{NameAction, WordKind};
use super::*;
use anonym_core::txt::nominal_dictionary::{analyze_names, lexicon};
use anonym_core::txt::{Category, ReviewDecision, spoken};
use std::collections::BTreeSet;

/// Beyond this, a changed stretch is taken as entirely rewritten.
const MAX_CELLS: usize = 4_000_000;

/// What the user had decided on a text, kept to be carried onto the next.
pub struct Choices {
    text: Zeroizing<String>,
    actions: Vec<NameAction>,
    /// The key of a name, and its word as written.
    keys: Vec<(String, String)>,
    questions: Vec<Question>,
    /// What the copy would not have left in clear.
    hidden: Vec<ByteSpan>,
}

struct Question {
    span: ByteSpan,
    category: Category,
    reason: serde_json::Value,
    answer: ReviewDecision,
}

/// The same choices on the corrected text.
pub struct Carried {
    pub actions: Vec<NameAction>,
    /// Aligned on the standard questions of the new review.
    pub answers: Vec<Option<ReviewDecision>>,
    /// Words whose choice did not follow, or which are asked again.
    pub again: Vec<String>,
}

#[derive(Clone, Copy)]
struct Word<'a> {
    span: ByteSpan,
    text: &'a str,
}

fn words(text: &str) -> Vec<Word<'_>> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            Word {
                span: ByteSpan {
                    start,
                    end: start + word.len(),
                },
                text: word,
            }
        })
        .collect()
}

/// A stretch of words written otherwise: from one text, and into the other.
type Hunk = (std::ops::Range<usize>, std::ops::Range<usize>);

/// For each old word, the new word it still is, and what was rewritten.
struct Alignment {
    same: Vec<Option<usize>>,
    back: Vec<Option<usize>>,
    hunks: Vec<Hunk>,
}

/// The longest run of items common to both, in order.
fn common<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut pairs: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    if (x.len() + 1).saturating_mul(y.len() + 1) <= MAX_CELLS {
        let width = y.len() + 1;
        let mut table = vec![0u32; (x.len() + 1) * width];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                table[i * width + j] = if x[i] == y[j] {
                    table[(i + 1) * width + j + 1] + 1
                } else {
                    table[(i + 1) * width + j].max(table[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() && j < y.len() {
            if x[i] == y[j] {
                pairs.push((head + i, head + j));
                (i, j) = (i + 1, j + 1);
            } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    pairs.extend((0..tail).map(|i| (a.len() - tail + i, b.len() - tail + i)));
    pairs
}

/// Paragraphs unchanged first, then the words of what lies between them.
fn align(old_text: &str, old: &[Word], new_text: &str, new: &[Word]) -> Alignment {
    let paragraphs = |text: &str, words: &[Word]| {
        let mut start = 0;
        let mut found = Vec::new();
        let mut at = 0;
        for paragraph in text.split("\n\n") {
            let end = start + paragraph.len();
            let first = at;
            while at < words.len() && words[at].span.start < end {
                at += 1;
            }
            found.push((paragraph.to_owned(), first..at));
            start = end + 2;
        }
        found
    };
    let (a, b) = (paragraphs(old_text, old), paragraphs(new_text, new));
    let texts = |p: &[(String, std::ops::Range<usize>)]| -> Vec<String> {
        p.iter().map(|(text, _)| text.clone()).collect()
    };
    let mut same = vec![None; old.len()];
    let (mut from_old, mut from_new) = (0, 0);
    let mut anchors = common(&texts(&a), &texts(&b));
    anchors.push((a.len(), b.len()));
    let mut hunks = Vec::new();
    for (i, j) in anchors {
        let start = |p: &[(String, std::ops::Range<usize>)], at: usize, end: usize| {
            p.get(at).map_or(end, |(_, words)| words.start)
        };
        let between = start(&a, from_old, old.len())..start(&a, i, old.len());
        let into = start(&b, from_new, new.len())..start(&b, j, new.len());
        let x: Vec<&str> = old[between.clone()].iter().map(|w| w.text).collect();
        let y: Vec<&str> = new[into.clone()].iter().map(|w| w.text).collect();
        let mut pairs = common(&x, &y);
        pairs.push((x.len(), y.len()));
        let (mut p, mut q) = (0, 0);
        for (m, n) in pairs {
            if m > p || n > q {
                hunks.push((
                    between.start + p..between.start + m,
                    into.start + q..into.start + n,
                ));
            }
            if m < x.len() && n < y.len() {
                same[between.start + m] = Some(into.start + n);
            }
            (p, q) = (m + 1, n + 1);
        }
        if let (Some((_, words)), Some((_, other))) = (a.get(i), b.get(j)) {
            for (m, n) in words.clone().zip(other.clone()) {
                same[m] = Some(n);
            }
        }
        (from_old, from_new) = (i + 1, j + 1);
    }
    let mut back = vec![None; new.len()];
    for (i, j) in same.iter().enumerate() {
        if let Some(j) = j {
            back[*j] = Some(i);
        }
    }
    Alignment { same, back, hunks }
}

/// The words inside `span`.
fn inside(words: &[Word], span: ByteSpan) -> std::ops::Range<usize> {
    let start = words.partition_point(|w| w.span.end <= span.start);
    let end = words.partition_point(|w| w.span.start < span.end);
    start..end.max(start)
}

/// One word written again, without doubt: near enough to be the same.
fn corrected(old: &str, new: &str) -> bool {
    old.to_lowercase() == new.to_lowercase()
        || !spoken::near(new, std::slice::from_ref(&old.to_owned())).is_empty()
}

struct Moves<'a> {
    old: Vec<Word<'a>>,
    new: Vec<Word<'a>>,
    alignment: Alignment,
}

impl Moves<'_> {
    /// Where the old words of `span` still stand, side by side.
    fn kept(&self, span: ByteSpan) -> Option<ByteSpan> {
        let range = inside(&self.old, span);
        let first = self.alignment.same[range.clone()].first().copied()??;
        for (n, i) in range.clone().enumerate() {
            if self.alignment.same[i] != Some(first + n) {
                return None;
            }
        }
        Some(ByteSpan {
            start: self.new[first].span.start,
            end: self.new[first + range.len() - 1].span.end,
        })
    }

    /// The first place where the same whole words are written.
    fn elsewhere(&self, span: ByteSpan) -> Option<ByteSpan> {
        let wanted: Vec<&str> = self.old[inside(&self.old, span)]
            .iter()
            .map(|w| w.text)
            .collect();
        if wanted.is_empty() {
            return None;
        }
        self.new
            .windows(wanted.len())
            .find(|run| run.iter().map(|w| w.text).eq(wanted.iter().copied()))
            .map(|run| ByteSpan {
                start: run[0].span.start,
                end: run[run.len() - 1].span.end,
            })
    }

    /// The words which surely replace the single word `word`, wherever it was
    /// written again.
    fn rewritten(&self, word: &str) -> Vec<ByteSpan> {
        let mut found = Vec::new();
        for (from, into) in &self.alignment.hunks {
            if from.clone().any(|i| self.old[i].text == word) {
                found.extend(
                    into.clone()
                        .filter(|&j| self.new[j].text != word && corrected(word, self.new[j].text))
                        .map(|j| self.new[j].span),
                );
            }
        }
        found
    }
}

impl Store {
    /// What the user decided on `draft`, before its transcript is corrected.
    pub fn names_choices(
        &self,
        draft: &TxtDraft,
        actions: &[NameAction],
        answers: &[ReviewDecision],
    ) -> Result<Choices, ExportError> {
        let review = self.names_review(draft, actions)?;
        let analysis = draft.analysis()?;
        let (decided, _) = super::super::names::decisions(analysis, draft, actions)?;
        let plan = analysis
            .under(&draft.input, &draft.report, &decided)?
            .plan()?;
        let rows = review.standard.identifier_reviews();
        if (!answers.is_empty() && answers.len() != rows.len())
            || rows.len() != review.plan.pending.len()
        {
            return Err(TxtError::InvalidSpan.into());
        }
        let mut questions = Vec::with_capacity(rows.len());
        let mut hidden: Vec<ByteSpan> = plan
            .automatic
            .iter()
            .chain(&plan.masked)
            .copied()
            .chain(plan.values.iter().map(|value| value.span))
            .collect();
        for (at, (row, pending)) in rows.iter().zip(&review.plan.pending).enumerate() {
            let answer = answers
                .get(at)
                .copied()
                .unwrap_or(ReviewDecision::Automatic);
            if !leaves(answer) {
                hidden.push(row.span());
            }
            let pending = serde_json::to_value(pending).map_err(|_| TxtError::Integrity)?;
            questions.push(Question {
                span: row.span(),
                category: row.category(),
                reason: pending["reason"].clone(),
                answer,
            });
        }
        // Names still asked: nothing says they may be read.
        hidden.extend(plan.pending.iter().copied().filter(|span| {
            !rows
                .iter()
                .zip(answers)
                .any(|(row, &answer)| row.span() == *span && leaves(answer))
        }));
        let keys = review
            .map
            .names
            .iter()
            .filter_map(|name| {
                let part = name.parts.first().or_else(|| name.occurrences.first())?;
                let word = draft.text().get(part.start..part.end)?;
                Some((name.key.clone(), word.to_owned()))
            })
            .collect();
        Ok(Choices {
            text: Zeroizing::new(draft.text().to_owned()),
            actions: actions.to_vec(),
            keys,
            questions,
            hidden,
        })
    }

    /// Carries `old` onto `draft`, the inspection of the corrected transcript,
    /// which may gain questions.
    pub fn carry_choices(
        &self,
        old: &Choices,
        draft: &mut TxtDraft,
    ) -> Result<Carried, ExportError> {
        let new_text = Zeroizing::new(draft.text().to_owned());
        let (before, after) = (words(&old.text), words(&new_text));
        let alignment = align(&old.text, &before, &new_text, &after);
        let moves = Moves {
            old: before,
            new: after,
            alignment,
        };
        let mut again: BTreeSet<String> = BTreeSet::new();
        // What replaces a choice which did not follow.
        let lost = |span: ByteSpan, again: &mut BTreeSet<String>| {
            let range = inside(&moves.old, span);
            for (from, into) in &moves.alignment.hunks {
                if range.clone().any(|i| from.contains(&i)) {
                    again.extend(
                        into.clone()
                            .map(|j| moves.new[j].text)
                            .filter(|w| !lexicon::is_function_word(&w.to_lowercase()))
                            .map(str::to_owned),
                    );
                }
            }
        };

        let base = self.names_review(draft, &[])?;
        let keys: Vec<(String, String)> = base
            .map
            .names
            .iter()
            .filter_map(|name| {
                let part = name.parts.first().or_else(|| name.occurrences.first())?;
                Some((
                    name.key.clone(),
                    new_text.get(part.start..part.end)?.to_owned(),
                ))
            })
            .collect();
        // A key still there, or that of the word which surely replaced its own.
        let key = |wanted: &str, hides: bool| -> Option<String> {
            let word = old
                .keys
                .iter()
                .find(|(key, _)| key == wanted)
                .map(|(_, w)| w);
            if moves
                .new
                .iter()
                .any(|w| Some(w.text) == word.map(String::as_str))
                || keys.iter().any(|(key, _)| key == wanted)
            {
                return Some(wanted.to_owned());
            }
            if !hides {
                return None;
            }
            let into = moves.rewritten(word?);
            keys.iter()
                .find(|(_, w)| into.iter().any(|s| new_text.get(s.start..s.end) == Some(w)))
                .map(|(key, _)| key.clone())
        };
        let mut actions: Vec<NameAction> = Vec::new();
        // Choices placed where another spelling was put right.
        let mut brought: Vec<NameAction> = Vec::new();
        for action in &old.actions {
            use NameAction as A;
            let mut made = Vec::new();
            match action {
                A::IsName { key: k } => made.extend(key(k, true).map(|key| A::IsName { key })),
                A::NotAName { key: k } => made.extend(key(k, false).map(|key| A::NotAName { key })),
                A::Detach { key: k } => made.extend(key(k, false).map(|key| A::Detach { key })),
                A::Attach { variant, base } => made.extend(
                    key(variant, true)
                        .zip(key(base, true))
                        .map(|(variant, base)| A::Attach { variant, base }),
                ),
                _ => {
                    let (span, hides) = placed(action);
                    let target = moves.kept(span).or_else(|| moves.elsewhere(span));
                    made.extend(target.map(|to| moved(action, to)));
                    let stood = made.len();
                    if hides && let [only] = &moves.old[inside(&moves.old, span)] {
                        made.extend(
                            moves
                                .rewritten(only.text)
                                .into_iter()
                                .map(|to| moved(action, to)),
                        );
                    }
                    brought.extend_from_slice(&made[stood..]);
                }
            }
            if made.is_empty() {
                match action {
                    A::IsName { key: k }
                    | A::NotAName { key: k }
                    | A::Detach { key: k }
                    | A::Attach { variant: k, .. } => {
                        let word = old.keys.iter().find(|(key, _)| key == k);
                        again.extend(word.map(|(_, word)| word.clone()));
                    }
                    _ => lost(placed(action).0, &mut again),
                }
            }
            for action in made {
                if !actions.contains(&action) {
                    actions.push(action);
                }
            }
        }
        let actions = one_per_word(actions, &brought, &new_text, &mut again);
        let mut actions = self.taken(draft, actions, &new_text, &mut again);

        self.ask_the_uncovered(old, draft, &moves, &new_text, &actions, &mut again)?;
        // What is now asked may take the place of what a choice named.
        actions = self.taken(draft, actions, &new_text, &mut again);

        let review = self.names_review(draft, &actions)?;
        let rows = review.standard.identifier_reviews();
        let mut answers: Vec<Option<ReviewDecision>> = vec![None; rows.len()];
        let mut used = vec![false; old.questions.len()];
        let fits = |question: &Question, at: usize| -> Result<bool, ExportError> {
            let pending =
                serde_json::to_value(&review.plan.pending[at]).map_err(|_| TxtError::Integrity)?;
            Ok(rows[at].category() == question.category
                && pending["reason"] == question.reason
                // A candidate is a place in a list made again.
                && !matches!(question.answer, ReviewDecision::Link { .. } | ReviewDecision::Automatic))
        };
        let written = |span: ByteSpan| new_text.get(span.start..span.end);
        // The same word at the same place, then the same word moved, then one
        // which surely replaces it, unless the answer lets it be read.
        for pass in 0..3 {
            for (n, question) in old.questions.iter().enumerate() {
                if used[n] {
                    continue;
                }
                let kept = moves.kept(question.span);
                let was = old.text.get(question.span.start..question.span.end);
                for at in 0..rows.len() {
                    let span = rows[at].span();
                    let same = match pass {
                        0 => kept == Some(span),
                        1 => kept.is_none() && written(span) == was,
                        _ => {
                            !leaves(question.answer)
                                && was.is_some_and(|was| moves.rewritten(was).contains(&span))
                        }
                    };
                    if same && answers[at].is_none() && fits(question, at)? {
                        answers[at] = Some(question.answer);
                        used[n] = true;
                        break;
                    }
                }
            }
        }
        for (question, used) in old.questions.iter().zip(used) {
            if used || matches!(question.answer, ReviewDecision::Automatic) {
                continue;
            }
            match moves.kept(question.span) {
                Some(span) => again.extend(written(span).map(str::to_owned)),
                None => lost(question.span, &mut again),
            }
        }
        Ok(Carried {
            actions,
            answers,
            again: again.into_iter().collect(),
        })
    }

    /// The actions the engine takes, one it no longer does left out alone.
    fn taken(
        &self,
        draft: &TxtDraft,
        actions: Vec<NameAction>,
        new_text: &str,
        again: &mut BTreeSet<String>,
    ) -> Vec<NameAction> {
        if self.names_review(draft, &actions).is_ok() {
            return actions;
        }
        let mut taken = Vec::new();
        for action in actions {
            taken.push(action);
            if self.names_review(draft, &taken).is_err()
                && let Some(refused) = taken.pop()
                && let Some(span) = spanned(&refused)
            {
                again.extend(new_text.get(span.start..span.end).map(str::to_owned));
            }
        }
        taken
    }

    /// Asks about every word which was hidden, or replaces one which was, and
    /// which the new review would leave in clear.
    fn ask_the_uncovered(
        &self,
        old: &Choices,
        draft: &mut TxtDraft,
        moves: &Moves,
        new_text: &str,
        actions: &[NameAction],
        again: &mut BTreeSet<String>,
    ) -> Result<(), ExportError> {
        let telling = |word: &str| !lexicon::is_function_word(&word.to_lowercase());
        let mut was_hidden = vec![false; moves.old.len()];
        for &span in &old.hidden {
            for i in inside(&moves.old, span) {
                was_hidden[i] = true;
            }
        }
        let hidden_words: BTreeSet<&str> = moves
            .old
            .iter()
            .zip(&was_hidden)
            .filter(|(word, hidden)| **hidden && telling(word.text))
            .map(|(word, _)| word.text)
            .collect();
        let mut wanted: Vec<bool> = (0..moves.new.len())
            .map(|j| match moves.alignment.back[j] {
                Some(i) => was_hidden[i],
                None => hidden_words.contains(moves.new[j].text),
            })
            .collect();
        for (from, into) in &moves.alignment.hunks {
            if from
                .clone()
                .any(|i| was_hidden[i] && telling(moves.old[i].text))
            {
                for j in into.clone() {
                    wanted[j] |= telling(moves.new[j].text);
                }
            }
        }

        let (decided, _) = super::super::names::decisions(draft.analysis()?, draft, actions)?;
        let analysis = analyze_names(&draft.input, &draft.report)?;
        let plan = analysis
            .under(&draft.input, &draft.report, &decided)?
            .plan()?;
        let covered: Vec<ByteSpan> = plan
            .automatic
            .iter()
            .chain(&plan.pending)
            .chain(&plan.masked)
            .copied()
            .chain(plan.values.iter().map(|value| value.span))
            .chain(
                draft
                    .report
                    .identifier_reviews()
                    .iter()
                    .map(|row| row.span()),
            )
            .collect();
        // The positions of a plan are those of the text without its mark.
        let mut asked: Vec<ByteSpan> = Vec::new();
        for (j, word) in moves.new.iter().enumerate() {
            let span = word.span;
            if !wanted[j]
                || !telling(word.text)
                || covered
                    .iter()
                    .any(|c| c.start <= span.start && span.end <= c.end)
            {
                continue;
            }
            again.insert(word.text.to_owned());
            match asked.last_mut() {
                Some(last) if new_text.get(last.end..span.start) == Some(" ") => {
                    last.end = span.end
                }
                _ => asked.push(span),
            }
        }
        if asked.is_empty() {
            return Ok(());
        }
        // Asked as a voice name is: "person" then gives a name, not a mask.
        let voiced: Vec<ByteSpan> = asked
            .iter()
            .copied()
            .filter(|span| new_text[span.start..span.end].starts_with(char::is_uppercase))
            .collect();
        draft
            .report
            .ask_instead(&draft.input, &asked, Category::SensitiveData, &voiced)?;
        draft.analysis = Default::default();
        Ok(())
    }
}

/// One word is one thing. Where a correction brings together choices which said
/// otherwise, the one made on the word as it was already written stands, and the
/// word is to be looked at again.
fn one_per_word(
    actions: Vec<NameAction>,
    brought: &[NameAction],
    new_text: &str,
    again: &mut BTreeSet<String>,
) -> Vec<NameAction> {
    // What an action says the word is, and the word.
    let said = |action: &NameAction| {
        use NameAction as A;
        let category = match *action {
            A::HideAs { category, .. } | A::Recategorize { category, .. } => Some(category),
            A::HidePassage { .. } => None,
            A::DeclarePlace { .. } => Some(WordKind::Place),
            A::DeclareOrganization { .. } => Some(WordKind::Organization),
            _ => return None,
        };
        let span = spanned(action)?;
        Some((category, new_text.get(span.start..span.end)?.to_lowercase()))
    };
    let mut kept: Vec<NameAction> = actions;
    let mut dropped = Vec::new();
    for (at, action) in kept.iter().enumerate() {
        let Some((category, word)) = said(action) else {
            continue;
        };
        let outdone = kept.iter().enumerate().any(|(other_at, other)| {
            let Some((other_category, other_word)) = said(other) else {
                return false;
            };
            // The one which stood, then the earlier one.
            let (mine, theirs) = (brought.contains(action), brought.contains(other));
            other_word == word
                && other_category != category
                && (mine || theirs)
                && (theirs, other_at) < (mine, at)
        });
        if outdone {
            dropped.push(at);
            if let Some(span) = spanned(action) {
                again.extend(new_text.get(span.start..span.end).map(str::to_owned));
            }
        }
    }
    for at in dropped.into_iter().rev() {
        kept.remove(at);
    }
    kept
}

/// Whether an answer lets the words be read.
fn leaves(answer: ReviewDecision) -> bool {
    matches!(
        answer,
        ReviewDecision::Keep | ReviewDecision::ExcludeFalsePositive
    )
}

fn spanned(action: &NameAction) -> Option<ByteSpan> {
    use NameAction as A;
    match *action {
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
    }
}

/// The range of an action which has one, and whether it hides it.
fn placed(action: &NameAction) -> (ByteSpan, bool) {
    let hides = !matches!(
        action,
        NameAction::KeepValue { .. } | NameAction::LeaveSensitive { .. }
    );
    (
        spanned(action).unwrap_or(ByteSpan { start: 0, end: 0 }),
        hides,
    )
}

/// `action` at its new place. Every gesture is named: one which keeps its old
/// position would act on another word.
fn moved(action: &NameAction, to: ByteSpan) -> NameAction {
    use NameAction as A;
    let mut moved = action.clone();
    match &mut moved {
        A::AddName { start, end }
        | A::KeepValue { start, end }
        | A::ReplaceKept { start, end }
        | A::DeclarePlace { start, end }
        | A::DeclareOrganization { start, end }
        | A::HidePassage { start, end }
        | A::LeaveSensitive { start, end }
        | A::Recategorize { start, end, .. }
        | A::HideAs { start, end, .. } => (*start, *end) = (to.start, to.end),
        A::IsName { .. } | A::NotAName { .. } | A::Attach { .. } | A::Detach { .. } => {}
    }
    moved
}
