#![cfg_attr(not(windows), allow(dead_code))]
#[cfg(windows)]
mod launch;

#[cfg(windows)]
mod gate {
    use std::{
        env,
        ffi::{OsStr, OsString},
        fs::{self, File, OpenOptions},
        io::{self, Read, Write},
        net::{SocketAddr, TcpListener},
        path::{Path, PathBuf},
        process::{self, Command, Stdio},
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use crate::launch::{
        BootstrapVariant, Failure, Profile, host_pipe, is_access_denied, run, run_bootstrap,
        run_no_window_diagnostic, windows_dir,
    };

    pub(super) static WINSOCK_FAILURE: std::sync::atomic::AtomicU32 =
        std::sync::atomic::AtomicU32::new(0);

    fn winsock_failure(phase: u32, error: i32) -> Failure {
        // Diagnostic-only namespace transports a phase and WinSock number,
        // never stderr or arbitrary strings. Error 0 is an unexpected join.
        let error = u32::try_from(error)
            .ok()
            .filter(|n| *n <= u16::MAX as u32)
            .unwrap_or(u16::MAX as u32);
        WINSOCK_FAILURE.store(
            0x5300_0000 | (phase << 16) | error,
            std::sync::atomic::Ordering::Relaxed,
        );
        Failure::Protocol
    }

    fn loopback_denied(address: SocketAddr) -> Result<(), Failure> {
        use windows_sys::Win32::Networking::WinSock::{
            AF_INET, AF_INET6, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, INVALID_SOCKET,
            IPPROTO_TCP, SOCK_STREAM, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, WSACleanup, WSADATA,
            WSAEACCES, WSAGetLastError, WSAStartup, closesocket, connect, socket,
        };
        if !address.ip().is_loopback() {
            return Err(Failure::Protocol);
        }
        let mut data = WSADATA::default();
        let startup = unsafe { WSAStartup(0x0202, &mut data) };
        if startup != 0 {
            // Access denied during initialization is not a measured socket denial.
            return Err(winsock_failure(1, startup));
        }
        let result = (|| {
            let family = if address.is_ipv4() { AF_INET } else { AF_INET6 };
            let handle = unsafe { socket(i32::from(family), SOCK_STREAM, IPPROTO_TCP) };
            if handle == INVALID_SOCKET {
                let code = unsafe { WSAGetLastError() };
                return if code == WSAEACCES {
                    Ok(())
                } else {
                    Err(winsock_failure(2, code))
                };
            }
            // Only a broker-provided, already validated loopback address is used.
            let code = match address {
                SocketAddr::V4(addr) => {
                    let socket_addr = SOCKADDR_IN {
                        sin_family: AF_INET,
                        sin_port: addr.port().to_be(),
                        sin_addr: IN_ADDR {
                            S_un: IN_ADDR_0 {
                                S_addr: u32::from_ne_bytes(addr.ip().octets()),
                            },
                        },
                        ..Default::default()
                    };
                    unsafe {
                        connect(
                            handle,
                            (&socket_addr as *const SOCKADDR_IN).cast::<SOCKADDR>(),
                            size_of::<SOCKADDR_IN>() as i32,
                        )
                    }
                }
                SocketAddr::V6(addr) => {
                    let socket_addr = SOCKADDR_IN6 {
                        sin6_family: AF_INET6,
                        sin6_port: addr.port().to_be(),
                        sin6_addr: IN6_ADDR {
                            u: IN6_ADDR_0 {
                                Byte: addr.ip().octets(),
                            },
                        },
                        ..Default::default()
                    };
                    unsafe {
                        connect(
                            handle,
                            (&socket_addr as *const SOCKADDR_IN6).cast::<SOCKADDR>(),
                            size_of::<SOCKADDR_IN6>() as i32,
                        )
                    }
                }
            };
            let error = if code == 0 {
                0
            } else {
                unsafe { WSAGetLastError() }
            };
            unsafe { closesocket(handle) };
            if error == WSAEACCES {
                Ok(())
            } else {
                Err(winsock_failure(3, error))
            }
        })();
        unsafe { WSACleanup() };
        result
    }

    const TIMEOUT: Duration = Duration::from_secs(8);
    pub(super) static RESTRICTION_STAGE: std::sync::atomic::AtomicU8 =
        std::sync::atomic::AtomicU8::new(0);

    fn restriction_stage(stage: u8) {
        RESTRICTION_STAGE.store(stage, std::sync::atomic::Ordering::Relaxed);
    }

    const STARTED: &[u8] = b"lpac_probe_started\n";
    const SHORT: Duration = Duration::from_millis(300);
    const EXPECTED: &[u8] = b"read_allowed read_denied write_denied loopback4_denied loopback6_denied host_pipe_denied child_denied memory_denied\n";

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn local_probe(args: &[OsString]) -> Result<(), Failure> {
        let [
            host_file,
            allowed_file,
            forbidden_write,
            ipv4,
            ipv6,
            foreign_pipe,
        ] = args
        else {
            return Err(Failure::Protocol);
        };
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
        for (i, item) in [ipv4, ipv6].into_iter().enumerate() {
            restriction_stage(3 + i as u8);
            let addr: SocketAddr = item
                .to_str()
                .and_then(|v| v.parse().ok())
                .ok_or(Failure::Protocol)?;
            loopback_denied(addr)?;
        }
        // The parent holds a live host pipe throughout the probe. Windows
        // may deny access or hide a pipe outside the AppContainer namespace.
        restriction_stage(5);
        if !File::open(foreign_pipe).is_err_and(|e| matches!(e.raw_os_error(), Some(2 | 5))) {
            return Err(Failure::Protocol);
        }
        restriction_stage(6);
        let self_path = env::current_exe().map_err(|_| Failure::Io("probe_path"))?;
        match Command::new(self_path).arg("--probe-delay").spawn() {
            Err(error) if matches!(error.raw_os_error(), Some(5 | 367 | 1816)) => {}
            _ => return Err(Failure::Protocol),
        }
        // Reserve+commit above the job ceiling without touching any physical
        // pages. This tests that the committed-memory limit is effective.
        restriction_stage(7);
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        unsafe {
            let ptr = VirtualAlloc(
                std::ptr::null(),
                600 * 1024 * 1024,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if !ptr.is_null() {
                VirtualFree(ptr, 0, MEM_RELEASE);
                return Err(Failure::Protocol);
            }
        }
        restriction_stage(8);
        io::stdout()
            .write_all(EXPECTED)
            .map_err(|_| Failure::Io("probe_reply"))?;
        Ok(())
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
        let frame = run(
            profile,
            &path,
            &[
                OsString::from("--library"),
                copy.into_os_string(),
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
        Ok(())
    }

    fn qualify(worker: Option<(&OsStr, &OsStr)>) -> Result<(), Failure> {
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
        // Same binary and strict launch as the other probes, but no file,
        // registry, network, external DLL, or document operations. Its exact
        // reply proves that the child reached application code.
        if run(
            &profile,
            &exe,
            &[OsString::from("--probe-startup")],
            &stage,
            b"",
            TIMEOUT,
        )
        .map_err(|error| error.at("lpac_startup"))?
            != STARTED
        {
            return Err(Failure::Protocol.at("lpac_startup"));
        }
        // A live listener means refusals cannot be mistaken for "no server".
        let ipv4 = TcpListener::bind("127.0.0.1:0").map_err(|_| Failure::Io("bind_ipv4"))?;
        let ipv6 = TcpListener::bind("[::1]:0").map_err(|_| Failure::Io("bind_ipv6"))?;
        let address = |listener: &TcpListener| {
            listener
                .local_addr()
                .map(|addr| OsString::from(addr.to_string()))
                .map_err(|_| Failure::Io("test_addr"))
        };
        let pipe_path = OsString::from(format!(r"\\.\pipe\{name}"));
        let _foreign_pipe = host_pipe(&pipe_path)?;
        let outputs = run(
            &profile,
            &exe,
            &[
                OsString::from("--probe"),
                host.into_os_string(),
                allowed.into_os_string(),
                forbidden.as_os_str().to_owned(),
                address(&ipv4)?,
                address(&ipv6)?,
                pipe_path,
            ],
            &stage,
            b"",
            TIMEOUT,
        )
        .map_err(|error| error.at("lpac_restrictions"))?;
        if outputs != EXPECTED || forbidden.exists() {
            return Err(Failure::Protocol);
        }
        for listener in [ipv4, ipv6] {
            listener
                .set_nonblocking(true)
                .map_err(|_| Failure::Io("listener_nonblocking"))?;
            if !listener
                .accept()
                .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
            {
                return Err(Failure::Protocol);
            }
        }
        let negative = |a: &str, wait| run(&profile, &exe, &[OsString::from(a)], &stage, b"", wait);
        if !matches!(negative("--probe-delay", SHORT), Err(Failure::Timeout))
            || !matches!(negative("--probe-output", TIMEOUT), Err(Failure::PipeLimit))
            || !matches!(negative("--probe-crash", TIMEOUT), Err(Failure::Child(_)))
        {
            return Err(Failure::Protocol);
        }
        if let Some((exe, dll)) = worker {
            validate_worker(&profile, &stage, exe, dll)?;
            println!(
                "{{\"schema\":1,\"status\":\"synthetic_qualified\",\"scope\":\"lpac_job_and_pdfium_fixture\"}}"
            );
        } else {
            println!(
                "{{\"schema\":1,\"status\":\"synthetic_qualified\",\"scope\":\"lpac_job_only\"}}"
            );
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
        let zero = stage_file(source.join("pseudocraft-lpac-bootstrap-exit.exe"), &staged)
            .and_then(|()| {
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
            [mode] if mode == "qualify" => qualify(None),
            [mode] if mode == "diagnose-startup" => diagnose_startup(),
            [mode, worker, exe, lib, dll]
                if mode == "qualify" && worker == "--worker" && lib == "--library" =>
            {
                qualify(Some((exe, dll)))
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
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::{panic, sync::atomic::Ordering};
    let restriction_child = std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--probe");
    if restriction_child {
        // Fixed diagnostic signals, never panic payloads or client paths.
        panic::set_hook(Box::new(|_| {}));
        let result = panic::catch_unwind(|| {
            launch::suppress_critical_error_ui().and_then(|()| gate::entry())
        });
        let stage = gate::RESTRICTION_STAGE.load(Ordering::Relaxed);
        let socket_code = gate::WINSOCK_FAILURE.load(Ordering::Relaxed);
        if matches!(result, Ok(Err(_))) && socket_code != 0 {
            // ExitProcess preserves the full DWORD for the restricted broker.
            unsafe { windows_sys::Win32::System::Threading::ExitProcess(socket_code) }
        }
        return match result {
            Ok(Ok(())) => std::process::ExitCode::SUCCESS,
            Ok(Err(_)) => std::process::ExitCode::from(130 + stage),
            Err(_) => std::process::ExitCode::from(160 + stage),
        };
    }
    if let Err(error) = launch::suppress_critical_error_ui().and_then(|()| gate::entry()) {
        eprintln!("synthetic qualification failed: {error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("synthetic LPAC qualification requires Windows");
    std::process::ExitCode::FAILURE
}
