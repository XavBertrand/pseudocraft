//! Synthetic launch variants and canaries. Never built by the default library.
use super::{BootstrapVariant, Failure, Handle, Profile, run_inner, wide};
use crate::dpapi_canary::BrokerCanaries;
use std::{
    ffi::{OsStr, OsString},
    io,
    path::Path,
    ptr::null,
    time::Duration,
};
use windows_sys::Win32::{
    Storage::FileSystem::PIPE_ACCESS_DUPLEX,
    System::{
        Diagnostics::Debug::{
            GetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
        },
        Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS},
    },
};

pub(crate) const HTTP_PHASES: &[&str] = &[
    "address",
    "system_directory",
    "load_library",
    "resolve",
    "open",
    "timeouts",
    "connect",
    "request",
    "disable_features",
    "autologon",
    "header_limit",
    "send",
    "receive",
    "query_status",
    "status",
];

pub(crate) fn host_pipe(path: &OsStr) -> Result<Handle, Failure> {
    let path = wide(path)?;
    Handle::new(
        unsafe {
            CreateNamedPipeW(
                path.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                1,
                null(),
            )
        },
        "host_pipe_fixture",
    )
}

pub(crate) fn run(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    input: &[u8],
    timeout: Duration,
) -> Result<Vec<u8>, Failure> {
    run_inner(
        profile,
        exe,
        argv,
        stage,
        input,
        timeout,
        // No console inheritance. Unlike CREATE_NO_WINDOW, this mode
        // does not request the console initialization path seen to fail
        // for even a Kernel32-only executable with this AppContainer.
        (BootstrapVariant::Detached, None, None),
    )
}

pub(crate) fn run_no_window_diagnostic(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    timeout: Duration,
) -> Result<Vec<u8>, Failure> {
    run_inner(
        profile,
        exe,
        argv,
        stage,
        b"",
        timeout,
        (BootstrapVariant::NoWindow, None, None),
    )
}

/// Alternate profiles are only reachable through the zero-input synthetic
/// bootstrap matrix, never through the PDFium qualification invocation.
pub(crate) fn run_bootstrap(
    profile: &Profile,
    exe: &Path,
    stage: &Path,
    timeout: Duration,
    variant: BootstrapVariant,
) -> Result<Vec<u8>, Failure> {
    run_inner(
        profile,
        exe,
        &[],
        stage,
        b"",
        timeout,
        (variant, None, None),
    )
}

pub(crate) fn run_standard_diagnostic(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    timeout: Duration,
) -> Result<Vec<u8>, Failure> {
    if !matches!(argv, [m, c, _] if m == "--probe" && (c == "net4" || c == "net6"))
        && !matches!(argv, [m, c] if m == "--probe" && c == "winsock_catalog")
    {
        return Err(Failure::Protocol);
    }
    run_inner(
        profile,
        exe,
        argv,
        stage,
        b"",
        timeout,
        (BootstrapVariant::AppContainerDetached, None, None),
    )
}

pub(crate) fn run_dpapi_canary(
    profile: &Profile,
    exe: &Path,
    stage: &Path,
    timeout: Duration,
    canaries: &BrokerCanaries,
) -> Result<Vec<u8>, Failure> {
    let attest = |child| {
        if !canaries
            .handle_not_inherited(child)
            .map_err(|_| Failure::Io("canary_handle_compare"))?
        {
            return Err(Failure::Io("unexpected_handle_inherited"));
        }
        Ok(())
    };
    let argv = [
        "--probe".into(),
        "dpapi_blob".into(),
        canaries.blob_path().as_os_str().to_owned(),
    ];
    run_inner(
        profile,
        exe,
        &argv,
        stage,
        b"",
        timeout,
        (BootstrapVariant::Detached, Some(&attest), None),
    )
}

pub(crate) fn is_access_denied(error: io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 10013))
}

// The standalone synthetic probe owns its error mode. Do not select
// CREATE_DEFAULT_ERROR_MODE. This standalone synthetic launcher owns the mode;
// it never changes the host registry, system policy or the application process.
pub(crate) fn suppress_critical_error_ui() -> Result<(), Failure> {
    let desired = SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX;
    unsafe {
        SetErrorMode(GetErrorMode() | desired);
        if GetErrorMode() & desired != desired {
            return Err(Failure::Io("error_mode_unverified"));
        }
    }
    Ok(())
}
