//! Synthetic Windows scoring only. No transcription, Markdown or file path is emitted.
use std::process::ExitCode;

#[cfg(any(test, all(windows, feature = "ocr-preview")))]
#[path = "../../../research/layout-md/m6c4/score.rs"]
mod score;

fn main() -> ExitCode {
    #[cfg(all(windows, feature = "ocr-preview"))]
    {
        std::panic::set_hook(Box::new(|_| {}));
        if let Ok(Some(report)) = std::panic::catch_unwind(score::run) {
            println!("{report}");
            return ExitCode::SUCCESS;
        }
    }
    println!(r#"{{"status":"score_unavailable"}}"#);
    ExitCode::FAILURE
}
