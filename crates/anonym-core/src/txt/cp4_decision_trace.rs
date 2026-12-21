//! Read-only, thread-local instrumentation. No text and no model access.
use super::ByteSpan;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug)]
pub struct Cp4DecisionTrace {
    pub span: ByteSpan,
    pub step: &'static str,
    pub rule: &'static str,
}

thread_local! {
    static TRACE: RefCell<Option<Vec<Cp4DecisionTrace>>> = const { RefCell::new(None) };
}

/// Only callers of this explicit audit entry point collect diagnostics.
/// A private guard restores the previous collector even on unwinding.
pub fn collect_cp4_decision_trace<T>(run: impl FnOnce() -> T) -> (T, Vec<Cp4DecisionTrace>) {
    struct Restore(Option<Vec<Cp4DecisionTrace>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TRACE.with(|trace| *trace.borrow_mut() = self.0.take());
        }
    }
    let guard = Restore(TRACE.with(|trace| trace.replace(Some(Vec::new()))));
    let out = run();
    let result = TRACE.with(|trace| trace.take().unwrap_or_default());
    drop(guard);
    (out, result)
}

pub(super) fn note(span: ByteSpan, step: &'static str, rule: &'static str) {
    TRACE.with(|trace| {
        if let Some(rows) = trace.borrow_mut().as_mut() {
            rows.push(Cp4DecisionTrace { span, step, rule });
        }
    });
}
