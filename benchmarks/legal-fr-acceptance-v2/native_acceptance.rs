// Test-only overlay for the two pinned Windows application checkouts.
// Only counters and fixed stage/error names are emitted, never text or aliases.
use anonym_core::inference::direct::ProductionModel;
use anonym_core::txt::{ByteSpan, Category, Detection, ProcessingResult, ReviewDecision};
use anonym_service::{Store, document};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Deserialize)]
struct Gold {
    complete_sensitivity: bool,
    spans: Vec<GoldSpan>,
}

#[derive(Deserialize)]
struct GoldSpan {
    start: usize,
    end: usize,
    surface: String,
    category: String,
    status: String,
    critical: bool,
    #[serde(default)]
    identity: Option<String>,
    #[serde(default)]
    possible_identities: Vec<String>,
    #[serde(default)]
    form: Option<String>,
}

impl GoldSpan {
    fn span(&self) -> ByteSpan {
        ByteSpan {
            start: self.start,
            end: self.end,
        }
    }

    fn sensitive(&self) -> bool {
        self.status == "sensitive"
    }
}

fn category_match(row: &GoldSpan, category: Category) -> bool {
    let gold = if row.category == "phone" {
        "phone_number"
    } else {
        &row.category
    };
    serde_json::to_value(category).is_ok_and(|value| value == gold)
}

fn overlap(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}

fn contains(a: ByteSpan, b: ByteSpan) -> bool {
    a.start <= b.start && b.end <= a.end
}

fn covers(span: ByteSpan, ranges: &[ByteSpan]) -> bool {
    let mut at = span.start;
    for range in ranges {
        if range.end <= at {
            continue;
        }
        if range.start > at {
            break;
        }
        at = range.end;
        if at >= span.end {
            return true;
        }
    }
    false
}

fn mark(
    row: &mut Value,
    stage: &'static str,
    detail: &'static str,
) -> (&'static str, &'static str) {
    row["failed_stage"] = json!(stage);
    row["failure_kind"] = json!(detail);
    row["execution_status"] = json!(if product_block(stage, detail) {
        "product_blocked"
    } else {
        "infrastructure_error"
    });
    (stage, detail)
}

// Only named, observed application failures complete an execution. A
// fixture/asset/timing/serializer/runner error (including "other") does not.
fn product_block(stage: &str, detail: &str) -> bool {
    matches!(
        (stage, detail),
        ("import", "document_refused" | "review_route_unavailable")
            | (
                "detect",
                "inference_input_limit"
                    | "inference_input"
                    | "inference_output"
                    | "nemo_mapping_rejected"
                    | "nemo_invalid_candidate_contract"
                    | "nemo_detector_contract"
                    | "nemo_final_entity_contract"
                    | "nemo_context_limit"
                    | "nemo_regex_budget"
            )
            | ("review", "mixed_unresolved_ranges")
            | (
                "prepare_review" | "resolve_review" | "prepare_substitutions" | "export",
                "identity_conflict"
                    | "invalid_span"
                    | "review_required"
                    | "unmasked_critical"
                    | "unmasked_sensitive"
                    | "integrity"
                    | "no_substitutions"
                    | "no_active_substitutions"
                    | "pseudonym_collision"
                    | "pseudonym_exhausted"
                    | "intervention_required"
            )
            | (
                "verify_export",
                "integrity"
                    | "artifact_missing"
                    | "artifact_changed"
                    | "missing"
                    | "wrong_bytes_or_source_changed"
            )
            | ("restore", "byte_mismatch")
            | ("verify_identity", "linked_owner_or_alias_mismatch")
    )
}

fn safe_error(error: ExportError) -> &'static str {
    use anonym_core::inference::InferenceError::*;
    use anonym_core::txt::TxtError;
    match error {
        ExportError::Txt(TxtError::Inference(MissingAsset | InvalidAsset | Initialization)) => {
            "inference_assets"
        }
        ExportError::Txt(TxtError::Inference(InputLimit)) => "inference_input_limit",
        ExportError::Txt(TxtError::Inference(InvalidInput)) => "inference_input",
        ExportError::Txt(TxtError::Inference(Execution)) => "inference_execution",
        ExportError::Txt(TxtError::Inference(InvalidOutput)) => "inference_output",
        ExportError::Txt(TxtError::Inference(IncompleteAnalysis)) => "inference_incomplete",
        ExportError::Txt(TxtError::PseudonymCollision) => "pseudonym_collision",
        ExportError::Txt(TxtError::PseudonymExhausted) => "pseudonym_exhausted",
        ExportError::InterventionRequired => "intervention_required",
        ExportError::ArtifactMissing => "artifact_missing",
        ExportError::ArtifactChanged => "artifact_changed",
        ExportError::Txt(anonym_core::txt::TxtError::IdentityConflict) => "identity_conflict",
        ExportError::Txt(anonym_core::txt::TxtError::InvalidSpan) => "invalid_span",
        ExportError::Txt(anonym_core::txt::TxtError::ReviewRequired) => "review_required",
        ExportError::Txt(anonym_core::txt::TxtError::UnmaskedCritical) => "unmasked_critical",
        ExportError::Txt(anonym_core::txt::TxtError::UnmaskedSensitive) => "unmasked_sensitive",
        ExportError::Txt(anonym_core::txt::TxtError::Integrity) => "integrity",
        ExportError::NoSubstitutions => "no_substitutions",
        _ => "other",
    }
}

fn diagnosed_nemo_failure(diagnostic: Option<Diagnostic>, error: ExportError) -> &'static str {
    match diagnostic.map(|d| d.reason) {
        Some(Reason::Product(_)) => "nemo_mapping_rejected",
        Some(Reason::Runtime(NemoFailureContext::CandidateContract)) => {
            "nemo_invalid_candidate_contract"
        }
        Some(Reason::Runtime(NemoFailureContext::DetectorContract)) => "nemo_detector_contract",
        Some(Reason::Runtime(NemoFailureContext::FinalEntityContract)) => {
            "nemo_final_entity_contract"
        }
        Some(Reason::Runtime(NemoFailureContext::ContextLimit)) => "nemo_context_limit",
        Some(Reason::Runtime(
            NemoFailureContext::RegexMatchLimit | NemoFailureContext::RegexTimedOut,
        )) => "nemo_regex_budget",
        Some(Reason::Runtime(
            NemoFailureContext::OrtInitialization | NemoFailureContext::LocalModelUnavailable,
        )) => "inference_assets",
        _ => safe_error(error),
    }
}

fn millis(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

// Observe the exact inference calls while forwarding recovery and failure
// callbacks unchanged. This measures wall-clock, not isolated ONNX kernels.
struct Timed<E> {
    engine: E,
    elapsed_ms: f64,
}

impl<E> Timed<E> {
    fn new(engine: E) -> Self {
        Self {
            engine,
            elapsed_ms: 0.0,
        }
    }

    fn measure<T>(&mut self, f: impl FnOnce(&mut E) -> T) -> T {
        let start = Instant::now();
        let result = f(&mut self.engine);
        self.elapsed_ms += millis(start);
        result
    }
}

impl<E: InferenceEngine> InferenceEngine for Timed<E> {
    fn infer(&mut self, request: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
        self.measure(|e| e.infer(request))
    }

    fn infer_for_detection(
        &mut self,
        request: InferenceInput<'_>,
    ) -> Result<anonym_core::inference::DetectionInference, InferenceError> {
        self.measure(|e| e.infer_for_detection(request))
    }

    fn reread_people(
        &mut self,
        excerpt: &str,
        threshold: f32,
    ) -> Result<Option<Vec<EntitySpan>>, InferenceError> {
        self.measure(|e| e.reread_people(excerpt, threshold))
    }

    fn final_nemo_entities(&mut self, text: &str) -> Result<Option<NemoOutput>, InferenceError> {
        self.measure(|e| e.final_nemo_entities(text))
    }

    fn report_nemo_product_failure(
        &mut self,
        reason: NemoProductFailure,
        completed: usize,
        total: usize,
    ) {
        self.engine
            .report_nemo_product_failure(reason, completed, total);
    }
}

fn owner<'a>(gold: &'a Gold, item: &Detection) -> Option<&'a str> {
    gold.spans
        .iter()
        .find(|row| {
            row.sensitive() && row.span() == item.span() && category_match(row, item.category())
        })
        .and_then(|row| row.identity.as_deref())
}

#[derive(Deserialize)]
struct ReviewedOwner {
    original: String,
    category: Category,
    owner: String,
    pseudonym: String,
}

fn confirm_grouped_owners(
    dictionary: &anonym_core::txt::TxtSession,
    output: &ProcessingResult,
    text: &str,
    links: &[(ByteSpan, ByteSpan, Category)],
) -> Option<usize> {
    if links.is_empty() {
        return Some(0);
    }
    let snapshot = serde_json::to_value(dictionary.snapshot()).ok()?;
    let owners: Vec<ReviewedOwner> = serde_json::from_value(snapshot["reviewed"].clone()).ok()?;
    let owner = |span: ByteSpan, category| {
        let written = output
            .replacement_spans()
            .iter()
            .find(|r| r.source == span)?;
        let alias =
            std::str::from_utf8(output.bytes.get(written.output.start..written.output.end)?)
                .ok()?;
        let source = text.get(span.start..span.end)?;
        owners
            .iter()
            .find(|row| {
                row.category == category && row.original == source && row.pseudonym == alias
            })
            .map(|row| row.owner.as_str())
    };
    let confirmed = links.iter().filter(|&&(a, b, category)|
        matches!((owner(a,category),owner(b,category)), (Some(left), Some(right)) if left == right)
    ).count();
    Some(confirmed)
}

#[derive(Deserialize)]
struct Assignment {
    original: String,
    category: Category,
    pseudonym: String,
}

#[derive(Deserialize)]
struct AliasOwner {
    original: String,
    category: Category,
    owner: String,
    form: Option<String>,
}

#[derive(Deserialize)]
struct IdentityRecords {
    #[serde(default)]
    reviewed: Vec<ReviewedOwner>,
    #[serde(default)]
    alias_owners: Vec<AliasOwner>,
    substitutions: Vec<Assignment>,
    name_bases: Vec<Assignment>,
}

#[derive(Debug, PartialEq, Eq)]
enum OwnerProof<'a> {
    Reviewed(&'a str),
    AutomaticDerived(&'a str),
    AutomaticBase(&'a str),
    Neutral,
    Unrecorded,
    Conflict,
}

impl<'a> OwnerProof<'a> {
    fn owner(&self) -> Option<&'a str> {
        match *self {
            Self::Reviewed(owner) | Self::AutomaticDerived(owner) | Self::AutomaticBase(owner) => {
                Some(owner)
            }
            Self::Neutral | Self::Unrecorded | Self::Conflict => None,
        }
    }
}

impl IdentityRecords {
    fn has_base(&self, category: Category, owner: &str) -> bool {
        self.name_bases
            .iter()
            .any(|base| base.category == category && base.original == owner)
    }

    fn trace(&self, category: Category, surface: &str, alias: &str) -> OwnerProof<'_> {
        let reviewed: Vec<_> = self
            .reviewed
            .iter()
            .filter(|entry| {
                entry.category == category && entry.original == surface && entry.pseudonym == alias
            })
            .collect();
        let forward: Vec<_> = self
            .substitutions
            .iter()
            .filter(|entry| entry.category == category && entry.original == surface)
            .collect();
        match reviewed.as_slice() {
            [entry] if !forward.iter().any(|entry| entry.pseudonym == alias) => {
                if self.has_base(category, &entry.owner) {
                    return OwnerProof::Reviewed(&entry.owner);
                }
                // Snapshot format reserves this namespace for neutral, non-owner masks.
                if entry.owner.starts_with("\0mask-") {
                    return OwnerProof::Neutral;
                }
                return OwnerProof::Unrecorded;
            }
            [] => {}
            _ => return OwnerProof::Conflict,
        }
        let [substitution] = forward.as_slice() else {
            return if forward.is_empty() {
                OwnerProof::Unrecorded
            } else {
                OwnerProof::Conflict
            };
        };
        if substitution.pseudonym != alias {
            return OwnerProof::Unrecorded;
        }
        let linked: Vec<_> = self
            .alias_owners
            .iter()
            .filter(|entry| entry.category == category && entry.original == surface)
            .collect();
        match linked.as_slice() {
            [entry] if entry.form.is_some() && self.has_base(category, &entry.owner) => {
                // DPAPI reopen calls TxtSession::from_snapshot, which validates
                // the form's exact rendering for current-form alias records.
                OwnerProof::AutomaticDerived(&entry.owner)
            }
            [..] if !linked.is_empty() => {
                if linked.len() > 1 {
                    OwnerProof::Conflict
                } else {
                    OwnerProof::Unrecorded
                }
            }
            _ if surface.is_ascii() => {
                // Without explicit alias metadata, only verify a same-surface
                // canonical full base in the ASCII subset. No guessing a
                // base from shared pseudonym text, initials or substrings.
                let key = surface.to_ascii_lowercase();
                let mut matching = self.name_bases.iter().filter(|entry| {
                    entry.category == category && entry.original == key && entry.pseudonym == alias
                });
                match (matching.next(), matching.next()) {
                    (Some(entry), None) => OwnerProof::AutomaticBase(&entry.original),
                    (None, _) => OwnerProof::Unrecorded,
                    _ => OwnerProof::Conflict,
                }
            }
            _ => OwnerProof::Unrecorded,
        }
    }
}

#[derive(Default, serde::Serialize)]
struct OwnerPairs {
    pairs: usize,
    same_gold: usize,
    distinct_gold: usize,
    correct_same: usize,
    correct_distinct: usize,
    false_merge: usize,
    false_split: usize,
    unobserved_same: usize,
    unobserved_distinct: usize,
}

impl OwnerPairs {
    fn add(&mut self, same_gold: bool, a: Option<&str>, b: Option<&str>) {
        self.pairs += 1;
        if same_gold {
            self.same_gold += 1;
        } else {
            self.distinct_gold += 1;
        }
        match (same_gold, a.zip(b).map(|(x, y)| x == y)) {
            (true, Some(true)) => self.correct_same += 1,
            (false, Some(false)) => self.correct_distinct += 1,
            (true, Some(false)) => self.false_split += 1,
            (false, Some(true)) => self.false_merge += 1,
            (true, None) => self.unobserved_same += 1,
            (false, None) => self.unobserved_distinct += 1,
        }
    }
}

fn name_reference(gold: &Gold) -> impl Iterator<Item = &GoldSpan> {
    gold.spans
        .iter()
        .filter(|g| g.sensitive() && matches!(g.category.as_str(), "person" | "organization"))
}

fn identity_reference(gold: &Gold) -> Value {
    let identities: BTreeSet<_> = name_reference(gold)
        .filter_map(|g| g.identity.as_deref().map(|id| (g.category.as_str(), id)))
        .collect();
    json!({
        "known_mentions":name_reference(gold).filter(|g| g.identity.is_some()).count(),
        "ambiguous_mentions":name_reference(gold).filter(|g| !g.possible_identities.is_empty()).count(),
        "unannotated_owner_mentions":name_reference(gold).filter(|g| g.identity.is_none() && g.possible_identities.is_empty()).count(),
        "distinct_known_identities":identities.len(),
        "person_identities":identities.iter().filter(|(category,_)| *category=="person").count(),
        "organization_identities":identities.iter().filter(|(category,_)| *category=="organization").count(),
    })
}

fn owner_consistency(
    gold: &Gold,
    result: &ProcessingResult,
    dictionary: &anonym_core::txt::TxtSession,
) -> Option<Value> {
    // Decrypted dictionary is ephemeral. Only these aggregate counts may leave the test.
    let records: IdentityRecords =
        serde_json::from_value(serde_json::to_value(dictionary.snapshot()).ok()?).ok()?;
    let mut mention_status = BTreeMap::<&'static str, usize>::from([
        ("annotated_known", 0),
        ("annotated_ambiguous", 0),
        ("observed", 0),
        ("not_exactly_written", 0),
        ("category_unconfirmed", 0),
        ("neutral_or_without_owner", 0),
        ("owner_record_ambiguous", 0),
        ("reviewed", 0),
        ("automatic_derived", 0),
        ("automatic_base", 0),
    ]);
    let mut rows = Vec::new();
    for g in name_reference(gold) {
        let Some(identity) = g.identity.as_deref() else {
            if !g.possible_identities.is_empty() {
                *mention_status.get_mut("annotated_ambiguous")? += 1;
            }
            continue;
        };
        *mention_status.get_mut("annotated_known")? += 1;
        let mut written = result
            .replacement_spans()
            .iter()
            .filter(|r| r.source == g.span());
        let Some(replacement) = written.next() else {
            *mention_status.get_mut("not_exactly_written")? += 1;
            rows.push((g, identity, None));
            continue;
        };
        if written.next().is_some() {
            return None;
        }
        let mut detected = result
            .detections
            .entities
            .iter()
            .filter(|r| r.span() == g.span());
        let Some(d) = detected.next().filter(|r| category_match(g, r.category())) else {
            *mention_status.get_mut("category_unconfirmed")? += 1;
            rows.push((g, identity, None));
            continue;
        };
        if detected.next().is_some() {
            return None;
        }
        // Corpus bytes have no BOM. Offsets here are the actual writer's map.
        let alias = std::str::from_utf8(
            result
                .bytes
                .get(replacement.output.start..replacement.output.end)?,
        )
        .ok()?;
        let proof = records.trace(d.category(), &g.surface, alias);
        let status = match proof {
            OwnerProof::Reviewed(_) => "reviewed",
            OwnerProof::AutomaticDerived(_) => "automatic_derived",
            OwnerProof::AutomaticBase(_) => "automatic_base",
            OwnerProof::Neutral | OwnerProof::Unrecorded => "neutral_or_without_owner",
            OwnerProof::Conflict => "owner_record_ambiguous",
        };
        *mention_status.get_mut(status)? += 1;
        if proof.owner().is_some() {
            *mention_status.get_mut("observed")? += 1;
        }
        rows.push((g, identity, proof.owner()));
    }
    let mut all = OwnerPairs::default();
    let mut cross_form = OwnerPairs::default();
    let mut different_graphy = OwnerPairs::default();
    let mut other_category_pairs = 0;
    for (i, (g, truth, prediction)) in rows.iter().enumerate() {
        for (h, other_truth, other_prediction) in &rows[i + 1..] {
            if g.category != h.category {
                other_category_pairs += 1;
                continue;
            }
            let same_gold = truth == other_truth;
            all.add(same_gold, *prediction, *other_prediction);
            if g.form
                .as_deref()
                .zip(h.form.as_deref())
                .is_some_and(|(a, b)| a != b)
            {
                cross_form.add(same_gold, *prediction, *other_prediction);
            }
            if g.surface.to_lowercase() != h.surface.to_lowercase() {
                different_graphy.add(same_gold, *prediction, *other_prediction);
            }
        }
    }
    Some(json!({
        "provenance": "exact_written_span_category_and_reopened_dictionary_only",
        "mentions": mention_status, "other_category_pairs_not_scored": other_category_pairs,
        "all": all, "cross_form": cross_form, "different_graphy": different_graphy,
    }))
}

fn alias_pairs(gold: &Gold, result: &ProcessingResult, row: &mut Value) {
    let mut rows = Vec::new();
    let mut unresolved = 0;
    for g in gold
        .spans
        .iter()
        .filter(|g| g.sensitive() && g.identity.is_some())
    {
        // Alias equality only tests same-form (full-span) references. First names,
        // initials and other derived forms are intentionally not compared here.
        let replacement = result
            .replacement_spans()
            .iter()
            .find(|r| r.source == g.span());
        if let (Some(replacement), Some(identity)) = (replacement, g.identity.as_deref()) {
            rows.push((
                g,
                identity,
                &result.bytes[replacement.output.start..replacement.output.end],
            ));
        } else {
            unresolved += 1;
        }
    }
    let (mut same, mut different, mut false_merge, mut false_split, mut unlike_form) =
        (0, 0, 0, 0, 0);
    for (i, (a, aid, ap)) in rows.iter().enumerate() {
        for (b, bid, bp) in &rows[i + 1..] {
            if a.surface.to_lowercase() != b.surface.to_lowercase() || a.category != b.category {
                unlike_form += 1;
                continue;
            }
            match (aid == bid, ap == bp) {
                (true, true) => same += 1,
                (false, false) => different += 1,
                (false, true) => false_merge += 1,
                (true, false) => false_split += 1,
            }
        }
    }
    row["repeated_surface_alias_pairs"] = json!({"same":same,"distinct":different,
        "false_merge":false_merge,"false_split":false_split,
        "unlike_form_not_scored":unlike_form,"unresolved_mentions":unresolved});
}

fn evaluate(
    store: &mut Store,
    profile: &str,
    root: &Path,
    dir: &Path,
    id: &str,
    row: &mut Value,
) -> Result<(), (&'static str, &'static str)> {
    let source = dir.join(format!("{id}.txt"));
    let bytes = fs::read(&source).map_err(|_| mark(row, "input", "source_missing"))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| mark(row, "input", "encoding"))?;
    let reference = fs::read(dir.join(format!("{id}.json")))
        .map_err(|_| mark(row, "input", "oracle_missing"))?;
    let gold: Gold =
        serde_json::from_slice(&reference).map_err(|_| mark(row, "input", "invalid_oracle"))?;
    if !gold.complete_sensitivity
        || gold.spans.is_empty()
        || !gold.spans.iter().any(GoldSpan::sensitive)
        || gold.spans.iter().any(|g| {
            g.start >= g.end
                || text.get(g.start..g.end) != Some(g.surface.as_str())
                || !matches!(g.status.as_str(), "sensitive" | "preserve")
        })
    {
        return Err(mark(row, "input", "oracle_incomplete_or_invalid_geometry"));
    }
    let mut ranges: Vec<_> = gold.spans.iter().map(GoldSpan::span).collect();
    ranges.sort_unstable();
    if ranges.windows(2).any(|p| overlap(p[0], p[1])) {
        return Err(mark(row, "input", "oracle_overlapping"));
    }
    row["source_bytes"] = json!(bytes.len());
    row["identity_reference"] = identity_reference(&gold);
    let case = store
        .create_case(id)
        .map_err(|_| mark(row, "import", "case_create_failed"))?;
    let rev = &case.active_revision;
    let loaded = document::load(&source).map_err(|error| {
        let detail = match error {
            anonym_service::PdfInspectionError::Refused(_) => "document_refused",
            anonym_service::PdfInspectionError::Export(error) => safe_error(error),
        };
        mark(row, "import", detail)
    })?;
    let document::Loaded::Review(input) = loaded else {
        return Err(mark(row, "import", "review_route_unavailable"));
    };
    let env_path = |key| std::env::var_os(key).map(PathBuf::from);
    let ort = env_path("PSEUDOCRAFT_NEMO_TEST_ORT_DLL")
        .ok_or_else(|| mark(row, "assets", "ort_missing"))?;
    let inspection = store
        .txt_inspection(&case.id, rev)
        .map_err(|e| mark(row, "import", safe_error(e)))?;
    let load_start = Instant::now();
    let mut draft = if profile == "m8" {
        let path = env_path("PSEUDOCRAFT_LEGAL_ACCEPTANCE_GLINER_DIR")
            .ok_or_else(|| mark(row, "assets", "m8_missing"))?;
        let engine =
            ProductionModel::load(&path, &ort).map_err(|_| mark(row, "assets", "m8_load"))?;
        row["model_load_ms"] = json!(millis(load_start));
        let started = Instant::now();
        let mut engine = Timed::new(engine);
        let result = inspection.inspect_loaded(input, &mut engine);
        row["inference_calls_ms"] = json!(engine.elapsed_ms);
        row["inspect_ms"] = json!(millis(started));
        result.map_err(|e| mark(row, "detect", safe_error(e)))
    } else {
        let graph_dir = env_path("PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR")
            .ok_or_else(|| mark(row, "assets", "nemo_missing"))?;
        let last = Cell::new(None);
        let diagnostic = Cell::new(None);
        let cancel = AtomicBool::new(false);
        let cpu = Cell::new(false);
        let nemo_profile = if profile == "s0" {
            NemoProfile::LegalFr
        } else {
            NemoProfile::ExperimentalS2
        };
        let started = Instant::now();
        let mut engine = Timed::new(Engine {
            models: NemoModelPaths {
                tokenizer: graph_dir.join("tokenizer.json"),
                graph_dir,
                ort_library: ort,
                qwen: None,
            },
            profile: nemo_profile,
            llm: None,
            detection_device: anonym_core::inference::device::DevicePreference::Cpu,
            cancel: &cancel,
            progress: |p: NemoProgress| {
                last.set(Some(p));
                if p.stage == NemoStage::Detection
                    && p.backend == Some(anonym_core::nemo_runtime::NemoBackend::Cpu)
                {
                    cpu.set(true);
                }
            },
            last_progress: &last,
            diagnostic: &diagnostic,
        });
        let result = inspection.inspect_loaded(input, &mut engine);
        row["inference_calls_ms"] = json!(engine.elapsed_ms);
        row["inspect_ms"] = json!(millis(started));
        if result.as_ref().is_ok_and(|d| {
            !cpu.get()
                || d.report().nemo_profile() != Some(nemo_profile)
                || d.report().nemo_llm_enabled() != Some(false)
        }) {
            return Err(mark(row, "detect", "unexpected_backend_profile_or_llm"));
        }
        result.map_err(|e| mark(row, "detect", diagnosed_nemo_failure(diagnostic.get(), e)))
    }?;
    if draft.text().as_bytes() != bytes {
        return Err(mark(row, "import", "projection_differs_from_oracle"));
    }
    let detections: Vec<_> = draft
        .report()
        .entities
        .iter()
        .chain(draft.report().identifier_reviews())
        .collect();
    let sensitive: Vec<_> = gold.spans.iter().filter(|g| g.sensitive()).collect();
    let positives = detections
        .iter()
        .filter(|d| {
            sensitive
                .iter()
                .any(|g| g.span() == d.span() && category_match(g, d.category()))
        })
        .count();
    let sensitive_detected = sensitive
        .iter()
        .filter(|g| {
            detections
                .iter()
                .any(|d| g.span() == d.span() && category_match(g, d.category()))
        })
        .count();
    let mut proposed_ranges: Vec<_> = detections.iter().map(|d| d.span()).collect();
    proposed_ranges.sort_unstable();
    row["detection"] = json!({"reported":detections.len(),"gold_sensitive":sensitive.len(),
        "predictions_exact_correct":positives,"gold_exact_correct":sensitive_detected,
        "gold_geometry_fully_covered":sensitive.iter().filter(|g| covers(g.span(),&proposed_ranges)).count(),
        "gold_critical_geometry_fully_covered":sensitive.iter().filter(|g|g.critical&&covers(g.span(),&proposed_ranges)).count(),
        "proposed_without_sensitive_overlap":detections.iter().filter(|d|
            !sensitive.iter().any(|g| overlap(g.span(), d.span()))).count(),
        "person_false_positives_without_sensitive_overlap":detections.iter().filter(|d| d.category() == Category::Person && !sensitive.iter().any(|g| overlap(g.span(), d.span()))).count(),
        "person_false_positive_common_roles":detections.iter().filter(|d| d.category() == Category::Person
            && !sensitive.iter().any(|g| overlap(g.span(),d.span()))
            && gold.spans.iter().any(|g| !g.sensitive() && g.category == "common_person_role"
                && overlap(g.span(),d.span()))).count(),
        "explicit_non_sensitive_touched":gold.spans.iter().filter(|g| !g.sensitive() &&
            detections.iter().any(|d| overlap(g.span(),d.span()))).count()});
    let started = Instant::now();
    let plan = store
        .prepare_txt_review(&case.id, rev, &mut draft)
        .map_err(|e| mark(row, "prepare_review", safe_error(e)))?;
    row["prepare_review_ms"] = json!(millis(started));
    let pending = draft.report().identifier_reviews();
    if pending.len() != plan.pending.len() {
        return Err(mark(row, "prepare_review", "review_plan_mismatch"));
    }
    row["mandatory_decisions"] = json!(plan.pending.len());
    row["planned_automatic_substitutions"] = json!(
        plan.proposed
            .iter()
            .filter(|p| p.pseudonym.is_some())
            .count()
    );
    // Research inventory only. The historic fields below remain untouched.
    if std::env::var_os("PSEUDOCRAFT_LEGAL_IDENTITY_SIDECAR").is_some() {
        row["_identity_audit"] = json!({
            "source": "typed_review_plan_pending_candidates",
            "mandatory_rows": plan.pending.len(),
            "with_candidates": plan.pending.iter().filter(|p| !p.candidates.is_empty()).count(),
            "with_compatible_candidate": plan.pending.iter().filter(|p| p.candidates.iter().any(|c| c.compatible)).count(),
            "candidate_options": plan.pending.iter().map(|p| p.candidates.len()).sum::<usize>(),
            "ui_actions_measured": null,
        });
    }
    let wire = serde_json::to_value(&plan.pending)
        .map_err(|_| mark(row, "review", "invalid_plan_serialization"))?;
    let mut decisions = Vec::new();
    let mut mixed = 0;
    for d in pending {
        let span = d.span();
        let mut intersecting: Vec<_> = sensitive
            .iter()
            .map(|g| g.span())
            .filter(|g| overlap(*g, span))
            .collect();
        intersecting.sort_unstable();
        if intersecting.is_empty() {
            decisions.push(ReviewDecision::Keep);
        } else if intersecting.iter().any(|s| contains(*s, span)) {
            decisions.push(ReviewDecision::Automatic);
        } else {
            // Permission to disclose or overmask cannot be inferred for a mixed range.
            mixed += 1;
            decisions.push(ReviewDecision::Automatic);
        }
    }
    row["non_sensitive_pending"] = json!(
        decisions
            .iter()
            .filter(|d| matches!(d, ReviewDecision::Keep))
            .count()
    );
    row["mixed_oracle_ranges_blocked"] = json!(mixed);
    let mut grouped = BTreeMap::<ByteSpan, Vec<usize>>::new();
    let mut group_right = 0;
    let mut group_wrong = 0;
    let mut group_unknown = 0;
    let mut individual = 0;
    for (i, target) in pending.iter().enumerate() {
        individual += wire
            .get(i)
            .and_then(|v| v["s2IdentitySuggestions"].as_array())
            .map_or(0, Vec::len);
        let Some(anchor) = wire
            .get(i)
            .and_then(|v| serde_json::from_value::<ByteSpan>(v["s2IdentityAnchor"].clone()).ok())
        else {
            continue;
        };
        let Some(j) = pending.iter().position(|d| d.span() == anchor) else {
            return Err(mark(row, "review", "anchor_not_pending"));
        };
        match (owner(&gold, target), owner(&gold, &pending[j])) {
            (Some(a), Some(b)) if a == b && target.category() == pending[j].category() => {
                group_right += 1;
                grouped.entry(anchor).or_default().push(i);
            }
            (Some(_), Some(_)) => group_wrong += 1,
            _ => group_unknown += 1,
        }
    }
    let mut historical = BTreeMap::<_, Vec<usize>>::new();
    for (i, (p, d)) in plan.pending.iter().zip(pending).enumerate() {
        if !p.candidates.is_empty() && p.candidates.iter().all(|c| c.compatible) {
            let category = d.category();
            let reason = p.reason as u8;
            let surface = &text[d.span().start..d.span().end];
            let candidate_ids: Vec<_> = p.candidates.iter().map(|c| c.id).collect();
            historical
                .entry((category, reason, surface, candidate_ids))
                .or_default()
                .push(i);
        }
    }
    let historical_max: usize = historical
        .values()
        .map(|cohort| cohort.len().saturating_sub(1))
        .sum();
    let historical_members: BTreeSet<_> = historical
        .values()
        .filter(|cohort| cohort.len() > 1)
        .flatten()
        .copied()
        .collect();
    let incremental_max = grouped
        .values()
        .flatten()
        .filter(|&&i| !historical_members.contains(&i))
        .count();
    row["identity_proposals"] = json!({"group_edges_correct":group_right,"group_edges_wrong":group_wrong,
        "group_edges_unscored":group_unknown,"individual_options":individual});
    row["review_gestures"] = json!({"individual_oracle_actions":pending.len(),
        "historical_grouping_savings_upper_bound":historical_max,
        "new_oracle_supported_savings_upper_bound":group_right,
        "incremental_beyond_historical_savings_upper_bound":incremental_max,
        "real_ui_gestures":null});
    if mixed > 0 {
        return Err(mark(row, "review", "mixed_unresolved_ranges"));
    }
    let mut group_links = Vec::new();
    for (anchor, members) in grouped {
        let index = pending
            .iter()
            .position(|d| d.span() == anchor)
            .ok_or_else(|| mark(row, "review", "anchor_not_pending"))?;
        if members.contains(&index) || !matches!(decisions[index], ReviewDecision::Automatic) {
            return Err(mark(row, "review", "anchor_decision_conflict"));
        }
        decisions[index] = ReviewDecision::Separate;
        for i in members {
            group_links.push((anchor, pending[i].span(), pending[i].category()));
            decisions[i] = serde_json::from_value(json!({"action":"link_s2","anchor":anchor}))
                .map_err(|_| mark(row, "review", "link_not_supported"))?;
        }
    }
    let mut edited = draft.report().clone();
    draft
        .resolve_safe_export_review(&mut edited, &plan, &decisions)
        .map_err(|e| mark(row, "resolve_review", safe_error(e)))?;
    *draft.report_mut() = edited;
    let prepare = Instant::now();
    let preview = store
        .preview_txt(&case.id, rev, &mut draft)
        .map_err(|e| mark(row, "prepare_substitutions", safe_error(e)))?;
    row["prepare_substitutions_ms"] = json!(millis(prepare));
    row["active_substitutions"] = json!(preview.substitutions);
    if preview.substitutions == 0 {
        return Err(mark(
            row,
            "prepare_substitutions",
            "no_active_substitutions",
        ));
    }
    let mut dictionary = store
        .revision(&case.id, rev)
        .map_err(|_| mark(row, "prepare_substitutions", "revision"))?
        .dictionary;
    let output = dictionary
        .rewrite(&bytes, draft.report().clone())
        .map_err(|e| mark(row, "prepare_substitutions", safe_error(e.into())))?;
    if output.bytes != preview.text.as_bytes() || output.substitution_count != preview.substitutions
    {
        return Err(mark(
            row,
            "prepare_substitutions",
            "preview_replacement_trace_mismatch",
        ));
    }
    let export_path = root.join(format!("{id}-protected.txt"));
    let record = store
        .export_txt(&case.id, rev, draft, &export_path)
        .map_err(|e| mark(row, "export", safe_error(e)))?;
    store
        .verify_export(&record.id)
        .map_err(|e| mark(row, "verify_export", safe_error(e)))?;
    if fs::read(export_path).map_err(|_| mark(row, "verify_export", "missing"))? != output.bytes
        || fs::read(source).map_err(|_| mark(row, "verify_export", "source_missing"))? != bytes
    {
        return Err(mark(row, "verify_export", "wrong_bytes_or_source_changed"));
    }
    row["exported"] = json!(true);
    let reopened = Store::open_test_native(&root.join("product-acceptance.db"))
        .map_err(|_| mark(row, "restore", "reopen_failure"))?;
    let exported_dictionary = reopened
        .revision(&case.id, &record.revision_id)
        .map_err(|_| mark(row, "restore", "revision_unavailable"))?
        .dictionary;
    let restored = exported_dictionary.restore(&preview.text);
    row["restored_exact"] = json!(restored.plain_text.as_bytes() == bytes);
    if restored.plain_text.as_bytes() != bytes {
        return Err(mark(row, "restore", "byte_mismatch"));
    }
    let published: Vec<_> = output
        .replacement_spans()
        .iter()
        .map(|r| r.source)
        .collect();
    let critical = sensitive.iter().filter(|g| g.critical).count();
    let complete = sensitive
        .iter()
        .filter(|g| covers(g.span(), &published))
        .count();
    let critical_complete = sensitive
        .iter()
        .filter(|g| g.critical && covers(g.span(), &published))
        .count();
    let partial = sensitive
        .iter()
        .filter(|g| {
            !covers(g.span(), &published) && published.iter().any(|s| overlap(*s, g.span()))
        })
        .count();
    let touched_non_sensitive = gold
        .spans
        .iter()
        .filter(|g| !g.sensitive() && published.iter().any(|s| overlap(*s, g.span())))
        .count();
    row["output_coverage"] = json!({"sensitive_total":sensitive.len(),"sensitive_complete":complete,
        "sensitive_partial":partial,"critical_total":critical,"critical_complete":critical_complete,
        "explicit_non_sensitive_touched":touched_non_sensitive,
        "replacements_without_sensitive_overlap":published.iter().filter(|s| !sensitive.iter().any(|g| overlap(**s,g.span()))).count()});
    alias_pairs(&gold, &output, row);
    row["owner_consistency"] = owner_consistency(&gold, &output, &exported_dictionary)
        .ok_or_else(|| mark(row, "verify_identity", "owner_trace_inconsistent"))?;
    row["review_gestures"]["oracle_selected_links"] = json!(group_links.len());
    let owner_count = confirm_grouped_owners(&exported_dictionary, &output, text, &group_links)
        .ok_or_else(|| mark(row, "verify_identity", "missing_reviewed_assignment"))?;
    row["review_gestures"]["confirmed_owner_and_alias_links"] = json!(owner_count);
    if owner_count != group_links.len() {
        return Err(mark(
            row,
            "verify_identity",
            "linked_owner_or_alias_mismatch",
        ));
    }
    Ok(())
}

#[test]
#[ignore = "requires pinned real model files and frozen public legal acceptance inputs"]
fn legal_product_acceptance() {
    let input = PathBuf::from(
        std::env::var_os("PSEUDOCRAFT_LEGAL_ACCEPTANCE_INPUT").expect("public corpus directory"),
    );
    let output = PathBuf::from(
        std::env::var_os("PSEUDOCRAFT_LEGAL_ACCEPTANCE_OUTPUT").expect("aggregate result path"),
    );
    let profile = std::env::var("PSEUDOCRAFT_LEGAL_ACCEPTANCE_PROFILE").expect("pinned profile");
    let candidate =
        std::env::var("PSEUDOCRAFT_LEGAL_ACCEPTANCE_GIT_SHA").expect("pinned product revision");
    assert!(
        candidate.len() == 40
            && candidate
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    assert!(matches!(profile.as_str(), "m8" | "s0" | "s2"));
    let root = tempfile::tempdir().expect("ephemeral synthetic case store");
    let mut store = Store::open_test_native(&root.path().join("product-acceptance.db"))
        .expect("native Windows store");
    let mut docs = Vec::new();
    let mut identity_docs = Vec::new();
    let sidecar = std::env::var_os("PSEUDOCRAFT_LEGAL_IDENTITY_SIDECAR").map(PathBuf::from);
    if let Some(path) = &sidecar {
        assert_ne!(*path, output);
        assert!(!path.exists(), "refusing to overwrite an existing research report");
    }
    for n in 1..=6 {
        let id = format!("ACC-{n:02}");
        let mut row = json!({"id":id,"exported":false,"restored_exact":false});
        let completed = evaluate(&mut store, &profile, root.path(), &input, &id, &mut row).is_ok();
        row["completed"] = json!(completed);
        if completed {
            row["execution_status"] = json!("completed");
        }
        if sidecar.is_some() {
            let audit = row.as_object_mut().expect("document report map").remove("_identity_audit");
            identity_docs.push(json!({"document":id,
                "execution_status":row["execution_status"], "identity":audit}));
        }
        docs.push(row);
    }
    let all_complete = docs.iter().all(|d| d["completed"] == true);
    let execution_complete = docs.iter().all(|d| {
        matches!(
            d["execution_status"].as_str(),
            Some("completed" | "product_blocked")
        )
    });
    let report = json!({"version":2,"profile":profile,"git_sha":candidate,"input_scope":"public_synthetic_french_legal_acceptance",
        "timing_scope":"inference_calls_ms includes the real model entry points and may include NeMo model loading; inspect_ms includes service intake and detection postprocessing",
        "decision_scope":"synthetic oracle decisions, no real UI gestures collected here",
        "execution_contract":1,"execution_complete":execution_complete,
        "all_documents_completed":all_complete,"documents":docs});
    fs::write(
        output,
        serde_json::to_vec_pretty(&report).expect("aggregate serialization"),
    )
    .expect("write aggregate report");
    if let Some(path) = sidecar {
        use std::{fs::OpenOptions, io::Write};
        let result = json!({"schema":1,"git_sha":candidate,"profile":profile,
                           "documents":identity_docs});
        OpenOptions::new().write(true).create_new(true).open(path)
            .expect("new research sidecar")
            .write_all(&serde_json::to_vec_pretty(&result).expect("aggregate serialization"))
            .expect("write aggregate sidecar");
    }
    assert!(
        execution_complete,
        "native acceptance infrastructure incomplete: read the aggregate report"
    );
}

#[test]
fn legal_product_acceptance_counts_union_not_any_overlap() {
    let span = |start, end| ByteSpan { start, end };
    assert!(covers(span(3, 10), &[span(1, 3), span(3, 6), span(6, 10)]));
    assert!(!covers(span(3, 10), &[span(1, 4), span(5, 10)]));
    assert!(!covers(span(3, 10), &[span(6, 10)]));
    assert!(!overlap(span(3, 6), span(6, 10)));
    assert!(contains(span(3, 10), span(5, 8)));
}

#[test]
fn legal_product_acceptance_owner_evidence_is_not_surface_or_alias_similarity() {
    // A small synthetic representation like the unpacked DPAPI dictionary;
    // tests below only exercise the scorer, not DPAPI.
    let records: IdentityRecords = serde_json::from_value(json!({
        "name_bases":[
            {"original":"owner-a","category":"person","pseudonym":"Alice Romarin"},
            {"original":"owner-b","category":"person","pseudonym":"Léa Prunelle"},
            {"original":"eva duron","category":"person","pseudonym":"Lana Carvi"}
        ],
        "substitutions":[
            {"original":"N. Roche","category":"person","pseudonym":"A. Romarin"},
            {"original":"Eva Duron","category":"person","pseudonym":"Lana Carvi"},
            {"original":"Félix Perron","category":"person","pseudonym":"Alice Romarin"}
        ],
        "alias_owners":[
            {"original":"N. Roche","category":"person","owner":"owner-a","form":"initial"}
        ],
        "reviewed":[
            {"original":"Nora Roche","category":"person","owner":"owner-a","pseudonym":"Alice Romarin","form":"full"},
            {"original":"Nora Roche","category":"person","owner":"owner-b","pseudonym":"Léa Prunelle","form":"full"},
            {"original":"Nora Roche","category":"person","owner":"\u{0}mask-test","pseudonym":"[MASQUE]","form":"full"}
        ]
    })).unwrap();
    let trace = |surface, alias| records.trace(Category::Person, surface, alias);
    assert_eq!(
        trace("Nora Roche", "Alice Romarin"),
        OwnerProof::Reviewed("owner-a")
    );
    assert_eq!(
        trace("Nora Roche", "Léa Prunelle"),
        OwnerProof::Reviewed("owner-b")
    );
    assert_eq!(trace("Nora Roche", "[MASQUE]"), OwnerProof::Neutral);
    assert_eq!(
        trace("N. Roche", "A. Romarin"),
        OwnerProof::AutomaticDerived("owner-a")
    );
    assert_eq!(trace("N. Roche", "Alice Romarin"), OwnerProof::Unrecorded);
    assert_eq!(
        trace("Eva Duron", "Lana Carvi"),
        OwnerProof::AutomaticBase("eva duron")
    );
    assert_eq!(
        trace("Félix Perron", "Alice Romarin"),
        OwnerProof::Unrecorded
    );
    let mut pairs = OwnerPairs::default();
    let a = trace("Nora Roche", "Alice Romarin").owner();
    let b = trace("N. Roche", "A. Romarin").owner();
    let homonym = trace("Nora Roche", "Léa Prunelle").owner();
    let neutral = trace("Nora Roche", "[MASQUE]").owner();
    pairs.add(true, a, b);
    pairs.add(false, a, homonym);
    pairs.add(false, a, b);
    pairs.add(true, a, homonym);
    pairs.add(true, a, neutral);
    pairs.add(false, a, neutral);
    assert_eq!(
        (
            pairs.correct_same,
            pairs.correct_distinct,
            pairs.false_merge,
            pairs.false_split,
            pairs.unobserved_same,
            pairs.unobserved_distinct
        ),
        (1, 1, 1, 1, 1, 1)
    );
}

#[test]
fn legal_product_acceptance_only_classifies_named_app_outcomes() {
    assert!(product_block("review", "mixed_unresolved_ranges"));
    assert!(product_block("prepare_substitutions", "identity_conflict"));
    assert!(product_block("restore", "byte_mismatch"));
    assert!(!product_block("input", "oracle_missing"));
    assert!(!product_block("assets", "m8_load"));
    assert!(!product_block("detect", "inference_assets"));
    assert!(!product_block("export", "other"));
    assert!(!product_block("review", "anchor_not_pending"));
    let mut row = json!({});
    mark(&mut row, "review", "mixed_unresolved_ranges");
    assert_eq!(row["execution_status"], "product_blocked");
    mark(&mut row, "review", "anchor_not_pending");
    assert_eq!(row["execution_status"], "infrastructure_error");
}
