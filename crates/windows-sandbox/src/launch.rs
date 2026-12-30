use std::{
    ffi::{OsStr, OsString},
    fs::File,
    mem::size_of,
    os::windows::{ffi::OsStrExt, io::FromRawHandle},
    path::Path,
    ptr::{null, null_mut},
    time::Duration,
};

pub(crate) mod ipc;
mod profile;
#[cfg(all(feature = "audio", not(feature = "probe")))]
pub(crate) mod stream;
mod token;
use profile::environment_block;
pub(crate) use profile::{Profile, windows_dir};
#[cfg(feature = "probe")]
pub(crate) mod probe;
#[cfg(feature = "probe")]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation},
    Security::{SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES},
    Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
            JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
            JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Pipes::CreatePipe,
        Threading::{
            CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
            PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        },
        WindowsProgramming::{
            PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT,
            PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
        },
    },
};

const MEMORY_CAP: usize = 512 * 1024 * 1024;
#[derive(Debug)]
pub(crate) enum Failure {
    Win32(&'static str, u32),
    Profile(i32),
    ProfileFolder(i32),
    ProfileFolderMismatch,
    Io(&'static str),
    Token,
    LpacAcl(&'static str),
    PipeLimit,
    Timeout,
    PipeDrainTimeout,
    Protocol,
    Child(u32),
    #[cfg(feature = "probe")]
    Stage(&'static str, Box<Failure>),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Win32(stage, code) => write!(out, "{stage}:win32:{code}"),
            Self::Profile(code) => write!(out, "profile:hresult:{code:#x}"),
            Self::ProfileFolder(code) => write!(out, "profile_folder:hresult:{code:#x}"),
            Self::ProfileFolderMismatch => out.write_str("profile_folder_outside_fresh_container"),
            Self::Io(stage) => write!(out, "io:{stage}"),
            Self::Token => out.write_str("unexpected_token"),
            Self::LpacAcl(which) => write!(out, "lpac_acl_proof:{which}"),
            Self::PipeLimit => out.write_str("output_limit"),
            Self::Timeout => out.write_str("execution_timeout"),
            Self::PipeDrainTimeout => out.write_str("pipe_drain_timeout"),
            Self::Protocol => out.write_str("protocol"),
            Self::Child(0xC000_0142) => {
                out.write_str("worker_exit:0xc0000142:status_dll_init_failed")
            }
            #[cfg(feature = "probe")]
            Self::Child(code) if code & 0xff00_0000 == 0x5300_0000 => {
                let phase = match (code >> 16) & 0xff {
                    1 => "startup",
                    2 => "socket",
                    3 => "connect",
                    4 => "catalog_open",
                    _ => "unknown_phase",
                };
                write!(out, "winsock_unqualified:{phase}:{}", code & 0xffff)
            }
            #[cfg(feature = "probe")]
            Self::Child(code) if code & 0xff00_0000 == 0x5400_0000 => {
                let phase = probe::HTTP_PHASES
                    .get(((code >> 16) & 0x7f) as usize)
                    .copied()
                    .unwrap_or("unknown_phase");
                let detail = if code & 0x0080_0000 != 0 {
                    ":extended_winsock_10013"
                } else {
                    ""
                };
                write!(out, "winhttp:{phase}:{}{detail}", code & 0xffff)
            }
            #[cfg(feature = "probe")]
            Self::Child(code @ (130..=138 | 160..=168)) => {
                let (kind, base) = if *code >= 160 {
                    ("panic", 160)
                } else {
                    ("refused", 130)
                };
                let step = [
                    "initialization",
                    "allowed_file",
                    "host_file_and_worker_write",
                    "ipv4",
                    "ipv6",
                    "foreign_pipe",
                    "child_creation",
                    "commit_limit",
                    "verdict_pipe",
                ][(*code - base) as usize];
                write!(out, "restriction_probe:{step}:{kind}")
            }
            Self::Child(code) => write!(out, "worker_exit:{code}"),
            #[cfg(feature = "probe")]
            Self::Stage(stage, error) => write!(out, "{stage}:{error}"),
        }
    }
}

#[cfg(feature = "probe")]
impl Failure {
    pub(crate) fn at(self, stage: &'static str) -> Self {
        Self::Stage(stage, Box::new(self))
    }
}

fn last(stage: &'static str) -> Failure {
    Failure::Win32(stage, unsafe { GetLastError() })
}

fn ok(status: i32, stage: &'static str) -> Result<(), Failure> {
    if status == 0 {
        Err(last(stage))
    } else {
        Ok(())
    }
}

fn wide(s: &OsStr) -> Result<Vec<u16>, Failure> {
    let mut result = s.encode_wide().collect::<Vec<_>>();
    if result.contains(&0) {
        return Err(Failure::Protocol);
    }
    result.push(0);
    Ok(result)
}

fn command_line(app: &Path, args: &[OsString]) -> Result<Vec<u16>, Failure> {
    let mut out = Vec::new();
    for arg in std::iter::once(app.as_os_str()).chain(args.iter().map(OsString::as_os_str)) {
        if !out.is_empty() {
            out.push(u16::from(b' '));
        }
        out.push(u16::from(b'"'));
        let mut slashes = 0;
        for c in arg.encode_wide() {
            match c {
                0 => return Err(Failure::Protocol),
                92 => slashes += 1,
                _ => {
                    let before_quote = c == u16::from(b'"');
                    out.extend(std::iter::repeat_n(
                        92,
                        if before_quote {
                            slashes * 2 + 1
                        } else {
                            slashes
                        },
                    ));
                    out.push(c);
                    slashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n(92, slashes * 2));
        out.push(u16::from(b'"'));
    }
    if out.len() >= 32767 {
        return Err(Failure::Protocol);
    }
    out.push(0);
    Ok(out)
}

pub(crate) struct Handle(HANDLE);

impl Handle {
    fn new(raw: HANDLE, stage: &'static str) -> Result<Self, Failure> {
        if raw.is_null() || raw as isize == -1 {
            Err(last(stage))
        } else {
            Ok(Self(raw))
        }
    }
    fn file(self) -> File {
        let raw = self.0;
        std::mem::forget(self);
        // SAFETY: File takes sole ownership of a pipe handle.
        unsafe { File::from_raw_handle(raw) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

struct Attr {
    ptr: LPPROC_THREAD_ATTRIBUTE_LIST,
    _storage: Vec<usize>,
}

impl Attr {
    fn new() -> Result<Self, Failure> {
        let mut size = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), 4, 0, &mut size) };
        if !(1..=64 * 1024).contains(&size) {
            return Err(last("attribute_size"));
        }
        let mut storage = vec![0; size.div_ceil(size_of::<usize>())];
        let ptr = storage.as_mut_ptr().cast();
        ok(
            unsafe { InitializeProcThreadAttributeList(ptr, 4, 0, &mut size) },
            "attribute_init",
        )?;
        Ok(Self {
            ptr,
            _storage: storage,
        })
    }

    fn set<T>(&self, id: u32, value: &T) -> Result<(), Failure> {
        // Caller retains attribute values through CreateProcessW.
        ok(
            unsafe {
                UpdateProcThreadAttribute(
                    self.ptr,
                    0,
                    id as usize,
                    std::ptr::from_ref(value).cast(),
                    size_of::<T>(),
                    null_mut(),
                    null(),
                )
            },
            "attribute_update",
        )
    }
}

impl Drop for Attr {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.ptr) };
    }
}

fn pipe(parent_owns_read_end: bool) -> Result<(Handle, Handle), Failure> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    let (mut read, mut write) = (null_mut(), null_mut());
    ok(
        unsafe { CreatePipe(&mut read, &mut write, &attributes, 4096) },
        "create_pipe",
    )?;
    let read = Handle::new(read, "pipe_read")?;
    let write = Handle::new(write, "pipe_write")?;
    let parent = if parent_owns_read_end {
        read.0
    } else {
        write.0
    };
    ok(
        unsafe { SetHandleInformation(parent, HANDLE_FLAG_INHERIT, 0) },
        "restrict_pipe_inherit",
    )?;
    Ok((read, write))
}

fn job() -> Result<Handle, Failure> {
    let job = Handle::new(unsafe { CreateJobObjectW(null(), null()) }, "create_job")?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.BasicLimitInformation.PerProcessUserTimeLimit = 40_000_000; // 4 s, 100ns units.
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_PROCESS_TIME;
    limits.ProcessMemoryLimit = MEMORY_CAP;
    limits.JobMemoryLimit = MEMORY_CAP;
    ok(
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        },
        "configure_job",
    )?;
    Ok(job)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BootstrapVariant {
    #[cfg(feature = "probe")]
    NoWindow,
    #[cfg(feature = "probe")]
    AppContainer,
    #[cfg(feature = "probe")]
    AppContainerDetached,
    #[cfg(feature = "probe")]
    Detached,
    Production,
    #[cfg(feature = "probe")]
    NoHandles,
}

struct KillGuard(Handle);

impl Drop for KillGuard {
    fn drop(&mut self) {
        // Covers failures before Job assignment and all early exits. The job
        // additionally kills on close; retained child handles are never inherited.
        unsafe { TerminateProcess(self.0.0, 0xef01) };
        unsafe { WaitForSingleObject(self.0.0, 1500) };
    }
}

#[allow(dead_code)] // called by the production library, not the probe binary
pub(crate) fn render_transport(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    input: &[u8],
    stdout_cap: usize,
) -> Result<Vec<u8>, Failure> {
    let output = run_inner(
        profile,
        exe,
        argv,
        stage,
        input,
        Duration::from_secs(8),
        (BootstrapVariant::Production, None, Some(stdout_cap)),
    )?;
    crate::wfp_observation::bfe_running()?;
    crate::net_policy::verify_no_loopback_exemption(&profile.sid_string()?)?;
    Ok(output)
}

// Only the synthetic probe supplies a callback. Production passes None.
type ExtraHandleProof<'a> = Option<&'a dyn Fn(HANDLE) -> Result<(), Failure>>;

fn run_inner(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    input: &[u8],
    timeout: Duration,
    (variant, attest_extra_handles, production_stdout_cap): (
        BootstrapVariant,
        ExtraHandleProof<'_>,
        Option<usize>,
    ),
) -> Result<Vec<u8>, Failure> {
    // Keep diagnostic input small enough to write before resume, even for a
    // negative probe that intentionally does not read. Production is streamed.
    let production = variant == BootstrapVariant::Production;
    if production != production_stdout_cap.is_some()
        || production_stdout_cap.is_some_and(|cap| !(1..=6_000_064).contains(&cap))
    {
        return Err(Failure::Protocol);
    }
    let input_max = if production { 16 * 1024 * 1024 } else { 1024 };
    if input.len() > input_max {
        return Err(Failure::Protocol);
    }
    let (lpac_required, use_handles, console) = match variant {
        BootstrapVariant::Production => (true, true, DETACHED_PROCESS),
        #[cfg(feature = "probe")]
        BootstrapVariant::Detached => (true, true, DETACHED_PROCESS),
        #[cfg(feature = "probe")]
        BootstrapVariant::AppContainerDetached => (false, true, DETACHED_PROCESS),
        #[cfg(feature = "probe")]
        BootstrapVariant::NoWindow => (true, true, CREATE_NO_WINDOW),
        #[cfg(feature = "probe")]
        BootstrapVariant::AppContainer => (false, true, CREATE_NO_WINDOW),
        #[cfg(feature = "probe")]
        BootstrapVariant::NoHandles => (true, false, CREATE_NO_WINDOW),
    };
    if production {
        let sid = profile.sid_string()?;
        crate::wfp_observation::bfe_running()?;
        crate::net_policy::verify_no_loopback_exemption(&sid)?;
        for (_, counts, _) in crate::wfp_observation::inventory(&sid) {
            if counts.permit != 0 {
                return Err(Failure::Io("explicit_sid_permit_requires_review"));
            }
        }
    }
    let job = job()?;
    let (stdin_r, stdin_w) = pipe(false)?;
    let (stdout_r, stdout_w) = pipe(true)?;
    let (stderr_r, stderr_w) = pipe(true)?;
    let handles = [stdin_r.0, stdout_w.0, stderr_w.0];
    let security = SECURITY_CAPABILITIES {
        AppContainerSid: profile.sid,
        Capabilities: null_mut(),
        CapabilityCount: 0,
        Reserved: 0,
    };
    let lpac = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
    let restrict_children = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
    let attrs = Attr::new()?;
    attrs.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &security)?;
    if lpac_required {
        attrs.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &lpac)?;
    }
    attrs.set(
        PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
        &restrict_children,
    )?;
    if use_handles {
        attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    }
    let startup = STARTUPINFOEXW {
        StartupInfo: windows_sys::Win32::System::Threading::STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: if use_handles { STARTF_USESTDHANDLES } else { 0 },
            hStdInput: if use_handles { handles[0] } else { null_mut() },
            hStdOutput: if use_handles { handles[1] } else { null_mut() },
            hStdError: if use_handles { handles[2] } else { null_mut() },
            ..Default::default()
        },
        lpAttributeList: attrs.ptr,
    };
    let mut proc = PROCESS_INFORMATION::default();
    let app = wide(exe.as_os_str())?;
    let cwd = wide(stage.as_os_str())?;
    let mut cmd = command_line(exe, argv)?;
    let env = environment_block(&windows_dir()?, &profile.local_data()?)?;
    ok(
        unsafe {
            CreateProcessW(
                app.as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                i32::from(use_handles),
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_SUSPENDED
                    | console
                    | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut proc,
            )
        },
        if lpac_required {
            "create_suspended_lpac"
        } else {
            "create_suspended_appcontainer"
        },
    )?;
    let process = KillGuard(Handle::new(proc.hProcess, "process")?);
    let primary_thread = Handle::new(proc.hThread, "primary_thread")?;
    ok(
        unsafe { AssignProcessToJobObject(job.0, process.0.0) },
        "assign_job_before_resume",
    )?;
    let mut in_job = 0;
    ok(
        unsafe { IsProcessInJob(process.0.0, job.0, &mut in_job) },
        "verify_job",
    )?;
    if in_job == 0 {
        return Err(Failure::Protocol);
    }
    token::token_flags(process.0.0, profile, lpac_required)?;
    // The full explicit allowlist comes only from the three local CreatePipe
    // calls above. Verify the identities in this actual suspended child.
    if use_handles {
        for handle in handles {
            if unsafe { GetFileType(handle) } != FILE_TYPE_PIPE
                || !ipc::child_handle_matches(process.0.0, handle)
                    .map_err(|_| Failure::Io("allowed_pipe_compare"))?
            {
                return Err(Failure::Io("allowlisted_pipe_not_inherited"));
            }
        }
    }
    if let Some(attest) = attest_extra_handles {
        attest(process.0.0)?;
    }

    drop(stdin_r);
    drop(stdout_w);
    drop(stderr_w);
    ipc::transfer(
        &job,
        &process,
        &primary_thread,
        ipc::ParentPipes {
            input: stdin_w,
            output: stdout_r,
            error: stderr_r,
        },
        input,
        timeout,
        production_stdout_cap,
    )
}
