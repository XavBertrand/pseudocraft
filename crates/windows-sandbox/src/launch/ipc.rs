//! Bounded transport after suspend-time security checks have passed.
use super::{Failure, Handle, KillGuard, last, ok};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CompareObjectHandles, DuplicateHandle, ERROR_INVALID_HANDLE, ERROR_NOT_SAME_OBJECT,
        GetLastError, HANDLE, SetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    System::{
        JobObjects::TerminateJobObject,
        Threading::{GetCurrentProcess, GetExitCodeProcess, ResumeThread, WaitForSingleObject},
    },
};

const STDOUT_CAP: usize = 16 * 1024;
const STDERR_CAP: usize = 4 * 1024;

pub(super) struct ParentPipes {
    pub(super) input: Handle,
    pub(super) output: Handle,
    pub(super) error: Handle,
}

pub(super) fn transfer(
    job: &Handle,
    process: &KillGuard,
    primary_thread: &Handle,
    pipes: ParentPipes,
    input: &[u8],
    timeout: Duration,
    production_stdout_cap: Option<usize>,
) -> Result<Vec<u8>, Failure> {
    let production = production_stdout_cap.is_some();
    let mut writer = pipes.input.file();
    let (send, receive) = mpsc::channel();
    if production {
        // The worker has to run to drain a document larger than the pipe.
        // On any failure KillGuard and the job close the child's endpoints,
        // unblocking this writer. No PDF is written to the filesystem.
        let input = input.to_vec();
        let reply = send.clone();
        thread::Builder::new()
            .spawn(move || {
                let result = writer
                    .write_all(&input)
                    .map(|()| Vec::new())
                    .map_err(|_| Failure::Io("write_input"));
                drop(writer);
                let _ = reply.send((2, result));
            })
            .map_err(|_| Failure::Io("start_pipe_writer"))?;
    } else {
        writer
            .write_all(input)
            .map_err(|_| Failure::Io("write_input"))?;
        drop(writer);
    }
    let tx = send.clone();
    let out = pipes.output.file();
    let err = pipes.error.file();
    let cap = production_stdout_cap.unwrap_or(STDOUT_CAP);
    thread::Builder::new()
        .spawn(move || {
            let _ = tx.send((0, capture(out, cap)));
        })
        .map_err(|_| Failure::Io("start_stdout_reader"))?;
    thread::Builder::new()
        .spawn(move || {
            let _ = send.send((1, capture(err, STDERR_CAP)));
        })
        .map_err(|_| Failure::Io("start_stderr_reader"))?;
    if unsafe { ResumeThread(primary_thread.0) } != 1 {
        return Err(last("resume_thread"));
    }
    let deadline = Instant::now() + timeout;
    let mut packets: [Option<Vec<u8>>; 3] = [None, None, (!production).then(Vec::new)];
    loop {
        while let Ok((index, data)) = receive.try_recv() {
            if matches!(data, Err(Failure::PipeLimit)) {
                stop(job, process)?;
                return Err(Failure::PipeLimit);
            }
            packets[index] = Some(data?);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let wait_ms = remaining.as_millis().min(15) as u32;
        // Prefer a signalled process over a simultaneously expiring deadline.
        match unsafe { WaitForSingleObject(process.0.0, wait_ms) } {
            WAIT_TIMEOUT if remaining.is_zero() => {
                stop(job, process)?;
                return Err(Failure::Timeout);
            }
            WAIT_TIMEOUT => continue,
            WAIT_OBJECT_0 => break,
            _ => return Err(last("wait_process")),
        }
    }
    // A loader exit is authoritative even when a pipe has not reached EOF.
    let mut exit = 0;
    ok(
        unsafe { GetExitCodeProcess(process.0.0, &mut exit) },
        "worker_exit_code",
    )?;
    if exit != 0 {
        return Err(Failure::Child(exit));
    }
    while packets.iter().any(Option::is_none) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let (index, data) = receive
            .recv_timeout(remaining)
            .map_err(|_| Failure::PipeDrainTimeout)?;
        packets[index] = Some(data?);
    }
    if packets[1].as_ref().is_none_or(|v| !v.is_empty()) {
        return Err(Failure::Protocol);
    }
    packets[0].take().ok_or(Failure::Protocol)
}

fn capture(file: File, cap: usize) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    file.take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Io("read_pipe"))?;
    if bytes.len() > cap {
        Err(Failure::PipeLimit)
    } else {
        Ok(bytes)
    }
}

fn stop(job: &Handle, process: &KillGuard) -> Result<(), Failure> {
    // Successful validation of a timeout/output limit requires the worker
    // to be signaled after stopping the job, not just a local timer expiry.
    let raw = process.0.0;
    let signaled = || unsafe { WaitForSingleObject(raw, 0) } == WAIT_OBJECT_0;
    if signaled() {
        return Ok(());
    }
    ok(
        unsafe { TerminateJobObject(job.0, 0xef01) },
        "stop_limited_job",
    )?;
    if unsafe { WaitForSingleObject(raw, 1500) } != WAIT_OBJECT_0 {
        return Err(Failure::Io("worker_not_reaped"));
    }
    Ok(())
}

/// Observe the child's corresponding numeric handle slot while suspended,
/// via the broker's own PROCESS_DUP_HANDLE creation handle. CreateProcessW
/// preserves an inherited handle's value. A reused slot is not evidence of
/// inheritance: CompareObjectHandles compares the actual kernel object.
/// No object contents are read and no handle is created/closed in the child.
pub(crate) fn child_handle_matches(
    child_process: HANDLE,
    expected_parent_handle: HANDLE,
) -> io::Result<bool> {
    let mut duplicate: HANDLE = null_mut();
    // SAFETY: both supplied handles are live in the broker (the expected
    // handle number is intentionally interpreted in the child handle table).
    // Only the broker gets a duplicate, with no desired access or inheritance.
    // Options=0: never close the child's source or copy its access rights.
    if unsafe {
        DuplicateHandle(
            child_process,
            expected_parent_handle,
            GetCurrentProcess(),
            &mut duplicate,
            0,
            0,
            0,
        )
    } == 0
    {
        let code = unsafe { GetLastError() };
        return if code == ERROR_INVALID_HANDLE {
            Ok(false)
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        };
    }
    if duplicate.is_null() {
        return Err(io::Error::other("missing child handle duplicate"));
    }
    // SAFETY: DuplicateHandle successfully returned a new local owned handle.
    let duplicate = unsafe { OwnedHandle::from_raw_handle(duplicate) };
    // SAFETY: both handle objects are live in the broker.
    let (same, status) = unsafe {
        SetLastError(0);
        let same = CompareObjectHandles(expected_parent_handle, duplicate.as_raw_handle());
        (same != 0, GetLastError())
    };
    if same {
        Ok(true)
    } else if status == ERROR_NOT_SAME_OBJECT {
        Ok(false)
    } else {
        Err(io::Error::other("inconclusive child handle identity"))
    }
}
