//! Evaluation only: aggregate results, no documents, pseudonyms, or raw predictions.
mod risk;

use anonym_core::{
    inference::direct::ProductionModel,
    txt::{ByteSpan, Category, TxtError, TxtSession},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    io::Write as _,
    path::Path,
    process::{Command, ExitCode},
    time::Instant,
};

#[derive(Deserialize)]
struct Corpus {
    version: u8,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    id: String,
    corpus: String,
    split: String,
    text: String,
    entities: Vec<Entity>,
    #[serde(default)]
    critical: bool,
    #[serde(default)]
    protected: Vec<ByteSpan>,
    #[serde(default)]
    identity: Vec<Mention>,
    #[serde(default)]
    expect_review: bool,
}
#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
struct Entity {
    #[serde(flatten)]
    span: ByteSpan,
    category: Category,
}
#[derive(Deserialize)]
struct Mention {
    #[serde(flatten)]
    span: ByteSpan,
    group: usize,
    token: usize,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
struct Causes {
    ignored: usize,
    partial_mask: usize,
    detected_not_replaced: usize,
    replacement_retains_surface: usize,
}

impl Causes {
    fn add(&mut self, rhs: Self) {
        self.ignored += rhs.ignored;
        self.partial_mask += rhs.partial_mask;
        self.detected_not_replaced += rhs.detected_not_replaced;
        self.replacement_retains_surface += rhs.replacement_retains_surface;
    }

    fn count(self) -> usize {
        self.ignored
            + self.partial_mask
            + self.detected_not_replaced
            + self.replacement_retains_surface
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
struct Counts {
    gold: usize,
    predicted: usize,
    exact: usize,
    overlap: usize,
    residual: usize,
    exported_gold: usize,
    #[serde(default)]
    literal_visible: usize,
    #[serde(default)]
    residual_causes: Causes,
}
impl Counts {
    fn add(&mut self, rhs: Self) {
        self.gold += rhs.gold;
        self.predicted += rhs.predicted;
        self.exact += rhs.exact;
        self.overlap += rhs.overlap;
        self.residual += rhs.residual;
        self.exported_gold += rhs.exported_gold;
        self.literal_visible += rhs.literal_visible;
        self.residual_causes.add(rhs.residual_causes);
    }
}
/// A gold occurrence identified only by its typed UTF-8 interval. A null
/// outcome means the document was not exported, not that it was protected.
#[derive(Serialize, Deserialize)]
struct GoldOccurrence {
    category: Category,
    #[serde(flatten)]
    span: ByteSpan,
    residual: Option<bool>,
    literal_visible: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct ResultRow {
    id: String,
    corpus: String,
    critical: bool,
    expected_review: bool,
    status: String,
    by_category: BTreeMap<Category, Counts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gold_occurrences: Option<Vec<GoldOccurrence>>,
    #[serde(default)]
    nir_profiles: BTreeMap<String, risk::NirCounts>,
    exact_restore: Option<bool>,
    dictionary_integrity: Option<bool>,
    retained_checks: usize,
    retention_errors: usize,
    identity_pairs: usize,
    identity_correct: usize,
    identity_merges: usize,
    identity_splits: usize,
    review_count: usize,
    detection_ms: f64,
    rewrite_ms: f64,
}
impl ResultRow {
    fn safe(&self) -> bool {
        if self.expected_review {
            return self.status == "review_required";
        }
        self.status == "exported"
            && self.exact_restore == Some(true)
            && self.dictionary_integrity == Some(true)
            && self.retention_errors == 0
            && self.identity_correct == self.identity_pairs
            && self
                .by_category
                .values()
                .all(|c| c.residual == 0 && c.residual_causes.count() == 0)
    }
}
#[derive(Serialize, Deserialize)]
struct Report {
    version: u8,
    profile: String,
    revision: String,
    corpus_sha256: Option<String>,
    os: String,
    arch: String,
    host: Option<String>,
    optimized: bool,
    available_cpus: Option<usize>,
    model_identity: BTreeMap<String, String>,
    process_ms: f64,
    model_load_ms: f64,
    peak_rss_bytes: Option<u64>,
    cpu_user_system_ticks: Option<u64>,
    cpu_ticks_per_second: Option<u64>,
    rows: Vec<ResultRow>,
}
fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match execute(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("M7: {message}");
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &[OsString]) -> Result<bool, &'static str> {
    match args.first().and_then(|v| v.to_str()) {
        Some("run") => {
            let [_, profile, corpus, model, runtime, json, md] = args else {
                return Err("run PROFILE CORPUS MODEL_DIR ORT_FILE OUT_JSON OUT_MD");
            };
            let report = run(
                profile.to_str().ok_or("invalid profile")?,
                Path::new(corpus),
                Path::new(model),
                Path::new(runtime),
            )?;
            let mut markdown = markdown(&report);
            let summary = machine_summary(&report);
            let fail = report.rows.iter().any(|r| {
                r.exact_restore == Some(false)
                    || r.dictionary_integrity == Some(false)
                    || r.status == "error"
                    || (r.critical && !r.safe())
            });
            let warn = report.rows.iter().any(|r| {
                !r.safe()
                    || r.by_category
                        .values()
                        .any(|c| c.exact != c.gold || c.exact != c.predicted)
            });
            let (verdict, reason) = if fail {
                (
                    "FAIL",
                    "Échec de traitement, d’intégrité ou d’un cas critique.",
                )
            } else if warn {
                (
                    "WARN",
                    "Écarts de détection ou sorties non sûres hors cas critiques ; voir les comptes.",
                )
            } else {
                ("PASS", "Tous les cas évalués satisfont leurs contrôles.")
            };
            markdown = format!("**{verdict}** : {reason}\n\n{markdown}");
            write_output(
                json,
                md,
                &serde_json::json!({"verdict": verdict, "reason": reason, "summary": summary, "report": report}),
                &markdown,
            )?;
            Ok(true)
        }
        Some("compare") => {
            let [_, base, candidate, json, md] = args else {
                return Err("compare BASE_JSON CANDIDATE_JSON OUT_JSON OUT_MD");
            };
            let read = |file| -> Result<Report, &'static str> {
                let v: serde_json::Value =
                    serde_json::from_slice(&fs::read(file).map_err(|_| "cannot read report")?)
                        .map_err(|_| "invalid report JSON")?;
                serde_json::from_value(v.get("report").cloned().ok_or("missing report")?)
                    .map_err(|_| "invalid report schema")
            };
            let (base, candidate) = (read(base)?, read(candidate)?);
            let comparison = compare(&base, &candidate)?;
            let ok = comparison["verdict"] != "FAIL";
            let md_text = format!(
                "# M7 : comparaison\n\n**{}** – {}\n\n| Mesure (micro exact) | Référence | Candidat | Δ absolu | Δ relatif |\n|---|---:|---:|---:|---:|\n{}\n\nRégressions : {}\n\nAméliorations : {}\n\n{}",
                comparison["verdict"].as_str().unwrap_or_default(),
                comparison["reason"].as_str().unwrap_or_default(),
                delta_rows(&comparison),
                as_id_list(&comparison["regressions"]),
                as_id_list(&comparison["improvements"]),
                markdown(&candidate)
            );
            write_output(json, md, &comparison, &md_text)?;
            Ok(ok)
        }
        _ => Err("commands: run, compare"),
    }
}

fn write_output(
    json_path: &OsString,
    md_path: &OsString,
    report: &serde_json::Value,
    text: &str,
) -> Result<(), &'static str> {
    if json_path == md_path {
        return Err("report paths must be different");
    }
    let encoded = serde_json::to_vec_pretty(report).map_err(|_| "invalid report")?;
    let mut json = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(json_path)
        .map_err(|_| "cannot create JSON report; choose a new path")?;
    let mut md = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(md_path)
        .map_err(|_| "cannot create Markdown report; choose a new path")?;
    json.write_all(&encoded)
        .and_then(|_| md.write_all(text.as_bytes()))
        .map_err(|_| "cannot write reports")
}

fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 120
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}
fn valid_span(text: &str, span: ByteSpan) -> bool {
    span.start < span.end && text.get(span.start..span.end).is_some()
}
fn run(
    profile: &str,
    corpus_path: &Path,
    model_dir: &Path,
    runtime: &Path,
) -> Result<Report, &'static str> {
    let started = Instant::now();
    if !matches!(profile, "smoke" | "regression" | "full" | "local-private") {
        return Err("unknown profile");
    }
    let private = profile == "local-private";
    if private && std::env::var_os("CI").is_some() {
        return Err("local-private is forbidden in CI");
    }
    let bytes = fs::read(corpus_path).map_err(|_| "cannot read corpus")?;
    let corpus: Corpus = serde_json::from_slice(&bytes).map_err(|_| "invalid corpus JSON")?;
    let mut ids = BTreeSet::new();
    if corpus.version != 1
        || corpus.cases.iter().any(|c| {
            !safe_id(&c.id)
                || !safe_id(&c.corpus)
                || !ids.insert(&c.id)
                || !matches!(c.split.as_str(), "regression" | "full")
                || c.text.starts_with('\u{feff}')
                || c.entities.iter().copied().collect::<BTreeSet<_>>().len() != c.entities.len()
                || c.entities
                    .iter()
                    .map(|e| e.span)
                    .chain(c.protected.iter().copied())
                    .chain(c.identity.iter().map(|m| m.span))
                    .any(|s| !valid_span(&c.text, s))
        })
    {
        return Err("invalid corpus version, identifiers, split or UTF-8 annotation");
    }
    let cases: Vec<_> = corpus
        .cases
        .iter()
        .filter(|c| match profile {
            "smoke" => c.split == "regression" && c.critical,
            "regression" => c.split == "regression",
            _ => true,
        })
        .collect();
    if cases.is_empty() {
        return Err("empty selected corpus");
    }
    let load_start = Instant::now();
    let mut production = ProductionModel::load(model_dir, runtime)
        .map_err(|_| "pinned production model/runtime could not load; no mock fallback")?;
    let model_load_ms = ms(load_start);
    let mut rows = Vec::new();
    for (index, case) in cases.into_iter().enumerate() {
        let mut row = assess(case, &mut production);
        if private {
            row.id = format!("local-{:06}", index + 1);
            row.corpus = "local-private".into();
            // The public qualification can carry source positions, but the
            // local-private report retains only its previous aggregate scope.
            row.gold_occurrences = None;
        }
        rows.push(row);
    }
    let process_ms = ms(started);
    let revision = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map_or_else(|| "unknown".into(), |s| s.trim().to_owned());
    let mut model_identity = BTreeMap::new();
    // The production loader already checks the weights and runtime against these pins.
    let integrity =
        fs::read(model_dir.join("integrity.json")).map_err(|_| "missing model manifest")?;
    model_identity.insert(
        "model_manifest_sha256".into(),
        format!("{:x}", Sha256::digest(integrity)),
    );
    let runtime = fs::read(runtime).map_err(|_| "cannot read runtime fingerprint")?;
    model_identity.insert(
        "ort_sha256".into(),
        format!("{:x}", Sha256::digest(runtime)),
    );
    let (ticks, ticks_per_second, rss) = process_stats();
    Ok(Report {
        version: 1,
        profile: profile.into(),
        revision,
        corpus_sha256: (!private).then(|| format!("{:x}", Sha256::digest(bytes))),
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        host: host_description(),
        optimized: !cfg!(debug_assertions),
        available_cpus: std::thread::available_parallelism().ok().map(|n| n.get()),
        model_identity,
        process_ms,
        model_load_ms,
        peak_rss_bytes: rss,
        cpu_user_system_ticks: ticks,
        cpu_ticks_per_second: ticks_per_second,
        rows,
    })
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1_000.0
}
fn host_description() -> Option<String> {
    std::env::var("PSEUDOCRAFT_BENCH_HOST")
        .ok()
        .and_then(|s| {
            let cleaned: String = s.chars().filter(|c| !c.is_control()).take(200).collect();
            (!cleaned.is_empty()).then_some(cleaned)
        })
        .or_else(|| {
            let cpu = fs::read_to_string("/proc/cpuinfo").ok()?;
            let (_, model) = cpu
                .lines()
                .find(|line| line.starts_with("model name"))?
                .split_once(':')?;
            Some(model.trim().to_owned())
        })
}
fn process_stats() -> (Option<u64>, Option<u64>, Option<u64>) {
    if !cfg!(target_os = "linux") {
        return (None, None, None);
    }
    let ticks = fs::read_to_string("/proc/self/stat").ok().and_then(|s| {
        let fields: Vec<_> = s.rsplit_once(')')?.1.split_whitespace().collect();
        Some(fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?)
    });
    let rate = Command::new("getconf")
        .arg("CLK_TCK")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok());
    let rss = fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines()
            .find_map(|s| s.strip_prefix("VmHWM:"))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
            .map(|n| n * 1024)
    });
    (ticks, rate, rss)
}

fn intersects(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

/// Each prediction and reference can count at most once, even on a split/join.
fn overlap_matches(gold: &[ByteSpan], predicted: &[ByteSpan]) -> usize {
    fn assign(
        g: usize,
        gold: &[ByteSpan],
        pred: &[ByteSpan],
        seen: &mut [bool],
        by_pred: &mut [Option<usize>],
    ) -> bool {
        for (i, &p) in pred.iter().enumerate() {
            if seen[i] || !intersects(gold[g], p) {
                continue;
            }
            seen[i] = true;
            if by_pred[i].is_none_or(|old| assign(old, gold, pred, seen, by_pred)) {
                by_pred[i] = Some(g);
                return true;
            }
        }
        false
    }
    let mut matched = vec![None; predicted.len()];
    for g in 0..gold.len() {
        assign(
            g,
            gold,
            predicted,
            &mut vec![false; predicted.len()],
            &mut matched,
        );
    }
    matched.iter().flatten().count()
}
fn fully_covered(
    span: ByteSpan,
    replacements: &[anonym_core::txt::ReplacementSpan],
    input: &str,
    output: &str,
) -> bool {
    let mut end = span.start;
    for r in replacements {
        if r.source.start <= end
            && r.source.end > end
            && input.get(r.source.start..r.source.end) != output.get(r.output.start..r.output.end)
        {
            end = r.source.end;
        }
    }
    end >= span.end
}

/// Search the actual artifact for the full annotated surface, ignoring case but not
/// punctuation or accents. A match wholly inside a replacement for a different
/// source span is not charged to this source occurrence (legitimate alias).
fn literal_visible(
    span: ByteSpan,
    replacements: &[anonym_core::txt::ReplacementSpan],
    input: &str,
    output: &str,
) -> bool {
    let Some(surface) = input.get(span.start..span.end) else {
        return false;
    };
    let Ok(search) = regex::RegexBuilder::new(&regex::escape(surface))
        .case_insensitive(true)
        .build()
    else {
        return false;
    };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let left_boundary = surface.chars().next().is_some_and(word);
    let right_boundary = surface.chars().next_back().is_some_and(word);
    search.find_iter(output).any(|hit| {
        if (left_boundary && output[..hit.start()].chars().next_back().is_some_and(word))
            || (right_boundary && output[hit.end()..].chars().next().is_some_and(word))
        {
            return false;
        }
        !replacements.iter().any(|r| {
            r.output.start <= hit.start()
                && hit.end() <= r.output.end
                && !intersects(r.source, span)
        })
    })
}

fn cause(
    span: ByteSpan,
    detected: bool,
    replacements: &[anonym_core::txt::ReplacementSpan],
    input: &str,
    output: &str,
) -> Causes {
    let own = replacements.iter().filter(|r| intersects(span, r.source));
    let any_replacement = own.clone().next().is_some();
    let any_changed = own.clone().any(|r| {
        input.get(r.source.start..r.source.end) != output.get(r.output.start..r.output.end)
    });
    let full = any_changed && fully_covered(span, replacements, input, output);
    if !full {
        return if any_changed {
            Causes {
                partial_mask: 1,
                ..Causes::default()
            }
        } else if any_replacement {
            Causes {
                replacement_retains_surface: 1,
                ..Causes::default()
            }
        } else if detected {
            Causes {
                detected_not_replaced: 1,
                ..Causes::default()
            }
        } else {
            Causes {
                ignored: 1,
                ..Causes::default()
            }
        };
    }
    let surface = &input[span.start..span.end];
    if own
        .filter_map(|r| output.get(r.output.start..r.output.end))
        .any(|replacement| {
            literal_visible(
                ByteSpan {
                    start: 0,
                    end: surface.len(),
                },
                &[],
                surface,
                replacement,
            )
        })
    {
        Causes {
            replacement_retains_surface: 1,
            ..Causes::default()
        }
    } else {
        Causes::default()
    }
}

// Severity for triage only, not a jurisdiction-specific assessment.
// Dates/locations/organizations are contextual outside an identity combination.
fn high_risk(c: Category) -> bool {
    matches!(
        c,
        Category::Nir
            | Category::Iban
            | Category::CreditCard
            | Category::BankAccount
            | Category::Passport
            | Category::DrivingLicence
            | Category::StudentId
            | Category::EmployeeId
    )
}

fn assess(case: &Case, engine: &mut ProductionModel) -> ResultRow {
    let mut row = ResultRow {
        id: case.id.clone(),
        corpus: case.corpus.clone(),
        critical: case.critical,
        expected_review: case.expect_review,
        status: "error".into(),
        by_category: BTreeMap::new(),
        gold_occurrences: Some(
            case.entities
                .iter()
                .map(|entity| GoldOccurrence {
                    category: entity.category,
                    span: entity.span,
                    residual: None,
                    literal_visible: None,
                })
                .collect(),
        ),
        nir_profiles: BTreeMap::new(),
        exact_restore: None,
        dictionary_integrity: None,
        retained_checks: case.protected.len(),
        retention_errors: 0,
        identity_pairs: case.identity.len() * case.identity.len().saturating_sub(1) / 2,
        identity_correct: 0,
        identity_merges: 0,
        identity_splits: 0,
        review_count: 0,
        detection_ms: 0.0,
        rewrite_ms: 0.0,
    };
    let occurrences = row.gold_occurrences.as_mut().expect("initialized above");
    occurrences.sort_unstable_by_key(|e| (e.category, e.span));
    for e in case.entities.iter().filter(|e| e.category == Category::Nir) {
        row.nir_profiles
            .entry(risk::nir_profile(&case.text[e.span.start..e.span.end]))
            .or_default()
            .annotated += 1;
    }
    let mut session = TxtSession::with_seed([0x31; 32]);
    let input = case.text.as_bytes();
    let t = Instant::now();
    let detection = session.detect(input, engine);
    row.detection_ms = ms(t);
    let Ok(detection) = detection else {
        return row;
    };
    row.review_count = detection.identifier_reviews().len();
    let mut gold = BTreeMap::<Category, Vec<ByteSpan>>::new();
    let mut predictions = BTreeMap::<Category, Vec<ByteSpan>>::new();
    for e in &case.entities {
        gold.entry(e.category).or_default().push(e.span);
    }
    for e in &detection.entities {
        predictions.entry(e.category()).or_default().push(e.span());
    }
    for &category in gold.keys().chain(predictions.keys()) {
        let g = gold.get(&category).map_or(&[][..], Vec::as_slice);
        let p = predictions.get(&category).map_or(&[][..], Vec::as_slice);
        row.by_category.insert(
            category,
            Counts {
                gold: g.len(),
                predicted: p.len(),
                exact: g.iter().filter(|s| p.contains(s)).count(),
                overlap: overlap_matches(g, p),
                ..Counts::default()
            },
        );
    }
    for e in case.entities.iter().filter(|e| e.category == Category::Nir) {
        if predictions
            .get(&Category::Nir)
            .is_some_and(|spans| spans.contains(&e.span))
        {
            row.nir_profiles
                .entry(risk::nir_profile(&case.text[e.span.start..e.span.end]))
                .or_default()
                .detected_exact += 1;
        }
    }
    let t = Instant::now();
    let result = session.rewrite(input, detection);
    row.rewrite_ms = ms(t);
    let artifact = match result {
        Ok(v) => v,
        Err(TxtError::ReviewRequired | TxtError::IdentityConflict) => {
            row.status = "review_required".into();
            return row;
        }
        Err(TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive) => {
            row.status = "guard_blocked".into();
            return row;
        }
        Err(_) => return row,
    };
    let Ok(output) = std::str::from_utf8(&artifact.bytes) else {
        return row;
    };
    row.status = "exported".into();
    row.exact_restore = Some(artifact.restore(output).plain_text == case.text);
    row.dictionary_integrity = Some(TxtSession::from_snapshot(session.snapshot()).is_ok_and(
        |restored| {
            let actual: BTreeMap<_, _> = restored
                .mappings()
                .map(|m| (m.pseudonym, (m.category, m.original)))
                .collect();
            let wanted: BTreeMap<_, _> = session
                .mappings()
                .map(|m| (m.pseudonym, (m.category, m.original)))
                .collect();
            actual == wanted
        },
    ));
    let replacements = artifact.replacement_spans();
    for (category, spans) in gold {
        let counters = row.by_category.entry(category).or_default();
        counters.exported_gold = spans.len();
        for span in spans {
            let detected = predictions.values().flatten().any(|&p| intersects(p, span));
            let not_covered = !fully_covered(span, replacements, &case.text, output);
            let visible = literal_visible(span, replacements, &case.text, output);
            let causes = cause(span, detected, replacements, &case.text, output);
            counters.residual += usize::from(not_covered);
            counters.literal_visible += usize::from(visible);
            counters.residual_causes.add(causes);
            let index = occurrences
                .binary_search_by_key(&(category, span), |e| (e.category, e.span))
                .expect("gold interval came from the same annotations");
            occurrences[index].residual = Some(not_covered || visible || causes.count() != 0);
            occurrences[index].literal_visible = Some(visible);
            if category == Category::Nir {
                let profile = row
                    .nir_profiles
                    .entry(risk::nir_profile(&case.text[span.start..span.end]))
                    .or_default();
                profile.exported += 1;
                profile.residual += usize::from(causes.count() != 0);
            }
        }
    }
    row.retention_errors = case
        .protected
        .iter()
        .filter(|&&p| replacements.iter().any(|r| intersects(r.source, p)))
        .count();
    let aliases: Vec<_> = case
        .identity
        .iter()
        .map(|m| {
            replacements
                .iter()
                .find(|r| r.source == m.span)
                .and_then(|r| output.get(r.output.start..r.output.end))
                .and_then(|s| s.split_whitespace().nth(m.token))
                .map(str::to_lowercase)
        })
        .collect();
    for (i, a) in case.identity.iter().enumerate() {
        for (j, b) in case.identity.iter().enumerate().skip(i + 1) {
            let (Some(left), Some(right)) = (&aliases[i], &aliases[j]) else {
                continue;
            };
            match (a.group == b.group, left == right) {
                (true, false) => row.identity_splits += 1,
                (false, true) => row.identity_merges += 1,
                _ => row.identity_correct += 1,
            }
        }
    }
    row
}

fn summarize<'a>(
    rows: impl Iterator<Item = &'a ResultRow>,
) -> (Counts, BTreeMap<Category, Counts>) {
    let mut counts = Counts::default();
    let mut categories = BTreeMap::<Category, Counts>::new();
    for row in rows {
        for (&category, &count) in &row.by_category {
            categories.entry(category).or_default().add(count);
            counts.add(count);
        }
    }
    (counts, categories)
}
fn ratio(a: usize, b: usize) -> Option<f64> {
    (b != 0).then(|| a as f64 / b as f64)
}
fn scores(c: Counts, tp: usize) -> [Option<f64>; 3] {
    [
        ratio(tp, c.predicted),
        ratio(tp, c.gold),
        ratio(2 * tp, c.predicted + c.gold),
    ]
}
fn pct(v: Option<f64>) -> String {
    v.map_or_else(|| "n/a".into(), |x| format!("{:.2} %", 100.0 * x))
}
fn macro_scores(categories: &BTreeMap<Category, Counts>, overlap: bool) -> [Option<f64>; 3] {
    std::array::from_fn(|i| {
        let values: Vec<_> = categories
            .values()
            .filter_map(|&c| scores(c, if overlap { c.overlap } else { c.exact })[i])
            .collect();
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    })
}
fn machine_summary(report: &Report) -> serde_json::Value {
    let metric = |rows: Vec<&ResultRow>| {
        let (all, categories) = summarize(rows.iter().copied());
        let exports = rows.iter().filter(|r| r.status == "exported").count();
        let blocked = rows
            .iter()
            .filter(|r| matches!(r.status.as_str(), "review_required" | "guard_blocked"))
            .count();
        let protected_exports = rows
            .iter()
            .filter(|r| {
                r.status == "exported"
                    && r.by_category
                        .values()
                        .all(|c| c.residual == 0 && c.residual_causes.count() == 0)
            })
            .count();
        let sensitive_exports = rows
            .iter()
            .filter(|r| {
                r.by_category
                    .iter()
                    .any(|(&category, c)| high_risk(category) && c.residual_causes.count() > 0)
            })
            .count();
        let mut outcomes = BTreeMap::<&str, usize>::new();
        for row in &rows {
            *outcomes.entry(row.status.as_str()).or_default() += 1;
        }
        let protection = serde_json::json!({"documents": rows.len(), "exports": exports, "blocked_for_review_or_guard": blocked,
            "protected_exports": protected_exports, "high_risk_residual_exports": sensitive_exports, "outcomes": outcomes,
            "export_fraction": ratio(exports, rows.len()), "blocked_fraction": ratio(blocked, rows.len()),
            "protected_fraction_of_exports": ratio(protected_exports, exports),
            "protected_fraction_of_all_documents": ratio(protected_exports, rows.len())});
        let category_scores = categories.iter().map(|(&category, &c)| {
            (category, serde_json::json!({"counts": c, "exact": scores(c, c.exact), "overlap": scores(c, c.overlap)}))
        }).collect::<BTreeMap<_,_>>();
        serde_json::json!({"documents": rows.len(), "counts": all,
            "exact_micro": scores(all,all.exact), "overlap_micro": scores(all,all.overlap),
            "exact_macro": macro_scores(&categories,false), "overlap_macro": macro_scores(&categories,true),
            "categories": category_scores, "protection": protection, "risk_v1": risk::summary(&rows)})
    };
    let by_corpus = report
        .rows
        .iter()
        .map(|x| x.corpus.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|name| {
            (
                name,
                metric(report.rows.iter().filter(|x| x.corpus == name).collect()),
            )
        })
        .collect::<BTreeMap<_, _>>();
    serde_json::json!({"overall":metric(report.rows.iter().collect()),"by_corpus":by_corpus,
        "score_order":["precision","recall","f1"]})
}
fn timing(rows: &[ResultRow]) -> (f64, f64) {
    let mut samples = rows
        .iter()
        .map(|r| r.detection_ms + r.rewrite_ms)
        .collect::<Vec<_>>();
    samples.sort_by(f64::total_cmp);
    (
        samples[(samples.len() - 1) / 2],
        samples[(95 * samples.len()).div_ceil(100) - 1],
    )
}
fn markdown(report: &Report) -> String {
    use std::fmt::Write;
    let (all, cats) = summarize(report.rows.iter());
    let mut text = String::new();
    let exports = report
        .rows
        .iter()
        .filter(|r| r.status == "exported")
        .count();
    let clean = report
        .rows
        .iter()
        .filter(|r| {
            r.status == "exported"
                && r.by_category
                    .values()
                    .all(|c| c.residual == 0 && c.residual_causes.count() == 0)
        })
        .count();
    let restores = report
        .rows
        .iter()
        .filter(|r| r.exact_restore == Some(true))
        .count();
    let expected_review = report.rows.iter().filter(|r| r.expected_review).count();
    let identity_correct: usize = report.rows.iter().map(|r| r.identity_correct).sum();
    let identity_pairs: usize = report.rows.iter().map(|r| r.identity_pairs).sum();
    let identity_splits: usize = report.rows.iter().map(|r| r.identity_splits).sum();
    let identity_merges: usize = report.rows.iter().map(|r| r.identity_merges).sum();
    let retained_checks: usize = report
        .rows
        .iter()
        .filter(|r| r.status == "exported")
        .map(|r| r.retained_checks)
        .sum();
    let retention_errors: usize = report.rows.iter().map(|r| r.retention_errors).sum();
    let (median, p95) = timing(&report.rows);
    let _ = writeln!(
        text,
        "# M7 : qualification {}\n\nRévision `{}` · {} {} · {} documents · {} mentions annotées\n\n- Exports automatiques : {exports}/{} ; sans mention annotée découverte : {clean}/{exports} ; mentions résiduelles : {}/{} sur les exports.\n- Restauration exacte : {restores}/{exports}. Revues attendues : {expected_review}. Identité : {identity_correct}/{identity_pairs} paires correctes, {identity_merges} fusions, {identity_splits} fragmentations.\n- Fragments utiles protégés : {} / {retained_checks}.\n- Chargement modèle : {:.1} ms ; traitement total : {:.1} ms ; médiane/p95 par document : {median:.1}/{p95:.1} ms.\n",
        report.profile,
        report.revision,
        report.os,
        report.arch,
        report.rows.len(),
        all.gold,
        report.rows.len(),
        all.residual,
        all.exported_gold,
        retained_checks - retention_errors,
        report.model_load_ms,
        report.process_ms
    );
    let severity_docs = report
        .rows
        .iter()
        .filter(|row| {
            row.by_category
                .iter()
                .any(|(&category, c)| high_risk(category) && c.residual_causes.count() > 0)
        })
        .count();
    let high: usize = cats
        .iter()
        .filter(|&(&c, _)| high_risk(c))
        .map(|(_, c)| c.residual_causes.count())
        .sum();
    let k = all.residual_causes;
    let _ = writeln!(
        text,
        "- Causes par mention sur les exports : {} ignorées, {} masquages partiels, {} détectées mais non substituées, {} surfaces retenues par la substitution.",
        k.ignored, k.partial_mask, k.detected_not_replaced, k.replacement_retains_surface
    );
    let _ = writeln!(
        text,
        "- Identifiants à forte sensibilité prédéfinie : {high} mentions insuffisamment couvertes dans {severity_docs}/{exports} exports."
    );
    let risks = risk::summary(&report.rows.iter().collect::<Vec<_>>());
    let _ = writeln!(
        text,
        "- Sans fuite critique annotée : {}/{} exports ; correction NIR seule (théorique) : {}/{} sans résidu, +{:.2} points.",
        risks["without_critical_residual"],
        exports,
        risks["counterfactual_protected_exports"],
        exports,
        risks["counterfactual_gain_exports_percentage_points"]
            .as_f64()
            .unwrap_or_default()
    );
    let literal_docs = report
        .rows
        .iter()
        .filter(|row| row.by_category.values().any(|c| c.literal_visible > 0))
        .count();
    let _ = writeln!(
        text,
        "- Surface originale entière retrouvée dans la sortie : {}/{}, dans {literal_docs}/{exports} exports (hors alias étrangers).",
        all.literal_visible, all.exported_gold
    );
    let cpu_seconds = report
        .cpu_user_system_ticks
        .zip(report.cpu_ticks_per_second)
        .filter(|&(_, rate)| rate > 0)
        .map(|(ticks, rate)| ticks as f64 / rate as f64);
    let warm = report
        .rows
        .iter()
        .skip(1)
        .map(|r| r.detection_ms + r.rewrite_ms)
        .sum::<f64>();
    let _ = writeln!(
        text,
        "- Hôte : {} ; CPU visibles : {:?} ; compilation optimisée : {}. CPU processus (s) : {:?} ; pic mémoire RSS (octets) : {:?}.",
        report.host.as_deref().unwrap_or("non renseigné"),
        report.available_cpus,
        report.optimized,
        cpu_seconds,
        report.peak_rss_bytes
    );
    let _ = writeln!(
        text,
        "- Premier document après chargement : {:.1} ms ; débit des {} suivants : {:?} docs/s. Les écarts de temps ne bloquent pas la CI.\n",
        report.rows[0].detection_ms + report.rows[0].rewrite_ms,
        report.rows.len() - 1,
        (warm > 0.0).then(|| (report.rows.len() - 1) as f64 * 1000.0 / warm)
    );
    let _ = writeln!(
        text,
        "| Corpus | Docs | Gold | TP exact | FP exact | FN exact | P exact | R exact | F1 exact | F1 partiel | Résidus / exposés |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    );
    let display = |c: Counts, label: &str, n: &str| {
        let [p, r, f] = scores(c, c.exact).map(pct);
        format!(
            "| {label} | {n} | {} | {} | {} | {} | {p} | {r} | {f} | {} | {}/{} |",
            c.gold,
            c.exact,
            c.predicted - c.exact,
            c.gold - c.exact,
            pct(scores(c, c.overlap)[2]),
            c.residual,
            c.exported_gold
        )
    };
    let _ = writeln!(
        text,
        "{}",
        display(all, "Micro", &report.rows.len().to_string())
    );
    for name in report
        .rows
        .iter()
        .map(|r| r.corpus.as_str())
        .collect::<BTreeSet<_>>()
    {
        let rows = report.rows.iter().filter(|r| r.corpus == name);
        let _ = writeln!(
            text,
            "{}",
            display(summarize(rows.clone()).0, name, &rows.count().to_string())
        );
    }
    let [p, r, f] = macro_scores(&cats, false).map(pct);
    let [po, ro, fo] = macro_scores(&cats, true).map(pct);
    let _ = writeln!(
        text,
        "\nMacro par catégorie ({} classes actives) : P {p}, R {r}, F1 {f} en exact ; P {po}, R {ro}, F1 {fo} en partiel.\n\n| Catégorie | Docs | Gold | TP exact | FP exact | FN exact | P exact | R exact | F1 exact | F1 partiel | Résidus / exposés |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
        cats.len()
    );
    for (category, c) in cats {
        let _ = writeln!(
            text,
            "{}",
            display(
                c,
                &format!("{category:?}"),
                &report
                    .rows
                    .iter()
                    .filter(|r| r.by_category.contains_key(&category))
                    .count()
                    .to_string()
            )
        );
    }
    text
}

fn compare(base: &Report, candidate: &Report) -> Result<serde_json::Value, &'static str> {
    if base.version != 1
        || candidate.version != 1
        || base.corpus_sha256 != candidate.corpus_sha256
        || base.profile != candidate.profile
        || base.optimized != candidate.optimized
        || base.os != candidate.os
        || base.arch != candidate.arch
        || base.corpus_sha256.is_none()
        || base.rows.is_empty()
        || !base
            .rows
            .iter()
            .map(|r| &r.id)
            .eq(candidate.rows.iter().map(|r| &r.id))
    {
        return Err(
            "incomparable reports: require identical public corpus, profile, cases and platform",
        );
    }
    let mut reg = Vec::new();
    let mut better = Vec::new();
    let mut hard = Vec::new();
    for (a, b) in base.rows.iter().zip(&candidate.rows) {
        let flags = a
            .by_category
            .keys()
            .chain(b.by_category.keys())
            .collect::<BTreeSet<_>>();
        let mut worse_category = false;
        let mut better_category = false;
        let worse = |x: Counts, y: Counts| {
            y.exact < x.exact
                || y.overlap < x.overlap
                || y.residual > x.residual
                || y.literal_visible > x.literal_visible
                || y.predicted.saturating_sub(y.exact) > x.predicted.saturating_sub(x.exact)
        };
        for category in flags {
            let old = a.by_category.get(category).copied().unwrap_or_default();
            let new = b.by_category.get(category).copied().unwrap_or_default();
            worse_category |= worse(old, new);
            better_category |= worse(new, old);
        }
        let regression = (a.safe() && !b.safe())
            || worse_category
            || b.identity_merges > a.identity_merges
            || b.retention_errors > a.retention_errors;
        if b.status == "error"
            || b.exact_restore == Some(false)
            || b.dictionary_integrity == Some(false)
            || (a.critical && ((a.safe() && regression) || b.identity_merges > a.identity_merges))
        {
            hard.push(&b.id);
        }
        if regression {
            reg.push(&b.id);
        }
        if (!a.safe() && b.safe())
            || better_category
            || b.identity_merges < a.identity_merges
            || b.retention_errors < a.retention_errors
        {
            better.push(&b.id);
        }
    }
    let model_differs = base.model_identity != candidate.model_identity;
    let (verdict, reason) = if !hard.is_empty() {
        ("FAIL", "Régression critique ou échec d’intégrité.")
    } else if !reg.is_empty() || model_differs {
        (
            "WARN",
            "Dégradation à examiner ou empreintes de modèles différentes.",
        )
    } else {
        ("PASS", "Aucune nouvelle régression détectée sur ce corpus.")
    };
    let (a, ac) = summarize(base.rows.iter());
    let (b, bc) = summarize(candidate.rows.iter());
    let delta = |x: Counts, y: Counts| {
        let old = scores(x, x.exact);
        let new = scores(y, y.exact);
        let metrics = ["précision", "rappel", "F1"]
            .into_iter()
            .zip(old.into_iter().zip(new))
            .map(|(label, (p, q))| {
                let d = p.zip(q).map(|(v, w)| w - v);
                serde_json::json!({"metric":label,"base":p,"candidate":q,"absolute":d,
                    "relative":d.zip(p).and_then(|(d,p)| (p != 0.0).then_some(d/p))})
            })
            .collect::<Vec<_>>();
        serde_json::json!({"baseline_counts":x,"candidate_counts":y,"metrics":metrics})
    };
    let category_deltas = ac
        .keys()
        .chain(bc.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|k| {
            (
                k,
                delta(
                    ac.get(&k).copied().unwrap_or_default(),
                    bc.get(&k).copied().unwrap_or_default(),
                ),
            )
        })
        .collect::<BTreeMap<_, _>>();
    Ok(
        serde_json::json!({"verdict":verdict,"reason":reason,"baseline":base.revision,"candidate":candidate.revision,
        "regressions":reg,"improvements":better,"blocking_cases":hard,"model_differs":model_differs,
        "documents":candidate.rows.len(),"micro":delta(a,b),"category_deltas":category_deltas}),
    )
}
fn as_id_list(v: &serde_json::Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}
fn delta_rows(v: &serde_json::Value) -> String {
    v["micro"]["metrics"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            format!(
                "| {} | {} | {} | {} | {} |",
                r["metric"].as_str().unwrap_or_default(),
                pct(r["base"].as_f64()),
                pct(r["candidate"].as_f64()),
                pct(r["absolute"].as_f64()),
                pct(r["relative"].as_f64())
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn span(start: usize, end: usize) -> ByteSpan {
        ByteSpan { start, end }
    }
    #[test]
    fn overlap_one_prediction_cannot_explain_two_gold_spans() {
        assert_eq!(overlap_matches(&[span(0, 3), span(4, 8)], &[span(1, 7)]), 1);
    }
    #[test]
    fn overlap_finds_maximum_not_first_greedy_assignment() {
        assert_eq!(
            overlap_matches(&[span(2, 6), span(0, 2)], &[span(1, 4), span(4, 6)]),
            2
        );
    }
    #[test]
    fn unchanged_alias_does_not_count_as_masking_at_its_source_position() {
        let changes = [anonym_core::txt::ReplacementSpan {
            source: span(0, 3),
            output: span(0, 3),
        }];
        assert!(!fully_covered(span(0, 3), &changes, "Eva", "Eva"));
        assert!(fully_covered(span(0, 3), &changes, "Eva", "Ada"));
        assert!(!fully_covered(span(0, 4), &changes, "Evaa", "Adaa"));
    }
    #[test]
    fn exact_surface_residual_ignores_alias_of_another_person_and_word_substrings() {
        let changes = [anonym_core::txt::ReplacementSpan {
            source: span(4, 8),
            output: span(4, 7),
        }];
        assert!(!literal_visible(span(0, 3), &changes, "Eva Noé", "Ada EVA"));
        assert!(!literal_visible(span(0, 3), &[], "Eva Noé", "Evaine"));
        assert!(literal_visible(span(0, 3), &[], "Eva Noé", "EVA !"));
    }
    #[test]
    fn residual_causes_distinguish_ignored_partial_and_retained() {
        let target = span(0, 5);
        let change = |source, output| anonym_core::txt::ReplacementSpan { source, output };
        assert_eq!(cause(target, false, &[], "Alice", "Alice").ignored, 1);
        assert_eq!(
            cause(target, true, &[], "Alice", "Alice").detected_not_replaced,
            1
        );
        assert_eq!(
            cause(
                target,
                true,
                &[change(span(0, 2), span(0, 2))],
                "Alice",
                "MNice"
            )
            .partial_mask,
            1
        );
        assert_eq!(
            cause(
                target,
                true,
                &[change(target, span(0, 5))],
                "Alice",
                "Alice"
            )
            .replacement_retains_surface,
            1
        );
        assert_eq!(
            cause(
                target,
                true,
                &[change(target, span(0, 7))],
                "Alice",
                "Alice !"
            )
            .replacement_retains_surface,
            1
        );
        assert_eq!(
            cause(target, true, &[change(target, span(0, 3))], "Alice", "Ada").count(),
            0
        );
    }
    #[test]
    fn unicode_gold_requires_byte_boundaries_and_no_touch_as_overlap() {
        assert!(valid_span("éà", span(0, 2)));
        assert!(!valid_span("éà", span(0, 1)));
        assert!(!intersects(span(0, 2), span(2, 4)));
    }
}
