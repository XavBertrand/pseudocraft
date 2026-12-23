//! What happens to the listed informations which are not names: replaced,
//! signalled or silently missed. Aggregated counts by type only. It uses only
//! the public API which predates the value dictionaries, so that the same
//! measure runs before and after them.
use super::metric::{self, Gold};
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, ReviewDecision, TxtSession,
        nominal_dictionary::{Decision, KeyId, NameDecision, inspect, lexicon, prepare_export},
    },
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, serde::Serialize)]
pub struct Type {
    pub values: usize,
    pub absent_values: usize,
    pub occurrences: usize,
    /// Same digits elsewhere: a list number, a date, a fraction, a quantity.
    pub numbers_not_counted: usize,
    pub replaced: usize,
    pub signalled: usize,
    pub silent: usize,
    pub silent_values: usize,
    /// Occurrences still readable in the output.
    pub remaining: usize,
    pub inconsistent_values: usize,
    /// Why a missed or signalled occurrence was not replaced, without it.
    pub causes: BTreeMap<String, usize>,
}

#[derive(Debug, serde::Serialize)]
pub struct Report {
    pub arm: &'static str,
    pub by_type: BTreeMap<String, Type>,
    pub rows_not_to_replace: usize,
    pub name_questions: usize,
    pub other_questions: usize,
    pub other_questions_distinct: usize,
    pub other_questions_by_category: BTreeMap<String, usize>,
    pub possible_misses_listed: usize,
    pub dates_changed_outside_list: usize,
    pub listed_dates_written_otherwise: usize,
    pub ordinary_words_masked_outside_list: usize,
    pub replacements_outside_list_and_names_by_category: BTreeMap<String, usize>,
    pub outside_shapes: BTreeMap<String, usize>,
    pub question_shapes: BTreeMap<String, usize>,
    pub restore_exact: bool,
    pub export_error: Option<String>,
}

#[derive(serde::Serialize)]
pub struct LocalDetail {
    pub not_replaced: Vec<(String, String, String)>,
    pub questions: Vec<(String, String)>,
    pub other_replacements: Vec<(String, String)>,
}

/// Type words and particles stay in clear beside a replaced proper name.
const KEPT_WORDS: &[&str] = &[
    "de",
    "des",
    "du",
    "d",
    "la",
    "le",
    "les",
    "l",
    "a",
    "au",
    "aux",
    "et",
    "en",
    "sur",
    "sous",
    "ecole",
    "college",
    "lycee",
    "universite",
    "creche",
    "clinique",
    "hopital",
    "ehpad",
    "cabinet",
    "etude",
    "selarl",
    "scp",
    "selas",
    "sarl",
    "sas",
    "sa",
    "sci",
    "eurl",
    "societe",
    "entreprise",
    "association",
    "club",
    "assurance",
    "mutuelle",
    "banque",
    "agence",
    "syndic",
    "cmp",
    "cmpp",
    "chu",
    "ch",
    "foyer",
    "centre",
    "mediation",
    "regiment",
    "rue",
    "avenue",
    "boulevard",
    "place",
    "quai",
    "chemin",
    "route",
    "impasse",
    "allee",
    "cours",
];

fn folded(c: char) -> char {
    metric::fold(&c.to_string()).chars().next().unwrap_or(c)
}

/// The words of `text` with their byte ranges, folded.
fn tokens(text: &str) -> Vec<(ByteSpan, String)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if c.is_alphanumeric() {
            start.get_or_insert(at);
        } else if let Some(from) = start.take() {
            let word: String = text[from..at].chars().map(folded).collect();
            out.push((
                ByteSpan {
                    start: from,
                    end: at,
                },
                word,
            ));
        }
    }
    out
}

fn find(haystack: &[(ByteSpan, String)], needle: &[String]) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    haystack
        .windows(needle.len())
        .enumerate()
        .filter(|(_, w)| w.iter().map(|t| &t.1).eq(needle.iter()))
        .map(|(i, w)| (i, i + w.len()))
        .collect()
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

/// Whether digits written here are the listed number. A short code is only
/// one between parentheses; elsewhere it is a list number, a count or part of
/// a date.
fn counted(text: &str, words: &[(ByteSpan, String)], at: usize, needle: &str) -> bool {
    let span = words[at].0;
    if needle.len() <= 3 {
        return text[..span.start].trim_end().ends_with('(')
            && text[span.end..].trim_start().starts_with(')');
    }
    let tags = shape(text, span, &[], words);
    !tags.contains("inside_a_compound") && !tags.contains("before_month_or_unit")
}

struct Row {
    kind: String,
    value: String,
}

/// Three tab separated columns with a header. The action column is the one
/// holding "replace", the value column the most varied of the others.
fn rows(list: &str) -> Result<(Vec<Row>, usize), String> {
    let mut lines = list.trim_start_matches('\u{feff}').lines();
    lines.next();
    let table: Vec<Vec<&str>> = lines
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split('\t').map(str::trim).collect())
        .collect();
    let columns = table.first().map_or(0, Vec::len);
    if columns < 3 || table.iter().any(|r| r.len() != columns) {
        return Err("the list is not a regular table".to_owned());
    }
    let distinct: Vec<usize> = (0..columns)
        .map(|c| table.iter().map(|r| r[c]).collect::<BTreeSet<_>>().len())
        .collect();
    let action = (0..columns)
        .find(|&c| table.iter().any(|r| r[c].eq_ignore_ascii_case("replace")))
        .ok_or("no action column")?;
    let value = (0..columns)
        .filter(|&c| c != action)
        .max_by_key(|&c| distinct[c])
        .ok_or("no value column")?;
    let kind = (0..columns)
        .filter(|&c| c != action && c != value)
        .min_by_key(|&c| distinct[c])
        .ok_or("no type column")?;
    let safe = |k: &str| {
        k.len() <= 24
            && k.chars()
                .all(|c| c.is_alphabetic() || matches!(c, '_' | '-' | ' '))
    };
    if distinct[kind] > 15 || table.iter().any(|r| !safe(r[kind])) {
        return Err("the type column does not look like a type column".to_owned());
    }
    let other = table
        .iter()
        .filter(|r| !r[action].eq_ignore_ascii_case("replace"))
        .count();
    let kept = table
        .iter()
        .map(|r| Row {
            kind: r[kind].to_owned(),
            value: r[value].to_owned(),
        })
        .collect();
    Ok((kept, other))
}

/// The calendar day a writing names.
fn day(written: &str) -> Option<(u32, u32, u32)> {
    const MONTHS: [&str; 12] = [
        "janvier",
        "fevrier",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "aout",
        "septembre",
        "octobre",
        "novembre",
        "decembre",
    ];
    let parts: Vec<String> = tokens(written).into_iter().map(|t| t.1).collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let number = |v: &str| v.trim_end_matches("er").parse::<u32>().ok();
    let month = number(b).or_else(|| MONTHS.iter().position(|m| m == b).map(|i| i as u32 + 1))?;
    let (first, last) = (number(a)?, number(c)?);
    let (year, day) = if first > 31 {
        (first, last)
    } else {
        (last, first)
    };
    Some((year % 100, month, day))
}

/// Coarse context of a range: never a word of the document.
fn shape(
    source: &str,
    span: ByteSpan,
    edits: &[(ByteSpan, String)],
    words: &[(ByteSpan, String)],
) -> String {
    let written = &source[span.start..span.end];
    let gap: String = source[..span.start]
        .chars()
        .rev()
        .take_while(|c| !c.is_alphanumeric())
        .take(4)
        .map(|c| if c == '\n' || c == '\r' { '¶' } else { c })
        .collect();
    let before = source[..span.start].trim_end();
    let after = source[span.end..].trim_start();
    let mut tags = Vec::new();
    if written.chars().all(|c| c.is_ascii_digit()) {
        tags.push("digits");
    }
    if before.ends_with('(') && after.starts_with(')') {
        tags.push("parenthesised");
    }
    if before.ends_with(['/', '.', '-']) || after.starts_with(['/', '-']) {
        tags.push("inside_a_compound");
    }
    let previous = words.iter().rev().find(|w| w.0.end <= span.start);
    if let Some((at, word)) = previous {
        if edits.iter().any(|e| overlaps(e.0, *at)) {
            tags.push("after_replaced");
        } else if KEPT_WORDS.contains(&word.as_str()) {
            tags.push("after_type_or_particle");
        } else if source[at.start..at.end].starts_with(char::is_uppercase) {
            tags.push("after_capital");
        }
    }
    let next = words.iter().find(|w| w.0.start >= span.end);
    if next.is_some_and(|(_, w)| {
        [
            "janvier",
            "fevrier",
            "mars",
            "avril",
            "mai",
            "juin",
            "juillet",
            "aout",
            "septembre",
            "octobre",
            "novembre",
            "decembre",
            "heures",
            "h",
            "euros",
            "ans",
            "mois",
            "jours",
        ]
        .contains(&w.as_str())
    }) {
        tags.push("before_month_or_unit");
    }
    if !written.chars().any(char::is_lowercase) && written.chars().any(char::is_uppercase) {
        tags.push("all_capitals");
    } else if written.starts_with(char::is_uppercase) {
        tags.push("capitalized");
    }
    let parts = tokens(written);
    if !parts.is_empty() && parts.iter().all(|(_, w)| lexicon::is_common_word(w)) {
        tags.push("common_words");
    }
    let line = source[..span.start]
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let recent: String = line
        .chars()
        .rev()
        .take(48)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if ["né ", "née ", "né(e)", "naissance"]
        .iter()
        .any(|m| recent.contains(m))
    {
        tags.push("after_birth_marker");
    }
    let gap: String = gap.chars().rev().collect();
    format!("{};words={};gap={gap:?}", tags.join("+"), parts.len())
}

/// `source` range rendered by the output, replacements applied.
fn rendering(source: &str, span: ByteSpan, edits: &[(ByteSpan, String)]) -> String {
    let mut out = String::new();
    let mut at = span.start;
    for (edit, value) in edits.iter().filter(|(e, _)| overlaps(*e, span)) {
        if edit.start > at {
            out.push_str(&source[at..edit.start]);
        }
        out.push_str(value);
        at = edit.end;
    }
    if at < span.end {
        out.push_str(&source[at..span.end]);
    }
    tokens(&out)
        .into_iter()
        .map(|t| t.1)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn run(
    input: &[u8],
    archive: &[u8],
    gold: &Gold,
    list: &str,
) -> Result<(Report, LocalDetail), String> {
    let (rows, rows_not_to_replace) = rows(list)?;
    let mut session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(input, archive, &session, &[])
        .map_err(|_| "replay refused: capture does not match this source".to_owned())?;
    let plan =
        inspect(&session, input, &report).map_err(|e| format!("plan refused: {}", e.code()))?;
    let answers: Vec<Decision> = plan
        .keys
        .iter()
        .enumerate()
        .filter(|(_, key)| key.question)
        .map(|(i, _)| Decision {
            revision: plan.revision,
            name: NameDecision::IsName { key: KeyId(i) },
        })
        .collect();
    let offset = usize::from(input.starts_with(&[0xef, 0xbb, 0xbf])) * 3;
    let source = std::str::from_utf8(&input[offset..]).map_err(|_| "invalid UTF-8".to_owned())?;
    let words = tokens(source);
    let questions: Vec<_> = plan.standard.identifier_reviews().to_vec();
    let other = super::arm::careful(&plan.standard);

    let mut result = Report {
        arm: "infos",
        by_type: BTreeMap::new(),
        rows_not_to_replace,
        name_questions: answers.len(),
        other_questions: questions.len(),
        other_questions_distinct: questions
            .iter()
            .filter_map(|q| source.get(q.span().start..q.span().end))
            .map(metric::fold)
            .collect::<BTreeSet<_>>()
            .len(),
        other_questions_by_category: BTreeMap::new(),
        possible_misses_listed: plan.candidates.len(),
        dates_changed_outside_list: 0,
        listed_dates_written_otherwise: 0,
        ordinary_words_masked_outside_list: 0,
        replacements_outside_list_and_names_by_category: BTreeMap::new(),
        outside_shapes: BTreeMap::new(),
        question_shapes: BTreeMap::new(),
        restore_exact: false,
        export_error: None,
    };
    for q in &questions {
        *result
            .other_questions_by_category
            .entry(format!("{:?}", q.category()))
            .or_default() += 1;
    }
    let mut detail = LocalDetail {
        not_replaced: Vec::new(),
        questions: questions
            .iter()
            .filter_map(|q| {
                let value = source.get(q.span().start..q.span().end)?;
                Some((format!("{:?}", q.category()), value.to_owned()))
            })
            .collect(),
        other_replacements: Vec::new(),
    };

    let mut edits = Vec::<(ByteSpan, String)>::new();
    let mut categories = Vec::new();
    let mut output = String::new();
    let answers_other: Vec<ReviewDecision> = other;
    match prepare_export(&session, input, &report, &answers, &answers_other)
        .and_then(|ready| session.rewrite(input, ready))
    {
        Err(error) => result.export_error = Some(error.code().to_owned()),
        Ok(exported) => {
            let bytes = &exported.bytes[offset..];
            output = String::from_utf8(bytes.to_vec()).map_err(|_| "invalid output".to_owned())?;
            result.restore_exact = session.restore(&output).plain_text == source;
            for r in exported.replacement_spans() {
                edits.push((r.source, output[r.output.start..r.output.end].to_owned()));
            }
            categories = exported
                .detections
                .entities
                .iter()
                .map(|d| (d.span(), format!("{:?}", d.category())))
                .collect();
        }
    }
    let candidates: Vec<ByteSpan> = plan.candidates.iter().map(|c| c.span).collect();
    let mut listed_spans = Vec::new();
    let emitted = tokens(&output);
    let spans: Vec<_> = edits.iter().map(|e| e.0).collect();

    for q in &questions {
        *result
            .question_shapes
            .entry(format!(
                "{:?}[{}]",
                q.category(),
                shape(source, q.span(), &edits, &words)
            ))
            .or_default() += 1;
    }

    for row in &rows {
        let kind = result.by_type.entry(row.kind.clone()).or_default();
        kind.values += 1;
        let needle: Vec<String> = tokens(&row.value).into_iter().map(|t| t.1).collect();
        let mut found = find(&words, &needle);
        if needle.len() == 1 && needle[0].chars().all(|c| c.is_ascii_digit()) {
            let before = found.len();
            found.retain(|&(first, _)| counted(source, &words, first, &needle[0]));
            kind.numbers_not_counted += before - found.len();
        }
        if found.is_empty() {
            kind.absent_values += 1;
            continue;
        }
        let mut renderings = BTreeSet::new();
        let mut rendered_by = Vec::new();
        let mut silent_value = false;
        for (first, last) in found {
            kind.occurrences += 1;
            let inside = &words[first..last];
            let span = ByteSpan {
                start: inside[0].0.start,
                end: inside[inside.len() - 1].0.end,
            };
            listed_spans.push(span);
            let needed: Vec<_> = inside
                .iter()
                .filter(|(_, w)| !KEPT_WORDS.contains(&w.as_str()) || inside.len() == 1)
                .collect();
            let covered = |at: ByteSpan| {
                spans
                    .iter()
                    .any(|&e| e.start <= at.start && at.end <= e.end)
            };
            let done = needed.iter().filter(|(at, _)| covered(*at)).count();
            if done == needed.len() && !needed.is_empty() {
                kind.replaced += 1;
                renderings.insert(rendering(source, span, &edits));
                let by: Vec<_> = categories
                    .iter()
                    .filter(|(at, _)| overlaps(*at, span))
                    .map(|(at, c)| {
                        let size = if at.start == span.start && at.end == span.end {
                            "same".to_owned()
                        } else {
                            let gap = |from: usize, to: usize| {
                                source.get(from..to).map_or(String::new(), |g| {
                                    g.chars()
                                        .map(|c| {
                                            if c.is_ascii_digit() {
                                                '9'
                                            } else if c.is_alphabetic() {
                                                'a'
                                            } else {
                                                c
                                            }
                                        })
                                        .take(6)
                                        .collect()
                                })
                            };
                            format!(
                                "{:?}/{:?}",
                                gap(at.start.min(span.start), span.start),
                                gap(span.end, at.end.max(span.end))
                            )
                        };
                        format!("{c} {size}")
                    })
                    .collect();
                rendered_by.push(format!(
                    "by_{}[{}]",
                    by.join("+"),
                    shape(source, span, &[], &words)
                ));
                continue;
            }
            let signalled = questions.iter().any(|q| overlaps(q.span(), span))
                || candidates.iter().any(|&c| overlaps(c, span));
            let written = &source[span.start..span.end];
            let cause = if done > 0 {
                "partly_replaced"
            } else if !written.chars().any(char::is_uppercase)
                && !written.chars().any(char::is_numeric)
            {
                "no_capital_and_no_digit"
            } else if needed.iter().all(|(_, w)| lexicon::is_common_word(w)) {
                "common_words_only"
            } else if needed
                .iter()
                .any(|(_, w)| lexicon::female_share(w).is_some())
            {
                "holds_a_listed_given_name"
            } else if written.chars().any(char::is_numeric) {
                "holds_digits"
            } else {
                "no_announcing_word"
            };
            *kind
                .causes
                .entry(format!(
                    "{}_{cause}[{}]",
                    if signalled { "signalled" } else { "silent" },
                    shape(source, span, &edits, &words)
                ))
                .or_default() += 1;
            detail
                .not_replaced
                .push((row.kind.clone(), cause.to_owned(), written.to_owned()));
            if signalled {
                kind.signalled += 1;
            } else {
                kind.silent += 1;
                silent_value = true;
            }
        }
        kind.silent_values += usize::from(silent_value);
        // A suffixed writing extends the shortest rendering, it does not
        // contradict it.
        let shortest = renderings
            .iter()
            .min_by_key(|r| r.len())
            .cloned()
            .unwrap_or_default();
        let inconsistent = renderings.iter().any(|r| !r.contains(&shortest));
        kind.inconsistent_values += usize::from(inconsistent);
        if inconsistent {
            let lengths: BTreeSet<usize> = renderings.iter().map(String::len).collect();
            let tag = if lengths.len() > 1 {
                "different_lengths"
            } else {
                "same_length"
            };
            *kind
                .causes
                .entry(format!("inconsistent[{tag}]"))
                .or_default() += 1;
            for by in rendered_by {
                *kind.causes.entry(by).or_default() += 1;
            }
        }
        // Read the output itself, outside what the export emitted.
        let digits = needle.len() == 1 && needle[0].chars().all(|c| c.is_ascii_digit());
        kind.remaining += find(&emitted, &needle)
            .into_iter()
            .filter(|&(first, _)| !digits || counted(&output, &emitted, first, &needle[0]))
            .count();
    }

    let names: BTreeSet<String> = gold.component_keys().collect();
    for (span, value) in &edits {
        if listed_spans.iter().any(|&l| overlaps(l, *span)) {
            continue;
        }
        let written = &source[span.start..span.end];
        let parts = tokens(written);
        if parts.iter().any(|(_, w)| names.contains(w.as_str())) {
            continue;
        }
        let category = categories
            .iter()
            .find(|(s, _)| s == span)
            .map_or_else(|| "unknown".to_owned(), |c| c.1.clone());
        *result
            .outside_shapes
            .entry(format!("{category}[{}]", shape(source, *span, &[], &words)))
            .or_default() += 1;
        // Another writing of a listed date is that date.
        if category == "Date"
            && day(written).is_some_and(|d| rows.iter().any(|r| day(&r.value) == Some(d)))
        {
            result.listed_dates_written_otherwise += 1;
            continue;
        }
        if category == "Date" {
            result.dates_changed_outside_list += 1;
        }
        if !written
            .chars()
            .any(|c| c.is_numeric() || c.is_uppercase() || c == '@')
            && parts
                .iter()
                .all(|(_, w)| lexicon::is_common_word(w) || lexicon::is_function_word(w))
        {
            result.ordinary_words_masked_outside_list += 1;
        }
        *result
            .replacements_outside_list_and_names_by_category
            .entry(category.clone())
            .or_default() += 1;
        detail
            .other_replacements
            .push((category, format!("{written} -> {value}")));
    }
    Ok((result, detail))
}
