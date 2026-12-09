//! Public pinned M7 campaign. Predictions and ordinal pairs stay inside the
//! process; output contains counts only. Experimental plans are not exports.
use super::*;
#[path = "campaign_v5.rs"]
mod v5_audit;
use ablation_cli::{Evidence, Selection};
use serde::Serialize;
use sha2::{Digest, Sha256};

const PIN: &str = "b39943b9630b5c0518bfbfa2076959809cd293c671bf6ddfa33f858617dd966f";
const IDS: &str = "ba7421557381db0159723f6a350f50c2595e668a5f3b091dc8b81401b4ecb027";
const COUNTS: [(&str, usize); 3] = [
    ("fr-pii-bench", 300),
    ("gretel-fr-finance", 443),
    ("openpii-fr", 2400),
];

#[derive(Deserialize)]
struct Corpus {
    version: u8,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    id: String,
    corpus: String,
    text: String,
    entities: Vec<GoldMention>,
    #[serde(default)]
    protected: Vec<ByteSpan>,
}
type Typed = (Category, ByteSpan);
type Groups = BTreeMap<Category, Vec<ByteSpan>>;

fn groups(rows: &[Typed]) -> Groups {
    let mut m: Groups = BTreeMap::new();
    for &(category, span) in rows {
        m.entry(category).or_default().push(span);
    }
    for spans in m.values_mut() {
        *spans = coverage_spans(std::mem::take(spans));
    }
    m
}

fn covered(text: &str, g: &GoldMention, m: &Groups) -> u8 {
    let Some(spans) = m.get(&g.category) else {
        return 0;
    };
    if g.category == Category::Person {
        return name_coverage(text, g.span(), spans);
    }
    if spans.iter().any(|b| b.start <= g.start && b.end >= g.end) {
        2
    } else if spans.iter().any(|&b| overlap(b, g.span())) {
        1
    } else {
        0
    }
}

#[derive(Default, Serialize)]
struct Scored {
    reference: u64,
    predicted: u64,
    exact: u64,
    false_positive_exact: u64,
    false_negative_exact: u64,
    full: u64,
    partial: u64,
    uncovered: u64,
    newly_full_vs_v0: u64,
    newly_not_full_vs_v0: u64,
    newly_full_vs_historical: u64,
    newly_not_full_vs_historical: u64,
}
impl Scored {
    fn json(&self) -> Value {
        let mut v = serde_json::to_value(self).expect("counts are serializable");
        let p = (self.predicted != 0).then(|| self.exact as f64 / self.predicted as f64);
        let r = (self.reference != 0).then(|| self.exact as f64 / self.reference as f64);
        let f = (self.predicted + self.reference != 0)
            .then(|| 2.0 * self.exact as f64 / (self.predicted + self.reference) as f64);
        v["precision_exact"] = json!(p);
        v["recall_exact"] = json!(r);
        v["f1_exact"] = json!(f);
        v
    }
}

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

struct Projection {
    ranges: Vec<Typed>,
    wall_us: u64,
    cpu_us: Option<u64>,
    roundtrip: bool,
    overlap: usize,
}

#[derive(Default)]
struct Totals {
    executions: u64,
    manual_documents: u64,
    pending_fully_projected: u64,
    critical: u64,
    roundtrip: u64,
    wall_us: u64,
    cpu_us: Option<u64>,
    overlap: u64,
    protected: u64,
    categories: BTreeMap<Category, Scored>,
}

impl Totals {
    fn record(
        &mut self,
        case: &Case,
        p: &Projection,
        historical: &Groups,
        v0: &Groups,
        pending: &[Typed],
        review_required: bool,
    ) {
        self.executions += 1;
        self.manual_documents += u64::from(review_required);
        self.roundtrip += u64::from(p.roundtrip);
        self.cpu_us = match (self.executions, self.cpu_us, p.cpu_us) {
            (1, _, new) => new,
            (_, Some(old), Some(new)) => old.checked_add(new),
            _ => None,
        };
        self.wall_us += p.wall_us;
        self.overlap += p.overlap as u64;
        let predicted: BTreeSet<_> = p.ranges.iter().copied().collect();
        let actual: BTreeSet<_> = case
            .entities
            .iter()
            .map(|g| (g.category, g.span()))
            .collect();
        let model = groups(&p.ranges);
        for &value in &predicted {
            let cat = self.categories.entry(value.0).or_default();
            cat.predicted += 1;
            if actual.contains(&value) {
                cat.exact += 1
            } else {
                cat.false_positive_exact += 1
            }
        }
        let mut risky = false;
        for g in &case.entities {
            let cat = self.categories.entry(g.category).or_default();
            cat.reference += 1;
            if !predicted.contains(&(g.category, g.span())) {
                cat.false_negative_exact += 1;
            }
            let state = covered(&case.text, g, &model);
            match state {
                2 => cat.full += 1,
                1 => cat.partial += 1,
                _ => cat.uncovered += 1,
            }
            let c = state == 2;
            let old = covered(&case.text, g, historical) == 2;
            let reference = covered(&case.text, g, v0) == 2;
            cat.newly_full_vs_historical += u64::from(c && !old);
            cat.newly_not_full_vs_historical += u64::from(!c && old);
            cat.newly_full_vs_v0 += u64::from(c && !reference);
            cat.newly_not_full_vs_v0 += u64::from(!c && reference);
            risky |= high_risk(g.category) && !c;
        }
        self.critical += u64::from(risky);
        self.protected += case
            .protected
            .iter()
            .filter(|&&b| predicted.iter().any(|&(_, p)| overlap(p, b)))
            .count() as u64;
        self.pending_fully_projected += pending
            .iter()
            .filter(|&&(category, span)| {
                category == Category::Person
                    && covered(
                        &case.text,
                        &GoldMention {
                            start: span.start,
                            end: span.end,
                            category,
                            owner: None,
                        },
                        &model,
                    ) == 2
            })
            .count() as u64;
    }

    fn json(&self) -> Value {
        json!({
            "executions":self.executions,
            "actual_review_documents":self.manual_documents,
            "pending_person_fully_projected":self.pending_fully_projected,
            "documents_with_critical_projection_residual":self.critical,
            "memory_roundtrip_exact":self.roundtrip,
            "projection_wall_us":self.wall_us,
            "projection_cpu_us":self.cpu_us,
            "other_category_overlaps":self.overlap,
            "protected_ranges_touched":self.protected,
            "by_category":self.categories.iter().map(|(k,v)| (k,v.json())).collect::<BTreeMap<_,_>>(),
        })
    }
}

fn verify_case(case: &Case) -> bool {
    let valid = |s: ByteSpan| s.start < s.end && case.text.get(s.start..s.end).is_some();
    !case.text.starts_with('\u{feff}')
        && !case.text.contains('\0')
        && case.text.len() as u64 <= MAX_TEXT
        && case.entities.iter().all(|e| valid(e.span()))
        && case.protected.iter().copied().all(valid)
        && case
            .entities
            .iter()
            .map(|g| (g.category, g.span()))
            .collect::<BTreeSet<_>>()
            .len()
            == case.entities.len()
}

pub(super) fn run(
    input: &Path,
    models: &Path,
    ort: &Path,
    output: &Path,
    full: bool,
    combined: Option<Selection>,
    run_v5: bool,
) -> Outcome<()> {
    let bytes = read_local(input, 128 * 1024 * 1024)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    if digest != PIN {
        return Err("unverified corpus: only the pinned public 3143 texts are accepted");
    }
    let corpus: Corpus = serde_json::from_slice(&bytes).map_err(|_| "invalid pinned corpus")?;
    let ids: BTreeSet<_> = corpus.cases.iter().map(|c| c.id.as_str()).collect();
    let mut id_hasher = Sha256::new();
    for id in &ids {
        id_hasher.update(id.as_bytes());
        id_hasher.update(b"\n");
    }
    let ids_digest = format!("{:x}", id_hasher.finalize());
    let sizes: BTreeMap<_, _> = COUNTS.into_iter().collect();
    if corpus.version != 1
        || ids_digest != IDS
        || ids.len() != 3143
        || corpus.cases.len() != 3143
        || sizes
            .iter()
            .any(|(name, n)| corpus.cases.iter().filter(|c| c.corpus == *name).count() != *n)
        || corpus.cases.iter().any(|c| !verify_case(c))
    {
        return Err("pinned corpus failed validation");
    }
    let models = local_absolute(models)?;
    let ort = local_absolute(ort)?;
    let output = output_directory(output)?;
    let cpu_start = process_usage().0;
    let start = Instant::now();
    let mut engine =
        ProductionModel::load(&models, &ort).map_err(|_| "verified model/runtime unavailable")?;
    let model_load_wall_ms = start.elapsed().as_millis() as u64;
    let mut totals: BTreeMap<&str, Totals> = BTreeMap::new();
    let mut per_corpus: BTreeMap<&str, BTreeMap<&str, Totals>> = BTreeMap::new();
    let mut pipeline_runs = [
        v5_audit::Runs::default(),
        v5_audit::Runs::default(),
        v5_audit::Runs::default(),
    ];
    let mut pipeline_comparison = v5_audit::PairedRuns::default();
    let mut historical_only = v5_audit::Transitions::default();
    let mut v0_only = v5_audit::Transitions::default();
    let mut v2_pipeline_conflicts = v5_audit::Conflicts::default();
    let mut exported = 0u64;
    let mut review = 0u64;
    let mut guard_blocked = 0u64;
    let mut critical_exports = 0u64;
    let mut n_error = 0u64;
    for case in &corpus.cases {
        let input = case.text.as_bytes();
        let mut session = TxtSession::with_seed([0x31; 32]);
        let ((raw, report, plan), trace) = {
            let (result, trace) = capture_with_focus(&[], || {
                let mut report = session.detect(input, &mut engine).map_err(status)?;
                let raw = report.clone();
                let plan = session.prepare_review(input, &mut report).map_err(status)?;
                Ok::<_, &'static str>((raw, report, plan))
            });
            (result?, trace)
        };
        let hist: Vec<_> = report
            .entities
            .iter()
            .map(|d| (d.category(), d.span()))
            .collect();
        let pending: Vec<_> = report
            .identifier_reviews()
            .iter()
            .map(|d| (d.category(), d.span()))
            .collect();
        let other: Vec<_> = hist
            .iter()
            .copied()
            .filter(|(c, _)| *c != Category::Person)
            .collect();
        let blocked = coverage_spans(
            hist.iter()
                .chain(&pending)
                .filter_map(|&(c, s)| (c != Category::Person).then_some(s))
                .collect(),
        );
        let people: Vec<_> = hist
            .iter()
            .chain(&pending)
            .filter_map(|&(c, s)| (c == Category::Person).then_some(s))
            .collect();
        let hstart = Instant::now();
        let hcpu = process_usage().0;
        // Match the historical M7 qualification route and fixed seed.
        // Do not simulate acceptance or use a prepared lexical plan here.
        let hround =
            match session.rewrite(input, raw.clone()) {
                Ok(out) => {
                    if let Ok(rendered) = std::str::from_utf8(&out.bytes) {
                        exported += 1;
                        let actual = coverage_spans(
                            out.replacement_spans()
                                .iter()
                                .filter_map(|r| {
                                    (case.text.get(r.source.start..r.source.end)
                                        != rendered.get(r.output.start..r.output.end))
                                    .then_some(r.source)
                                })
                                .collect(),
                        );
                        critical_exports +=
                            u64::from(case.entities.iter().filter(|g| high_risk(g.category)).any(
                                |g| !actual.iter().any(|b| b.start <= g.start && b.end >= g.end),
                            ));
                        out.restore(rendered).plain_text == case.text
                    } else {
                        n_error += 1;
                        false
                    }
                }
                Err(TxtError::ReviewRequired | TxtError::IdentityConflict) => {
                    review += 1;
                    false
                }
                Err(TxtError::UnmaskedCritical | TxtError::UnmaskedSensitive) => {
                    guard_blocked += 1;
                    false
                }
                Err(_) => {
                    n_error += 1;
                    false
                }
            };
        let history = Projection {
            ranges: hist,
            wall_us: hstart.elapsed().as_micros() as u64,
            cpu_us: process_usage()
                .0
                .zip(hcpu)
                .and_then(|(a, b)| a.checked_sub(b)),
            roundtrip: hround,
            overlap: 0,
        };
        let projection = |p: &[ByteSpan], wall_us, cpu_us, roundtrip| Projection {
            ranges: other
                .iter()
                .copied()
                .chain(p.iter().map(|&s| (Category::Person, s)))
                .collect(),
            overlap: p
                .iter()
                .filter(|&&s| blocked.iter().any(|&b| overlap(b, s)))
                .count(),
            wall_us,
            cpu_us,
            roundtrip,
        };
        let start = Instant::now();
        let cpu = process_usage().0;
        let exhaustive = lexical::evaluate_exhaustive(&case.text, &people, &blocked);
        if exhaustive.counts["status"] != "ok" {
            return Err("exhaustive projection did not execute");
        }
        let exp = projection(
            &exhaustive.edits,
            start.elapsed().as_micros() as u64,
            process_usage()
                .0
                .zip(cpu)
                .and_then(|(a, b)| a.checked_sub(b)),
            exhaustive.counts["exact_roundtrip"] == true,
        );
        let start = Instant::now();
        let cpu = process_usage().0;
        let baseline = lexical::evaluate_unified(&case.text, &people, &exhaustive);
        if baseline.counts["status"] != "ok" {
            return Err("V0 projection did not execute");
        }
        let v0 = projection(
            &baseline.edits,
            exp.wall_us + start.elapsed().as_micros() as u64,
            process_usage()
                .0
                .zip(cpu)
                .and_then(|(a, b)| a.checked_sub(b))
                .zip(exp.cpu_us)
                .and_then(|(a, b)| a.checked_add(b)),
            baseline.counts["exact_roundtrip"] == true,
        );
        let historic_groups = groups(&history.ranges);
        let v0_groups = groups(&v0.ranges);
        let mut record = |mode, p: &Projection| {
            totals.entry(mode).or_default().record(
                case,
                p,
                &historic_groups,
                &v0_groups,
                &pending,
                !plan.pending.is_empty(),
            );
            per_corpus
                .entry(mode)
                .or_default()
                .entry(case.corpus.as_str())
                .or_default()
                .record(
                    case,
                    p,
                    &historic_groups,
                    &v0_groups,
                    &pending,
                    !plan.pending.is_empty(),
                );
        };
        record("historical", &history);
        record("exhaustive", &exp);
        record("v0", &v0);
        let compared = if run_v5 {
            let historical_people: Vec<_> = history
                .ranges
                .iter()
                .copied()
                .filter_map(|(c, s)| (c == Category::Person).then_some(s))
                .collect();
            let pending_spans: Vec<_> = pending.iter().map(|&(_, s)| s).collect();
            let start5 = Instant::now();
            let cpu5 = process_usage().0;
            let v5 = lexical::evaluate_v5(
                &case.text,
                &baseline,
                &historical_people,
                &blocked,
                &pending_spans,
            );
            if v5.counts["status"] != "ok"
                || v5.counts["exact_roundtrip"] != true
                || v5.counts["whole_historical_person_fallbacks"].as_u64()
                    != Some(v5.fallback.len() as u64)
            {
                return Err("V5 plan or ledger invalid");
            }
            let p5 = projection(
                &v5.edits,
                v0.wall_us + start5.elapsed().as_micros() as u64,
                process_usage()
                    .0
                    .zip(cpu5)
                    .and_then(|(a, b)| a.checked_sub(b))
                    .zip(v0.cpu_us)
                    .and_then(|(a, b)| a.checked_add(b)),
                true,
            );
            let final_groups = groups(&p5.ranges);
            let all5 = coverage_spans(p5.ranges.iter().map(|&(_, s)| s).collect());
            // Use a clean initial dictionary, not the one advanced by the M7 legacy comparison above.
            let initial = TxtSession::with_seed([0x31; 32]);
            let p =
                pipeline::compare_files(&initial, input, &raw, &baseline.edits, &v5.edits, &output);
            if [&p.historical, &p.v0, &p.v5].iter().any(|arm| {
                arm.summary["approval_supplied"] != false
                    || arm.summary["published"] != (arm.disposition == "written")
            }) {
                return Err("guarded experiment arm did not attest its disposition");
            }
            pipeline_comparison.record(case, &p);
            for (record, arm) in pipeline_runs.iter_mut().zip([&p.historical, &p.v0, &p.v5]) {
                record.record(case, arm);
            }
            for g in case
                .entities
                .iter()
                .filter(|g| g.category == Category::Person)
            {
                let old = covered(&case.text, g, &historic_groups) == 2;
                let zero = covered(&case.text, g, &v0_groups) == 2;
                if old != zero {
                    let stat = if old {
                        &mut historical_only
                    } else {
                        &mut v0_only
                    };
                    stat.record(
                        &case.text,
                        g.span(),
                        covered(&case.text, g, &final_groups),
                        name_coverage(&case.text, g.span(), &all5),
                        &p,
                    );
                }
            }
            record("v5", &p5);
            Some(p)
        } else {
            None
        };
        if full {
            let evidence = Evidence::from(&trace, &report, false);
            for (name, m) in ablation_cli::run(&case.text, &people, &blocked, &evidence, combined) {
                if m.value.counts["status"] != "ok" || m.value.counts["native_execution"] != true {
                    return Err("an ablation did not execute on complete independent evidence");
                }
                if name == "v2"
                    && let Some(p) = &compared
                {
                    for &s in m
                        .value
                        .edits
                        .iter()
                        .filter(|&&s| blocked.iter().any(|&b| overlap(b, s)))
                    {
                        v2_pipeline_conflicts.record(&case.text, s, p);
                    }
                }
                record(
                    name,
                    &projection(
                        &m.value.edits,
                        m.wall_us,
                        m.cpu_us,
                        m.value.counts["exact_roundtrip"] == true,
                    ),
                );
            }
        }
    }
    let (end_cpu, peak) = process_usage();
    let modes: BTreeMap<_, _> = totals
        .iter()
        .map(|(&mode, t)| {
            let mut v = t.json();
            v["execution_label"] = json!(mode);
            v["by_corpus"] = json!(
                per_corpus[mode]
                    .iter()
                    .map(|(&n, t)| (n, t.json()))
                    .collect::<BTreeMap<_, _>>()
            );
            (mode, v)
        })
        .collect();
    let mut report = json!({
        "schema_version":1,"corpus_sha256":digest,"case_count":corpus.cases.len(),"corpus_totals":sizes,
        "mode_executions":totals.iter().map(|(&n,t)|(n,t.executions)).collect::<BTreeMap<_,_>>(),
        "roundtrip_exact":totals.iter().map(|(&n,t)|(n,t.roundtrip)).collect::<BTreeMap<_,_>>(),
        "modes":modes,"v4_mask":combined.map(Selection::names).unwrap_or_default(),
        "shared":{
            "document_set_sha256":ids_digest,"model_load_wall_ms":model_load_wall_ms,
            "peak_process_bytes":peak,"total_cpu_us":end_cpu.zip(cpu_start).and_then(|(a,b)|a.checked_sub(b)),
            "legacy_exported":exported,"legacy_review_blocked":review,"legacy_guard_blocked":guard_blocked,
            "legacy_exports_with_critical_residual":critical_exports,"technical_errors":n_error,
        }
    });
    if run_v5 {
        let [history, v0, v5] = pipeline_runs;
        report["pipeline"] = json!({"historical":history,"v0":v0,"v5":v5});
        report["pipeline_comparison"] = json!(pipeline_comparison);
        report["transitions_v5"] = json!({"historical_only":historical_only,"v0_only":v0_only});
        report["v2_conflicts_in_pipeline"] = json!(v2_pipeline_conflicts);
        report["username_witnesses"] = json!(v5_audit::witnesses(&mut engine, &output)?);
    }
    write_json(&output, "lexical-campaign.json", &report)
}
