#![cfg_attr(not(windows), allow(dead_code))]
#[cfg(windows)]
#[path = "probe/dpapi_canary.rs"]
mod dpapi_canary;
#[cfg(windows)]
#[path = "probe/http_canary.rs"]
mod http_canary;
#[cfg(windows)]
#[path = "probe/http_matrix.rs"]
mod http_matrix;
#[cfg(windows)]
mod launch;
#[cfg(windows)]
#[path = "probe/legacy_network.rs"]
mod legacy_network;
#[cfg(windows)]
mod net_policy;
#[cfg(windows)]
mod wfp_observation;

#[cfg(windows)]
#[path = "probe/gate.rs"]
mod gate;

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
            launch::probe::suppress_critical_error_ui().and_then(|()| gate::entry())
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
    if let Err(error) = launch::probe::suppress_critical_error_ui().and_then(|()| gate::entry()) {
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
