use anonym_core::{
    nemo_runtime::NemoLlmModel,
    txt::contextual::{run_cuda_worker, run_nemo_cuda_worker},
};
use std::{io, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (path, budget, ordinal, nemo) = match args.as_slice() {
        [path, budget, ordinal] => (path, budget, ordinal, None),
        [path, budget, ordinal, kind] => {
            let kind = match kind.to_str() {
                Some("nemo-qwen25-15b") => NemoLlmModel::Qwen25_15b,
                Some("nemo-qwen3-4b") => NemoLlmModel::Qwen3Instruct4b2507,
                _ => return ExitCode::FAILURE,
            };
            (path, budget, ordinal, Some(kind))
        }
        _ => return ExitCode::FAILURE,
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
    let result = if let Some(kind) = nemo {
        run_nemo_cuda_worker(
            &path,
            budget,
            ordinal,
            kind,
            io::stdin().lock(),
            io::stdout().lock(),
        )
    } else {
        run_cuda_worker(
            &path,
            budget,
            ordinal,
            io::stdin().lock(),
            io::stdout().lock(),
        )
    };
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
