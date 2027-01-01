//! Runs one C11 step over the windows on several threads and hands the results
//! to the calling thread in window order, so the outcome does not depend on the
//! number of threads. An error, a panic or a cancellation fails the whole step.
use super::{C11Failure, check_cancel};
use std::{
    collections::BTreeMap,
    ops::ControlFlow,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

const MAX_THREADS: usize = 8;

/// Half of the logical processors, at most eight, never more than the windows.
/// `requested` is for tests and measurements; no screen sets it.
pub(super) fn thread_count(requested: Option<usize>, available: usize, windows: usize) -> usize {
    requested
        .unwrap_or_else(|| (available / 2).min(MAX_THREADS))
        .min(windows)
        .max(1)
}

pub(super) fn available() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

/// `completed` receives the number of finished windows, strictly increasing.
/// `merge` sees each result once, in window order, until it breaks.
pub(super) fn in_order<T: Send>(
    count: usize,
    threads: usize,
    cancel: &AtomicBool,
    work: impl Fn(usize) -> Result<T, C11Failure> + Sync,
    mut completed: impl FnMut(usize),
    mut merge: impl FnMut(usize, T) -> ControlFlow<()>,
) -> Result<(), C11Failure> {
    check_cancel(cancel)?;
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let outcome = thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        for _ in 0..threads.max(1) {
            let (send, next, stop, work) = (send.clone(), &next, &stop, &work);
            scope.spawn(move || {
                while !stop.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= count {
                        break;
                    }
                    let result = catch_unwind(AssertUnwindSafe(|| work(i)))
                        .unwrap_or(Err(C11Failure::OrtExecution));
                    if send.send((i, result)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        let (mut waiting, mut merged, mut done) = (BTreeMap::new(), 0, 0);
        let outcome = 'receive: {
            for (i, result) in receive {
                if result.is_ok() {
                    done += 1;
                    completed(done);
                }
                if let Err(error) = check_cancel(cancel) {
                    break 'receive Err(error);
                }
                waiting.insert(i, result);
                while let Some(result) = waiting.remove(&merged) {
                    match result {
                        Ok(value) => {
                            if merge(merged, value).is_break() {
                                break 'receive Ok(());
                            }
                            merged += 1;
                        }
                        Err(error) => break 'receive Err(error),
                    }
                }
            }
            // Never a partial success.
            if merged == count {
                Ok(())
            } else {
                Err(C11Failure::OrtExecution)
            }
        };
        stop.store(true, Ordering::Release);
        outcome
    });
    check_cancel(cancel)?;
    outcome
}
