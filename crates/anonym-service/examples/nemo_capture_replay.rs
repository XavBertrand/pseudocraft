//! Explicit Windows research executable, never built into PseudoCraft.
#[cfg(windows)]
fn main() -> std::process::ExitCode {
    if let Err(code) = windows::run() {
        // Fixed codes only. No path, source text or underlying runtime error.
        eprintln!("{code}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("experimental_capture_requires_windows_dpapi");
    std::process::ExitCode::FAILURE
}

#[cfg(windows)]
mod windows {
    use anonym_core::{
        inference::NemoProfile,
        nemo_replay::{
            Capture, ProductPhase, canonical_source, capture_cpu, effective_labels, replay,
        },
        txt::{ReviewReason, TxtSession},
    };
    use anonym_service::{files, read_experimental_capture, write_experimental_capture};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read},
        os::windows::fs::OpenOptionsExt,
        path::Path,
    };

    const SCHEMAS_SHA256: &str = "a643882324dfe71d122b015cb03098b3ed22e4cb428a16a73ffc188218090e8f";

    pub fn run() -> Result<(), &'static str> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        match args.as_slice() {
            [mode, source, schema_file, arm, graphs, runtime, output] if mode == "capture" => {
                capture(
                    Path::new(source),
                    Path::new(schema_file),
                    arm.to_str().ok_or("invalid_schema_arm")?,
                    Path::new(graphs),
                    Path::new(runtime),
                    Path::new(output),
                )
            }
            [mode, source, profile, capture] if mode == "replay" => {
                let profile = match profile.to_str() {
                    Some("reference") => NemoProfile::Reference,
                    Some("legal-fr") => NemoProfile::LegalFr,
                    _ => return Err("invalid_profile"),
                };
                replay_capture(Path::new(source), profile, Path::new(capture))
            }
            [mode, source, schemas, arm, artifact] if mode == "replay-detailed" => detailed(
                Path::new(source),
                Path::new(schemas),
                arm.to_str().ok_or("schema_arm")?,
                Path::new(artifact),
                None,
            ),
            [mode, source, schemas, arm, artifact, policy] if mode == "replay-detailed" => {
                detailed(
                    Path::new(source),
                    Path::new(schemas),
                    arm.to_str().ok_or("schema_arm")?,
                    Path::new(artifact),
                    Some(Path::new(policy)),
                )
            }
            _ => Err(
                "usage: capture SOURCE.txt SCHEMAS.json S0|S1|S2 MODEL_DIR ONNXRUNTIME.dll OUT.pcncap | replay SOURCE.txt reference|legal-fr INPUT.pcncap",
            ),
        }
    }

    fn digest(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn value_digest(value: &Value) -> Result<String, &'static str> {
        let bytes = serde_json::to_vec(value).map_err(|_| "replay_report")?;
        Ok(digest(&bytes))
    }

    fn locked_file(path: &Path) -> Result<File, &'static str> {
        files::validate_local(path, false).map_err(|_| "invalid_local_asset_path")?;
        let file = OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ only: pin the checked file during capture.
            .custom_flags(0x0020_0000) // FILE_FLAG_OPEN_REPARSE_POINT
            .open(path)
            .map_err(|_| "asset_open")?;
        if !file.metadata().map_err(|_| "asset_open")?.is_file() {
            return Err("invalid_local_asset_path");
        }
        Ok(file)
    }

    fn pinned_file(
        path: &Path,
        bytes: Option<u64>,
        expected_hash: &str,
    ) -> Result<File, &'static str> {
        let mut file = locked_file(path)?;
        if bytes.is_some_and(|size| file.metadata().map_or(true, |m| m.len() != size)) {
            return Err("asset_integrity");
        }
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash).map_err(|_| "asset_open")?;
        if format!("{:x}", hash.finalize()) != expected_hash {
            return Err("asset_integrity");
        }
        Ok(file)
    }

    fn capture(
        source: &Path,
        manifest: &Path,
        arm: &str,
        graph_dir: &Path,
        ort: &Path,
        output: &Path,
    ) -> Result<(), &'static str> {
        let git = option_env!("PSEUDOCRAFT_EXPERIMENT_GIT").ok_or("missing_build_commit")?;
        if git.len() != 40 || !git.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("invalid_build_commit");
        }
        files::validate_local(output, true).map_err(|_| "invalid_capture_destination")?;
        if output.extension().and_then(|ext| ext.to_str()) != Some("pcncap")
            || !matches!(fs::symlink_metadata(output), Err(e) if e.kind() == io::ErrorKind::NotFound)
        {
            return Err("invalid_capture_destination");
        }
        let (_, document) = files::read_source(source).map_err(|_| "invalid_source_file")?;
        let text = canonical_source(&document).map_err(|_| "invalid_source_file")?;
        let mut schema_bytes = Vec::new();
        locked_file(manifest)?
            .take(100_001)
            .read_to_end(&mut schema_bytes)
            .map_err(|_| "schema_read")?;
        if digest(&schema_bytes) != SCHEMAS_SHA256 {
            return Err("schema_integrity");
        }
        let schemas: Value = serde_json::from_slice(&schema_bytes).map_err(|_| "schema_parse")?;
        let size = match arm {
            "S0" => 65,
            "S1" => 68,
            "S2" => 54,
            _ => return Err("invalid_schema_arm"),
        };
        let row = &schemas["schemas"][arm];
        let labels: Vec<String> = serde_json::from_value(
            row.get("native_order")
                .unwrap_or(&row["model_order"])
                .clone(),
        )
        .map_err(|_| "schema_parse")?;
        if labels.len() != size {
            return Err("schema_integrity");
        }
        let manifest: Value = serde_json::from_str(include_str!(
            "../../../tools/nemo-compatible/gliner2-native-pack.json"
        ))
        .map_err(|_| "model_manifest")?;
        let mut assets = Vec::new();
        for entry in manifest["files"].as_array().ok_or("model_manifest")? {
            assets.push(pinned_file(
                &graph_dir.join(entry["name"].as_str().ok_or("model_manifest")?),
                Some(entry["bytes"].as_u64().ok_or("model_manifest")?),
                entry["sha256"].as_str().ok_or("model_manifest")?,
            )?);
        }
        let runtime: Value =
            serde_json::from_str(include_str!("../../../tools/m2/runtime-assets.json"))
                .map_err(|_| "runtime_manifest")?;
        let libs = &runtime["windows"]["files"];
        let directory = ort.parent().ok_or("runtime_manifest")?;
        if ort.file_name().and_then(|name| name.to_str()) != Some("onnxruntime.dll") {
            return Err("runtime_manifest");
        }
        assets.push(pinned_file(
            ort,
            None,
            libs["onnxruntime/capi/onnxruntime.dll"]
                .as_str()
                .ok_or("runtime_manifest")?,
        )?);
        assets.push(pinned_file(
            &directory.join("onnxruntime_providers_shared.dll"),
            None,
            libs["onnxruntime/capi/onnxruntime_providers_shared.dll"]
                .as_str()
                .ok_or("runtime_manifest")?,
        )?);
        let started = std::time::Instant::now();
        let plaintext = zeroize::Zeroizing::new(
            capture_cpu(
                text,
                graph_dir,
                &graph_dir.join("tokenizer.json"),
                ort,
                &effective_labels(&labels),
                git,
                &|| false,
            )
            .map_err(|_| "head_capture_failed")?,
        );
        let windows = Capture::decode(&plaintext)
            .map_err(|_| "head_capture_invalid")?
            .window_count();
        write_experimental_capture(output, &plaintext).map_err(|_| "capture_not_saved")?;
        println!(
            "{}",
            json!({"capture_saved": true, "backend": "cpu", "arm": arm, "windows": windows,
                "capture_and_seal_ms": started.elapsed().as_millis()})
        );
        drop(assets);
        Ok(())
    }

    fn detailed(
        source: &Path,
        schema_file: &Path,
        arm: &str,
        artifact: &Path,
        policy: Option<&Path>,
    ) -> Result<(), &'static str> {
        use std::{collections::BTreeMap, io::IsTerminal};
        if std::io::stdout().is_terminal() {
            return Err("private_pipe_required");
        }
        let count = match arm {
            "S0" => 65,
            "S1" => 68,
            "S2" => 54,
            _ => return Err("schema_arm"),
        };
        let mut bytes = Vec::new();
        locked_file(schema_file)?
            .take(100_001)
            .read_to_end(&mut bytes)
            .map_err(|_| "schema_read")?;
        if digest(&bytes) != SCHEMAS_SHA256 {
            return Err("schema_integrity");
        }
        let parsed: Value = serde_json::from_slice(&bytes).map_err(|_| "schema_parse")?;
        let row = &parsed["schemas"][arm];
        let listed: Vec<String> = serde_json::from_value(
            row.get("native_order")
                .unwrap_or(&row["model_order"])
                .clone(),
        )
        .map_err(|_| "schema_parse")?;
        if listed.len() != count {
            return Err("schema_integrity");
        }
        let (_, document) = files::read_source(source).map_err(|_| "invalid_source_file")?;
        let protected = read_experimental_capture(artifact).map_err(|_| "capture_open_failed")?;
        let capture = Capture::decode(protected.payload()).map_err(|_| "head_capture_invalid")?;
        if !capture.matches_labels(&effective_labels(&listed)) {
            return Err("capture_arm_mismatch");
        }
        let git = option_env!("PSEUDOCRAFT_EXPERIMENT_GIT").ok_or("missing_build_commit")?;
        let pack: Value = serde_json::from_str(include_str!(
            "../../../tools/nemo-compatible/gliner2-native-pack.json"
        ))
        .map_err(|_| "model_manifest")?;
        let runtime: Value =
            serde_json::from_str(include_str!("../../../tools/m2/runtime-assets.json"))
                .map_err(|_| "runtime_manifest")?;
        let hash = |name: &str| {
            pack["files"]
                .as_array()?
                .iter()
                .find(|entry| entry["name"].as_str() == Some(name))?["sha256"]
                .as_str()
        };
        let expected = [
            hash("encoder.onnx").ok_or("model_manifest")?,
            hash("head.onnx").ok_or("model_manifest")?,
            hash("tokenizer.json").ok_or("model_manifest")?,
            runtime["windows"]["files"]["onnxruntime/capi/onnxruntime.dll"]
                .as_str()
                .ok_or("runtime_manifest")?,
        ];
        if !capture.matches_provenance(git, expected) {
            return Err("capture_provenance_mismatch");
        }
        let mut thresholds = BTreeMap::new();
        if let Some(path) = policy {
            let mut bytes = Vec::new();
            locked_file(path)?
                .take(16_385)
                .read_to_end(&mut bytes)
                .map_err(|_| "policy_read")?;
            if bytes.len() > 16_384 {
                return Err("policy_limit");
            }
            thresholds = serde_json::from_slice(&bytes).map_err(|_| "policy_parse")?;
        }
        let row = anonym_core::nemo_replay::calibration_record(&document, &capture, &thresholds)
            .map_err(|_| "calibration_replay_failed")?;
        serde_json::to_writer(std::io::stdout().lock(), &row).map_err(|_| "private_pipe_write")
    }

    fn replay_capture(
        source: &Path,
        profile: NemoProfile,
        artifact: &Path,
    ) -> Result<(), &'static str> {
        let (_, document) = files::read_source(source).map_err(|_| "invalid_source_file")?;
        let text = canonical_source(&document).map_err(|_| "invalid_source_file")?;
        let protected = read_experimental_capture(artifact).map_err(|_| "capture_open_failed")?;
        let capture = Capture::decode(protected.payload()).map_err(|_| "head_capture_invalid")?;
        let neural = capture.replay(text).map_err(|_| "head_replay_failed")?;
        let result = replay(
            &document,
            &neural,
            &TxtSession::with_seed([42; 32]),
            &[],
            profile,
        )
        .map_err(|_| "deterministic_replay_failed")?;
        let trace = &result.native.evidence;
        let detector = serde_json::to_value(neural.values().collect::<Vec<_>>())
            .map_err(|_| "replay_report")?;
        let final_entities =
            serde_json::to_value(&result.native.final_entities).map_err(|_| "replay_report")?;
        let product = match &result.product {
            ProductPhase::Ready { report, review } => {
                let mut reasons = [0usize; 3];
                for item in &review.pending {
                    reasons[match item.reason {
                        ReviewReason::Identifier => 0,
                        ReviewReason::AmbiguousIdentity => 1,
                        ReviewReason::IdentityConflict => 2,
                    }] += 1;
                }
                json!({"status":"review_ready", "automatic":report.entities.len(),
                    "review_identifier":reasons[0], "review_ambiguous_identity":reasons[1],
                    "review_identity_conflict":reasons[2], "groups_proposed":
                        review.proposed.iter().map(|p| p.group).collect::<std::collections::BTreeSet<_>>().len()})
            }
            ProductPhase::MappingBlocked {
                reason,
                completed,
                total,
            } => {
                json!({"status":"mapping_blocked","reason":reason,"completed":completed,"total":total})
            }
            ProductPhase::ReviewBlocked => json!({"status":"review_blocked"}),
        };
        println!(
            "{}",
            json!({
                "windows":capture.window_count(), "neural":neural.len(),
                "final_entities":result.native.final_entities.entities.len(),
                "profile":profile, "product":product,
                "human_decisions":"not_loaded", "history":"empty_research_session", "export":"not_attempted",
                "local_comparison_sha256":{
                    "neural":value_digest(&detector)?,
                    "regex":value_digest(&trace["_regex_detection_results"])?,
                    "admission":value_digest(&trace["_admission_results"])?,
                    "reconciliation":value_digest(&trace["_reconciled_candidates"])?,
                    "final_entities":value_digest(&final_entities)?,
                }
            })
        );
        Ok(())
    }
}
