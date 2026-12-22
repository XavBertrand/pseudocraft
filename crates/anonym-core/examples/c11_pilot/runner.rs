#[cfg(test)]
use anonym_core::nemo_replay::c11_archive::capture_c11_before_s2;
use anonym_core::{
    nemo_replay::{ProductPhase, c11_archive::replay_c11_before_s2, canonical_source},
    txt::{
        ByteSpan, TxtSession, nemo_exact_group_research::exact_person_groups_in_prepared_review,
        nemo_organization_group_research::organization_suggestions_in_prepared_review,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    process::ExitCode,
};

#[path = "dynamic_io.rs"]
mod dynamic_io;

type Outcome<T> = Result<T, &'static str>;
const MAX_CAPTURE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
const LABELS: &str = include_str!("../../src/nemo_s2_labels.json");
#[cfg(test)]
const PINNED_ORT: &str = include_str!("../../../../tools/m2/runtime-assets.json");
#[cfg(test)]
const PACK_METADATA: &str = "pseudocraft-c11.json";
const CAPTURE_FILE: &str = "capture.json";
const SEAL_FILE: &str = "capture.provenance.json";
const ONE_SHOT_MARKER: &str = ".c11-capture.started";

fn ensure(condition: bool, error: &'static str) -> Outcome<()> {
    condition.then_some(()).ok_or(error)
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

/// Do not follow symbolic links at any component. In the 0700 run directory
/// this also excludes accidental redirects onto a Git tree or shared device.
fn literal_existing(path: &Path) -> Outcome<PathBuf> {
    ensure(path.is_absolute(), "use absolute paths")?;
    let mut previous = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::RootDir => (),
            Component::Normal(name) => {
                previous.push(name);
                let metadata = fs::symlink_metadata(&previous).map_err(|_| "path unavailable")?;
                ensure(!metadata.is_symlink(), "symbolic links are not allowed")?;
            }
            _ => return Err("relative components are not allowed"),
        }
    }
    Ok(previous)
}

fn path_outside_git(path: &Path) -> Outcome<()> {
    for parent in path.ancestors() {
        match fs::symlink_metadata(parent.join(".git")) {
            Ok(_) => return Err("the private directory must be outside any Git tree"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("cannot verify Git tree boundary"),
        }
        // A bare repository has no .git child but HEAD, objects/ and refs/.
        if parent.join("HEAD").is_file()
            && parent.join("objects").is_dir()
            && parent.join("refs").is_dir()
        {
            return Err("the private directory must be outside any Git tree");
        }
    }
    Ok(())
}

fn private_dir(path: &Path) -> Outcome<PathBuf> {
    let path = literal_existing(path)?;
    let m = fs::metadata(&path).map_err(|_| "private directory unavailable")?;
    ensure(
        m.is_dir() && m.mode() & 0o777 == 0o700,
        "capture directory must have mode 0700",
    )?;
    path_outside_git(&path)?;
    // Reject WSL /mnt/ drives explicitly even with metadata emulation.
    ensure(
        !path.starts_with("/mnt"),
        "store the capture on the private WSL filesystem",
    )?;
    Ok(path)
}

fn regular(path: &Path) -> Outcome<(PathBuf, fs::Metadata)> {
    let path = literal_existing(path)?;
    let m = fs::metadata(&path).map_err(|_| "file unavailable")?;
    ensure(m.is_file(), "not a regular file")?;
    Ok((path, m))
}

fn read(path: &Path, upper: u64, private: bool) -> Outcome<Vec<u8>> {
    let (path, meta) = regular(path)?;
    ensure(meta.len() <= upper, "input exceeds the fixed limit")?;
    if private {
        ensure(
            meta.mode() & 0o777 == 0o600 && meta.nlink() == 1,
            "private files must have mode 0600 and one link",
        )?;
    }
    let file = File::open(path).map_err(|_| "cannot read file")?;
    let mut bytes = Vec::new();
    file.take(upper + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read file")?;
    ensure(
        bytes.len() as u64 == meta.len(),
        "file changed while reading",
    )?;
    Ok(bytes)
}

fn file_sha(path: &Path, expected_size: Option<u64>) -> Outcome<String> {
    let (path, meta) = regular(path)?;
    ensure(
        expected_size.is_none_or(|size| meta.len() == size),
        "asset size mismatch",
    )?;
    ensure(
        meta.len() <= 16 * 1024 * 1024 * 1024,
        "asset exceeds the fixed limit",
    )?;
    let mut file = File::open(path).map_err(|_| "cannot read asset")?;
    let mut dig = Sha256::new();
    let mut buf = vec![0_u8; 1024 * 1024];
    let mut len = 0_u64;
    loop {
        let n = file.read(&mut buf).map_err(|_| "cannot read asset")?;
        if n == 0 {
            break;
        }
        len += n as u64;
        ensure(len <= meta.len(), "asset changed while reading")?;
        dig.update(&buf[..n]);
    }
    ensure(len == meta.len(), "asset changed while reading")?;
    Ok(format!("{:x}", dig.finalize()))
}

fn check_absent(path: &Path) -> Outcome<()> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("output or acquisition marker already exists; no retry made"),
    }
}

fn sync_dir(dir: &Path) -> Outcome<()> {
    let handle = File::open(dir).map_err(|_| "cannot open private directory")?;
    handle
        .sync_all()
        .map_err(|_| "cannot sync private directory")
}

fn write_once(path: &Path, data: &[u8]) -> Outcome<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| "cannot create exclusive private file")?;
    ensure(
        file.metadata()
            .map_err(|_| "cannot verify private file")?
            .mode()
            & 0o777
            == 0o600,
        "private file could not be created with mode 0600",
    )?;
    file.write_all(data)
        .map_err(|_| "cannot write private file")?;
    file.sync_all().map_err(|_| "cannot sync private file")
}

/// No-clobber publication of a complete file. Never use rename to replace an
/// existing capture/seal. Partial/staging files remain inaccessible to replay.
fn publish(dir: &Path, name: &str, data: &[u8]) -> Outcome<()> {
    let stage = dir.join(format!(".{name}.partial"));
    write_once(&stage, data)?;
    fs::hard_link(&stage, dir.join(name)).map_err(|_| "cannot publish private file")?;
    fs::remove_file(stage).map_err(|_| "cannot clear partial staging file")?;
    sync_dir(dir)
}

#[cfg(test)]
#[derive(Deserialize)]
struct PackFile {
    bytes: u64,
    sha256: String,
}

#[cfg(test)]
#[derive(Deserialize)]
struct PackMeta {
    schema: u8,
    model: String,
    precision: String,
    base_revision: String,
    adapter_manifest_sha256: String,
    step: u16,
    plan_sha256: String,
    parity: Value,
    files: BTreeMap<String, PackFile>,
}

#[cfg(test)]
const REQUIRED_PACK: [&str; 7] = [
    "boundary_manifest.json",
    "tokenizer.json",
    "encoder_fp32.onnx",
    "routed_gather_fp32.onnx",
    "boundary_head_L64_fp32.onnx",
    "boundary_head_L128_fp32.onnx",
    "boundary_head_L256_fp32.onnx",
];

#[cfg(test)]
fn validate_pack(path: &Path, required_sha: &str) -> Outcome<PathBuf> {
    let graph = literal_existing(path)?;
    let bytes = read(&graph.join(PACK_METADATA), 256 * 1024, false)?;
    ensure(
        sha(&bytes) == required_sha,
        "qualified C11 manifest hash mismatch",
    )?;
    let meta: PackMeta =
        serde_json::from_slice(&bytes).map_err(|_| "invalid C11 qualification metadata")?;
    ensure(
        meta.schema == 1
            && meta.model == "gliner25-c11"
            && meta.precision == "fp32"
            && meta.base_revision == "7b005274e82da37dcf1f5fd9d6a2ef413c6a004c"
            && meta.plan_sha256
                == "33bca90c67da062624bf2e5f2c3ffb3c6e0d7bb7ff07a87e4fa2923c133caeb0"
            && meta.step == 200
            && is_lower_hex(&meta.adapter_manifest_sha256, 64)
            && meta.parity["status"] == "passed"
            && meta.parity["reference_sha256"]
                .as_str()
                .is_some_and(|s| is_lower_hex(s, 64)),
        "unqualified C11 FP32 checkpoint",
    )?;
    ensure(
        REQUIRED_PACK.iter().all(|f| meta.files.contains_key(*f)),
        "qualified package inventory incomplete",
    )?;
    for (name, spec) in &meta.files {
        ensure(
            REQUIRED_PACK.contains(&name.as_str())
                || name
                    .strip_suffix(".data")
                    .is_some_and(|n| n.ends_with(".onnx") && REQUIRED_PACK.contains(&n)),
            "unexpected or unsafe asset in C11 inventory",
        )?;
        ensure(
            is_lower_hex(&spec.sha256, 64)
                && file_sha(&graph.join(name), Some(spec.bytes))? == spec.sha256,
            "qualified C11 asset hash mismatch",
        )?;
    }
    let entries: Result<Vec<_>, _> = fs::read_dir(&graph)
        .map_err(|_| "package directory unreadable")?
        .collect();
    ensure(
        entries
            .map_err(|_| "package inventory unreadable")?
            .iter()
            .all(|entry| {
                let name = entry.file_name();
                name == PACK_METADATA || name.to_str().is_some_and(|n| meta.files.contains_key(n))
            }),
        "unexpected files in qualified C11 package",
    )?;
    let header = read(&graph.join("boundary_manifest.json"), 256 * 1024, false)?;
    let header: Value =
        serde_json::from_slice(&header).map_err(|_| "invalid boundary model metadata")?;
    ensure(
        header["architecture"] == "boundary"
            && header["length_buckets"] == json!([64, 128, 256])
            && header["token_pooling"] == "first",
        "C11 boundary contract mismatch",
    )?;
    Ok(graph)
}

#[cfg(test)]
fn validate_ort(path: &Path, expected: &str) -> Outcome<PathBuf> {
    let path = literal_existing(path)?;
    let pin: Value =
        serde_json::from_str(PINNED_ORT).map_err(|_| "invalid shipped runtime manifest")?;
    ensure(
        pin["wsl"]["sha256"] == expected
            && file_sha(&path, pin["wsl"]["bytes"].as_u64())? == expected,
        "pinned WSL runtime hash mismatch",
    )?;
    Ok(path)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Seal {
    schema: u8,
    c11_profile: String,
    capture_build_sha: String,
    capture_executable_sha256: String,
    source_sha256: String,
    model_manifest_sha256: String,
    ort_sha256: String,
    labels_sha256: String,
    capture_sha256: String,
    capture_bytes: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    schema: u8,
    source_sha256: String,
    model_manifest_sha256: String,
    ort_sha256: String,
    capture_build_sha: String,
}

fn json_bytes<T: Serialize>(value: &T) -> Outcome<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| "cannot encode research metadata")
}

fn compiled_build() -> Outcome<&'static str> {
    let build = option_env!("C11_PILOT_BUILD_SHA")
        .ok_or("compile with C11_PILOT_BUILD_SHA set to the exact clean worktree SHA")?;
    ensure(is_lower_hex(build, 40), "invalid embedded build SHA")?;
    Ok(build)
}

#[cfg(test)]
fn capture(
    source: &Path,
    graph: &Path,
    ort: &Path,
    output: &Path,
    model_sha: &str,
    ort_sha: &str,
    build: &str,
) -> Outcome<()> {
    ensure(
        output.file_name() == Some(OsStr::new(CAPTURE_FILE)),
        "capture output must be named capture.json",
    )?;
    let dir = private_dir(output.parent().ok_or("invalid capture directory")?)?;
    let marker_path = dir.join(ONE_SHOT_MARKER);
    for filename in [
        ONE_SHOT_MARKER,
        CAPTURE_FILE,
        SEAL_FILE,
        ".capture.json.partial",
        ".capture.provenance.json.partial",
    ] {
        check_absent(&dir.join(filename))?;
    }
    let input = read(source, MAX_SOURCE_BYTES, false)?;
    let canonical = canonical_source(&input).map_err(|_| "invalid UTF-8 TXT source")?;
    ensure(
        !canonical.trim().is_empty() && !canonical.contains('\0'),
        "invalid TXT source",
    )?;
    ensure(
        is_lower_hex(model_sha, 64) && is_lower_hex(ort_sha, 64),
        "expected pinned SHA-256 digests",
    )?;
    let graph = validate_pack(graph, model_sha)?;
    let ort = validate_ort(ort, ort_sha)?;
    let executable = env::current_exe().map_err(|_| "cannot resolve research executable")?;
    let executable_hash = file_sha(&executable, None)?;
    let marker = Marker {
        schema: 1,
        source_sha256: sha(&input),
        model_manifest_sha256: model_sha.to_owned(),
        ort_sha256: ort_sha.to_owned(),
        capture_build_sha: build.to_owned(),
    };
    write_once(&marker_path, &json_bytes(&marker)?)?;
    sync_dir(&dir)?;
    // Never call acquisition again, including errors after this point.
    let archive = capture_c11_before_s2(&input, &graph, &ort).map_err(
        |_| "one-shot C11 acquisition failed; preserve the marker and do not retry automatically",
    )?;
    validate_pack(&graph, model_sha)?;
    validate_ort(&ort, ort_sha)?;
    let seal = Seal {
        schema: 1,
        c11_profile: "c11_experimental_s2_cpu_fp32".to_owned(),
        capture_build_sha: marker.capture_build_sha,
        capture_executable_sha256: executable_hash,
        source_sha256: marker.source_sha256,
        model_manifest_sha256: marker.model_manifest_sha256,
        ort_sha256: marker.ort_sha256,
        labels_sha256: sha(LABELS.as_bytes()),
        capture_sha256: sha(&archive),
        capture_bytes: archive.len(),
    };
    publish(&dir, CAPTURE_FILE, &archive)?;
    publish(&dir, SEAL_FILE, &json_bytes(&seal)?)
}

fn seed(s: &str) -> Outcome<[u8; 32]> {
    ensure(is_lower_hex(s, 64), "expected a lowercase 32-byte seed")?;
    let mut bytes = [0; 32];
    for (i, dst) in bytes.iter_mut().enumerate() {
        *dst = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| "invalid fixed seed")?;
    }
    Ok(bytes)
}

fn check_seal(root: &Path, input: &[u8], archive: &[u8]) -> Outcome<Seal> {
    let seal: Seal = serde_json::from_slice(&read(&root.join(SEAL_FILE), 16 * 1024, true)?)
        .map_err(|_| "capture seal incomplete or invalid")?;
    let marker: Marker =
        serde_json::from_slice(&read(&root.join(ONE_SHOT_MARKER), 16 * 1024, true)?)
            .map_err(|_| "capture marker incomplete or invalid")?;
    ensure(
        seal.schema == 1
            && marker.schema == 1
            && seal.c11_profile == "c11_experimental_s2_cpu_fp32"
            && seal.labels_sha256 == sha(LABELS.as_bytes())
            && seal.capture_bytes == archive.len()
            && seal.capture_sha256 == sha(archive)
            && seal.source_sha256 == sha(input)
            && is_lower_hex(&seal.capture_executable_sha256, 64)
            && is_lower_hex(&seal.capture_build_sha, 40)
            && is_lower_hex(&seal.model_manifest_sha256, 64)
            && is_lower_hex(&seal.ort_sha256, 64)
            && seal.capture_build_sha == marker.capture_build_sha
            && seal.source_sha256 == marker.source_sha256
            && seal.model_manifest_sha256 == marker.model_manifest_sha256
            && seal.ort_sha256 == marker.ort_sha256,
        "capture provenance mismatch",
    )?;
    Ok(seal)
}

fn report(
    input: &[u8],
    archive: &[u8],
    seed: [u8; 32],
    build: &str,
    acquired: &str,
) -> Outcome<Value> {
    let source = canonical_source(input).map_err(|_| "invalid UTF-8 TXT source")?;
    let session = TxtSession::with_seed(seed);
    let ProductPhase::Ready { report, review } =
        replay_c11_before_s2(input, archive, &session, &[])
            .map_err(|_| "invalid decoded archive")?
    else {
        return Err("the replay did not prepare a complete initial review");
    };
    let people = exact_person_groups_in_prepared_review(source, &report, &review)
        .map_err(|_| "person proposal validation failed")?;
    let orgs = organization_suggestions_in_prepared_review(source, &report, &review)
        .map_err(|_| "organization proposal validation failed")?;
    let mut in_proposal = BTreeSet::<ByteSpan>::new();
    let mut usable = BTreeSet::<ByteSpan>::new();
    let mut groups = 0_usize;
    let mut eligible_memberships = 0_usize;
    for group in people {
        in_proposal.extend(group.members.iter().map(|m| m.span));
        if group.vetoes.is_empty() {
            let eligible: Vec<_> = group
                .members
                .iter()
                .filter(|m| m.vetoes.is_empty())
                .map(|m| m.span)
                .collect();
            if eligible.len() >= 2 {
                groups += 1;
                eligible_memberships += eligible.len();
                usable.extend(eligible);
            }
        }
    }
    for group in orgs {
        in_proposal.extend(group.members.iter().copied());
        if group.vetoes.is_empty() && group.members.len() >= 2 {
            groups += 1;
            eligible_memberships += group.members.len();
            usable.extend(group.members);
        }
    }
    let mut existing_owner_eligible = BTreeSet::new();
    let explicit_groups = anonym_core::txt::nemo_exact_group_research::existing_owner_groups(
        source,
        &report,
        &review,
        &vec![anonym_core::txt::ReviewDecision::Automatic; review.pending.len()],
        &BTreeSet::new(),
    )
    .map_err(|_| "existing-owner proposal validation failed")?;
    for group in &explicit_groups {
        let spans = group
            .iter()
            .map(|member| member.span)
            .collect::<BTreeSet<_>>();
        in_proposal.extend(&spans);
        usable.extend(&spans);
        existing_owner_eligible.extend(spans);
        eligible_memberships += group.len();
        groups += 1;
    }
    let no_group_reasons = anonym_core::txt::nemo_exact_group_research::exact_group_entry_census(
        source,
        &report,
        &review,
        &in_proposal,
    )
    .map_err(|_| "group census failed")?;
    let nominal = report.nominal_summary(source);
    let by_label =
        report
            .nemo_product_observations()
            .iter()
            .fold(BTreeMap::new(), |mut acc, row| {
                *acc.entry(row.raw.label.as_str()).or_insert(0) += 1usize;
                acc
            });
    let pending = review.pending.len();
    let theoretical = if eligible_memberships == usable.len() {
        pending
            .checked_sub(usable.len())
            .and_then(|n| n.checked_add(groups))
    } else {
        None
    };
    Ok(json!({
        "schema": 1, "stage": "paired_model_free_c11_initial_rust_plan",
        "build_sha": build, "capture_build_sha": acquired,
        "scope": "fresh_seeded_txt_session_no_ocr_no_existing_dictionary",
        "inference_runs_in_replay": 0,
        "pending_lines": pending, "pending_people": nominal.pending_person_rows,
        "established_person_owners": nominal.established_full_name_owners,
        "planned_automatic_rows": report.entities.len(),
        "active_substitutions_observed": Value::Null,
        "rust_usable_groups": groups, "rust_distinct_grouped_pending": usable.len(),
        "initial_existing_owner_groups": explicit_groups.len(),
        "initial_existing_owner_grouped_pending": existing_owner_eligible.len(),
        "initial_no_group_reasons": no_group_reasons,
        "rust_distinct_proposed_pending": in_proposal.len(),
        "rust_distinct_unavailable_pending": in_proposal.difference(&usable).count(),
        "product_observations_by_projected_label": by_label,
        "theoretical_initial_confirmations_or_decisions": theoretical,
        "completed_group_confirmations": Value::Null, "ui_gestures": Value::Null,
        "incorrect_attributions": Value::Null, "unknown_attributions": Value::Null,
        "new_critical_losses": Value::Null, "restoration_exact": Value::Null,
    }))
}

fn replay(
    source: &Path,
    archive_path: &Path,
    output: &Path,
    fixed_seed: &str,
    build: &str,
) -> Outcome<()> {
    ensure(
        archive_path.file_name() == Some(OsStr::new(CAPTURE_FILE)),
        "capture input must be named capture.json",
    )?;
    let archive_dir = private_dir(archive_path.parent().ok_or("invalid capture directory")?)?;
    let out_dir = private_dir(output.parent().ok_or("invalid report directory")?)?;
    let name = output
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or("invalid report filename")?;
    ensure(
        name.starts_with("report-")
            && name.ends_with(".json")
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')),
        "report filename must use report-*.json",
    )?;
    check_absent(&out_dir.join(name))?;
    let input = read(source, MAX_SOURCE_BYTES, false)?;
    let archive = read(&archive_dir.join(CAPTURE_FILE), MAX_CAPTURE_BYTES, true)?;
    let seal = check_seal(&archive_dir, &input, &archive)?;
    let fixed_seed = seed(fixed_seed)?;
    let value = report(&input, &archive, fixed_seed, build, &seal.capture_build_sha)?;
    let output_bytes = json_bytes(&value)?;
    let binding_name = format!("{name}.binding.json");
    check_absent(&out_dir.join(&binding_name))?;
    let executable = env::current_exe().map_err(|_| "cannot resolve research executable")?;
    let binding = json!({
        "schema": 1,
        "profile": "c11_experimental_s2_cpu_fp32",
        "scope": "fresh_seeded_txt_session_no_ocr_no_existing_dictionary",
        "source_sha256": seal.source_sha256,
        "capture_sha256": seal.capture_sha256,
        "capture_build_sha": seal.capture_build_sha,
        "model_manifest_sha256": seal.model_manifest_sha256,
        "ort_sha256": seal.ort_sha256,
        "labels_sha256": seal.labels_sha256,
        "session_seed_sha256": sha(&fixed_seed),
        "replay_build_sha": build,
        "replay_executable_sha256": file_sha(&executable, None)?,
        "report_sha256": sha(&output_bytes),
    });
    publish(&out_dir, name, &output_bytes)?;
    publish(&out_dir, &binding_name, &json_bytes(&binding)?)
}

fn exact_text(value: &OsStr) -> Outcome<&str> {
    value.to_str().ok_or("invalid UTF-8 hexadecimal argument")
}

fn dispatch(args: &[OsString], build: &str) -> Outcome<()> {
    match args {
        [cmd, ..] if cmd == "capture" => Err("this extension does not permit new C11 inference"),
        [cmd, txt, file, out, fixed_seed, expected_sha] if cmd == "replay" => {
            ensure(
                exact_text(expected_sha)? == build,
                "replay executable was built for a different SHA",
            )?;
            replay(
                Path::new(txt),
                Path::new(file),
                Path::new(out),
                exact_text(fixed_seed)?,
                build,
            )
        }
        [cmd, txt, capture, out, fixed_seed, expected_sha] if cmd == "audit" => {
            ensure(
                exact_text(expected_sha)? == build,
                "audit executable build mismatch",
            )?;
            dynamic_io::audit(
                Path::new(txt),
                Path::new(capture),
                Path::new(out),
                None,
                exact_text(fixed_seed)?,
                build,
            )
        }
        [cmd, txt, capture, out, worksheet, fixed_seed, expected_sha] if cmd == "audit" => {
            ensure(
                exact_text(expected_sha)? == build,
                "audit executable build mismatch",
            )?;
            dynamic_io::audit(
                Path::new(txt),
                Path::new(capture),
                Path::new(out),
                Some(Path::new(worksheet)),
                exact_text(fixed_seed)?,
                build,
            )
        }
        [
            cmd,
            txt,
            capture,
            script,
            out,
            fixed_seed,
            prior_sha,
            expected_sha,
        ] if cmd == "scenario-from" => {
            ensure(
                exact_text(expected_sha)? == build,
                "scenario executable build mismatch",
            )?;
            dynamic_io::scenario_from(
                Path::new(txt),
                Path::new(capture),
                Path::new(script),
                Path::new(out),
                exact_text(fixed_seed)?,
                build,
                exact_text(prior_sha)?,
            )
        }
        [cmd, txt, capture, script, out, fixed_seed, expected_sha] if cmd == "scenario" => {
            ensure(
                exact_text(expected_sha)? == build,
                "scenario executable build mismatch",
            )?;
            dynamic_io::scenario(
                Path::new(txt),
                Path::new(capture),
                Path::new(script),
                Path::new(out),
                None,
                exact_text(fixed_seed)?,
                build,
            )
        }
        [
            cmd,
            txt,
            capture,
            script,
            out,
            trace,
            fixed_seed,
            expected_sha,
        ] if cmd == "scenario" => {
            ensure(
                exact_text(expected_sha)? == build,
                "scenario executable build mismatch",
            )?;
            dynamic_io::scenario(
                Path::new(txt),
                Path::new(capture),
                Path::new(script),
                Path::new(out),
                Some(Path::new(trace)),
                exact_text(fixed_seed)?,
                build,
            )
        }
        _ => Err(
            "usage: replay SOURCE CAPTURE REPORT SEED_HEX BUILD_SHA | audit SOURCE CAPTURE REPORT [WORKSHEET] SEED_HEX BUILD_SHA | scenario SOURCE CAPTURE SCENARIO REPORT [TRACE] SEED_HEX BUILD_SHA | scenario-from SOURCE CAPTURE SCENARIO REPORT SEED_HEX PRIOR_SHA BUILD_SHA",
        ),
    }
}

pub(super) fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match compiled_build().and_then(|build| dispatch(&args, build)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Fixed messages only, never a case path or model observation.
            eprintln!("C11 research runner: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
        sync::atomic::{AtomicUsize, Ordering},
    };

    pub(super) struct Temp(pub(super) PathBuf);
    impl Temp {
        pub(super) fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let name = format!(
                "c11-pilot-test-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            );
            let out = std::env::temp_dir().join(name);
            fs::DirBuilder::new().mode(0o700).create(&out).unwrap();
            Self(out)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    pub(super) fn frozen_archive(root: &Path) -> (PathBuf, PathBuf) {
        frozen_archive_with_text(root, "Mme Élodie Varnel confirme.\r\n")
    }

    pub(super) fn frozen_archive_with_text(root: &Path, input: &str) -> (PathBuf, PathBuf) {
        let observations = [
            ("first_name", "Élodie"),
            ("last_name", "Varnel"),
            ("person", "Élodie Varnel"),
        ];
        let rows: Vec<_> = observations.into_iter().map(|(label, spelling)| {
            let start = input.find(spelling).unwrap();
            let end = start + spelling.len();
            json!({"label": label, "utf8": [start, end], "chars": [input[..start].chars().count(), input[..end].chars().count()], "score": 0.96})
        }).collect();
        let data = json!({
            "schema": 1, "contract": "c11-decoded-pre-s2-exact-v1",
            "source_sha256": sha(input.as_bytes()), "complete": true,
            "window_count": 1, "decoded_unique_rows": 3, "rows": rows,
        });
        let capture = root.join(CAPTURE_FILE);
        let source = root.join("original.txt");
        let archive = json_bytes(&data).unwrap();
        write_once(&source, input.as_bytes()).unwrap();
        write_once(&capture, &archive).unwrap();
        let marker = Marker {
            schema: 1,
            source_sha256: sha(input.as_bytes()),
            model_manifest_sha256: "a".repeat(64),
            ort_sha256: "b".repeat(64),
            capture_build_sha: "c".repeat(40),
        };
        let seal = Seal {
            schema: 1,
            c11_profile: "c11_experimental_s2_cpu_fp32".to_string(),
            capture_build_sha: marker.capture_build_sha.clone(),
            capture_executable_sha256: "d".repeat(64),
            source_sha256: marker.source_sha256.clone(),
            model_manifest_sha256: marker.model_manifest_sha256.clone(),
            ort_sha256: marker.ort_sha256.clone(),
            labels_sha256: sha(LABELS.as_bytes()),
            capture_sha256: sha(&archive),
            capture_bytes: archive.len(),
        };
        write_once(&root.join(ONE_SHOT_MARKER), &json_bytes(&marker).unwrap()).unwrap();
        write_once(&root.join(SEAL_FILE), &json_bytes(&seal).unwrap()).unwrap();
        (source, capture)
    }

    #[test]
    fn wsl_private_paths_and_exclusive_publication() {
        let tmp = Temp::new();
        let dir = &tmp.0;
        assert!(private_dir(dir).is_ok());
        publish(dir, "report-test.json", b"first").unwrap();
        let result = dir.join("report-test.json");
        assert_eq!(fs::metadata(&result).unwrap().mode() & 0o777, 0o600);
        assert!(publish(dir, "report-test.json", b"second").is_err());
        assert_eq!(fs::read(&result).unwrap(), b"first");
        let path = dir.join("link");
        symlink(dir, &path).unwrap();
        assert!(private_dir(&path).is_err());
        fs::set_permissions(dir, fs::Permissions::from_mode(0o750)).unwrap();
        assert!(private_dir(dir).is_err());
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        write_once(&dir.join(".git"), b"gitdir: somewhere").unwrap();
        assert!(private_dir(dir).is_err());
    }

    #[test]
    fn headless_replay_uses_synthetic_archive_without_model_or_text_output() {
        let tmp = Temp::new();
        let (source, archive) = frozen_archive(&tmp.0);
        let output = tmp.0.join("report-a.json");
        replay(
            &source,
            &archive,
            &output,
            &"2a".repeat(32),
            &"e".repeat(40),
        )
        .unwrap();
        let bytes = fs::read(&output).unwrap();
        let json: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["inference_runs_in_replay"], 0);
        assert_eq!(
            json["scope"],
            "fresh_seeded_txt_session_no_ocr_no_existing_dictionary"
        );
        assert!(json["ui_gestures"].is_null());
        for hidden in [
            "Varnel",
            "Élodie",
            "original.txt",
            "source_sha256",
            "capture_sha256",
            "ort_sha256",
        ] {
            assert!(!String::from_utf8_lossy(&bytes).contains(hidden));
        }
    }

    #[test]
    fn incomplete_or_changed_replay_never_writes_a_report() {
        let tmp = Temp::new();
        let (source, archive) = frozen_archive(&tmp.0);
        let output = tmp.0.join("report-stale.json");
        fs::write(&source, b"tampered").unwrap();
        assert!(
            replay(
                &source,
                &archive,
                &output,
                &"2a".repeat(32),
                &"e".repeat(40)
            )
            .is_err()
        );
        assert!(!output.exists());
        fs::remove_file(tmp.0.join(SEAL_FILE)).unwrap();
        assert!(
            replay(
                &source,
                &archive,
                &output,
                &"2a".repeat(32),
                &"e".repeat(40)
            )
            .is_err()
        );
        assert!(!output.exists());
    }

    #[test]
    fn persisted_one_shot_marker_refuses_capture_without_loading_any_assets() {
        let tmp = Temp::new();
        let dir = &tmp.0;
        write_once(
            &dir.join(ONE_SHOT_MARKER),
            b"already acquired or interrupted",
        )
        .unwrap();
        let fail = capture(
            Path::new("/nonexistent/test-dossier"),
            Path::new("/nonexistent/model"),
            Path::new("/nonexistent/ort"),
            &dir.join(CAPTURE_FILE),
            &"a".repeat(64),
            &"b".repeat(64),
            &"c".repeat(40),
        )
        .unwrap_err();
        assert_eq!(
            fail,
            "output or acquisition marker already exists; no retry made"
        );
        assert!(!dir.join(CAPTURE_FILE).exists());
    }
}
