//! Reference metric of the "name dictionary" bench. Not part of the runtime.
//!
//! It is deliberately independent from the engine under test: its own word
//! splitting, case folding and particle list. Public results are counters only.
use anonym_core::txt::ByteSpan;
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization_alignments::{UnicodeNormalization, char::is_combining_mark};

const PARTICLES: &[&str] = &[
    "de", "du", "des", "d", "le", "la", "les", "van", "von", "der", "den", "di", "da", "del",
    "della", "dos", "das", "ben", "ibn", "mac", "mc", "saint", "sainte",
];
/// The engine's own list, read here so that the metric follows its updates.
const CIVIL_TITLES: &str = include_str!("../../data/names/civil_titles.txt");

/// Listed bare or as a dotted abbreviation.
fn title_word(folded: &str) -> bool {
    CIVIL_TITLES
        .lines()
        .any(|t| t.strip_suffix('.').unwrap_or(t) == folded && t != "m.")
}

pub fn fold(value: &str) -> String {
    let composed: String = value.nfc().map(|(c, _)| c).collect();
    composed.to_lowercase()
}

#[derive(Clone, Copy)]
struct Word<'a> {
    span: ByteSpan,
    text: &'a str,
}

fn words(source: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, c) in source.char_indices() {
        if c.is_alphanumeric() || is_combining_mark(c) {
            start.get_or_insert(at);
        } else if let Some(from) = start.take() {
            out.push(Word {
                span: ByteSpan {
                    start: from,
                    end: at,
                },
                text: &source[from..at],
            });
        }
    }
    if let Some(from) = start {
        out.push(Word {
            span: ByteSpan {
                start: from,
                end: source.len(),
            },
            text: &source[from..],
        });
    }
    out
}

fn joiner(value: &str) -> bool {
    matches!(value, "-" | "\u{2010}" | "\u{2011}" | "'" | "\u{2019}")
}

fn is_title(source: &str, word: &Word<'_>) -> bool {
    let folded = fold(word.text);
    // "me" and "m" are only civil titles when written "Me" and "M.".
    (title_word(&folded) && folded != "me")
        || word.text == "Me"
        || (word.text == "M" && source[word.span.end..].starts_with('.'))
}

/// A reference component: the folded words of one whitespace token.
type Component = Vec<String>;

pub struct Gold {
    components: BTreeSet<Component>,
    /// Components carried by at least two reference persons with 2+ tokens.
    shared: BTreeSet<Component>,
}

/// Another spelling of a reference word: same typography once accents and
/// ligatures are removed, or one letter apart. Written independently of the
/// engine, which never measures itself.
pub fn spelling_variant(a: &str, b: &str) -> bool {
    let plain = |value: &str| -> Vec<char> {
        fold(value)
            .nfd()
            .map(|(c, _)| c)
            .filter(|&c| !is_combining_mark(c))
            .collect::<String>()
            .replace('œ', "oe")
            .replace('æ', "ae")
            .chars()
            .collect()
    };
    let (a, b) = (plain(a), plain(b));
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    if long.len() - short.len() > 1 {
        return false;
    }
    let same = short
        .iter()
        .zip(long.iter())
        .take_while(|(x, y)| x == y)
        .count();
    if same == short.len() {
        return true;
    }
    let skip = usize::from(short.len() == long.len());
    short[same + skip..] == long[same + 1..]
}

impl Gold {
    /// Whether `word` is absent from the reference but spells one of its words.
    pub fn varies(&self, word: &str) -> bool {
        self.components
            .iter()
            .flatten()
            .any(|own| spelling_variant(own, word))
    }

    pub fn holds(&self, word: &str) -> bool {
        self.components
            .iter()
            .flatten()
            .any(|own| *own == fold(word))
    }

    pub fn parse(list: &str) -> Self {
        let mut components = BTreeSet::new();
        let mut carriers = BTreeMap::<Component, usize>::new();
        for line in list.trim_start_matches('\u{feff}').lines() {
            let person: BTreeSet<Component> = line
                .split_whitespace()
                .filter_map(|token| {
                    let mut parts: Vec<String> =
                        words(token).iter().map(|w| fold(w.text)).collect();
                    while parts
                        .first()
                        .is_some_and(|p| PARTICLES.contains(&p.as_str()) || title_word(p))
                    {
                        parts.remove(0);
                    }
                    (parts.iter().map(|p| p.chars().count()).sum::<usize>() >= 2).then_some(parts)
                })
                .collect();
            if line.split_whitespace().count() >= 2 {
                for component in &person {
                    *carriers.entry(component.clone()).or_default() += 1;
                }
            }
            components.extend(person);
        }
        let shared = carriers
            .into_iter()
            .filter_map(|(component, n)| (n >= 2).then_some(component))
            .collect();
        Self { components, shared }
    }

    /// Folded components, for aggregate counting only: never print them.
    #[allow(dead_code)]
    pub fn component_keys(&self) -> impl Iterator<Item = String> + '_ {
        self.components.iter().map(|parts| parts.join("-"))
    }

    /// Capitalized (initial or all caps) occurrences of reference components.
    fn occurrences(&self, source: &str) -> Vec<(ByteSpan, &Component)> {
        let all = words(source);
        let mut out = Vec::new();
        for component in &self.components {
            for window in all.windows(component.len()) {
                if window[0].text.starts_with(char::is_uppercase)
                    && window
                        .iter()
                        .zip(component)
                        .all(|(w, c)| &fold(w.text) == c)
                    && window
                        .windows(2)
                        .all(|p| joiner(&source[p[0].span.end..p[1].span.start]))
                {
                    out.push((
                        ByteSpan {
                            start: window[0].span.start,
                            end: window[window.len() - 1].span.end,
                        },
                        component,
                    ));
                }
            }
        }
        out.sort_unstable_by_key(|(span, _)| (span.start, span.end));
        out
    }
}

/// A replaced word outside the reference is no false positive when the plan
/// attached it to a family holding a reference word. Returns how many were, and
/// how many spellings of a reference word were not.
#[cfg(feature = "nominal-dictionary")]
pub fn variants(
    gold: &Gold,
    keys: &[anonym_core::txt::nominal_dictionary::PlanKey],
    off: &mut Vec<String>,
) -> (usize, usize) {
    let (mut attached, mut unattached) = (0, 0);
    off.retain(|word| {
        let Some(at) = keys.iter().position(|k| fold(&k.key) == *word) else {
            return true;
        };
        let root = keys[at].attached_to.map_or(at, |id| id.0);
        let family = keys
            .iter()
            .enumerate()
            .filter(|(i, k)| *i == root || k.attached_to.is_some_and(|id| id.0 == root));
        if family
            .into_iter()
            .any(|(i, k)| i != at && gold.holds(&k.key))
        {
            attached += 1;
            return false;
        }
        unattached += usize::from(gold.varies(word));
        true
    });
    (attached, unattached)
}

/// Where each reference occurrence stands before any answer is given. Unlike
/// the export counters, this stays measurable when the export is refused.
#[derive(Debug, serde::Serialize)]
pub struct Coverage {
    pub gold_automatic: usize,
    pub gold_pending_question: usize,
    pub gold_silently_clear: usize,
}

pub fn coverage(
    source: &str,
    gold: &Gold,
    automatic: &[ByteSpan],
    pending: &[ByteSpan],
) -> Coverage {
    let edits: Vec<Edit> = {
        let mut sorted = automatic.to_vec();
        sorted.sort_unstable();
        sorted
            .into_iter()
            .map(|source| Edit {
                source,
                output: source,
            })
            .collect()
    };
    let mut out = Coverage {
        gold_automatic: 0,
        gold_pending_question: 0,
        gold_silently_clear: 0,
    };
    for (span, _) in gold.occurrences(source) {
        if covered(span, &edits) {
            out.gold_automatic += 1;
        } else if pending.iter().any(|&p| overlaps(p, span)) {
            out.gold_pending_question += 1;
        } else {
            out.gold_silently_clear += 1;
        }
    }
    out
}

/// Reference occurrences left in clear by the export without any question ever
/// covering them.
pub fn silently_clear_after_export(
    source: &str,
    gold: &Gold,
    edits: &[Edit],
    pending: &[ByteSpan],
) -> usize {
    let mut edits = edits.to_vec();
    edits.sort_unstable_by_key(|e| e.source);
    gold.occurrences(source)
        .into_iter()
        .filter(|&(span, _)| !covered(span, &edits) && !pending.iter().any(|&p| overlaps(p, span)))
        .count()
}

/// One emitted substitution, in body byte offsets (BOM excluded).
#[derive(Clone, Copy)]
pub struct Edit {
    pub source: ByteSpan,
    pub output: ByteSpan,
}

pub struct Exported<'a> {
    pub output: &'a str,
    pub edits: &'a [Edit],
}

#[derive(Debug, Default, serde::Serialize)]
pub struct Metrics {
    pub gold_components: usize,
    pub gold_capitalized_occurrences: usize,
    /// Occurrences lying in a rule detection, left out of consistency.
    pub gold_inside_independent_protection: usize,
    /// Null when nothing was exported: an absent output proves nothing.
    pub replaced: Option<usize>,
    pub residual_in_output: Option<usize>,
    pub recall: Option<f64>,
    pub inconsistent_components: Option<usize>,
    pub shared_surname_violations: Option<usize>,
    pub civil_titles_replaced: Option<usize>,
    pub fp_keys: Option<usize>,
}

/// Per component detail, written only to an explicit path outside the tree.
#[derive(serde::Serialize)]
pub struct Detail {
    pub components: Vec<ComponentDetail>,
    pub false_positive_keys: Vec<String>,
    /// The same keys, numbered for review. Filled by the names arm.
    pub off_list: Vec<OffList>,
}

#[derive(serde::Serialize)]
pub struct OffList {
    pub number: usize,
    pub key: String,
    pub admission: Vec<&'static str>,
    pub common_word: bool,
    pub listed_given_name: bool,
    pub asked: bool,
    pub occurrences: usize,
    pub contexts: Vec<String>,
}
#[derive(serde::Serialize)]
pub struct ComponentDetail {
    pub component: String,
    pub replaced: usize,
    pub missed: usize,
    pub renderings: Vec<String>,
    pub missed_contexts: Vec<String>,
}

fn overlaps(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

fn covered(span: ByteSpan, edits: &[Edit]) -> bool {
    let mut cursor = span.start;
    for edit in edits {
        if edit.source.start <= cursor && cursor < edit.source.end {
            cursor = edit.source.end;
        }
    }
    cursor >= span.end
}

/// The words of the output which render `span`. Words align by position when
/// the replaced text keeps the same shape; otherwise the whole replacement is
/// the rendering.
fn rendering(source: &str, exported: &Exported<'_>, span: ByteSpan) -> String {
    let significant = |text: &str| -> Vec<(ByteSpan, String)> {
        words(text)
            .iter()
            .filter(|w| !is_title(text, w) && !PARTICLES.contains(&fold(w.text).as_str()))
            .map(|w| (w.span, fold(w.text)))
            .collect()
    };
    let mut parts = Vec::new();
    for edit in exported.edits.iter().filter(|e| overlaps(e.source, span)) {
        let before = significant(&source[edit.source.start..edit.source.end]);
        let after = significant(&exported.output[edit.output.start..edit.output.end]);
        if before.len() != after.len() {
            parts.push(fold(&exported.output[edit.output.start..edit.output.end]));
            continue;
        }
        for ((at, _), (_, rendered)) in before.into_iter().zip(after) {
            let at = ByteSpan {
                start: at.start + edit.source.start,
                end: at.end + edit.source.start,
            };
            if overlaps(at, span) {
                parts.push(rendered);
            }
        }
    }
    parts.join(" ")
}

/// `person` are the source ranges the arm replaced *as person names*; they are
/// the only substitutions which can be nominal false positives.
pub fn measure(
    source: &str,
    gold: &Gold,
    exported: Option<Exported<'_>>,
    person: &[ByteSpan],
    independent: &[ByteSpan],
) -> (Metrics, Detail) {
    let occurrences = gold.occurrences(source);
    let mut metrics = Metrics {
        gold_components: gold.components.len(),
        gold_capitalized_occurrences: occurrences.len(),
        gold_inside_independent_protection: occurrences
            .iter()
            .filter(|(span, _)| independent.iter().any(|&p| overlaps(p, *span)))
            .count(),
        ..Metrics::default()
    };
    let mut detail = Detail {
        components: Vec::new(),
        false_positive_keys: Vec::new(),
        off_list: Vec::new(),
    };
    let Some(exported) = exported else {
        return (metrics, detail);
    };
    let mut replaced = 0;
    let mut renderings = BTreeMap::<&Component, BTreeSet<String>>::new();
    let mut per = BTreeMap::<&Component, (usize, Vec<String>, usize)>::new();
    for &(span, component) in &occurrences {
        let row = per.entry(component).or_default();
        if covered(span, exported.edits) {
            replaced += 1;
            row.0 += 1;
            // An independent protection renders its whole range its own way.
            if !independent.iter().any(|&p| overlaps(p, span)) {
                renderings
                    .entry(component)
                    .or_default()
                    .insert(rendering(source, &exported, span));
            }
        } else {
            row.2 += 1;
            let from = source.floor_char_boundary(span.start.saturating_sub(40));
            let to = source.floor_char_boundary((span.end + 40).min(source.len()));
            row.1.push(source[from..to].to_owned());
        }
    }
    let residual = gold
        .occurrences(exported.output)
        .into_iter()
        .filter(|(span, _)| !exported.edits.iter().any(|e| overlaps(e.output, *span)))
        .count();
    let inconsistent: BTreeSet<&Component> = renderings
        .iter()
        .filter_map(|(c, r)| (r.len() > 1).then_some(*c))
        .collect();
    let source_words = words(source);
    let titles = source_words
        .iter()
        .filter(|w| {
            is_title(source, w) && exported.edits.iter().any(|e| overlaps(e.source, w.span))
        })
        .count();
    let gold_words: BTreeSet<&String> = gold.components.iter().flatten().collect();
    let false_positives: BTreeSet<String> = source_words
        .iter()
        .filter(|w| {
            person.iter().any(|&p| overlaps(p, w.span))
                && exported.edits.iter().any(|e| overlaps(e.source, w.span))
                && !is_title(source, w)
                && w.text.chars().count() >= 2
        })
        .map(|w| fold(w.text))
        .filter(|w| !PARTICLES.contains(&w.as_str()) && !gold_words.contains(w))
        .collect();
    metrics.replaced = Some(replaced);
    metrics.residual_in_output = Some(residual);
    metrics.recall = (!occurrences.is_empty()).then(|| replaced as f64 / occurrences.len() as f64);
    metrics.inconsistent_components = Some(inconsistent.len());
    metrics.shared_surname_violations = Some(
        inconsistent
            .iter()
            .filter(|c| gold.shared.contains(**c))
            .count(),
    );
    metrics.civil_titles_replaced = Some(titles);
    metrics.fp_keys = Some(false_positives.len());
    detail.components = per
        .into_iter()
        .map(
            |(component, (done, missed_contexts, missed))| ComponentDetail {
                component: component.join("-"),
                replaced: done,
                missed,
                renderings: renderings
                    .get(component)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect(),
                missed_contexts,
            },
        )
        .collect();
    detail.false_positive_keys = false_positives.into_iter().collect();
    (metrics, detail)
}
