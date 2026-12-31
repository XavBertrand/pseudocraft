//! A long-running worker that reads one recording and streams its answer.
//!
//! Same confinement as the page renderer, checked the same way on the suspended
//! process. What differs: the job limits, a read-only handle on one file in
//! addition to the pipes, an output read as it comes, and a kill switch.

use std::{
    ffi::{OsString, c_void},
    fs::File,
    io::{Read, Write},
    mem::size_of,
    os::windows::io::AsRawHandle,
    path::Path,
    ptr::{null, null_mut},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{DuplicateHandle, HANDLE, WAIT_OBJECT_0},
    Security::SECURITY_CAPABILITIES,
    Storage::FileSystem::{FILE_GENERIC_READ, FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType},
    System::{
        JobObjects::{
            CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{
            CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
            GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
            PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
            UpdateProcThreadAttribute, WaitForSingleObject,
        },
        WindowsProgramming::{
            PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT,
            PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
        },
    },
};

use super::{
    Failure, Handle, KillGuard, Profile, command_line, environment_block, ipc, last, ok, pipe,
    token, wide, windows_dir,
};

/// A safety net above the two gibibytes the transcription is meant to stay under.
const MEMORY_CAP: usize = 3 * 1024 * 1024 * 1024;
const ATTRIBUTES: u32 = 5;

struct Attributes {
    ptr: LPPROC_THREAD_ATTRIBUTE_LIST,
    _storage: Vec<usize>,
}

impl Attributes {
    fn new() -> Result<Self, Failure> {
        let mut size = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), ATTRIBUTES, 0, &mut size) };
        if !(1..=64 * 1024).contains(&size) {
            return Err(last("attribute_size"));
        }
        let mut storage = vec![0; size.div_ceil(size_of::<usize>())];
        let ptr = storage.as_mut_ptr().cast();
        ok(
            unsafe { InitializeProcThreadAttributeList(ptr, ATTRIBUTES, 0, &mut size) },
            "attribute_init",
        )?;
        Ok(Self {
            ptr,
            _storage: storage,
        })
    }

    fn set<T>(&self, id: u32, value: &T) -> Result<(), Failure> {
        // The caller keeps the value alive until CreateProcessW returns.
        ok(
            unsafe {
                UpdateProcThreadAttribute(
                    self.ptr,
                    0,
                    id as usize,
                    std::ptr::from_ref(value).cast::<c_void>(),
                    size_of::<T>(),
                    null_mut(),
                    null(),
                )
            },
            "attribute_update",
        )
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.ptr) };
    }
}

struct Job(Handle);

// SAFETY: a job handle has no thread affinity and the calls made on it are
// thread safe.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    fn new() -> Result<Self, Failure> {
        let job = Handle::new(unsafe { CreateJobObjectW(null(), null()) }, "create_job")?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
            | JOB_OBJECT_LIMIT_JOB_MEMORY
            | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.ProcessMemoryLimit = MEMORY_CAP;
        limits.JobMemoryLimit = MEMORY_CAP;
        ok(
            unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            },
            "configure_job",
        )?;
        Ok(Self(job))
    }

    fn kill(&self) {
        unsafe { TerminateJobObject(self.0.0, 0xef01) };
    }
}

/// Stops the worker from any thread.
#[derive(Clone)]
pub struct Killer(Arc<Job>);

impl Killer {
    pub fn kill(&self) {
        self.0.kill();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Exit {
    pub success: bool,
    /// Zero when Windows does not report it.
    pub peak_working_set: usize,
}

/// A running confined worker. Dropping it kills the process; so does the death
/// of this process, which closes the job.
pub struct Worker {
    // Declaration order is drop order: the process first, then its job.
    process: KillGuard,
    job: Arc<Job>,
    output: Option<File>,
    sid: String,
    _watchdog: mpsc::Sender<()>,
}

impl Worker {
    pub fn output(&mut self) -> Option<File> {
        self.output.take()
    }

    pub fn killer(&self) -> Killer {
        Killer(self.job.clone())
    }

    /// Waits for the end, after the output has been read. `success` is false for
    /// any exit code but zero, and when the network policy no longer holds.
    pub(crate) fn wait(self, patience: Duration) -> Result<Exit, Failure> {
        let raw = self.process.0.0;
        let millis = u32::try_from(patience.as_millis()).unwrap_or(u32::MAX - 1);
        if unsafe { WaitForSingleObject(raw, millis) } != WAIT_OBJECT_0 {
            self.job.kill();
            return Err(Failure::Timeout);
        }
        let mut code = 1;
        ok(
            unsafe { GetExitCodeProcess(raw, &mut code) },
            "worker_exit_code",
        )?;
        let mut memory = PROCESS_MEMORY_COUNTERS::default();
        let known = unsafe {
            K32GetProcessMemoryInfo(
                raw,
                &mut memory,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
        } != 0;
        crate::wfp_observation::bfe_running()?;
        crate::net_policy::verify_no_loopback_exemption(&self.sid)?;
        Ok(Exit {
            success: code == 0,
            peak_working_set: if known { memory.PeakWorkingSetSize } else { 0 },
        })
    }
}

/// An inheritable copy of `file` that can only read.
fn read_only(file: &File) -> Result<Handle, Failure> {
    let mut copy: HANDLE = null_mut();
    let current = unsafe { GetCurrentProcess() };
    ok(
        unsafe {
            DuplicateHandle(
                current,
                file.as_raw_handle(),
                current,
                &mut copy,
                FILE_GENERIC_READ,
                1,
                0,
            )
        },
        "duplicate_recording",
    )?;
    let copy = Handle::new(copy, "recording_handle")?;
    if unsafe { GetFileType(copy.0) } != FILE_TYPE_DISK {
        return Err(Failure::Io("recording_not_a_file"));
    }
    Ok(copy)
}

/// Starts the worker. `request` receives the value of the recording's handle in
/// the child and returns what is written on its standard input.
pub(crate) fn spawn(
    profile: &Profile,
    exe: &Path,
    directory: &Path,
    recording: &File,
    request: impl FnOnce(u64) -> Vec<u8>,
    deadline: Duration,
) -> Result<Worker, Failure> {
    let sid = profile.sid_string()?;
    crate::wfp_observation::bfe_running()?;
    crate::net_policy::verify_no_loopback_exemption(&sid)?;
    for (_, counts, _) in crate::wfp_observation::inventory(&sid) {
        if counts.permit != 0 {
            return Err(Failure::Io("explicit_sid_permit_requires_review"));
        }
    }
    let job = Arc::new(Job::new()?);
    let (stdin_r, stdin_w) = pipe(false)?;
    let (stdout_r, stdout_w) = pipe(true)?;
    let (stderr_r, stderr_w) = pipe(true)?;
    let audio = read_only(recording)?;
    let input = request(audio.0 as usize as u64);
    let handles = [stdin_r.0, stdout_w.0, stderr_w.0, audio.0];
    let jobs = [job.0.0];
    let security = SECURITY_CAPABILITIES {
        AppContainerSid: profile.sid,
        Capabilities: null_mut(),
        CapabilityCount: 0,
        Reserved: 0,
    };
    let lpac = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
    let children = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
    let attributes = Attributes::new()?;
    attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &security)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &lpac)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &children)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    // In the job from its creation: no instant where it could outlive us.
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    let startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: stdin_r.0,
            hStdOutput: stdout_w.0,
            hStdError: stderr_w.0,
            ..Default::default()
        },
        lpAttributeList: attributes.ptr,
    };
    let mut information = PROCESS_INFORMATION::default();
    let application = wide(exe.as_os_str())?;
    let cwd = wide(directory.as_os_str())?;
    let mut command = command_line(exe, &[] as &[OsString])?;
    let environment = environment_block(&windows_dir()?, &profile.local_data()?)?;
    ok(
        unsafe {
            CreateProcessW(
                application.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_SUSPENDED
                    | DETACHED_PROCESS
                    | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut information,
            )
        },
        "create_suspended_lpac",
    )?;
    let process = KillGuard(Handle::new(information.hProcess, "process")?);
    let thread_handle = Handle::new(information.hThread, "primary_thread")?;
    let mut in_job = 0;
    ok(
        unsafe { IsProcessInJob(process.0.0, job.0.0, &mut in_job) },
        "verify_job",
    )?;
    if in_job == 0 {
        return Err(Failure::Protocol);
    }
    token::token_flags(process.0.0, profile, true)?;
    for (index, handle) in handles.into_iter().enumerate() {
        let expected = if index == 3 {
            FILE_TYPE_DISK
        } else {
            FILE_TYPE_PIPE
        };
        if unsafe { GetFileType(handle) } != expected
            || !ipc::child_handle_matches(process.0.0, handle)
                .map_err(|_| Failure::Io("allowed_handle_compare"))?
        {
            return Err(Failure::Io("allowlisted_handle_not_inherited"));
        }
    }
    drop((stdin_r, stdout_w, stderr_w, audio));

    let mut writer = stdin_w.file();
    thread::Builder::new()
        .spawn(move || {
            let _ = writer.write_all(&input);
        })
        .map_err(|_| Failure::Io("start_pipe_writer"))?;
    // Native libraries may write there; a full pipe must not stall the worker,
    // and nothing it says is kept.
    let mut error = stderr_r.file();
    thread::Builder::new()
        .spawn(move || {
            let mut block = [0; 4096];
            while error.read(&mut block).is_ok_and(|read| read > 0) {}
        })
        .map_err(|_| Failure::Io("start_stderr_reader"))?;
    let (watchdog, finished) = mpsc::channel::<()>();
    let timed = job.clone();
    thread::Builder::new()
        .spawn(move || {
            if finished.recv_timeout(deadline) == Err(mpsc::RecvTimeoutError::Timeout) {
                timed.kill();
            }
        })
        .map_err(|_| Failure::Io("start_watchdog"))?;
    if unsafe { ResumeThread(thread_handle.0) } != 1 {
        return Err(last("resume_thread"));
    }
    Ok(Worker {
        process,
        job,
        output: Some(stdout_r.file()),
        sid,
        _watchdog: watchdog,
    })
}
