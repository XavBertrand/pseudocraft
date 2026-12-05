//! Historical loopback diagnostics only; not part of the production verdict.
use crate::launch::{
    Failure, Profile,
    probe::{HTTP_PHASES, run_standard_diagnostic},
};
use std::{
    ffi::OsString,
    io,
    net::{SocketAddr, TcpListener},
    path::Path,
    thread,
    time::{Duration, SystemTime},
};

const CHECKED: &[u8] = b"fixed_check_pass\n";
const TIMEOUT: Duration = Duration::from_secs(8);

pub(crate) static WINSOCK_FAILURE: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

pub(crate) fn winsock_failure(phase: u32, error: i32) -> Failure {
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

pub(crate) fn http_failure(error: crate::http_canary::HttpFailure) -> Failure {
    let index = HTTP_PHASES
        .iter()
        .position(|&s| s == error.phase)
        .unwrap_or(0x7f);
    let code = error.code.min(u16::MAX as u32);
    let denied = if error.winsock == Some(10013) {
        0x0080_0000
    } else {
        0
    };
    WINSOCK_FAILURE.store(
        0x5400_0000 | ((index as u32) << 16) | code | denied,
        std::sync::atomic::Ordering::Relaxed,
    );
    Failure::Protocol
}

pub(crate) fn loopback_control(address: SocketAddr, expected_connect: bool) -> Result<(), Failure> {
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, INVALID_SOCKET, IPPROTO_TCP,
        SOCK_STREAM, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, WSACleanup, WSADATA, WSAEACCES,
        WSAGetLastError, WSAStartup, closesocket, connect, socket,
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
            return if !expected_connect && code == WSAEACCES {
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
        if (expected_connect && code == 0) || (!expected_connect && code != 0 && error == WSAEACCES)
        {
            Ok(())
        } else {
            Err(winsock_failure(3, error))
        }
    })();
    unsafe { WSACleanup() };
    result
}

pub(crate) fn qualify(
    profile: &Profile,
    exe: &Path,
    stage: &Path,
    child: &impl Fn(&[OsString]) -> Result<Vec<u8>, Failure>,
    checked: &impl Fn(&[OsString], &[u8]) -> Result<(), Failure>,
    record: &mut impl FnMut(&str, Result<(), Failure>),
) {
    let diagnostic = |label: &str, result: Result<Vec<u8>, Failure>| match result {
        Ok(reply) if reply == CHECKED => println!("qualification_diagnostic:{label}:pass"),
        Ok(_) => println!("qualification_diagnostic:{label}:unexpected_reply"),
        Err(error) => println!("qualification_diagnostic:{label}:fail:{error}"),
    };
    let catalog = ["--probe".into(), "winsock_catalog".into()];
    diagnostic("lpac_catalog_open", child(&catalog));
    diagnostic(
        "standard_catalog_open",
        run_standard_diagnostic(profile, exe, &catalog, stage, TIMEOUT),
    );

    for (family, listen, label, check) in [
        ("ipv4_positive", "127.0.0.1:0", "lpac_ipv4", "net4"),
        ("ipv6_positive", "[::1]:0", "lpac_ipv6", "net6"),
    ] {
        let setup = (|| {
            let listener = TcpListener::bind(listen).map_err(|_| Failure::Io("bind_control"))?;
            listener
                .set_nonblocking(true)
                .map_err(|_| Failure::Io("nonblocking_control"))?;
            let addr = listener
                .local_addr()
                .map_err(|_| Failure::Io("listener_address"))?;
            // Same raw Winsock functions and version as the restricted arm.
            loopback_control(addr, true)?;
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            loop {
                match listener.accept() {
                    Ok((socket, _)) => {
                        drop(socket);
                        break;
                    }
                    Err(e)
                        if e.kind() == io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => return Err(Failure::Io("positive_listener_did_not_accept")),
                }
            }
            Ok((listener, addr))
        })();
        match setup {
            Ok((listener, addr)) => {
                record(family, Ok(()));
                let denied = checked(
                    &["--probe".into(), check.into(), addr.to_string().into()],
                    CHECKED,
                );
                let no_connection = listener
                    .accept()
                    .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock);
                record(
                    label,
                    denied.and(if no_connection {
                        Ok(())
                    } else {
                        Err(Failure::Protocol)
                    }),
                );
                let comparison = ["--probe".into(), check.into(), addr.to_string().into()];
                diagnostic(
                    if check == "net4" {
                        "standard_appcontainer_ipv4"
                    } else {
                        "standard_appcontainer_ipv6"
                    },
                    run_standard_diagnostic(profile, exe, &comparison, stage, TIMEOUT),
                );
            }
            Err(error) => {
                record(family, Err(error));
                record(label, Err(Failure::Io("positive_control_missing")));
            }
        }
    }
    for (family, listen, policy) in [
        ("ipv4", "127.0.0.1:0", "net_policy4"),
        ("ipv6", "[::1]:0", "net_policy6"),
    ] {
        let advisory = child(&["--probe".into(), policy.into()]);
        match advisory {
            Ok(reply) => {
                let value = std::str::from_utf8(&reply)
                    .ok()
                    .and_then(|line| line.trim_end().strip_prefix("policy_advisory:"))
                    .and_then(|n| n.parse::<u8>().ok());
                if let Some(value) = value {
                    println!("qualification_diagnostic:net_policy_{family}:type:{value}");
                } else {
                    println!("qualification_diagnostic:net_policy_{family}:invalid_reply");
                }
            }
            Err(error) => println!("qualification_diagnostic:net_policy_{family}:{error}"),
        }

        let result = (|| {
            let listener =
                TcpListener::bind(listen).map_err(|_| Failure::Io("http_loopback_bind"))?;
            let addr = listener
                .local_addr()
                .map_err(|_| Failure::Io("http_loopback_address"))?;
            let observed = crate::http_matrix::observer(listener)?;
            let response = crate::http_canary::try_loopback_http(addr).map_err(http_failure);
            let connection = observed
                .join()
                .map_err(|_| Failure::Io("http_observer_panic"))??;
            response?;
            if !connection {
                return Err(Failure::Io("http_positive_not_observed"));
            }
            Ok(())
        })();
        if let Err(error) = result {
            let code = WINSOCK_FAILURE.swap(0, std::sync::atomic::Ordering::Relaxed);
            let status = if code == 0 {
                error
            } else {
                Failure::Child(code)
            };
            println!("qualification_diagnostic:http_positive_{family}:fail:{status}");
            println!("qualification_diagnostic:http_lpac_{family}:not_run_no_positive");
            continue;
        }
        println!("qualification_diagnostic:http_positive_{family}:pass");

        let result = (|| {
            let listener =
                TcpListener::bind(listen).map_err(|_| Failure::Io("http_loopback_bind"))?;
            let addr = listener
                .local_addr()
                .map_err(|_| Failure::Io("http_loopback_address"))?;
            let observed = crate::http_matrix::observer(listener)?;
            let interval_begin = SystemTime::now();
            let attempt = checked(
                &["--probe".into(), "http".into(), addr.to_string().into()],
                CHECKED,
            );
            let interval_end = SystemTime::now();
            let connection = observed
                .join()
                .map_err(|_| Failure::Io("http_observer_panic"))??;
            if connection || attempt.is_ok() {
                println!("qualification_diagnostic:http_lpac_{family}:unexpected_connection");
            } else if let Err(error) = &attempt {
                println!("qualification_diagnostic:http_lpac_{family}:no_connection:{error}");
            }
            let observation = crate::wfp_observation::events::observe(
                &profile.sid_string()?,
                exe,
                addr,
                interval_begin,
                interval_end,
            );
            let observation = match observation {
                crate::wfp_observation::events::Observation::MatchedDrop => "matched_drop",
                crate::wfp_observation::events::Observation::NoMatchedDrop => "no_matching_drop",
                crate::wfp_observation::events::Observation::Unavailable => "unavailable",
            };
            println!("qualification_diagnostic:wfp_{family}:{observation}");
            if connection || attempt.is_ok() {
                return Err(Failure::Io("unexpected_http_loopback_connection"));
            }
            Ok(())
        })();
        // The alternate probe can demonstrate a violation but cannot
        // substitute for a missed required TCP security check.
        if let Err(error) = result {
            record(
                if family == "ipv4" {
                    "http_lpac_ipv4"
                } else {
                    "http_lpac_ipv6"
                },
                Err(error),
            );
        }
    }
}
