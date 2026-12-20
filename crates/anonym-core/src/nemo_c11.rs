//! Headless C11 CPU detector and unchanged post-detector S2 policy.
//! This feature has no LLM dependency and can be verified independently.
use crate::inference::direct::initialize_pinned_runtime;
use nemo_gliner2_qualification::{
    c11_boundary::BoundaryRuntime,
    infer::EntityMap,
    native::{self, Backend as NemoBackend, NativeResult, NemoProgress, NemoStage},
    prepare::windows_with_width,
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum C11Failure {
    Cancelled,
    InvalidInput,
    OrtInitialization,
    ModelUnavailable,
    CandidateContract,
    OrtExecution,
}

pub(crate) fn analyze(
    source: &str,
    graph_dir: &Path,
    ort_library: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(NemoProgress),
) -> Result<NativeResult, C11Failure> {
    let check = || {
        if cancel.load(Ordering::Acquire) {
            Err(C11Failure::Cancelled)
        } else {
            Ok(())
        }
    };
    let event = |stage, completed, total, backend| NemoProgress {
        stage,
        completed,
        total,
        backend,
        retries: 0,
        retry_reason: None,
    };
    check()?;
    if source.is_empty() || source.contains('\0') {
        return Err(C11Failure::InvalidInput);
    }
    progress(event(NemoStage::Preparing, 0, None, None));
    initialize_pinned_runtime(ort_library).map_err(|_| C11Failure::OrtInitialization)?;
    let mut runtime = BoundaryRuntime::from_initialized_path(graph_dir)
        .map_err(|_| C11Failure::ModelUnavailable)?;
    let labels: Vec<String> = serde_json::from_str(include_str!("nemo_s2_labels.json"))
        .map_err(|_| C11Failure::InvalidInput)?;
    let doc = [source.to_owned()];
    let mut selected = None;
    for width in [128, 96, 64, 32] {
        let windows = windows_with_width(&doc, width);
        let mut fits = true;
        for window in &windows {
            check()?;
            let piece = source
                .get(window.byte[0]..window.byte[1])
                .ok_or(C11Failure::InvalidInput)?;
            if !runtime
                .window_fits(piece, &labels)
                .map_err(|_| C11Failure::CandidateContract)?
            {
                fits = false;
                break;
            }
        }
        if fits {
            selected = Some(windows);
            break;
        }
    }
    let Some(windows) = selected else {
        return Err(C11Failure::CandidateContract);
    };
    let total = windows.len();
    let mut raw = EntityMap::new();
    for (i, window) in windows.iter().enumerate() {
        check()?;
        progress(event(
            NemoStage::Detection,
            i,
            Some(total),
            Some(NemoBackend::Cpu),
        ));
        let piece = source
            .get(window.byte[0]..window.byte[1])
            .ok_or(C11Failure::InvalidInput)?;
        // C11's native floor for the first experimental arm. S2 still applies
        // its own unchanged label/geometry rules to the complete candidate map.
        for (_, mut item) in runtime
            .extract(piece, &labels, 0.20)
            .map_err(|_| C11Failure::OrtExecution)?
        {
            for b in &mut item.utf8 {
                *b += window.byte[0];
            }
            for c in &mut item.char {
                *c += window.char[0];
            }
            let key = (item.char, item.label.clone());
            if raw.get(&key).is_none_or(|old| item.score > old.score) {
                raw.insert(key, item);
            }
        }
    }
    check()?;
    let result = native::finalize_configured_cpu(source, &raw, total, &|source, evidence| {
        crate::txt::experimental_s2::project_native_evidence(source, evidence)
            .map_err(|_| "S2 source geometry".into())
    })
    .map_err(|_| C11Failure::CandidateContract)?;
    check()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn rejects_cancelled_or_invalid_input_before_opening_models() {
        let missing = Path::new("not-a-c11-pack");
        assert_eq!(
            analyze(
                "Texte fictif.",
                missing,
                missing,
                &AtomicBool::new(true),
                |_| panic!("cancelled run reported progress")
            )
            .err(),
            Some(C11Failure::Cancelled)
        );
        assert_eq!(
            analyze(
                "nul\0 interne",
                missing,
                missing,
                &AtomicBool::new(false),
                |_| panic!("invalid input reported progress")
            )
            .err(),
            Some(C11Failure::InvalidInput)
        );
    }
}
