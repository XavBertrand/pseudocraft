//! The measured arms. `cp4` is the current product route and `names` the name
//! dictionary; both answer every pending decision conservatively, without any
//! inference.
use super::metric::{self, Coverage, Detail, Edit, Exported, Gold, Metrics};
use anonym_core::{
    nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
    txt::{
        ByteSpan, Category, DetectionReport, DetectionSource, ReviewDecision, TxtError, TxtSession,
        lexical_components::{
            inspect_revision, inspect_standard_review, prepare_export_with_protections,
        },
    },
};

#[derive(Debug, serde::Serialize)]
pub struct Report {
    pub schema: u8,
    pub arm: &'static str,
    pub inferences: u8,
    #[serde(flatten)]
    pub metrics: Metrics,
    #[serde(flatten)]
    pub coverage: Coverage,
    /// Null when nothing was exported.
    pub gold_silently_clear_after_export: Option<usize>,
    /// Mandatory decisions before export, all categories.
    pub questions: usize,
    pub questions_nominal: usize,
    pub questions_other: usize,
    pub automatic_occurrences: usize,
    pub export_ok: bool,
    /// Variant name of the refusing step; never any document content.
    pub export_error: Option<String>,
    pub restore_exact: Option<bool>,
    /// Non-person standard ranges which differ from the cp4 review, splits
    /// apart. Null for cp4 itself.
    pub protections_changed: Option<usize>,
    pub protections_split: Option<usize>,
    /// Null for cp4, which has no dictionary keys.
    pub admitted_keys_that_are_civil_titles: Option<usize>,
    /// Spellings of a reference word sharing its pseudonym, then those which
    /// do not. Null for cp4.
    pub gold_variants_attached: Option<usize>,
    pub gold_variants_unattached: Option<usize>,
    /// Role accuracy against the owner's reference, counts only. Null without it.
    pub roles: Option<RoleAccuracy>,
    /// Standard questions about a person or organization, which the bench
    /// answers with a neutral mask. The screen offers that answer only when a
    /// question declares it; the core report does not carry that flag, so the
    /// count is the share of answers the service test must confirm.
    pub name_questions_masked: Option<usize>,
}

/// `P` given name, `N` surname. A component the plan does not hold as a key
/// (compounds, refused words) is `not_planned`; a tie is `ambivalent`.
#[derive(Debug, Default, serde::Serialize)]
pub struct RoleAccuracy {
    pub filled: usize,
    pub correct: usize,
    pub given_as_surname: usize,
    pub surname_as_given: usize,
    pub ambivalent: usize,
    pub not_planned: usize,
    pub exactness: Option<f64>,
}

fn role_accuracy(table: &str, keys: &[anonym_core::txt::nominal_dictionary::PlanKey]) -> RoleAccuracy {
    let mut out = RoleAccuracy::default();
    for line in table.lines().skip(1) {
        let Some((component, expected)) = line.split_once('\t') else { continue };
        let expected = expected.trim();
        if expected != "P" && expected != "N" {
            continue;
        }
        out.filled += 1;
        let Some(found) = keys.iter().find(|k| k.key == component) else {
            out.not_planned += 1;
            continue;
        };
        match (expected, found.role) {
            ("P", "given") | ("N", "surname") => out.correct += 1,
            ("P", "surname") => out.given_as_surname += 1,
            ("N", "given") => out.surname_as_given += 1,
            _ => out.ambivalent += 1,
        }
    }
    out.exactness = (out.filled > 0).then(|| out.correct as f64 / out.filled as f64);
    out
}

/// A careful user: the most protective answer `resolve_review` accepts for each
/// standard review. Only identities and organizations admit a neutral mask;
/// every other category is replaced by its pseudonym.
fn careful(standard: &DetectionReport) -> Vec<ReviewDecision> {
    standard
        .identifier_reviews()
        .iter()
        .map(|item| match item.category() {
            Category::Person | Category::Organization => ReviewDecision::Mask,
            _ => ReviewDecision::Substitute,
        })
        .collect()
}

#[cfg(feature = "nominal-dictionary")]
/// `(changed, split)` between the non-person ranges of two standard reviews.
/// A declared split range and the remainders inside it are not changes.
pub fn compare_protections(
    reference: &DetectionReport,
    standard: &DetectionReport,
    split: &[ByteSpan],
) -> (usize, usize) {
    let spans = |report: &DetectionReport| -> std::collections::BTreeSet<ByteSpan> {
        report
            .entities
            .iter()
            .chain(report.identifier_reviews())
            .filter(|d| d.category() != Category::Person)
            .map(|d| d.span())
            .collect()
    };
    let (before, after) = (spans(reference), spans(standard));
    let lost = before
        .difference(&after)
        .filter(|s| !split.contains(s))
        .count();
    let added = after
        .difference(&before)
        .filter(|s| !split.iter().any(|w| w.start <= s.start && s.end <= w.end))
        .count();
    let cut = before.iter().filter(|s| split.contains(s)).count();
    (lost + added, cut)
}

fn independent(report: &DetectionReport) -> Vec<ByteSpan> {
    report
        .entities
        .iter()
        .chain(report.identifier_reviews())
        .filter(|d| d.source() == DetectionSource::Rule && d.category() != Category::Person)
        .map(|d| d.span())
        .collect()
}

fn refusal(step: &str, error: TxtError) -> String {
    format!("{step}:{error:?}")
}

pub fn cp4(input: &[u8], archive: &[u8], gold: &Gold) -> Result<(Report, Detail), String> {
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(input, archive, &session, &[])
        .map_err(|_| "replay refused: capture does not match this source".to_owned())?;
    let (plan, revision) =
        inspect_revision(input, &report).map_err(|e| refusal("lexical_plan", e))?;
    let (standard, _) = inspect_standard_review(&session, input, &report)
        .map_err(|e| refusal("standard_review", e))?;
    let questions_nominal = plan.review_scopes.len();
    let questions_other = standard.identifier_reviews().len();
    let automatic_occurrences = plan.occurrences.len()
        + standard
            .entities
            .iter()
            .filter(|d| d.category() != Category::Person)
            .count();
    let protections: Vec<_> = (0..questions_nominal)
        .map(|scope| revision.protect(scope))
        .collect();
    let decisions = careful(&standard);
    let automatic: Vec<ByteSpan> = plan
        .occurrences
        .iter()
        .map(|o| o.span)
        .chain(
            standard
                .entities
                .iter()
                .filter(|d| d.category().requires_masking() && d.category() != Category::Person)
                .map(|d| d.span()),
        )
        .collect();
    let pending: Vec<ByteSpan> = plan
        .review_scopes
        .iter()
        .flatten()
        .copied()
        .chain(standard.identifier_reviews().iter().map(|d| d.span()))
        .collect();
    measured(
        "cp4",
        Planned {
            questions_nominal,
            questions_other,
            automatic_occurrences,
            automatic,
            pending,
            independent: independent(&report),
            protections: None,
        },
        input,
        gold,
        session,
        |session| {
            prepare_export_with_protections(
                session,
                input,
                &report,
                &[],
                &protections,
                &decisions,
            )
        },
    )
}

#[cfg(feature = "nominal-dictionary")]
pub fn names(
    input: &[u8],
    archive: &[u8],
    gold: &Gold,
    roles_reference: Option<&str>,
) -> Result<(Report, Detail), String> {
    use anonym_core::txt::nominal_dictionary::{
        Decision, KeyId, NameDecision, inspect, lexicon, prepare_export,
    };
    let session = TxtSession::with_seed([42; 32]);
    let report = replay_c11_hybrid_before_s2(input, archive, &session, &[])
        .map_err(|_| "replay refused: capture does not match this source".to_owned())?;
    let plan = inspect(&session, input, &report).map_err(|e| refusal("nominal_plan", e))?;
    // The conservative answer to "is this a person's name?" is yes.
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
    let questions_other = plan.standard.identifier_reviews().len();
    let other = careful(&plan.standard);
    let masked = plan
        .standard
        .entities
        .iter()
        .filter(|d| d.category().requires_masking() && d.category() != Category::Person)
        .map(|d| d.span());
    let automatic: Vec<ByteSpan> = plan.automatic.iter().copied().chain(masked).collect();
    let pending: Vec<ByteSpan> = plan
        .pending
        .iter()
        .copied()
        .chain(plan.standard.identifier_reviews().iter().map(|d| d.span()))
        .collect();
    let (reference, _) = inspect_standard_review(&session, input, &report)
        .map_err(|e| refusal("standard_review", e))?;
    let protections = compare_protections(&reference, &plan.standard, &plan.split);
    let others = plan
        .standard
        .entities
        .iter()
        .filter(|d| d.category() != Category::Person)
        .count();
    let source = std::str::from_utf8(input)
        .map_err(|_| "invalid UTF-8".to_owned())?
        .trim_start_matches('\u{feff}');
    let keys = plan.keys.clone();
    let (mut row, mut detail) = measured(
        "names",
        Planned {
            questions_nominal: answers.len(),
            questions_other,
            automatic_occurrences: plan.automatic.len() + others,
            automatic,
            pending,
            independent: independent(&report),
            protections: Some(protections),
        },
        input,
        gold,
        session,
        |session| prepare_export(session, input, &report, &answers, &other),
    )?;
    let (attached, unattached) = metric::variants(gold, &keys, &mut detail.false_positive_keys);
    row.metrics.fp_keys = row.metrics.fp_keys.map(|_| detail.false_positive_keys.len());
    row.gold_variants_attached = Some(attached);
    row.gold_variants_unattached = Some(unattached);
    row.roles = roles_reference.map(|table| role_accuracy(table, &keys));
    row.name_questions_masked = Some(
        plan.standard
            .identifier_reviews()
            .iter()
            .filter(|item| matches!(item.category(), Category::Person | Category::Organization))
            .count(),
    );
    detail.off_list = off_list(source, &keys, &detail.false_positive_keys);
    row.admitted_keys_that_are_civil_titles = Some(
        keys.iter()
            .filter(|k| {
                lexicon::is_civil_title(&k.key)
                    || lexicon::is_civil_title(&format!("{}.", k.key))
            })
            .count(),
    );
    Ok((row, detail))
}

/// Replaced words absent from the reference, numbered in order of appearance.
#[cfg(feature = "nominal-dictionary")]
fn off_list(
    source: &str,
    keys: &[anonym_core::txt::nominal_dictionary::PlanKey],
    words: &[String],
) -> Vec<metric::OffList> {
    let context = |span: ByteSpan| {
        let from = source.floor_char_boundary(span.start.saturating_sub(40));
        let to = source.floor_char_boundary((span.end + 40).min(source.len()));
        source[from..to].replace(['\r', '\n', '\t'], " ")
    };
    let mut found: Vec<_> = words
        .iter()
        .map(|word| {
            let key = keys.iter().find(|k| metric::fold(&k.key) == *word);
            let spans = key.map_or(&[][..], |k| &k.occurrences);
            (spans.first().map(|s| s.start), word, key, spans)
        })
        .collect();
    found.sort_by_key(|row| (row.0.is_none(), row.0));
    found
        .into_iter()
        .enumerate()
        .map(|(i, (_, word, key, spans))| metric::OffList {
            number: i + 1,
            key: word.clone(),
            admission: key.map_or_else(Vec::new, |k| k.origins.clone()),
            common_word: key.is_some_and(|k| k.common_word),
            listed_given_name: key.is_some_and(|k| k.listed_given_name),
            asked: key.is_some_and(|k| k.question),
            occurrences: spans.len(),
            contexts: spans.iter().take(2).map(|&s| context(s)).collect(),
        })
        .collect()
}

/// What one arm decided before exporting.
struct Planned {
    questions_nominal: usize,
    questions_other: usize,
    automatic_occurrences: usize,
    automatic: Vec<ByteSpan>,
    pending: Vec<ByteSpan>,
    /// Non-nominal rule detections.
    independent: Vec<ByteSpan>,
    protections: Option<(usize, usize)>,
}

/// Export, restoration and metrics, identical for every arm.
fn measured(
    arm: &'static str,
    planned: Planned,
    input: &[u8],
    gold: &Gold,
    mut session: TxtSession,
    prepare: impl FnOnce(&TxtSession) -> Result<DetectionReport, TxtError>,
) -> Result<(Report, Detail), String> {
    let Planned {
        questions_nominal,
        questions_other,
        automatic_occurrences,
        automatic,
        pending,
        independent,
        protections,
    } = planned;
    let offset = usize::from(input.starts_with(&[0xef, 0xbb, 0xbf])) * 3;
    let source = std::str::from_utf8(&input[offset..]).map_err(|_| "invalid UTF-8".to_owned())?;
    let coverage = metric::coverage(source, gold, &automatic, &pending);

    let mut export_error = None;
    let mut output = None;
    let mut person = Vec::<ByteSpan>::new();
    match prepare(&session) {
        Err(error) => export_error = Some(refusal("prepare_export", error)),
        Ok(staged) => {
            person = staged
                .entities
                .iter()
                .filter(|d| d.category() == Category::Person)
                .map(|d| d.span())
                .collect();
            match session.rewrite(input, staged) {
                Err(error) => export_error = Some(refusal("rewrite", error)),
                Ok(result) => output = Some(result),
            }
        }
    }
    let edits: Vec<Edit> = output
        .iter()
        .flat_map(|r| r.replacement_spans())
        .map(|r| Edit {
            source: r.source,
            output: r.output,
        })
        .collect();
    let text = match &output {
        Some(result) => Some(
            std::str::from_utf8(&result.bytes[offset..]).map_err(|_| "invalid output".to_owned())?,
        ),
        None => None,
    };
    let restore_exact = output.as_ref().map(|result| {
        std::str::from_utf8(&result.bytes)
            .is_ok_and(|out| session.restore(out).plain_text.as_bytes() == input)
    });
    let silent = output
        .as_ref()
        .map(|_| metric::silently_clear_after_export(source, gold, &edits, &pending));
    let (metrics, detail) = metric::measure(
        source,
        gold,
        text.map(|output| Exported {
            output,
            edits: &edits,
        }),
        &person,
        &independent,
    );
    Ok((
        Report {
            schema: 1,
            arm,
            inferences: 0,
            metrics,
            coverage,
            gold_silently_clear_after_export: silent,
            questions: questions_nominal + questions_other,
            questions_nominal,
            questions_other,
            automatic_occurrences,
            export_ok: export_error.is_none(),
            export_error,
            restore_exact,
            protections_changed: protections.map(|(changed, _)| changed),
            protections_split: protections.map(|(_, split)| split),
            admitted_keys_that_are_civil_titles: None,
            gold_variants_attached: None,
            gold_variants_unattached: None,
            roles: None,
            name_questions_masked: None,
        },
        detail,
    ))
}
