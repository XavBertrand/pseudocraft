#[cfg(not(all(feature = "native", feature = "local-llm")))]
fn main() -> std::process::ExitCode {
    eprintln!("This example requires native,local-llm");
    std::process::ExitCode::FAILURE
}

#[cfg(all(feature = "native", feature = "local-llm"))]
#[path = "m8_cuda_qualification/runner.rs"]
mod runner;
#[cfg(all(feature = "native", feature = "local-llm"))]
fn main() -> std::process::ExitCode {
    runner::main()
}
