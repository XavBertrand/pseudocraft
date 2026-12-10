#![allow(unexpected_cfgs)]
#[cfg(not(feature = "native"))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}

#[cfg(feature = "native")]
mod runner;
#[cfg(feature = "native")]
fn main() -> std::process::ExitCode {
    runner::main()
}
