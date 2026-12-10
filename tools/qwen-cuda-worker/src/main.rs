use anonym_core::txt::contextual::run_cuda_worker;
use std::{io, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path, budget, ordinal] = args.as_slice() else {
        return ExitCode::FAILURE;
    };
    let path = PathBuf::from(path);
    let Some(budget) = budget.to_str().and_then(|value| value.parse::<u64>().ok()) else {
        return ExitCode::FAILURE;
    };
    let ordinal = match ordinal.to_str() {
        Some("auto") => None,
        Some(value) => match value.parse::<u32>() {
            Ok(id) => Some(id),
            Err(_) => return ExitCode::FAILURE,
        },
        None => return ExitCode::FAILURE,
    };
    if !path.is_absolute() {
        return ExitCode::FAILURE;
    }
    // Never print runtime errors, model output or document fragments to logs.
    if run_cuda_worker(
        &path,
        budget,
        ordinal,
        io::stdin().lock(),
        io::stdout().lock(),
    )
    .is_ok()
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
