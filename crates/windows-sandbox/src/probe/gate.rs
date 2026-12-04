use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::launch::{
    BootstrapVariant, Failure, Profile,
    probe::{
        host_pipe, is_access_denied, run, run_bootstrap, run_dpapi_canary, run_no_window_diagnostic,
    },
    windows_dir,
};

// Console entry point reads only the stable exit-code signal.
pub(super) use crate::legacy_network::WINSOCK_FAILURE;
use crate::legacy_network::{http_failure, loopback_control, winsock_failure};

const TIMEOUT: Duration = Duration::from_secs(8);
pub(super) static RESTRICTION_STAGE: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(0);

fn restriction_stage(stage: u8) {
    RESTRICTION_STAGE.store(stage, std::sync::atomic::Ordering::Relaxed);
}

const STARTED: &[u8] = b"lpac_probe_started\n";
const SHORT: Duration = Duration::from_millis(300);
const CHECKED: &[u8] = b"fixed_check_pass\n";

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn local_probe(args: &[OsString]) -> Result<(), Failure> {
    let [check, tail @ ..] = args else {
        return Err(Failure::Protocol);
    };
    match (check.to_str(), tail) {
        (Some("files"), [host_file, allowed_file, forbidden_write]) => {
            restriction_stage(1);
            let mut allowed = Vec::new();
            File::open(allowed_file)
                .map_err(|_| Failure::Io("read_expected_grant"))?
                .take(32)
                .read_to_end(&mut allowed)
                .map_err(|_| Failure::Io("read_expected_bytes"))?;
            if allowed != b"analytical fixture" {
                return Err(Failure::Protocol);
            }
            restriction_stage(2);
            if !File::open(host_file).is_err_and(is_access_denied)
                || !OpenOptions::new()
                    .append(true)
                    .open(host_file)
                    .is_err_and(is_access_denied)
                || !OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(forbidden_write)
                    .is_err_and(is_access_denied)
            {
                return Err(Failure::Protocol);
            }
        }
        (Some("net4" | "net6"), [addr]) => {
            let v4 = check == "net4";
            restriction_stage(if v4 { 3 } else { 4 });
            let addr: SocketAddr = addr
                .to_str()
                .and_then(|v| v.parse().ok())
                .ok_or(Failure::Protocol)?;
            if addr.is_ipv4() != v4 {
                return Err(Failure::Protocol);
            }
            loopback_control(addr, false)?;
        }
        (Some("dpapi_blob"), [path]) => {
            if !crate::dpapi_canary::child_blob_denied(Path::new(path)) {
                return Err(Failure::Io("dpapi_blob_access_not_denied"));
            }
        }
        (Some("http"), [raw]) => {
            let address: SocketAddr = raw
                .to_str()
                .and_then(|s| s.parse().ok())
                .ok_or(Failure::Protocol)?;
            crate::http_canary::try_loopback_http(address).map_err(http_failure)?;
        }
        (Some("net_policy4" | "net_policy6"), []) => {
            let kind = crate::net_policy::diagnose_loopback(check == "net_policy4")?;
            if kind > 255 {
                return Err(Failure::Protocol);
            }
            return writeln!(io::stdout(), "policy_advisory:{kind}")
                .map_err(|_| Failure::Io("policy_reply"));
        }
        (Some("winsock_catalog"), []) => {
            // Diagnostic only: a read-only open of a specific system
            // key. No values are read, no change to registry permissions.
            use windows_sys::Win32::System::Registry::{
                HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, RegCloseKey, RegOpenKeyExW,
            };
            let key: Vec<u16> =
                r"SYSTEM\CurrentControlSet\Services\WinSock2\Parameters\Protocol_Catalog9"
                    .encode_utf16()
                    .chain([0])
                    .collect();
            let mut handle = std::ptr::null_mut();
            let status = unsafe {
                RegOpenKeyExW(
                    HKEY_LOCAL_MACHINE,
                    key.as_ptr(),
                    0,
                    KEY_QUERY_VALUE,
                    &mut handle,
                )
            };
            if status != 0 {
                return Err(winsock_failure(4, status as i32));
            }
            unsafe { RegCloseKey(handle) };
        }
        (Some("named_pipe"), [foreign_pipe]) => {
            // A fixture server is alive outside the container during this check.
            restriction_stage(5);
            if !File::open(foreign_pipe).is_err_and(|e| matches!(e.raw_os_error(), Some(2 | 5))) {
                return Err(Failure::Protocol);
            }
        }
        (Some("child"), []) => {
            restriction_stage(6);
            let self_path = env::current_exe().map_err(|_| Failure::Io("probe_path"))?;
            match Command::new(self_path).arg("--probe-delay").spawn() {
                Err(error) if matches!(error.raw_os_error(), Some(5 | 367 | 1816)) => {}
                Ok(mut child) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Failure::Protocol);
                }
                Err(_) => return Err(Failure::Protocol),
            }
        }
        (Some("memory"), []) => {
            restriction_stage(7);
            use windows_sys::Win32::System::Memory::{
                MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
            };
            unsafe {
                let ptr = VirtualAlloc(
                    std::ptr::null_mut(),
                    600 * 1024 * 1024,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                );
                if !ptr.is_null() {
                    VirtualFree(ptr, 0, MEM_RELEASE);
                    return Err(Failure::Protocol);
                }
            }
        }
        _ => return Err(Failure::Protocol),
    }
    restriction_stage(8);
    io::stdout()
        .write_all(CHECKED)
        .map_err(|_| Failure::Io("probe_reply"))
}

fn grant_read_execute(stage: &Path, profile: &Profile) -> Result<(), Failure> {
    let sid = profile.sid_string()?;
    let icacls = windows_dir()?.join("System32").join("icacls.exe");
    // Execute Windows' own ACL tool only on a fresh research staging path.
    // No user file, executable arguments, or paths are supplied by a PDF.
    let result = Command::new(icacls)
        .arg(stage)
        .arg("/grant:r")
        .arg(format!("*{sid}:(OI)(CI)(RX)"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| Failure::Io("acl_setup"))?;
    if !result.success() {
        return Err(Failure::Io("acl_grant"));
    }
    Ok(())
}

fn fixture() -> Vec<u8> {
    // Exact public-only vector fixture generated by ../pdfium-worker/smoke.py.
    let content = b"q 0 g 0 0 36 36 re f Q\n";
    let stream = [
        format!("<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        content,
        b"endstream",
    ]
    .concat();
    let objects: [&[u8]; 4] = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 1 /Kids [4 0 R] >>",
        &stream,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 72 72] /Rotate 0 /Resources << >> /Contents 3 0 R >>",
    ];
    let mut data = b"%PDF-1.4\n%\xc2\xb5\xc2\xb5\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.into_iter().enumerate() {
        offsets.push(data.len());
        data.extend(format!("{} 0 obj\n", i + 1).as_bytes());
        data.extend(object);
        data.extend(b"\nendobj\n");
    }
    let xref = data.len();
    data.extend(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets {
        data.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    data.extend(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    data
}

fn stage_file(from: impl AsRef<Path>, to: &Path) -> Result<(), Failure> {
    // Create a fresh file inheriting the staging directory ACL (do not
    // carry over security metadata from an arbitrary build directory).
    let reader = File::open(from).map_err(|_| Failure::Io("open_trusted_stage_source"))?;
    let mut reader = reader.take(64 * 1024 * 1024 + 1);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|_| Failure::Io("create_staged_file"))?;
    let copied = io::copy(&mut reader, &mut output).map_err(|_| Failure::Io("stage_binary"))?;
    if copied == 0 || reader.limit() == 0 {
        return Err(Failure::Protocol);
    }
    Ok(())
}

fn validate_worker(
    profile: &Profile,
    stage: &Path,
    worker: &OsStr,
    dll: &OsStr,
) -> Result<(), Failure> {
    let path = stage.join("pdfium-worker.exe");
    let copy = stage.join("pdfium.dll");
    stage_file(worker, &path)?;
    stage_file(dll, &copy)?;
    for _ in 0..3 {
        let frame = run(
            profile,
            &path,
            &[
                OsString::from("--library"),
                copy.as_os_str().to_owned(),
                OsString::from("render"),
                OsString::from("0"),
                OsString::from("72"),
            ],
            stage,
            &fixture(),
            TIMEOUT,
        )
        .map_err(|error| error.at("pdfium_render"))?;
        let pixels = frame
            .strip_prefix(b"P5\n72 72\n255\n")
            .ok_or(Failure::Protocol)?;
        if pixels.len() != 72 * 72 || pixels[0] != 255 || pixels[71 * 72] != 0 {
            return Err(Failure::Protocol);
        }
    }
    Ok(())
}

fn qualify(worker: Option<(&OsStr, &OsStr)>, legacy_network: bool) -> Result<(), Failure> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Failure::Protocol)?
        .as_nanos();
    let name = format!("PseudoCraft.Probe.{}.{stamp}", process::id());
    let scratch_path = env::temp_dir().join(&name);
    fs::create_dir(&scratch_path).map_err(|_| Failure::Io("create_scratch"))?;
    // Never install a cleanup guard for a pre-existing, unowned path.
    let scratch = Scratch(scratch_path);
    let host = scratch.0.join("not-granted.txt");
    fs::write(&host, b"analytic outside sandbox").map_err(|_| Failure::Io("host_sentinel"))?;
    let stage = scratch.0.join("worker");
    fs::create_dir(&stage).map_err(|_| Failure::Io("create_stage"))?;
    let profile = Profile::create(&name)?;
    grant_read_execute(&stage, &profile)?;
    let allowed = stage.join("readable.txt");
    let forbidden = stage.join("must-not-exist.txt");
    fs::write(&allowed, b"analytical fixture").map_err(|_| Failure::Io("allowed_fixture"))?;
    let exe = stage.join("qualification-probe.exe");
    stage_file(
        env::current_exe().map_err(|_| Failure::Io("self_path"))?,
        &exe,
    )?;
    let child = |args: &[OsString]| run(&profile, &exe, args, &stage, b"", TIMEOUT);
    let checked = |args: &[OsString], expected: &[u8]| {
        child(args).and_then(|reply| {
            if reply == expected {
                Ok(())
            } else {
                Err(Failure::Protocol)
            }
        })
    };
    let mut failures = 0;
    let mut record = |label: &str, result: Result<(), Failure>| match result {
        Ok(()) => println!("qualification_check:{label}:pass"),
        Err(error) => {
            failures += 1;
            println!("qualification_check:{label}:fail:{error}");
        }
    };

    // These are independent cases: a network problem must not conceal a
    // working PDFium render, or make unrelated safety checks appear passed.
    record(
        "lpac_startup",
        checked(&["--probe-startup".into()], STARTED),
    );
    record(
        "files",
        (|| {
            if fs::read(&host).map_err(|_| Failure::Io("host_sentinel_control"))?
                != b"analytic outside sandbox"
            {
                return Err(Failure::Protocol);
            }
            checked(
                &[
                    "--probe".into(),
                    "files".into(),
                    host.as_os_str().to_owned(),
                    allowed.as_os_str().to_owned(),
                    forbidden.as_os_str().to_owned(),
                ],
                CHECKED,
            )?;
            if forbidden.exists() {
                return Err(Failure::Protocol);
            }
            Ok(())
        })(),
    );
    record(
        "dpapi_and_handle_allowlist",
        (|| {
            let canaries = crate::dpapi_canary::BrokerCanaries::create(&scratch.0)
                .map_err(|_| Failure::Io("create_synthetic_dpapi_control"))?;
            let reply = run_dpapi_canary(&profile, &exe, &stage, TIMEOUT, &canaries)?;
            if reply != CHECKED {
                return Err(Failure::Protocol);
            }
            Ok(())
        })(),
    );
    record(
        "named_pipe",
        (|| {
            let path = OsString::from(format!(r"\\.\pipe\{name}"));
            let _fixture = host_pipe(&path)?;
            checked(&["--probe".into(), "named_pipe".into(), path], CHECKED)
        })(),
    );
    record(
        "child_creation",
        checked(&["--probe".into(), "child".into()], CHECKED),
    );
    record(
        "memory_limit",
        checked(&["--probe".into(), "memory".into()], CHECKED),
    );
    let expect_error = |argument: &str, delay, expected: fn(&Failure) -> bool| match run(
        &profile,
        &exe,
        &[argument.into()],
        &stage,
        b"",
        delay,
    ) {
        Err(error) if expected(&error) => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(Failure::Protocol),
    };
    record(
        "timeout",
        expect_error("--probe-delay", SHORT, |e| matches!(e, Failure::Timeout)),
    );
    record(
        "output_limit",
        expect_error("--probe-output", TIMEOUT, |e| {
            matches!(e, Failure::PipeLimit)
        }),
    );
    record(
        "crash",
        expect_error("--probe-crash", TIMEOUT, |e| matches!(e, Failure::Child(_))),
    );

    record(
        "no_configured_loopback_exemption",
        profile
            .sid_string()
            .and_then(|sid| crate::net_policy::verify_no_loopback_exemption(&sid)),
    );
    if legacy_network {
        crate::legacy_network::qualify(&profile, &exe, &stage, &child, &checked, &mut record);
    } else {
        // BFE health and a per-SID inventory, not a reconstruction of
        // Windows' effective network decision or a new connection probe.
        record(
            "base_filtering_engine_running",
            crate::wfp_observation::bfe_running(),
        );
        let sid = profile.sid_string()?;
        for (layer, counts, inspection) in crate::wfp_observation::inventory(&sid) {
            let status = match inspection {
                Ok(()) => "visible_snapshot".to_string(),
                Err(error) => format!("incomplete:{error}"),
            };
            println!(
                "qualification_diagnostic:wfp_policy:{layer}:{status}:visible={}:exact_block={}:exact_permit={}:exact_other={}:other_scope={}",
                counts.visible, counts.block, counts.permit, counts.other, counts.other_scope,
            );
            if counts.permit != 0 {
                record(
                    "explicit_sid_permit_requires_review",
                    Err(Failure::Protocol),
                );
            }
        }
    }

    if let Some((exe, dll)) = worker {
        record(
            "pdfium_render_3x",
            validate_worker(&profile, &stage, exe, dll),
        );
    }
    if !legacy_network {
        record(
            "no_configured_loopback_exemption_after",
            profile
                .sid_string()
                .and_then(|sid| crate::net_policy::verify_no_loopback_exemption(&sid)),
        );
    }
    if failures > 0 {
        eprintln!("synthetic qualification failed: {failures} independent check(s) failed");
        return Err(Failure::Protocol.at("not_qualified"));
    }
    if !legacy_network {
        println!(
            "{{\"schema\":2,\"status\":\"synthetic_boundary_attested\",\"scope\":\"{}\"}}",
            if worker.is_some() {
                "lpac_job_and_pdfium_fixture"
            } else {
                "lpac_job_only"
            },
        );
    } else if worker.is_some() {
        println!(
            "{{\"schema\":1,\"status\":\"synthetic_qualified\",\"scope\":\"lpac_job_and_pdfium_fixture\"}}"
        );
    } else {
        println!("{{\"schema\":1,\"status\":\"synthetic_qualified\",\"scope\":\"lpac_job_only\"}}");
    }
    Ok(())
}

fn diagnose_startup() -> Result<(), Failure> {
    let original = env::current_exe().map_err(|_| Failure::Io("self_path"))?;
    let source = original.parent().ok_or(Failure::Protocol)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Failure::Protocol)?
        .as_nanos();
    let name = format!("PseudoCraft.Startup.{}.{stamp}", process::id());
    let scratch_path = env::temp_dir().join(&name);
    fs::create_dir(&scratch_path).map_err(|_| Failure::Io("create_scratch"))?;
    let scratch = Scratch(scratch_path);
    let stage = scratch.0.join("worker");
    fs::create_dir(&stage).map_err(|_| Failure::Io("create_stage"))?;
    let profile = Profile::create(&name)?;
    grant_read_execute(&stage, &profile)?;

    struct StartupCase {
        label: &'static str,
        image: std::path::PathBuf,
        args: &'static [&'static str],
        expected: &'static [u8],
    }
    let cases = [
        StartupCase {
            label: "kernel32_only",
            image: source.join("pseudocraft-lpac-bootstrap.exe"),
            args: &[],
            expected: b"lpac_bootstrap_started\n",
        },
        StartupCase {
            label: "pdfium_worker_image",
            image: source.join("pseudocraft-pdfium-worker.exe"),
            args: &["--startup-canary"],
            expected: b"lpac_worker_started\n",
        },
        StartupCase {
            label: "rust_broker_image",
            image: original.clone(),
            args: &["--probe-startup"],
            expected: STARTED,
        },
    ];
    for StartupCase {
        label: stage_name,
        image,
        args,
        expected,
    } in cases
    {
        let staged = stage.join(format!("{stage_name}.exe"));
        let result = stage_file(image, &staged).and_then(|()| {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            run_no_window_diagnostic(&profile, &staged, &args, &stage, TIMEOUT)
        });
        match result {
            Ok(marker) if marker == expected => println!("startup_matrix:{stage_name}:pass"),
            Ok(_) => println!("startup_matrix:{stage_name}:unexpected_reply"),
            Err(error) => println!("startup_matrix:{stage_name}:{error}"),
        }
    }
    // A separate Kernel32-only executable returns a fixed exit code
    // without ever asking for a standard handle.
    let staged = stage.join("bootstrap-exit.exe");
    let zero =
        stage_file(source.join("pseudocraft-lpac-bootstrap-exit.exe"), &staged).and_then(|()| {
            run_bootstrap(
                &profile,
                &staged,
                &stage,
                TIMEOUT,
                BootstrapVariant::NoHandles,
            )
        });
    match zero {
        Err(Failure::Child(138)) => println!("startup_matrix:lpac_no_handles:pass"),
        Err(error) => println!("startup_matrix:lpac_no_handles:{error}"),
        Ok(_) => println!("startup_matrix:lpac_no_handles:unexpected_reply"),
    }
    let staged = stage.join("bootstrap-alternates.exe");
    stage_file(source.join("pseudocraft-lpac-bootstrap.exe"), &staged)?;
    for (label, variant) in [
        ("lpac_detached_console", BootstrapVariant::Detached),
        ("standard_appcontainer", BootstrapVariant::AppContainer),
    ] {
        match run_bootstrap(&profile, &staged, &stage, TIMEOUT, variant) {
            Ok(marker) if marker == b"lpac_bootstrap_started\n" => {
                println!("startup_matrix:{label}:pass")
            }
            Ok(_) => println!("startup_matrix:{label}:unexpected_reply"),
            Err(error) => println!("startup_matrix:{label}:{error}"),
        }
    }
    // Diagnostic matrix deliberately cannot yield a qualified verdict.
    Ok(())
}

pub(crate) fn entry() -> Result<(), Failure> {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "qualify" => qualify(None, false),
        [mode] if mode == "diagnose-startup" => diagnose_startup(),
        [mode, worker, exe, lib, dll]
            if (mode == "qualify" || mode == "diagnose-legacy-network")
                && worker == "--worker"
                && lib == "--library" =>
        {
            qualify(Some((exe, dll)), mode == "diagnose-legacy-network")
        }
        [mode, rest @ ..] if mode == "--probe" => local_probe(rest),
        [mode] if mode == "--probe-startup" => io::stdout()
            .write_all(STARTED)
            .map_err(|_| Failure::Io("startup_reply")),
        [mode] if mode == "--probe-delay" => {
            thread::sleep(Duration::from_secs(30));
            Err(Failure::Protocol)
        }
        [mode] if mode == "--probe-output" => io::stdout()
            .write_all(&[b'x'; 20000])
            .map_err(|_| Failure::Io("probe_stdout")),
        [mode] if mode == "--probe-crash" => process::abort(),
        _ => Err(Failure::Protocol),
    }
}
