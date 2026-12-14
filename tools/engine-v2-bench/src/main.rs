#![forbid(unsafe_code)]

mod convergence;
mod evaluate;
use evaluate::{Gold, Quality, Row};
use pseudocraft_engine::{
    Document, Kind, NativeEvidence, ProtectionMandate, Sensitivity, Source, analyze_with_mandates,
    business_category as category,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const FROZEN: &str = "02b698c3ee0b527964795bfaa88ba7e6f7cff5a7";
const DOC_IDS: [&str; 6] = ["ACC-01", "ACC-02", "ACC-03", "ACC-04", "ACC-05", "ACC-06"];
const MANIFEST: &str = include_str!("../../../benchmarks/legal-fr-acceptance-v2/manifest.json");
const DEFAULT_CAPTURE: &str = "benchmarks/core-v2/captures/s2-acceptance-v2.json";
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
struct Manifest {
    documents: Vec<ManifestDocument>,
}

#[derive(Deserialize)]
struct ManifestDocument {
    id: String,
    sha256: String,
    ground_truth_sha256: String,
    words: usize,
}

#[derive(Debug, Deserialize)]
struct Entity {
    start: usize,
    end: usize,
    label: String,
    source: String,
    score: Option<f64>,
}

impl Entity {
    fn row(&self) -> Row<'_> {
        Row {
            start: self.start,
            end: self.end,
            category: category(&self.label),
        }
    }
}

#[derive(Deserialize)]
struct Capture {
    version: u32,
    revision: String,
    profile: String,
    scope: String,
    coordinates: String,
    corpus_manifest_sha256: String,
    model_provenance: Value,
    documents: Vec<CapturedDocument>,
}

#[derive(Deserialize)]
struct CapturedDocument {
    id: String,
    source_sha256: String,
    source_bytes: usize,
    entities: Vec<Entity>,
    projected_neural: Vec<Entity>,
    neural: Vec<Entity>,
    observations: EvidenceLedger,
    windows_examined: usize,
    neural_passes: usize,
    historical_replay: Historic,
    parity: Parity,
    timings_us: Value,
}

#[derive(Deserialize)]
struct EvidenceLedger {
    availability: String,
    observations: Vec<CapturedEvidence>,
}

#[derive(Deserialize)]
struct CapturedEvidence {
    start: usize,
    end: usize,
    proposed_label: String,
    effective_label: Option<String>,
    native_score: Option<f64>,
    source: String,
    source_instance: Option<String>,
    route: String,
    admission: String,
    reason: String,
    arbitration: String,
    reference: EvidenceReference,
}

#[derive(Deserialize)]
struct EvidenceReference {
    detection_result_id: String,
    observation_id: String,
}

impl CapturedEvidence {
    fn to_native<'a>(&self, doc: &'a Document) -> Result<NativeEvidence<'a>> {
        let source = match self.source.as_str() {
            "initial_detector" => Source::Neural,
            "regex_builtin" => Source::Rule,
            _ => return Err("unrecognized native evidence source or score domain".into()),
        };
        let mut observation = doc.observe(
            doc.span(self.start, self.end)?,
            kind(&self.proposed_label),
            source,
            self.native_score,
        )?;
        observation.label = Some(self.proposed_label.clone());
        observation.provenance = Some(self.source.clone());
        Ok(NativeEvidence {
            observation,
            effective_label: self.effective_label.clone(),
            source_instance: self.source_instance.clone(),
            route: self.route.clone(),
            admission: self.admission.clone(),
            reason: self.reason.clone(),
            arbitration: self.arbitration.clone(),
            result_id: self.reference.detection_result_id.clone(),
            observation_id: self.reference.observation_id.clone(),
        })
    }
}

#[derive(Deserialize, serde::Serialize)]
struct Historic {
    status: String,
    #[serde(default)]
    automatic: Vec<HistoricRow>,
    #[serde(default)]
    pending: Vec<HistoricRow>,
    review_count: Option<usize>,
    prepared_automatic_count: Option<usize>,
    reason: Option<String>,
}

#[derive(Deserialize, serde::Serialize)]
struct HistoricRow {
    start: usize,
    end: usize,
    category: String,
    #[serde(default)]
    source: Option<String>,
}

// Admission authority is the pinned product's independent Rule + mandatory
// export category, not a heuristic inferred from a neutral model label.
// Keep this boundary identical to S2 02b698c's Category::requires_masking.
fn historic_mandates<'a>(doc: &'a Document, h: &Historic) -> Result<Vec<ProtectionMandate<'a>>> {
    if h.status != "ready" {
        return Err("unavailable pinned independent protection ledger".into());
    }
    h.automatic
        .iter()
        .filter(|r| {
            r.source.as_deref() == Some("rule")
                && matches!(
                    r.category.as_str(),
                    "iban"
                        | "nir"
                        | "credit_card"
                        | "bank_account"
                        | "phone_number"
                        | "email"
                        | "passport"
                        | "student_id"
                        | "driving_licence"
                        | "identity_card"
                        | "employee_id"
                        | "license_plate"
                        | "sensitive_data"
                )
        })
        .map(|row| {
            let mut proof = doc.observe(
                doc.span(row.start, row.end)?,
                Kind::Other,
                Source::Rule,
                None,
            )?;
            proof.provenance = Some(format!("historical.export_mandate.{}", row.category));
            Ok(ProtectionMandate::from_authorized_rule(&proof)?)
        })
        .collect()
}

#[derive(Deserialize, serde::Serialize)]
struct Parity {
    native_final_entities: bool,
    native_evidence: bool,
    typed_observations: bool,
    historical_rows: bool,
    historical_full_report_and_plan: bool,
}

impl Parity {
    fn complete(&self) -> bool {
        self.native_final_entities
            && self.native_evidence
            && self.typed_observations
            && self.historical_rows
            && self.historical_full_report_and_plan
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn check_document(fixture: &CapturedDocument, doc: &Document) -> Result<()> {
    if fixture.source_bytes != doc.text().len()
        || sha(doc.text().as_bytes()) != fixture.source_sha256
    {
        return Err(format!("{}: capture and TXT do not match", fixture.id).into());
    }
    for row in fixture
        .entities
        .iter()
        .chain(&fixture.projected_neural)
        .chain(&fixture.neural)
    {
        doc.span(row.start, row.end)?;
        if row.label.is_empty()
            || row.source.is_empty()
            || row
                .score
                .is_some_and(|s| !s.is_finite() || !(0.0..=1.0).contains(&s))
        {
            return Err(format!("{}: invalid captured observation", fixture.id).into());
        }
    }
    if fixture.windows_examined == 0 || fixture.neural_passes != 1 || !fixture.parity.complete() {
        return Err(format!(
            "{}: missing one-time live and replay parity evidence",
            fixture.id
        )
        .into());
    }
    let h = &fixture.historical_replay;
    if h.status == "ready" {
        if h.review_count != Some(h.pending.len())
            || h.prepared_automatic_count
                .is_none_or(|n| n > h.automatic.len())
        {
            return Err(format!("{}: inconsistent historical plan", fixture.id).into());
        }
        for r in h.automatic.iter().chain(&h.pending) {
            doc.span(r.start, r.end)?;
            if r.category.is_empty() {
                return Err("invalid historic category".into());
            }
        }
    } else if !matches!(h.status.as_str(), "mapping_blocked" | "review_blocked")
        || h.review_count.is_some()
        || !h.automatic.is_empty()
        || !h.pending.is_empty()
    {
        return Err(format!("{}: unrecognized historical stage", fixture.id).into());
    }
    Ok(())
}

fn read_gold(
    path: &Path,
    doc: &Document,
    fixture: &CapturedDocument,
    expected_gold_sha256: &str,
) -> Result<Gold> {
    let bytes = fs::read(path)?;
    if sha(&bytes) != expected_gold_sha256 {
        return Err(format!(
            "{}: ground truth differs from the frozen manifest",
            fixture.id
        )
        .into());
    }
    let gold: Gold = serde_json::from_slice(&bytes)?;
    if gold.id != fixture.id
        || gold.text_sha256 != fixture.source_sha256
        || !gold.complete_sensitivity
    {
        return Err(format!("{}: invalid identity or scope of ground truth", fixture.id).into());
    }
    let mut keys = BTreeSet::new();
    for row in &gold.spans {
        if doc.slice(doc.span(row.start, row.end)?)? != row.surface
            || !matches!(row.status.as_str(), "sensitive" | "preserve")
            || (row.status == "preserve" && row.critical)
            || !keys.insert((row.start, row.end, &row.category, &row.status))
        {
            return Err(format!("{}: invalid gold row", fixture.id).into());
        }
    }
    Ok(gold)
}

fn source(name: &str) -> Source {
    if name.to_ascii_lowercase().contains("regex") || name.to_ascii_lowercase().contains("rule") {
        Source::Rule
    } else {
        Source::Neural
    }
}

fn kind(name: &str) -> Kind {
    match category(name) {
        "person" => Kind::Person,
        "organization" => Kind::Organization,
        "email" | "credit_card" | "iban" | "phone" => Kind::Identifier,
        _ => Kind::Other,
    }
}

fn pct(numerator: usize, denominator: usize) -> Option<f64> {
    evaluate::ratio(numerator, denominator).map(|p| p * 100.0)
}

fn sum<'a>(quality: impl Iterator<Item = &'a Quality>) -> Value {
    let (
        mut n,
        mut gold,
        mut exact,
        mut geometry,
        mut full,
        mut partial,
        mut missing,
        mut critical,
        mut protected,
        mut invariant,
    ) = (0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    let mut fp = BTreeMap::<&str, usize>::new();
    let mut fn_ = BTreeMap::<&str, usize>::new();
    for q in quality {
        n += q.predictions;
        gold += q.reference;
        exact += q.exact_matches;
        geometry += q.exact_geometry_matches;
        full += q.fully_covered;
        partial += q.partially_covered;
        missing += q.not_covered;
        critical += q.critical_reference;
        protected += q.critical_fully_covered;
        invariant += q.explicit_invariants_touched;
        for (c, qty) in &q.false_positive_by_category {
            *fp.entry(c).or_default() += qty;
        }
        for (c, qty) in &q.false_negative_by_category {
            *fn_.entry(c).or_default() += qty;
        }
    }
    json!({
        "predictions": n, "reference": gold, "exact_matches": exact, "exact_geometry_matches":geometry,
        "precision_pct": pct(exact,n), "recall_pct":pct(exact,gold), "f1_pct":pct(exact*2,n+gold),
        "fully_covered_by_spans": full, "partially_covered_by_spans": partial, "not_covered_by_spans":missing,
        "critical_reference":critical, "critical_fully_covered_by_spans":protected,
        "explicit_invariants_intersected":invariant, "exact_false_positive_by_category":fp, "exact_false_negative_by_category":fn_
    })
}

fn micros(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX)
}

fn run(
    corpus: &Path,
    capture_path: &Path,
    comparison: bool,
    previous: Option<&Value>,
) -> Result<Value> {
    let total = Instant::now();
    if fs::metadata(capture_path)?.len() > 32 * 1024 * 1024 {
        return Err("capture exceeds the benchmark reader's 32 MiB limit".into());
    }
    let capture_bytes = fs::read(capture_path)?;
    let capture: Capture = serde_json::from_slice(&capture_bytes)?;
    if capture.version != 1
        || capture.revision != FROZEN
        || capture.profile != "s2_n2_cpu"
        || capture.scope != "public_synthetic_only"
        || capture.coordinates != "utf8_bytes_zero_based_half_open"
        || capture.corpus_manifest_sha256 != sha(MANIFEST.as_bytes())
        || capture.model_provenance["qwen"] != false
        || capture.model_provenance["device"] != "cpu"
        || !capture.model_provenance.is_object()
        || capture.documents.len() != DOC_IDS.len()
        || !capture.documents.iter().map(|d| d.id.as_str()).eq(DOC_IDS)
    {
        return Err("unrecognized S2 capture or incomplete public corpus".into());
    }
    let pin: Value = serde_json::from_str(include_str!(
        "../../nemo-compatible/gliner2-native-pack.json"
    ))?;
    let label_pin = include_bytes!("../../../crates/anonym-core/src/nemo_s2_labels.json");
    if capture.model_provenance["source_revision"] != pin["source_revision"]
        || capture.model_provenance["release"] != pin["release"]
        || capture.model_provenance["files"] != pin["files"]
        || capture.model_provenance["s2_labels_sha256"] != sha(label_pin)
        || capture.model_provenance["ort_version"] != "1.24.3"
        || capture.model_provenance["ort_sha256"]
            != "12e097b0705253189cd2cde73a091febefb7348edcfe606cd54aec010a4bab2b"
    {
        return Err("unrecognized S2 pack, label schema or Linux CPU runtime".into());
    }
    if let Some(previous) = previous
        && (previous["report_version"] != 1
            || previous["capture_sha256"] != sha(&capture_bytes)
            || previous["corpus_manifest_sha256"] != sha(MANIFEST.as_bytes())
            || previous["safety_pass"] != true
            || !previous["documents"].as_array().is_some_and(|docs| {
                docs.iter()
                    .map(|d| d["id"].as_str().unwrap_or_default())
                    .eq(DOC_IDS)
            }))
    {
        return Err("previous report is not an accepted replay of the same frozen inputs".into());
    }
    let manifest: Manifest = serde_json::from_str(MANIFEST)?;
    if !manifest.documents.iter().map(|d| d.id.as_str()).eq(DOC_IDS) {
        return Err("unrecognized frozen corpus manifest".into());
    }
    let mut candidates = Vec::new();
    let mut neural = Vec::new();
    let mut reports = Vec::new();
    let mut historical_candidates = Vec::new();
    let mut historical_reviews = 0;
    let mut proposed_delta = 0isize;
    let mut review_count = 0;
    let mut convergence = convergence::Convergence::new()?;
    let mut safety_pass = true;
    for (fixture, expected) in capture.documents.iter().zip(&manifest.documents) {
        if fixture.source_sha256 != expected.sha256 {
            return Err(format!(
                "{}: capture is not on the frozen public fixture",
                fixture.id
            )
            .into());
        }
        let doc = Document::new(fs::read_to_string(
            corpus.join(format!("{}.txt", fixture.id)),
        )?);
        check_document(fixture, &doc)?;
        let start = Instant::now();
        let observations = fixture
            .entities
            .iter()
            .map(|e| {
                let mut item = doc.observe(
                    doc.span(e.start, e.end)?,
                    kind(&e.label),
                    source(&e.source),
                    e.score,
                )?;
                item.label = Some(e.label.clone());
                item.provenance = Some(e.source.clone());
                Ok(item)
            })
            .collect::<Result<Vec<_>>>()?;
        if fixture.observations.availability != "complete" {
            return Err(format!("{}: native evidence is incomplete", fixture.id).into());
        }
        let native = fixture
            .observations
            .observations
            .iter()
            .map(|row| row.to_native(&doc))
            .collect::<Result<Vec<_>>>()?;
        let raw = fixture
            .neural
            .iter()
            .map(|e| {
                let mut item = doc.observe(
                    doc.span(e.start, e.end)?,
                    kind(&e.label),
                    Source::Neural,
                    e.score,
                )?;
                item.label = Some(e.label.clone());
                item.provenance = Some(e.source.clone());
                Ok(item)
            })
            .collect::<Result<Vec<_>>>()?;
        let obligations = historic_mandates(&doc, &fixture.historical_replay)?;
        let analysis = analyze_with_mandates(&doc, &observations, &native, &raw, &obligations)?;
        let core_us = micros(start);
        // Gold is read only after Core V2 completes. The engine cannot access the path or oracle.
        let gold = read_gold(
            &corpus.join(format!("{}.json", fixture.id)),
            &doc,
            fixture,
            &expected.ground_truth_sha256,
        )?;
        let metrics_started = Instant::now();
        let neuronal = evaluate::evaluate(&gold, fixture.projected_neural.iter().map(Entity::row));
        let rows: Vec<_> = analysis
            .mentions()
            .iter()
            .filter(|m| m.sensitivity != Sensitivity::Preserve)
            .flat_map(|m| {
                m.categories.iter().map(|category| Row {
                    start: m.span.start(),
                    end: m.span.end(),
                    category,
                })
            })
            .collect();
        let mut review_composition = BTreeMap::from([
            ("exact_sensitive", 0usize),
            ("inexact_sensitive_overlap", 0),
            ("invariant_overlap", 0),
            ("standalone_false_positive", 0),
        ]);
        for review in analysis.review_items() {
            let mention = &analysis.mentions()[review.mention.0];
            let (start, end) = (mention.span.start(), mention.span.end());
            let kind = evaluate::review_class(&gold, start, end, &mention.categories);
            *review_composition
                .get_mut(kind)
                .expect("known review class") += 1;
        }
        let potential = evaluate::evaluate(&gold, rows.iter().copied());
        let baseline = fixture.entities.iter().map(Entity::row).collect::<Vec<_>>();
        let critical_losses = evaluate::critical_losses(&gold, &baseline, &rows);
        let upstream = fixture
            .neural
            .iter()
            .chain(&fixture.entities)
            .map(Entity::row)
            .collect::<Vec<_>>();
        let residual = evaluate::residual_errors(&gold, &rows, &upstream);
        let candidate_geometry = rows
            .iter()
            .map(|r| (r.start, r.end))
            .collect::<BTreeSet<_>>();
        let previous_critical_losses = previous
            .map(|p| -> Result<_> {
                let last = &p["documents"][reports.len()];
                let geometry: BTreeSet<(usize, usize)> =
                    serde_json::from_value(last["candidate_geometry"].clone())?;
                if geometry.is_empty() && last["core_v2_unresolved_mentions"]["predictions"] != 0 {
                    return Err("previous report has missing candidate geometry".into());
                }
                let previous_rows = geometry
                    .into_iter()
                    .map(|(start, end)| {
                        doc.span(start, end)?;
                        Ok(Row {
                            start,
                            end,
                            category: "",
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(evaluate::critical_losses(&gold, &previous_rows, &rows))
            })
            .transpose()?;
        let preserved = analysis
            .mentions()
            .iter()
            .filter(|m| m.preservation_reason.is_some())
            .collect::<Vec<_>>();
        let preserves: Vec<_> = preserved
            .iter()
            .map(|m| {
                json!({
                    "start":m.span.start(), "end":m.span.end(), "categories":m.categories,
                    "documentary_evidence": m.documentary_evidence.map(|p| json!({"start":p.span.start(),"end":p.span.end(),"role":format!("{:?}",p.role)})),
                    "reason": match m.preservation_reason {
                        Some(pseudocraft_engine::PreservationReason::ExplicitExhibitHeading) =>
                            "explicit_exhibit_heading",
                        Some(pseudocraft_engine::PreservationReason::ExplicitDepartmentCode) =>
                            "explicit_department_code",
                        Some(pseudocraft_engine::PreservationReason::ExplicitFolioIndex) =>
                            "explicit_folio_index",
                        Some(pseudocraft_engine::PreservationReason::DocumentedExhibitReference) =>
                            "documented_exhibit_reference",
                        Some(pseudocraft_engine::PreservationReason::DocumentedValueRole) => "documented_value_role",
                        None => unreachable!("filtered"),
                    }
                })
            })
            .collect();
        let intersects_preserved = |start, end| {
            preserved
                .iter()
                .any(|m| start < m.span.end() && m.span.start() < end)
        };
        let suspect_historical_intersections = fixture
            .historical_replay
            .automatic
            .iter()
            .filter(|row| intersects_preserved(row.start, row.end))
            .count();
        let sensitive_preserved = gold
            .spans
            .iter()
            .filter(|row| row.status == "sensitive" && intersects_preserved(row.start, row.end))
            .count();
        let dossier_safety_pass = critical_losses.is_empty()
            && previous_critical_losses.as_ref().is_none_or(Vec::is_empty)
            && sensitive_preserved == 0
            && suspect_historical_intersections == 0;
        safety_pass &= dossier_safety_pass;
        let protection_mandates = analysis
            .mandates()
            .iter()
            .map(|m| json!({"start":m.span().start(),"end":m.span().end(),"reason":m.authority()}))
            .collect::<Vec<_>>();
        let category_arbitrations = analysis
            .mentions()
            .iter()
            .filter_map(|m| {
                m.category_reason.map(|reason| {
                    json!({
                        "start":m.span.start(), "end":m.span.end(), "categories": m.categories,
                        "reason":match reason {
                            pseudocraft_engine::CategoryReason::CorroboratedPaymentCard =>
                                "corroborated_payment_card"
                        },
                    })
                })
            })
            .collect::<Vec<_>>();
        let boundary_competitions = analysis
            .mentions()
            .iter()
            .filter_map(|m| {
                m.boundary_competition.map(|b| json!({
                "previous_start": b.previous.start(), "previous_end": b.previous.end(),
                "competing_start": b.complementary.start(), "competing_end": b.complementary.end(),
                "start":m.span.start(), "end":m.span.end(), "reason":"local_inverted_addressee"
            }))
            })
            .collect::<Vec<_>>();
        let proposal_decisions = analysis.mentions().iter().filter_map(|m| m.proposal.as_ref().map(|p| json!({
            "span":[m.span.start(),m.span.end()], "categories": m.categories,
            "previous":p.previous.map(|s| [s.start(),s.end()]), "reason":format!("{:?}",p.reason),
            "raw_indices": m.corroborated_raw_indices,
            "corroboration": p.corroboration.map(|c| json!({
                "source_type":"document_grammar", "source_occurrence":[c.source.occurrence.start(),c.source.occurrence.end()],
                "source_kernel":[c.source.kernel.start(),c.source.kernel.end()],
                "target_occurrence":[c.target.occurrence.start(),c.target.occurrence.end()],
                "target_kernel":[c.target.kernel.start(),c.target.kernel.end()]
            })),
            "documentary_spans":p.documentary_spans.iter().map(|s| [s.start(),s.end()]).collect::<Vec<_>>(),
        }))).collect::<Vec<_>>();
        let nominations = analysis
            .mentions()
            .iter()
            .filter_map(|m| {
                m.nominative_validation.map(|v| {
                    json!({
                        "previous_start":v.title_inclusive.start(), "start":m.span.start(),
                        "end":m.span.end(), "reason":"civil_title_before_valid_nominative"
                    })
                })
            })
            .collect::<Vec<_>>();
        let corroborated_recoveries = analysis.mentions().iter()
            .filter(|m| !m.corroborated_raw_indices.is_empty() && m.proposal.is_none())
            .map(|m| json!({"start":m.span.start(), "end":m.span.end(), "category":"person",
                "raw_indices":m.corroborated_raw_indices,"reason":"documentary_nominal_corroboration"}))
            .collect::<Vec<_>>();
        let initial_extensions = analysis.mentions().iter().filter_map(|m| m.initial_extension.map(|e| json!({
            "original_start":e.original_surname.start(),
            "start":m.span.start(), "end":m.span.end(), "reason":"local_initial_before_admitted_surname"
        }))).collect::<Vec<_>>();
        let stats = analysis.stats();
        review_count += stats.unresolved_reviews;
        let historic = &fixture.historical_replay;
        let historic_quality = (historic.status == "ready").then(|| {
            evaluate::evaluate(
                &gold,
                historic
                    .automatic
                    .iter()
                    .chain(&historic.pending)
                    .map(|r| Row {
                        start: r.start,
                        end: r.end,
                        category: &r.category,
                    }),
            )
        });
        if let Some(review_count) = historic.review_count {
            historical_reviews += review_count;
            // This field belongs to the frozen historical comparison. The
            // current iteration delta lives in convergence.review instead.
            proposed_delta += isize::try_from(convergence.foundation_rows(&fixture.id)?)?
                - isize::try_from(review_count)?;
        }
        convergence.record(
            &fixture.id,
            expected.words,
            &analysis,
            &potential,
            historic.review_count,
        )?;
        let doc_delta = historic_quality.as_ref().map(|h| {
            json!({
                "exact_matches":potential.exact_matches as i64 - h.exact_matches as i64,
                "fully_covered_by_spans":potential.fully_covered as i64 - h.fully_covered as i64,
                "review_rows":stats.unresolved_reviews as i64 - historic.pending.len() as i64
            })
        });
        reports.push(json!({
            "id": fixture.id,
            "projected_neural_candidates": neuronal,
            "core_v2_unresolved_mentions": potential,
            "reference_sensitive_mentions": potential.reference,
            "candidate_geometry":candidate_geometry,
            "residual_sensitive_errors":residual,
            "identity_oracle_inventory": {
                "person":evaluate::identity_oracle(&gold, "person"),
                "organization":evaluate::identity_oracle(&gold, "organization"),
            },
            "safety_pass":dossier_safety_pass,
            "critical_coverage_loss_vs_foundation": critical_losses,
            "critical_coverage_loss_vs_previous": previous_critical_losses,
            "native_evidence_rows_before_s2_projection": fixture.neural.len(),
            "gliner2_windows":fixture.windows_examined,
            "historic_replay_pre_review": {
                "status": historic.status,
                "reason":historic.reason,
                "candidate_metrics": historic_quality,
                "review_items":historic.review_count,
                "prepared_automatic_count": historic.prepared_automatic_count,
                "parity": fixture.parity,
                "historical_replay_us":fixture.timings_us["historical_replay"],
            },
            "paired_delta_pre_review_geometry_only":doc_delta,
            "core_v2": {
                "observations":stats.observations, "mentions":stats.mentions,
                "review_items":stats.unresolved_reviews, "competing_mentions":stats.competing_mentions,
                "review_composition":review_composition,
                "identities_assigned":stats.identities_assigned, "replacements_prepared":stats.replacements_prepared,
                "business_admission":{"preserved":preserves,"historical_automatic_intersections":suspect_historical_intersections,"sensitive_intersections":sensitive_preserved,"initial_extensions":initial_extensions,"boundary_competitions":boundary_competitions,"proposals":proposal_decisions,"category_arbitrations":category_arbitrations,"nominative_validations":nominations,"corroborated_recoveries":corroborated_recoveries,"protection_mandates":protection_mandates}, "identity_coherence":null, "review_gestures":null,
                "sensitive_protected":null, "critical_residual":null,
                "preservation_after_rewrite":null, "restored_exact":null,
                "after_synthetic_review":null, "runtime_us":core_us
            },
            "metrics_us": micros(metrics_started)
        }));
        if let Some(q) = historic_quality {
            historical_candidates.push(q);
        }
        candidates.push(potential);
        neural.push(neuronal);
    }
    let historical = if comparison {
        let archived: Value =
            serde_json::from_str(include_str!("../reference/v2-comparative.json"))?;
        if archived["functional_candidate_pass"] != false
            || archived["comparative_reports_complete"] != true
        {
            return Err("historical comparison archive is not a complete negative verdict".into());
        }
        let arm = &archived["arms"]["s2-develop"];
        json!({
            "qualification_run": 49118686173u64, "historic_engine": "1aeb675",
            "scope": "archived native Windows historical S2 on the same fixtures, not a paired Core V2 export",
            "s2_develop_windows":arm,
            "deltas":null
        })
    } else {
        Value::Null
    };
    let candidate_totals = sum(candidates.iter());
    let convergence = convergence.finish(
        &candidate_totals,
        (historical_candidates.len() == DOC_IDS.len()).then_some(historical_reviews),
    )?;
    Ok(json!({
        "report_version":1,
        "safety_pass":safety_pass,
        "compared_previous":previous.is_some(),
        "convergence":convergence,
        "scope":"synthetic TXT / deterministic shadow, not qualification or export",
        "capture_sha256":sha(&capture_bytes),
        "corpus_manifest_sha256":sha(MANIFEST.as_bytes()),
        "detector_revision":capture.revision,
        "detector_profile":capture.profile,
        "model_provenance":capture.model_provenance,
        "projected_neural_candidates":sum(neural.iter()),
        "core_v2_unresolved_mentions":candidate_totals,
        "core_v2_unresolved_review_items":review_count,
        "historic_replay_pre_review": {
            "measured_documents":historical_candidates.len(),
            "expected_documents":DOC_IDS.len(),
            "candidates_on_measured_documents":sum(historical_candidates.iter()),
            "review_rows_on_measured_documents":historical_reviews,
            "paired_review_row_delta_on_measured_documents":proposed_delta,
            "exported_or_restored":null
        },
        "documents":reports,
        "historical_windows_comparison":historical,
        "wall_us":micros(total)
    }))
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or("expected replay or compare")?;
    let comparison = match mode.to_str() {
        Some("replay") => false,
        Some("compare") => true,
        _ => return Err("expected replay or compare".into()),
    };
    let corpus = args.next().map_or_else(
        || PathBuf::from("target/legal-fr-acceptance-v2"),
        PathBuf::from,
    );
    let capture = args
        .next()
        .map_or_else(|| PathBuf::from(DEFAULT_CAPTURE), PathBuf::from);
    let previous = if let Some(flag) = args.next() {
        if flag != "--previous" {
            return Err("expected optional --previous <previous-report.json>".into());
        }
        let path = PathBuf::from(args.next().ok_or("missing previous report path")?);
        if args.next().is_some() {
            return Err("too many arguments".into());
        }
        Some(serde_json::from_slice(&fs::read(path)?)?)
    } else {
        None
    };
    let report = run(&corpus, &capture, comparison, previous.as_ref())?;
    convergence::print_table(&report["convergence"]);
    println!("{}", serde_json::to_string_pretty(&report)?);
    if report["safety_pass"] != true {
        let rejected = report["documents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|doc| doc["safety_pass"] == false)
            .filter_map(|doc| doc["id"].as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!("privacy gate rejected: {rejected}; full diagnostic on stdout").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_bytes_and_offsets_inside_a_utf8_scalar() {
        let doc = Document::new("été".into());
        let mut fixture = CapturedDocument {
            id: "unit".into(),
            source_sha256: sha(doc.text().as_bytes()),
            source_bytes: doc.text().len(),
            entities: vec![Entity {
                start: 1,
                end: 3,
                label: "person".into(),
                source: "gliner2".into(),
                score: Some(0.5),
            }],
            projected_neural: vec![],
            neural: vec![],
            observations: EvidenceLedger {
                availability: "complete".into(),
                observations: vec![],
            },
            windows_examined: 1,
            neural_passes: 1,
            historical_replay: Historic {
                status: "ready".into(),
                automatic: vec![],
                pending: vec![],
                review_count: Some(0),
                prepared_automatic_count: Some(0),
                reason: None,
            },
            parity: Parity {
                native_final_entities: true,
                native_evidence: true,
                typed_observations: true,
                historical_rows: true,
                historical_full_report_and_plan: true,
            },
            timings_us: Value::Null,
        };
        assert!(check_document(&fixture, &doc).is_err());
        fixture.entities[0].start = 0;
        assert!(check_document(&fixture, &doc).is_ok());
        fixture.source_sha256 = sha("été ".as_bytes());
        assert!(check_document(&fixture, &doc).is_err());
    }
}
