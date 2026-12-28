//! A hidden name, town or company is not left readable inside another word:
//! "Zarvil2026", "Zarvil_26", "ZarvilTemesta" or "czarvil".
use super::{
    super::{
        ByteSpan, Category, surface::name_hyphen, surface::restoration_boundary, surface::word,
    },
    admission::Status,
    correction::mask,
    decisions::Recategory,
    lexicon,
    report::{Computed, review_row},
    standard_policy::ValueKind,
    tokens,
};
use std::{collections::BTreeSet, sync::LazyLock};

static ORDINARY: LazyLock<BTreeSet<String>> = LazyLock::new(lexicon::folded_words);

/// What a word must not show, folded, without accents.
#[derive(Default)]
struct Hidden {
    /// Replaced already: a word which contains it is replaced too.
    replaced: BTreeSet<String>,
    /// Only asked about: the user says of both whether they stay.
    asked: BTreeSet<String>,
}

fn fold(written: &str) -> String {
    tokens::accent_key(&tokens::key(written))
}

/// The words of a value which tell it apart: not "de" nor "Conseil".
fn telling(value: &str) -> Vec<String> {
    let words: Vec<&str> = value
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let alone = words.len() == 1;
    words
        .into_iter()
        .filter(|w| {
            let key = tokens::key(w);
            !lexicon::is_function_word(&key)
                && !lexicon::is_civil_title(&key)
                && (alone || !lexicon::is_common_word(&key) && !lexicon::is_legal_stopword(&key))
        })
        .map(fold)
        .collect()
}

fn hidden(text: &str, computed: &Computed) -> Hidden {
    let mut found = Hidden::default();
    for (key, status) in &computed.statuses {
        if *status != Status::Ask && !computed.relabeled.contains(key) {
            found.replaced.insert(fold(key));
        }
    }
    let written = |span: ByteSpan| telling(&text[span.start..span.end]);
    let place_or_company = |kind| matches!(kind, ValueKind::Place | ValueKind::Organization);
    for slot in &computed.policy.slots {
        if place_or_company(slot.kind) {
            found.replaced.extend(written(slot.span));
        }
    }
    let named = |category| {
        matches!(
            category,
            Category::Person | Category::Location | Category::Organization
        )
    };
    let standard = &computed.standard;
    for row in standard.entities.iter().filter(|d| named(d.category)) {
        found.replaced.extend(written(row.span));
    }
    for &(span, category) in &computed.chosen {
        if matches!(
            category,
            Recategory::Person | Recategory::Place | Recategory::Organization
        ) {
            found.replaced.extend(written(span));
        }
    }
    for row in standard
        .identifier_reviews
        .iter()
        .filter(|d| named(d.category))
    {
        found.asked.extend(written(row.span));
    }
    found.replaced.retain(|w| w.chars().count() > 1);
    found.asked.retain(|w| w.chars().count() > 1);
    found
}

/// The words of a text, digits and underscores included.
fn glued_words(text: &str) -> Vec<ByteSpan> {
    let mut found = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if word(c) {
            start.get_or_insert(at);
        } else if let Some(start) = start.take() {
            found.push(ByteSpan { start, end: at });
        }
    }
    found
}

/// The pieces of a word, cut at underscores, between letters and digits, and
/// where a capital starts again.
fn pieces(text: &str, whole: ByteSpan) -> Vec<ByteSpan> {
    let mut found = Vec::new();
    let mut start = None;
    let mut previous: Option<char> = None;
    let mut chars = text[whole.start..whole.end].char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let at = whole.start + at;
        if c == '_' {
            if let Some(start) = start.take() {
                found.push(ByteSpan { start, end: at });
            }
            previous = None;
            continue;
        }
        // An accent written apart belongs to its letter.
        if !c.is_alphanumeric() {
            continue;
        }
        let next_is_lower = chars.peek().is_some_and(|&(_, n)| n.is_lowercase());
        let cut = previous.is_some_and(|p| {
            p.is_numeric() != c.is_numeric()
                || c.is_uppercase() && (p.is_lowercase() || p.is_uppercase() && next_is_lower)
        });
        if cut && let Some(from) = start.take() {
            found.push(ByteSpan {
                start: from,
                end: at,
            });
        }
        start.get_or_insert(at);
        previous = Some(c);
    }
    if let Some(start) = start {
        found.push(ByteSpan {
            start,
            end: whole.end,
        });
    }
    found
}

struct Match {
    span: ByteSpan,
    asked: bool,
}

/// What of a hidden word shows inside `whole`.
fn matches(
    text: &str,
    whole: ByteSpan,
    hidden: &Hidden,
    ordinary: &BTreeSet<String>,
) -> Vec<Match> {
    let pieces = pieces(text, whole);
    let mut found = Vec::new();
    for from in 0..pieces.len() {
        for to in from..pieces.len() {
            let span = ByteSpan {
                start: pieces[from].start,
                end: pieces[to].end,
            };
            let written = fold(&text[span.start..span.end]);
            let letters = written.chars().count();
            // A word on its own is read by the other rules.
            if span != whole {
                if hidden.replaced.contains(&written) {
                    found.push(Match {
                        span,
                        asked: letters < 4,
                    });
                } else if hidden.asked.contains(&written) {
                    found.push(Match { span, asked: true });
                }
            }
            // One letter glued before a name.
            let mut after = written.chars();
            let glued = after.next().is_some_and(char::is_alphabetic);
            let rest = after.as_str();
            if from == to
                && glued
                && rest.chars().count() >= 5
                && (hidden.replaced.contains(rest) || hidden.asked.contains(rest))
                && !ordinary.contains(&written)
                && !hidden.replaced.contains(&written)
            {
                found.push(Match { span, asked: true });
            }
        }
    }
    found
}

/// A pseudonym may not be glued to a hyphen either.
fn restorable(text: &str, mut span: ByteSpan) -> ByteSpan {
    let joined = |c: char| word(c) || name_hyphen(c);
    while !restoration_boundary(text, span.start, span.end) {
        let wider = ByteSpan {
            start: text[..span.start].trim_end_matches(joined).len(),
            end: text.len() - text[span.end..].trim_start_matches(joined).len(),
        };
        if wider == span {
            break;
        }
        span = wider;
    }
    span
}

/// Hides, or asks about, every word which shows what is hidden elsewhere.
pub(super) fn hide_glued(text: &str, computed: &mut Computed) {
    let hidden = hidden(text, computed);
    if hidden.replaced.is_empty() && hidden.asked.is_empty() {
        return;
    }
    let within =
        |outer: ByteSpan, inner: ByteSpan| outer.start <= inner.start && inner.end <= outer.end;
    let overlap = |a: ByteSpan, b: ByteSpan| a.start < b.end && b.start < a.end;
    for whole in glued_words(text) {
        let found = matches(text, whole, &hidden, &ORDINARY);
        if found.is_empty() {
            continue;
        }
        // A question replaces nothing yet: the user may answer to keep.
        let replaced: Vec<ByteSpan> = computed
            .occurrences
            .iter()
            .flat_map(|o| o.parts.iter().map(|p| p.span).chain(o.initials))
            .chain(computed.policy.slots.iter().map(|s| s.span))
            .chain(computed.policy.masked.iter().copied())
            .chain(computed.standard.entities.iter().map(|d| d.span))
            .collect();
        let open: Vec<&Match> = found
            .iter()
            // Nor what is replaced already, alone or with what surrounds it.
            .filter(|m| {
                !replaced
                    .iter()
                    .any(|&r| within(r, m.span) || within(m.span, r))
            })
            .collect();
        if open.is_empty() {
            continue;
        }
        let span = restorable(text, whole);
        // What the user left in clear stays so.
        if computed
            .confirmed
            .iter()
            .copied()
            .chain(computed.policy.user_kept.iter().map(|k| k.0))
            .any(|shown| overlap(shown, span))
        {
            continue;
        }
        let taken = computed
            .occurrences
            .iter()
            .map(|o| o.span)
            .chain(replaced.iter().copied())
            .any(|t| overlap(t, span));
        let asked = open.iter().all(|m| m.asked);
        // A review corrected twice asks once.
        if asked
            && computed
                .standard
                .identifier_reviews
                .iter()
                .any(|d| within(d.span, span))
        {
            continue;
        }
        if asked && !taken {
            computed.policy.kept.retain(|k| !overlap(k.0, span));
            computed.candidates.retain(|c| !overlap(c.span, span));
            computed.policy.uncertified.push(span);
            let standard = &mut computed.standard;
            standard.keepable_remainders.insert(span);
            standard.identifier_reviews.push(review_row(span));
            standard.identifier_reviews.sort_by_key(|d| d.span);
        } else {
            mask(computed, span);
        }
    }
}
