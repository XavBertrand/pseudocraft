//! Developer-only local TXT diagnostic. Never writes an export or a case dictionary.
use anonym_core::{
    inference::direct::ProductionModel,
    txt::{
        ByteSpan, Category, DetectionReport, ExactIdentityMention, ReviewPlan, TxtError,
        TxtSession, identity_diagnostics::capture_with_focus,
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
    if gold.mentions.len() + gold.legal_negative.len() > MAX_ANNOTATIONS {
        return Err("too many annotations");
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

fn status(error: TxtError) -> &'static str {
    match error {
        TxtError::ReviewRequired => "review_required",
        TxtError::UnmaskedCritical => "unmasked_critical",
        TxtError::UnmaskedSensitive => "unmasked_sensitive",
        TxtError::Integrity | TxtError::IntegrityAt(_) => "integrity",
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

fn run() -> Outcome<()> {
    let mut args = BTreeMap::new();
    let mut input = std::env::args_os().skip(1);
    let mut private = false;
    while let Some(flag) = input.next() {
        if flag == "--private-report" && !private {
            private = true;
            continue;
        }
        let flag = flag.to_str().ok_or("invalid flag")?;
        if !matches!(
            flag,
            "--txt" | "--out" | "--models" | "--ort" | "--gold" | "--oracle" | "--focus"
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
    let (analysis, trace) = capture_with_focus(&focus, || {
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
    });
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
            "summary": summary,
        });
        write_json(&output, "identity-private.json", &private_value)?;
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    if std::env::args_os().any(|arg| arg == "--help") {
        println!(
            "m73-identity-diagnostic --txt FILE --out PRIVATE_DIR [--private-report] [--gold JSON] [--focus JSON] (--models DIR --ort FILE | --oracle JSON)"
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
    fn gold_rejects_split_utf8_offsets_and_overlaps() {
        let bad: Gold =
            serde_json::from_value(json!({"mentions":[{"start":1,"end":2,"category":"person"}]}))
                .unwrap();
        assert!(validate_gold(&bad, "é").is_err());
        let overlap: Gold=serde_json::from_value(json!({"mentions":[{"start":0,"end":2,"category":"person"}],"legal_negative":[{"start":0,"end":3}]})).unwrap();
        assert!(validate_gold(&overlap, "é!").is_err());
    }
}
