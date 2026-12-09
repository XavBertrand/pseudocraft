//! Developer-only TXT diagnostic. Only the pinned public V5 campaign can write disposable benchmark outputs.
use anonym_core::{
    inference::direct::ProductionModel,
    txt::{
        ByteSpan, Category, DetectionReport, ExactIdentityMention, ReviewPlan, TxtError,
        TxtSession,
        identity_diagnostics::{
            ShadowDisposition, ShadowPlan, Stage, Trace, capture_for_shadow, capture_with_focus,
        },
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

#[path = "m73_identity_diagnostic/ablation_cli.rs"]
mod ablation_cli;
#[path = "m73_identity_diagnostic/campaign.rs"]
mod campaign;
#[path = "m73_identity_diagnostic/lexical.rs"]
mod lexical;
#[path = "m73_identity_diagnostic/pipeline.rs"]
mod pipeline;

type Outcome<T> = Result<T, &'static str>;
const MAX_TEXT: u64 = 8 * 1024 * 1024;
const MAX_ANNOTATIONS: usize = 4096;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gold {
    #[serde(default)]
    mentions: Vec<GoldMention>,
    #[serde(default)]
    legal_negative: Vec<ByteSpan>,
    #[serde(default)]
    components: Vec<GoldComponent>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GoldComponent {
    span: ByteSpan,
    family: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GoldMention {
    start: usize,
    end: usize,
    category: Category,
    // These are reference groups for scoring only, never sent to the engine.
    #[serde(default)]
    owner: Option<u32>,
}
impl GoldMention {
    fn span(&self) -> ByteSpan {
        ByteSpan {
            start: self.start,
            end: self.end,
        }
    }
}

fn read_local(path: &Path, max: u64) -> Outcome<Vec<u8>> {
    let path = local_absolute(path)?;
    if !path.is_file() || fs::metadata(&path).map_err(|_| "input unavailable")?.len() > max {
        return Err("unsupported input file or size");
    }
    let mut bytes = vec![];
    File::open(path)
        .map_err(|_| "input unavailable")?
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "input unreadable")?;
    if bytes.len() as u64 > max {
        return Err("input too large");
    }
    Ok(bytes)
}
fn local_absolute(path: &Path) -> Outcome<PathBuf> {
    let p = path.canonicalize().map_err(|_| "path unavailable")?;
    #[cfg(windows)]
    if !matches!(
        p.components().next(),
        Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))
    ) {
        return Err("network and device paths are not supported");
    }
    Ok(p)
}
fn output_directory(path: &Path) -> Outcome<PathBuf> {
    let p = local_absolute(path)?;
    if !p.is_dir()
        || p.ancestors().any(|parent| {
            let marker = parent.join(".git");
            marker.is_file()
                || marker.join("HEAD").is_file()
                || (parent.join("HEAD").is_file() && parent.join("objects").is_dir())
        })
    {
        return Err("use an existing private local directory outside all Git worktrees");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(&p)
            .map_err(|_| "output directory unavailable")?
            .permissions()
            .mode()
            & 0o077
            != 0
        {
            return Err("private output directory needs mode 0700");
        }
    }
    Ok(p)
}
fn write_json(dir: &Path, filename: &str, value: &Value) -> Outcome<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(dir.join(filename))
        .map_err(|_| "output collision or write error")?;
    serde_json::to_writer_pretty(&mut file, value).map_err(|_| "report write failed")?;
    file.write_all(b"\n")
        .and_then(|_| file.sync_all())
        .map_err(|_| "report write failed")
}
fn identity(category: Category) -> bool {
    matches!(
        category,
        Category::Person | Category::Organization | Category::Location
    )
}
fn overlap(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}
fn validate_gold(gold: &Gold, body: &str) -> Outcome<()> {
    if gold.mentions.len() + gold.legal_negative.len() + gold.components.len() > MAX_ANNOTATIONS {
        return Err("too many annotations");
    }
    let people: Vec<_> = gold
        .mentions
        .iter()
        .filter(|m| m.category == Category::Person)
        .map(GoldMention::span)
        .collect();
    let mut components = BTreeSet::new();
    for component in &gold.components {
        let span = component.span;
        if span.start >= span.end
            || body.get(span.start..span.end).is_none()
            || !people
                .iter()
                .any(|m| m.start <= span.start && m.end >= span.end)
            || !components.insert(span)
        {
            return Err("invalid or duplicate component annotation");
        }
    }
    if components
        .iter()
        .zip(components.iter().skip(1))
        .any(|(a, b)| a.end > b.start)
    {
        return Err("overlapping component annotations");
    }
    let mut spans = BTreeSet::new();
    for span in gold
        .mentions
        .iter()
        .map(GoldMention::span)
        .chain(gold.legal_negative.iter().copied())
    {
        if span.start >= span.end || body.get(span.start..span.end).is_none() {
            return Err("annotation contains invalid UTF-8 byte ranges");
        }
        if !spans.insert(span) {
            return Err("duplicate annotation range");
        }
    }
    if spans
        .iter()
        .zip(spans.iter().skip(1))
        .any(|(&a, &b)| overlap(a, b))
    {
        return Err("annotation ranges overlap");
    }
    if gold.mentions.iter().any(|g| !identity(g.category)) {
        return Err("unsupported reference category");
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Observed {
    span: ByteSpan,
    category: Category,
    group: Option<usize>,
}
fn observations(report: &DetectionReport, plan: &ReviewPlan) -> Vec<Observed> {
    report
        .entities
        .iter()
        .zip(&plan.proposed)
        .map(|(d, p)| Observed {
            span: d.span(),
            category: d.category(),
            group: Some(p.group),
        })
        .chain(report.identifier_reviews().iter().map(|d| Observed {
            span: d.span(),
            category: d.category(),
            group: None,
        }))
        .filter(|m| identity(m.category))
        .collect()
}
fn ratio(a: usize, b: usize) -> Option<f64> {
    (b > 0).then(|| a as f64 / b as f64)
}
fn score(gold: &Gold, observed: &[Observed]) -> Value {
    let predicted: BTreeMap<_, _> = observed
        .iter()
        .map(|m| ((m.span, m.category), m.group))
        .collect();
    let boundary: BTreeSet<_> = observed.iter().map(|m| m.span).collect();
    let exact = gold
        .mentions
        .iter()
        .filter(|g| predicted.contains_key(&(g.span(), g.category)))
        .count();
    let fragments = gold
        .mentions
        .iter()
        .filter(|g| {
            !boundary.contains(&g.span())
                && observed
                    .iter()
                    .filter(|o| o.category == g.category && overlap(o.span, g.span()))
                    .take(2)
                    .count()
                    == 2
        })
        .count();
    let legal_false = gold
        .legal_negative
        .iter()
        .filter(|s| observed.iter().any(|p| overlap(**s, p.span)))
        .count();
    let (mut pair_same, mut split, mut pair_distinct, mut merged) = (0, 0, 0, 0);
    let mut expected = BTreeMap::<(Category, u32), BTreeSet<usize>>::new();
    let eligible: Vec<_> = gold
        .mentions
        .iter()
        .filter_map(|g| {
            let o = g.owner?;
            let p = predicted.get(&(g.span(), g.category)).copied().flatten()?;
            expected.entry((g.category, o)).or_default().insert(p);
            Some((g.category, o, p))
        })
        .collect();
    for (i, &(ac, ag, ap)) in eligible.iter().enumerate() {
        for &(bc, bg, bp) in &eligible[i + 1..] {
            if ac != bc {
                continue;
            }
            if ag == bg {
                pair_same += 1;
                split += usize::from(ap != bp);
            } else {
                pair_distinct += 1;
                merged += usize::from(ap == bp);
            }
        }
    }
    json!({
        "reference_mentions": gold.mentions.len(),
        "predicted_mentions": observed.len(),
        "exact_typed_matches": exact,
        "exact_boundaries": gold.mentions.iter().filter(|g| boundary.contains(&g.span())).count(),
        "precision_exact": ratio(exact, observed.len()),
        "recall_exact": ratio(exact, gold.mentions.len()),
        "f1_exact": ratio(2*exact, observed.len()+gold.mentions.len()),
        "fragmented_references": fragments,
        "fragmentation_rate": ratio(fragments, gold.mentions.len()),
        "annotated_legal_negative_ranges": gold.legal_negative.len(),
        "legal_negative_ranges_hit": legal_false,
        "reference_mentions_with_owner": gold.mentions.iter().filter(|g| g.owner.is_some()).count(),
        "reference_mentions_with_comparable_group": eligible.len(),
        "additional_groups_for_split_identities": expected.values().map(|g| g.len().saturating_sub(1)).sum::<usize>(),
        "reference_same_owner_pairs_comparable": pair_same, "incorrectly_split_pairs": split,
        "reference_distinct_owner_pairs_comparable": pair_distinct, "incorrectly_merged_pairs": merged,
    })
}

fn shadow_category(category: Category) -> bool {
    matches!(category, Category::Person | Category::Organization)
}

fn shadow_scores(gold: &Gold, legacy: &[Observed], shadow: &ShadowPlan) -> Value {
    // All annotated pairs of determinate owners in-scope, even when either
    // side is undetected or abstains. Never shrink the common denominator.
    let old: BTreeMap<_, _> = legacy
        .iter()
        .map(|m| ((m.span, m.category), m.group))
        .collect();
    let new: BTreeMap<_, _> = shadow
        .decisions
        .iter()
        .map(|m| ((m.span, m.category), m.anchor))
        .collect();
    let reference: Vec<_> = gold
        .mentions
        .iter()
        .filter(|g| g.owner.is_some() && shadow_category(g.category))
        .collect();
    let mut same = 0;
    let mut distinct = 0;
    let mut before = [0; 6];
    let mut after = [0; 6];
    let (mut correct_preserved, mut correct_lost, mut correct_gained) = (0, 0, 0);
    for (i, a) in reference.iter().enumerate() {
        for b in reference
            .iter()
            .skip(i + 1)
            .filter(|b| b.category == a.category)
        {
            let is_same = a.owner == b.owner;
            same += usize::from(is_same);
            distinct += usize::from(!is_same);
            let keys = ((a.span(), a.category), (b.span(), b.category));
            let (o, n) = (
                old.get(&keys.0)
                    .copied()
                    .flatten()
                    .zip(old.get(&keys.1).copied().flatten())
                    .map(|(x, y)| x == y),
                new.get(&keys.0)
                    .copied()
                    .flatten()
                    .zip(new.get(&keys.1).copied().flatten())
                    .map(|(x, y)| x == y),
            );
            let slot = |link| match (is_same, link) {
                (true, Some(true)) => 0,
                (true, Some(false)) => 1,
                (true, None) => 2,
                (false, Some(true)) => 3,
                (false, Some(false)) => 4,
                (false, None) => 5,
            };
            before[slot(o)] += 1;
            after[slot(n)] += 1;
            correct_preserved += usize::from(is_same && o == Some(true) && n == Some(true));
            correct_lost += usize::from(is_same && o == Some(true) && n != Some(true));
            correct_gained += usize::from(is_same && o != Some(true) && n == Some(true));
        }
    }
    let report = |v: [usize; 6]| {
        json!({"correct_links":v[0], "false_splits":v[1],
        "unresolved_same_owner":v[2], "false_merges":v[3], "correct_separations":v[4],
        "unresolved_distinct_owners":v[5]})
    };
    let owners: BTreeMap<_, _> = reference
        .iter()
        .map(|g| ((g.span(), g.category), g.owner))
        .collect();
    let (mut right, mut wrong, mut unscored) = (0, 0, 0);
    for d in shadow
        .decisions
        .iter()
        .filter(|d| d.disposition == ShadowDisposition::Proposed)
    {
        let a = owners.get(&(d.span, d.category));
        let b = d.anchor.and_then(|span| owners.get(&(span, d.category)));
        match a.zip(b) {
            Some((a, b)) if a == b => right += 1,
            Some(_) => wrong += 1,
            None => unscored += 1,
        }
    }
    let indeterminate: Vec<_> = gold
        .mentions
        .iter()
        .filter(|g| g.owner.is_none() && shadow_category(g.category))
        .collect();
    let indeterminate_before = indeterminate
        .iter()
        .filter(|g| {
            old.get(&(g.span(), g.category))
                .is_some_and(Option::is_some)
        })
        .count();
    let indeterminate_after = indeterminate
        .iter()
        .filter(|g| {
            new.get(&(g.span(), g.category))
                .is_some_and(Option::is_some)
        })
        .count();
    let indeterminate_proposed = shadow
        .decisions
        .iter()
        .filter(|d| {
            d.disposition == ShadowDisposition::Proposed
                && indeterminate
                    .iter()
                    .any(|g| d.span == g.span() && d.category == g.category)
        })
        .count();
    json!({"same_owner_pairs":same,"different_owner_pairs":distinct,
        "before":report(before),"shadow":report(after),"correct_links_preserved":correct_preserved,
        "correct_links_lost":correct_lost,"correct_links_gained":correct_gained,
        "proposed_correct":right,"proposed_incorrect":wrong,"proposed_unscored":unscored,
        "indeterminate_reference_mentions":indeterminate.len(),
        "indeterminate_retained_before":indeterminate_before,
        "indeterminate_retained_after":indeterminate_after,
        "indeterminate_new_proposals":indeterminate_proposed})
}

fn summarize_shadow(plan: &ShadowPlan, gold: Option<&Gold>, observed: &[Observed]) -> Value {
    use ShadowDisposition::*;
    let count = |d| {
        plan.decisions
            .iter()
            .filter(|item| item.disposition == d)
            .count()
    };
    json!({
        "eligible_mentions": plan.decisions.len(),
        "legacy_pending": count(Proposed) + count(Ambiguous) + count(RetainedForReview),
        "legacy_pending_with_proposal": count(Proposed),
        "legacy_pending_still_ambiguous": count(Ambiguous),
        "legacy_pending_kept_in_review_without_clear_alternative": count(RetainedForReview),
        "additional_abstentions": count(AdditionalAbstention),
        "retained_links_locally_preserved": count(Preserved),
        "retained_singletons_or_unique_anchors": count(Singleton),
        "explicit_incompatibilities":plan.explicit_incompatibilities,
        "soft_counterindications":plan.soft_counterindications,
        "insufficient_evidence":plan.insufficient_evidence,
        "technical_blockers":plan.technical_blockers,
        "owners_with_multiple_anchors":plan.owners_with_multiple_anchors,
        "scoped_anchor_links":plan.scoped_anchor_links,
        "inherited_links_not_revalidated":plan.inherited_unverified,
        "new_proposals_blocked_by_transitivity":plan.proposals_blocked_by_inherited_group,
        "restored_local_proposals":plan.restored_local_proposals,
        "reproposed_explicitly_incompatible":plan.reproposed_explicitly_incompatible,
        "reproposed_soft_counterindications":plan.reproposed_soft_counterindications,
        "reproposed_insufficient_evidence":plan.reproposed_insufficient_evidence,
        "reproposed_technical_blockers":plan.reproposed_technical_blockers,
        "reference_comparison":gold.map(|g| shadow_scores(g, observed, plan)),
    })
}

fn incremental_provenance(gold: &Gold, strict: &ShadowPlan, incremental: &ShadowPlan) -> Value {
    let confirmed: BTreeMap<_, _> = strict
        .decisions
        .iter()
        .filter_map(|d| d.anchor.map(|a| ((d.span, d.category), a)))
        .collect();
    let result: BTreeMap<_, _> = incremental
        .decisions
        .iter()
        .filter_map(|d| d.anchor.map(|a| ((d.span, d.category), a)))
        .collect();
    let references: Vec<_> = gold
        .mentions
        .iter()
        .filter(|g| g.owner.is_some() && shadow_category(g.category))
        .collect();
    let (mut verified_correct, mut verified_wrong, mut inherited_correct, mut inherited_wrong) =
        (0, 0, 0, 0);
    for (i, a) in references.iter().enumerate() {
        for b in references
            .iter()
            .skip(i + 1)
            .filter(|b| b.category == a.category)
        {
            let keys = ((a.span(), a.category), (b.span(), b.category));
            if result
                .get(&keys.0)
                .zip(result.get(&keys.1))
                .is_none_or(|(a, b)| a != b)
            {
                continue;
            }
            let verified = confirmed
                .get(&keys.0)
                .zip(confirmed.get(&keys.1))
                .is_some_and(|(a, b)| a == b);
            match (verified, a.owner == b.owner) {
                (true, true) => verified_correct += 1,
                (true, false) => verified_wrong += 1,
                (false, true) => inherited_correct += 1,
                (false, false) => inherited_wrong += 1,
            }
        }
    }
    json!({"evidence_supported_correct_pairs":verified_correct,"evidence_supported_false_merges":verified_wrong,
        "inherited_correct_pairs":inherited_correct,"inherited_false_merges":inherited_wrong})
}

fn status(error: TxtError) -> &'static str {
    match error {
        TxtError::ReviewRequired => "review_required",
        TxtError::UnmaskedCritical => "unmasked_critical",
        TxtError::UnmaskedSensitive => "unmasked_sensitive",
        TxtError::Integrity => "integrity",
        TxtError::PseudonymCollision | TxtError::PseudonymExhausted => {
            "alias_collision_or_exhaustion"
        }
        TxtError::IdentityConflict => "identity_conflict",
        _ => "invalid_input_or_engine_error",
    }
}

#[cfg(target_os = "linux")]
fn process_usage() -> (Option<u64>, Option<u64>) {
    // getrusage accounts for all threads of the process; Linux ru_maxrss is KiB.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return (None, None);
    }
    let micro = |time: libc::timeval| -> Option<u64> {
        u64::try_from(time.tv_sec)
            .ok()?
            .checked_mul(1_000_000)?
            .checked_add(u64::try_from(time.tv_usec).ok()?)
    };
    (
        micro(usage.ru_utime)
            .zip(micro(usage.ru_stime))
            .and_then(|(a, b)| a.checked_add(b)),
        u64::try_from(usage.ru_maxrss)
            .ok()
            .and_then(|n| n.checked_mul(1024)),
    )
}
#[cfg(windows)]
fn process_usage() -> (Option<u64>, Option<u64>) {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };
    // These Win32 calls write only into the supplied process accounting structures.
    unsafe {
        let process = GetCurrentProcess();
        let mut creation: FILETIME = std::mem::zeroed();
        let (mut exit, mut kernel, mut user) = (creation, creation, creation);
        let micro = |time: FILETIME| {
            ((u64::from(time.dwHighDateTime) << 32) + u64::from(time.dwLowDateTime)) / 10
        };
        let cpu = (GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) != 0)
            .then(|| micro(kernel) + micro(user));
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let size = counters.cb;
        let peak = (GetProcessMemoryInfo(process, &mut counters, size) != 0)
            .then_some(counters.PeakWorkingSetSize as u64);
        (cpu, peak)
    }
}
#[cfg(not(any(windows, target_os = "linux")))]
fn process_usage() -> (Option<u64>, Option<u64>) {
    (None, None)
}

// These metrics compare projected name coverage, not successful exports or
// owner resolution. Annotated unknown owners still count for privacy coverage.
fn name_coverage(body: &str, span: ByteSpan, edits: &[ByteSpan]) -> u8 {
    let mut matched = false;
    let mut exposed = false;
    let mut i = edits.partition_point(|edit| edit.end <= span.start);
    for (offset, ch) in body[span.start..span.end].char_indices() {
        // Count combining marks too; otherwise a decomposed spelling can be
        // incorrectly claimed as fully covered. Whitespace/punctuation are not
        // part of the denominator.
        if !(ch.is_alphabetic() || ('\u{0300}'..='\u{036f}').contains(&ch)) {
            continue;
        }
        let start = span.start + offset;
        while edits.get(i).is_some_and(|edit| edit.end <= start) {
            i += 1;
        }
        if edits
            .get(i)
            .is_some_and(|edit| edit.start <= start && start + ch.len_utf8() <= edit.end)
        {
            matched = true;
        } else {
            exposed = true;
        }
    }
    match (matched, exposed) {
        (true, false) => 2,
        (true, true) => 1,
        _ => 0,
    }
}

fn coverage_spans(mut spans: Vec<ByteSpan>) -> Vec<ByteSpan> {
    spans.sort_unstable();
    let mut union: Vec<ByteSpan> = Vec::new();
    for span in spans {
        if let Some(last) = union.last_mut().filter(|last| span.start <= last.end) {
            last.end = last.end.max(span.end);
        } else {
            union.push(span);
        }
    }
    union
}

fn score_lexical_projections(
    body: &str,
    gold: &Gold,
    observed: &[Observed],
    strict: Option<&ShadowPlan>,
    incremental: Option<&ShadowPlan>,
    lexical: &[ByteSpan],
) -> Value {
    let gold_people: Vec<_> = gold
        .mentions
        .iter()
        .filter(|g| g.category == Category::Person)
        .map(GoldMention::span)
        .collect();
    let all_annotated = coverage_spans(gold.mentions.iter().map(GoldMention::span).collect());
    let historic = coverage_spans(
        observed
            .iter()
            .filter(|o| o.category == Category::Person && o.group.is_some())
            .map(|o| o.span)
            .collect(),
    );
    let shadow_spans = |plan: &ShadowPlan| {
        coverage_spans(
            plan.decisions
                .iter()
                .filter(|d| d.category == Category::Person && d.anchor.is_some())
                .map(|d| d.span)
                .collect(),
        )
    };
    let hits = |edits: &[ByteSpan]| {
        let overlaps = |span: ByteSpan| {
            edits
                .get(edits.partition_point(|edit| edit.end <= span.start))
                .is_some_and(|edit| edit.start < span.end)
        };
        let mut counts = [0usize; 3];
        for &span in &gold_people {
            counts[name_coverage(body, span, edits) as usize] += 1;
        }
        json!({
            "full": counts[2], "partial": counts[1], "uncovered": counts[0],
            "annotated_nonperson_mentions_touched": gold.mentions.iter()
                .filter(|g| g.category != Category::Person && overlaps(g.span())).count(),
            "annotated_legal_negative_touched": gold.legal_negative.iter()
                .filter(|&&span| overlaps(span)).count(),
        })
    };
    let lexical_union = coverage_spans(lexical.to_vec());
    let unannotated = lexical
        .iter()
        .filter(|edit| {
            let j = all_annotated.partition_point(|span| span.end <= edit.start);
            all_annotated
                .get(j)
                .is_none_or(|span| span.start >= edit.end)
        })
        .count();
    let mut new_full = 0;
    let mut lost_full = 0;
    for &span in &gold_people {
        let prior = name_coverage(body, span, &historic) == 2;
        let after = name_coverage(body, span, &lexical_union) == 2;
        new_full += usize::from(!prior && after);
        lost_full += usize::from(prior && !after);
    }
    json!({
        "reference_person_mentions": gold_people.len(),
        "reference_person_mentions_without_owner": gold.mentions.iter()
            .filter(|g| g.category == Category::Person && g.owner.is_none()).count(),
        "reference_legal_negative_ranges": gold.legal_negative.len(),
        "reference_nonperson_mentions": gold.mentions.len() - gold_people.len(),
        "historical": hits(&historic),
        "shadow_strict": strict.map(|p| hits(&shadow_spans(p))),
        "shadow_incremental": incremental.map(|p| hits(&shadow_spans(p))),
        "lexical": hits(&lexical_union),
        "lexical_fully_covered_previously_not_full": new_full,
        "lexical_not_full_previously_fully_covered": lost_full,
        "lexical_edits_outside_annotated_mentions": unannotated,
    })
}

fn exhaustive_reference(
    body: &str,
    gold: &Gold,
    trace: &Trace,
    observed_people: &[ByteSpan],
    exhaustive: &lexical::Exhaustive,
) -> Value {
    let absent_from = |reference: &[ByteSpan], span: ByteSpan| {
        reference
            .get(reference.partition_point(|p| p.end <= span.start))
            .is_none_or(|p| p.start >= span.end)
    };
    let people = coverage_spans(observed_people.to_vec());
    let edits = coverage_spans(exhaustive.edits.clone());
    let evidence_complete = trace
        .counts
        .get(&Stage::SeedInput)
        .is_none_or(|n| n.dropped == 0 && n.outside_focus == 0);
    // Seeds of model origin entering arbitration, not raw GLiNER logits.
    let model_seeds = coverage_spans(
        trace
            .events
            .iter()
            .filter(|e| {
                e.stage == Stage::SeedInput
                    && e.category == Some(Category::Person)
                    && e.source == Some(anonym_core::txt::DetectionSource::Model)
            })
            .map(|e| e.span)
            .collect(),
    );
    let metrics_for = |refs: &[ByteSpan]| {
        let full = |span| name_coverage(body, span, &edits) == 2;
        json!({
            "reference":refs.len(),
            "absent_from_final_person":refs.iter().filter(|&&s| absent_from(&people,s)).count(),
            "recovered_from_final_person_absence":refs.iter().filter(|&&s| absent_from(&people,s) && full(s)).count(),
            "absent_from_admitted_model_seed":evidence_complete.then(|| refs.iter().filter(|&&s| absent_from(&model_seeds,s)).count()),
            "recovered_from_admitted_model_seed_absence":evidence_complete.then(|| refs.iter().filter(|&&s| absent_from(&model_seeds,s) && full(s)).count()),
            "fully_covered":refs.iter().filter(|&&s| full(s)).count(),
        })
    };
    let mentions = gold
        .mentions
        .iter()
        .filter(|g| g.category == Category::Person)
        .map(GoldMention::span)
        .collect::<Vec<_>>();
    let components = gold.components.iter().map(|g| g.span).collect::<Vec<_>>();
    let keys: BTreeSet<_> = gold
        .components
        .iter()
        .map(|c| {
            (
                lexical::exhaustive_key(&body[c.span.start..c.span.end]),
                c.family,
            )
        })
        .collect();
    let role_result = |family| {
        json!({
            "reference_keys":keys.iter().filter(|(_,r)| *r == family).count(),
            "predicted_keys": exhaustive.discovered.iter().filter(|(_,r)| *r == family).count(),
            "reference_keys_discovered": keys.intersection(&exhaustive.discovered)
                .filter(|(_,r)| *r == family).count(),
            // An extra key is not by itself a demonstrated false positive; those
            // are counted separately on the explicitly negative spans.
        })
    };
    let overlaps = |reference: &[ByteSpan], span| !absent_from(reference, span);
    json!({
        "role_key_discovery": (!keys.is_empty()).then(|| json!({
            "given":role_result(false), "family":role_result(true),
        })),
        "mentions":metrics_for(&mentions),
        "components":(!components.is_empty()).then(||metrics_for(&components)),
        "model_seed_evidence_complete":evidence_complete,
        "new_negative_ranges_hit_outside_final_person":gold.legal_negative.iter()
            .filter(|&&s| overlaps(&edits,s) && absent_from(&people,s)).count(),
    })
}

fn run() -> Outcome<()> {
    let mut args = BTreeMap::new();
    let mut input = std::env::args_os().skip(1);
    let mut private = false;
    let mut run_shadow = false;
    let mut run_lexical = false;
    let mut ablation_full = false;
    let mut run_v5 = false;
    while let Some(flag) = input.next() {
        if flag == "--v5" && !run_v5 {
            run_v5 = true;
            continue;
        }
        if flag == "--ablation-full" && !ablation_full {
            ablation_full = true;
            continue;
        }
        if flag == "--lexical" && !run_lexical {
            run_lexical = true;
            continue;
        }
        if flag == "--shadow" && !run_shadow {
            run_shadow = true;
            continue;
        }
        if flag == "--private-report" && !private {
            private = true;
            continue;
        }
        let flag = flag.to_str().ok_or("invalid flag")?;
        if !matches!(
            flag,
            "--txt"
                | "--out"
                | "--models"
                | "--ort"
                | "--gold"
                | "--oracle"
                | "--focus"
                | "--ablation-corpus"
                | "--v4-mask"
        ) {
            return Err("unknown flag");
        }
        if args
            .insert(
                flag.to_owned(),
                PathBuf::from(input.next().ok_or("missing value")?),
            )
            .is_some()
        {
            return Err("duplicate flag");
        }
    }
    let path = |key| {
        args.get(key)
            .map(PathBuf::as_path)
            .ok_or("required argument missing")
    };
    let combined = args
        .get("--v4-mask")
        .map(|p| ablation_cli::Selection::parse(p.to_str().ok_or("invalid V4 mask")?))
        .transpose()?;
    if combined.is_some() && !ablation_full {
        return Err("V4 selection requires --ablation-full");
    }
    if run_v5 && (!ablation_full || !args.contains_key("--ablation-corpus")) {
        return Err("V5 qualification requires the pinned public corpus and --ablation-full");
    }
    if let Some(corpus) = args.get("--ablation-corpus") {
        if private
            || run_shadow
            || run_lexical
            || ["--oracle", "--txt", "--gold", "--focus"]
                .iter()
                .any(|k| args.contains_key(*k))
        {
            return Err("public corpus mode does not accept private report or local inputs");
        }
        return campaign::run(
            corpus,
            path("--models")?,
            path("--ort")?,
            path("--out")?,
            ablation_full,
            combined,
            run_v5,
        );
    }
    if ablation_full && !run_lexical {
        return Err("local ablations require --lexical");
    }
    let output = output_directory(path("--out")?)?;
    let input = read_local(path("--txt")?, MAX_TEXT)?;
    let raw = std::str::from_utf8(&input).map_err(|_| "TXT must be UTF-8")?;
    let body = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    if body.contains('\0') {
        return Err("TXT must not contain NUL");
    }
    let gold = args
        .get("--gold")
        .map(|p| {
            let bytes = read_local(p, MAX_TEXT)?;
            let gold: Gold =
                serde_json::from_slice(&bytes).map_err(|_| "invalid reference JSON")?;
            validate_gold(&gold, body)?;
            Ok::<_, &'static str>(gold)
        })
        .transpose()?;
    let oracle = args
        .get("--oracle")
        .map(|p| {
            let bytes = read_local(p, MAX_TEXT)?;
            serde_json::from_slice::<Vec<ExactIdentityMention>>(&bytes)
                .map_err(|_| "invalid oracle JSON")
        })
        .transpose()?;
    if oracle.is_some() && (args.contains_key("--models") || args.contains_key("--ort")) {
        return Err("oracle mode does not take a model or runtime");
    }
    let focus = args
        .get("--focus")
        .map(|p| {
            let spans = serde_json::from_slice::<Vec<ByteSpan>>(&read_local(p, MAX_TEXT)?)
                .map_err(|_| "invalid focus JSON")?;
            if spans.len() > 128
                || spans
                    .iter()
                    .any(|s| s.start >= s.end || body.get(s.start..s.end).is_none())
            {
                return Err("invalid focus range or more than 128 ranges");
            }
            Ok(spans)
        })
        .transpose()?
        .unwrap_or_default();
    let mut session = TxtSession::new().map_err(status)?;
    let start = Instant::now();
    let before_cpu = process_usage().0;
    let mut model = if oracle.is_none() {
        let models = local_absolute(path("--models")?)?;
        let runtime = local_absolute(path("--ort")?)?;
        Some(
            ProductionModel::load(&models, &runtime)
                .map_err(|_| "verified offline model/runtime unavailable")?,
        )
    } else {
        None
    };
    let load_ms = start.elapsed().as_millis() as u64;
    let prepare = || {
        let mut report = match (&oracle, &mut model) {
            (Some(mentions), None) => session.diagnostic_exact_mentions(&input, mentions),
            (None, Some(engine)) => session.detect(&input, engine),
            _ => unreachable!(),
        }
        .map_err(status)?;
        let plan = session
            .prepare_review(&input, &mut report)
            .map_err(status)?;
        Ok::<_, &'static str>((report, plan))
    };
    let (analysis, trace) = if run_shadow {
        capture_for_shadow(&focus, prepare)
    } else {
        capture_with_focus(&focus, prepare)
    };
    let (report, plan) = analysis?;
    let observed = observations(&report, &plan);
    let decisions = plan.pending.len();
    let pending_identities = observed.iter().filter(|p| p.group.is_none()).count();
    let (result, mapping) = if decisions > 0 {
        ("review_required", None)
    } else {
        let mut approved = report.clone();
        let checked = approved
            .resolve_export_review(&input, &plan, &[], &report)
            .and_then(|_| session.rewrite(&input, approved));
        match checked {
            Ok(out) => ("rewritten_and_reversed", Some(out)),
            Err(error) => (status(error), None),
        }
    };
    let (cpu, peak) = process_usage();
    // Public report: schema allowlist. No source strings, aliases, offsets, group IDs,
    // file names, dataset IDs, fingerprints, paths, or human-entered free text.
    let identity_evidence = trace.identity_evidence.summary();
    let (shadow, incremental, shadow_summary) = if run_shadow {
        let mut retained = Vec::new();
        let mut pending = Vec::new();
        for m in observed.iter().filter(|m| shadow_category(m.category)) {
            if let Some(group) = m.group {
                retained.push((m.span, m.category, group));
            } else {
                pending.push((m.span, m.category));
            }
        }
        let shadow_start = Instant::now();
        let shadow_cpu = process_usage().0;
        let shadow = trace
            .identity_evidence
            .shadow_plan(body, &retained, &pending);
        let (after_cpu, after_peak) = process_usage();
        let shadow_wall_us = shadow_start.elapsed().as_micros() as u64;
        let incremental_start = Instant::now();
        let incremental = shadow.as_ref().map(|plan| {
            trace
                .identity_evidence
                .incremental_shadow(body, plan, &retained)
        });
        let incremental_wall_us = incremental_start.elapsed().as_micros() as u64;
        let shadow_summary = json!({
            "incremental": incremental.as_ref().map(|p|json!({
                "metrics":summarize_shadow(p,gold.as_ref(),&observed),
                "wall_us":incremental_wall_us,
                "reference_provenance":gold.as_ref().zip(shadow.as_ref()).map(|(g,s)|incremental_provenance(g,s,p)),
            })),
            "status": if shadow.is_some() { "observed" } else { "incomplete_evidence" },
            "metrics": shadow.as_ref().map(|p| summarize_shadow(p, gold.as_ref(), &observed)),
            "wall_us": shadow_wall_us,
            "cpu_us": after_cpu.zip(shadow_cpu).and_then(|(a,b)|a.checked_sub(b)),
            "process_peak_memory_bytes": after_peak,
        });
        (shadow, incremental, Some(shadow_summary))
    } else {
        (None, None, None)
    };
    // Always use the same frozen detection for both lexical projections.
    let lexical_inputs = || {
        let people: Vec<_> = observed
            .iter()
            .filter(|o| o.category == Category::Person)
            .map(|o| o.span)
            .collect();
        let other = coverage_spans(
            report
                .entities
                .iter()
                .chain(report.identifier_reviews())
                .filter(|d| d.category() != Category::Person)
                .map(|d| d.span())
                .collect(),
        );
        (people, other)
    };
    let lexical_summary = run_lexical.then(|| {
        let (people, blocked) = lexical_inputs();
        let start = Instant::now();
        let before = process_usage().0;
        // No reference spans, owners or labels are ever passed to the prototype.
        let evaluation = lexical::evaluate(body, &people, &blocked);
        let (after, peak) = process_usage();
        let wall_us = start.elapsed().as_micros() as u64;
        let union = coverage_spans(evaluation.edits.clone());
        let mut pending = [0usize; 3];
        for o in observed
            .iter()
            .filter(|o| o.category == Category::Person && o.group.is_none())
        {
            pending[name_coverage(body, o.span, &union) as usize] += 1;
        }
        json!({
            "counts": evaluation.counts,
            "historical_pending_person_projections": {
                "covered": pending[2], "partial": pending[1], "uncovered": pending[0],
            },
            "projection_wall_us": wall_us,
            "projection_cpu_us": after.zip(before).and_then(|(a,b)|a.checked_sub(b)),
            "process_peak_memory_bytes": peak,
            "reference_coverage": gold.as_ref().map(|g| score_lexical_projections(
                body, g, &observed, shadow.as_ref(), incremental.as_ref(), &evaluation.edits)),
        })
    });
    let mut lexical_reference = None;
    let exhaustive_summary = run_lexical.then(|| {
        let (people, blocked) = lexical_inputs();
        let start = Instant::now();
        let before = process_usage().0;
        let evaluation = lexical::evaluate_exhaustive(body, &people, &blocked);
        let (after, peak) = process_usage();
        let wall_us = start.elapsed().as_micros() as u64;
        let unified_start = Instant::now();
        let unified_before = process_usage().0;
        let unified: lexical::Unified = lexical::evaluate_unified(body, &people, &evaluation);
        let unified_after = process_usage().0;
        let unified_wall_us = unified_start.elapsed().as_micros() as u64;
        if private {
            lexical_reference = Some(json!({
                "choices": evaluation.edits.iter().map(|b|json!({"span":b})).collect::<Vec<_>>(),
                "roots": evaluation.accepted_root_components.iter().map(|(b,family)|json!({"span":b,"family":family})).collect::<Vec<_>>(),
                "unified_edits": unified.edits,
            }));
        }
        json!({
            "unified": {
                "counts": unified.counts,
                "projection_wall_us": unified_wall_us,
                "projection_cpu_us": unified_after.zip(unified_before).and_then(|(a,b)|a.checked_sub(b)),
                "reference_coverage": gold.as_ref().map(|g| score_lexical_projections(
                    body, g, &observed, shadow.as_ref(), incremental.as_ref(), &unified.edits)),
            },
            "counts": evaluation.counts,
            "projection_wall_us": wall_us,
            "projection_cpu_us": after.zip(before).and_then(|(a,b)|a.checked_sub(b)),
            "process_peak_memory_bytes": peak,
            "reference_coverage": gold.as_ref().map(|g| score_lexical_projections(
                body, g, &observed, shadow.as_ref(), incremental.as_ref(), &evaluation.edits)),
            "discovery_and_recovery": gold.as_ref().map(|g| exhaustive_reference(
                body, g, &trace, &people, &evaluation)),
        })
    });
    let ablations = ablation_full.then(|| {
        let (people, blocked) = lexical_inputs();
        let evidence = ablation_cli::Evidence::from(&trace, &report, oracle.is_some());
        ablation_cli::run(body, &people, &blocked, &evidence, combined)
    });
    let ablation_summary = ablations.as_ref().map(|plans| plans.iter().map(|(&mode, m)| {
        let reference_coverage = (m.value.counts["status"]=="ok").then(|| gold.as_ref().map(|g|
            score_lexical_projections(body,g,&observed,shadow.as_ref(),incremental.as_ref(),&m.value.edits)
        )).flatten();
        (mode,json!({"counts":m.value.counts,"projection_wall_us":m.wall_us,"projection_cpu_us":m.cpu_us,
            "reference_coverage":reference_coverage}))
    }).collect::<BTreeMap<_,_>>());
    let summary = json!({
        "schema_version": 1,
        "mode": if oracle.is_some() { "oracle" } else { "automatic" },
        "counts": {
            "identity_mentions": observed.len(),
            "identity_groups": observed.iter().filter_map(|m|m.group.map(|g|(m.category,g))).collect::<BTreeSet<_>>().len(),
            "automatic_substitutions_all_categories": report.entities.len(),
            "mandatory_decisions_all_categories": decisions,
            "mandatory_identity_decisions": pending_identities,
            "identity_decisions_per_100_identity_mentions": ratio(pending_identities*100,observed.len()),
            "neutral_masks_applied": 0,
            "verified_substitutions": mapping.as_ref().map(|m|m.substitution_count),
        },
        "stage_counts": trace.counts,
        "identity_evidence": identity_evidence,
        "shadow": shadow_summary,
        "lexical_experiment": lexical_summary,
        "lexical_exhaustive_experiment": exhaustive_summary,
        "lexical_ablations": ablation_summary,
        "v4_mask": combined.map(ablation_cli::Selection::names).unwrap_or_default(),
        "reference_scores": gold.as_ref().map(|g|score(g,&observed)),
        "strict_rewrite": result,
        "model_load_wall_ms": if oracle.is_some() { None } else { Some(load_ms) },
        "total_wall_ms": start.elapsed().as_millis() as u64,
        "total_cpu_us": cpu.zip(before_cpu).and_then(|(a,b)|a.checked_sub(b)),
        "process_peak_memory_bytes": peak,
    });
    write_json(&output, "identity-aggregate.json", &summary)?;
    if private {
        let private_value = json!({
            "schema_version": 1,
            "source": body,
            "trace": trace,
            "shadow_decisions": shadow.as_ref().map(|p| &p.decisions),
            "incremental_shadow_decisions": incremental.as_ref().map(|p| &p.decisions),
            "locally_rejected_review_candidates": identity_evidence.private_reproposals(),
            "retained": report.entities.iter().zip(&plan.proposed).map(|(d,p)|json!({
                "detection":d, "identity_group":p.group, "proposed_pseudonym":p.pseudonym,
            })).collect::<Vec<_>>(),
            "pending": report.identifier_reviews().iter().zip(&plan.pending).map(|(d,p)|json!({
                "detection":d, "decision":p,
            })).collect::<Vec<_>>(),
            "replacements": mapping.as_ref().map(|out| {
                let output = std::str::from_utf8(&out.bytes).expect("engine emits UTF-8");
                let output = output.strip_prefix('\u{feff}').unwrap_or(output);
                out.replacement_spans().iter().map(|d|json!({
                    "source":d.source,
                    "pseudonym":output.get(d.output.start..d.output.end),
                })).collect::<Vec<_>>()
            }),
            "lexical_reference": lexical_reference,
            "ablation_edits": ablations.as_ref().map(|plans| plans.iter().filter(|(_,m)|m.value.counts["status"]=="ok")
                .map(|(&k,m)|(k,&m.value.edits)).collect::<BTreeMap<_,_>>()),
            "summary": summary,
        });
        write_json(&output, "identity-private.json", &private_value)?;
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    if std::env::args_os().any(|arg| arg == "--help") {
        println!(
            "m73-identity-diagnostic --txt FILE --out PRIVATE_DIR [--private-report] [--shadow] [--lexical] [--gold JSON] [--focus JSON] (--models DIR --ort FILE | --oracle JSON)"
        );
        println!(
            "m73-identity-diagnostic --ablation-corpus PINNED_JSON --models DIR --ort FILE --out DIR [--ablation-full] [--v4-mask v1,v3]"
        );
        println!(
            "For a local TXT use --lexical --ablation-full to evaluate V1/V2/V3 independently."
        );
        return std::process::ExitCode::SUCCESS;
    }
    match run() {
        Ok(()) => {
            println!("Identity diagnostic completed. Reports written locally.");
            std::process::ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("Identity diagnostic stopped: {reason}.");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_boundaries_and_partial_fragments_are_distinct() {
        let gold: Gold=serde_json::from_value(json!({"mentions":[{"start":0,"end":10,"category":"person","owner":1},{"start":11,"end":14,"category":"person","owner":1}], "legal_negative":[{"start":15,"end":18}]})).unwrap();
        let make = |start, end, group| Observed {
            span: ByteSpan { start, end },
            category: Category::Person,
            group: Some(group),
        };
        let got = score(
            &gold,
            &[
                make(0, 4, 0),
                make(5, 10, 1),
                make(11, 14, 2),
                make(15, 18, 3),
            ],
        );
        assert_eq!(got["exact_typed_matches"], 1);
        assert_eq!(got["fragmented_references"], 1);
        assert_eq!(got["legal_negative_ranges_hit"], 1);
        assert_eq!(got["reference_same_owner_pairs_comparable"], 0);
        assert_eq!(got["reference_mentions_with_comparable_group"], 1);
    }
    #[test]
    fn only_comparable_pairs_count_and_tables_never_emit_owner_ids() {
        let gold: Gold=serde_json::from_value(json!({"mentions":[{"start":0,"end":1,"category":"person","owner":123456789},{"start":2,"end":3,"category":"person","owner":123456789},{"start":4,"end":5,"category":"person","owner":2},{"start":6,"end":7,"category":"person","owner":2}]})).unwrap();
        let make = |v, group| Observed {
            span: ByteSpan {
                start: v,
                end: v + 1,
            },
            category: Category::Person,
            group,
        };
        let got = score(
            &gold,
            &[
                make(0, Some(0)),
                make(2, Some(1)),
                make(4, Some(0)),
                make(6, None),
            ],
        );
        assert_eq!(got["incorrectly_split_pairs"], 1);
        assert_eq!(got["incorrectly_merged_pairs"], 1);
        assert_eq!(got["reference_mentions_with_comparable_group"], 3);
        assert!(!got.to_string().contains("123456789"));
    }
    #[test]
    fn projection_counts_full_partial_unknown_and_unannotated_separately() {
        let body = "Élie Durand, Nora, Ville.";
        let n = body.find("Nora").unwrap();
        let v = body.find("Ville").unwrap();
        let full = ByteSpan {
            start: 0,
            end: body.find(',').unwrap(),
        };
        let short = ByteSpan {
            start: n,
            end: n + 4,
        };
        let other = ByteSpan {
            start: v,
            end: v + 5,
        };
        let gold = Gold {
            mentions: vec![
                GoldMention {
                    start: 0,
                    end: full.end,
                    category: Category::Person,
                    owner: Some(1),
                },
                GoldMention {
                    start: short.start,
                    end: short.end,
                    category: Category::Person,
                    owner: None,
                },
            ],
            legal_negative: vec![other],
            components: vec![],
        };
        let lexical = [
            ByteSpan {
                start: 0,
                end: "Élie".len(),
            },
            short,
            other,
        ];
        let observed = [Observed {
            span: full,
            category: Category::Person,
            group: Some(0),
        }];
        let got = score_lexical_projections(body, &gold, &observed, None, None, &lexical);
        assert_eq!(got["reference_person_mentions"], 2);
        assert_eq!(got["reference_person_mentions_without_owner"], 1);
        assert_eq!(got["historical"]["full"], 1);
        assert_eq!(got["lexical"]["full"], 1);
        assert_eq!(got["lexical"]["partial"], 1);
        assert_eq!(got["lexical"]["annotated_legal_negative_touched"], 1);
        assert_eq!(got["lexical_fully_covered_previously_not_full"], 1);
        assert_eq!(got["lexical_not_full_previously_fully_covered"], 1);
        assert!(got["shadow_strict"].is_null());
        let joined = [
            lexical[0],
            ByteSpan {
                start: body.find("Durand").unwrap(),
                end: full.end,
            },
        ];
        assert_eq!(name_coverage(body, full, &joined), 2);
    }

    #[test]
    fn gold_rejects_split_utf8_offsets_and_overlaps() {
        let bad: Gold =
            serde_json::from_value(json!({"mentions":[{"start":1,"end":2,"category":"person"}]}))
                .unwrap();
        assert!(validate_gold(&bad, "é").is_err());
        let overlap: Gold=serde_json::from_value(json!({"mentions":[{"start":0,"end":2,"category":"person"}],"legal_negative":[{"start":0,"end":3}]})).unwrap();
        assert!(validate_gold(&overlap, "é!").is_err());
    }
}
