//! WSL-only private research CLI. Never run against a dossier in CI.
#[cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    feature = "nemo-c11",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
#[path = "c11_pilot/runner.rs"]
mod runner;

#[cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    feature = "nemo-c11",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
))]
fn main() -> std::process::ExitCode {
    runner::main()
}

#[cfg(not(all(
    target_os = "linux",
    target_arch = "x86_64",
    feature = "nemo-c11",
    feature = "nemo-replay",
    feature = "identity-diagnostics"
)))]
fn main() -> std::process::ExitCode {
    eprintln!(
        "Research runner requires Linux x86_64 and nemo-c11,nemo-replay,identity-diagnostics"
    );
    std::process::ExitCode::FAILURE
}
