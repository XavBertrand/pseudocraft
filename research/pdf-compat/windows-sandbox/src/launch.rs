use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read, Write},
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::FromRawHandle,
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use crate::dpapi_canary::{BrokerCanaries, child_handle_matches};

use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE, HANDLE_FLAG_INHERIT,
        LocalFree, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::{
        AccessCheck,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        DuplicateToken, EqualSid, FreeSid, GENERIC_MAPPING, GetTokenInformation,
        Isolation::{
            CreateAppContainerProfile, DeleteAppContainerProfile, GetAppContainerFolderPath,
        },
        PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, SecurityIdentification,
        TOKEN_APPCONTAINER_INFORMATION, TOKEN_DUPLICATE, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
        TokenAppContainerSid, TokenCapabilities, TokenIsAppContainer,
    },
    Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType, PIPE_ACCESS_DUPLEX},
    System::{
        Com::CoTaskMemFree,
        Diagnostics::Debug::{
            GetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
            JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
            JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        Pipes::{CreateNamedPipeW, CreatePipe, PIPE_REJECT_REMOTE_CLIENTS},
        SystemInformation::GetWindowsDirectoryW,
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            OpenProcessToken, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
            PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ResumeThread,
            STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
            WaitForSingleObject,
        },
        WindowsProgramming::{
            PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT,
            PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
        },
    },
};

const MEMORY_CAP: usize = 512 * 1024 * 1024;
const STDOUT_CAP: usize = 16 * 1024;
const STDERR_CAP: usize = 4 * 1024;
pub(crate) const HTTP_PHASES: &[&str] = &[
    "address",
    "system_directory",
    "load_library",
    "resolve",
    "open",
    "timeouts",
    "connect",
    "request",
    "disable_features",
    "autologon",
    "header_limit",
    "send",
    "receive",
    "query_status",
    "status",
];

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
            Self::Child(code) if code & 0xff00_0000 == 0x5400_0000 => {
                let phase = HTTP_PHASES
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
            Self::Stage(stage, error) => write!(out, "{stage}:{error}"),
        }
    }
}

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

fn profile_local_dir(path: &Path, unique: &OsStr) -> bool {
    use std::path::{Component, Prefix};

    let local_volume = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    let equals = |value: &OsStr, expected: &OsStr| {
        value
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
    };
    let parent = path.parent();
    path.is_absolute()
        && local_volume
        && !path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        && path
            .file_name()
            .is_some_and(|v| equals(v, OsStr::new("AC")))
        && parent
            .and_then(Path::file_name)
            .is_some_and(|v| equals(v, unique))
        && parent
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_some_and(|v| equals(v, OsStr::new("Packages")))
}

fn environment_block(system_root: &Path, local: &Path) -> Result<Vec<u16>, Failure> {
    let temp = local.join("Temp");
    // Ordered by key using Windows' case-insensitive environment ordering.
    // Never inherit the broker's PATH, USERPROFILE, tokens or other variables.
    let mut result = Vec::new();
    for (key, value) in [
        ("LOCALAPPDATA=", local),
        ("SystemRoot=", system_root),
        ("TEMP=", temp.as_path()),
        ("TMP=", temp.as_path()),
    ] {
        let mut item = OsString::from(key);
        item.push(value);
        result.extend(wide(&item)?);
    }
    result.push(0);
    if result.len() > 32767 {
        return Err(Failure::Protocol);
    }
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

pub(crate) fn windows_dir() -> Result<PathBuf, Failure> {
    let mut buf = vec![0_u16; 32768];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(last("windows_directory"));
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..len])))
}

pub(crate) struct Profile {
    name: Vec<u16>,
    sid: PSID,
}

impl Profile {
    pub(crate) fn create(unique: &str) -> Result<Self, Failure> {
        let name = wide(OsStr::new(unique))?;
        let label = wide(OsStr::new("PseudoCraft PDF sandbox"))?;
        let mut sid = null_mut();
        let code = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                label.as_ptr(),
                label.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        // The name is unique. Never reuse an earlier profile with possibly
        // different network or access settings.
        if code < 0 {
            return Err(Failure::Profile(code));
        }
        if sid.is_null() {
            unsafe { DeleteAppContainerProfile(name.as_ptr()) };
            return Err(Failure::Token);
        }
        Ok(Self { name, sid })
    }

    fn local_data(&self) -> Result<PathBuf, Failure> {
        let sid = wide(OsStr::new(&self.sid_string()?))?;
        let mut raw = null_mut();
        let code = unsafe { GetAppContainerFolderPath(sid.as_ptr(), &mut raw) };
        if code < 0 || raw.is_null() {
            if !raw.is_null() {
                unsafe { CoTaskMemFree(raw.cast()) };
            }
            return Err(Failure::ProfileFolder(code));
        }
        let count = (0..32768).find(|&n| unsafe { *raw.add(n) == 0 });
        let path = count.map(|n| {
            PathBuf::from(OsString::from_wide(unsafe {
                std::slice::from_raw_parts(raw, n)
            }))
        });
        unsafe { CoTaskMemFree(raw.cast()) };
        let unique = OsString::from_wide(&self.name[..self.name.len() - 1]);
        path.filter(|p| profile_local_dir(p, &unique))
            .ok_or(Failure::ProfileFolderMismatch)
    }

    pub(crate) fn sid_string(&self) -> Result<String, Failure> {
        let mut p: *mut u16 = null_mut();
        ok(
            unsafe { ConvertSidToStringSidW(self.sid, &mut p) },
            "sid_string",
        )?;
        if p.is_null() {
            return Err(Failure::Token);
        }
        let count = (0..256).find(|&n| unsafe { *p.add(n) == 0 });
        let result = count
            .and_then(|n| String::from_utf16(unsafe { std::slice::from_raw_parts(p, n) }).ok())
            .ok_or(Failure::Token);
        unsafe { LocalFree(p.cast()) };
        result
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.sid);
            DeleteAppContainerProfile(self.name.as_ptr());
        }
    }
}

pub(crate) struct Handle(HANDLE);

pub(crate) fn host_pipe(path: &OsStr) -> Result<Handle, Failure> {
    let path = wide(path)?;
    Handle::new(
        unsafe {
            CreateNamedPipeW(
                path.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                1,
                null(),
            )
        },
        "host_pipe_fixture",
    )
}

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

fn token_info(
    token: HANDLE,
    class: TOKEN_INFORMATION_CLASS,
    stage: &'static str,
) -> Result<(Vec<usize>, usize), Failure> {
    let mut required = 0;
    let status = unsafe { GetTokenInformation(token, class, null_mut(), 0, &mut required) };
    if status != 0 || !matches!(unsafe { GetLastError() }, ERROR_INSUFFICIENT_BUFFER) {
        return Err(last(stage));
    }
    if !(4..=65536).contains(&required) {
        return Err(Failure::Token);
    }
    let mut data = vec![0_usize; (required as usize).div_ceil(size_of::<usize>())];
    let mut written = 0;
    ok(
        unsafe {
            GetTokenInformation(
                token,
                class,
                data.as_mut_ptr().cast(),
                required,
                &mut written,
            )
        },
        stage,
    )?;
    if written < 4 || written > required {
        return Err(Failure::Token);
    }
    Ok((data, written as usize))
}

fn checked_container_sid(token: HANDLE, expected: PSID) -> Result<(), Failure> {
    let (data, written) = token_info(token, TokenAppContainerSid, "inspect_container_sid")?;
    if written < size_of::<TOKEN_APPCONTAINER_INFORMATION>() {
        return Err(Failure::Token);
    }
    // GetTokenInformation returns a pointer into this owned, aligned buffer.
    let actual =
        unsafe { (*data.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer };
    let offset = (actual as usize)
        .checked_sub(data.as_ptr() as usize)
        .ok_or(Failure::Token)?;
    if written.saturating_sub(offset) < 8 {
        return Err(Failure::Token);
    }
    let sid = actual.cast::<u8>();
    let (revision, count) = unsafe { (*sid, *sid.add(1) as usize) };
    if revision != 1 || count > 15 || written - offset < 8 + count * 4 {
        return Err(Failure::Token);
    }
    if unsafe { EqualSid(actual, expected) } == 0 {
        return Err(Failure::LpacAcl("different_container_sid"));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Denied,
    Granted,
}

fn access_probe(token: HANDLE, sddl: &str, stage: &'static str) -> Result<Access, Failure> {
    const READ_CANARY: u32 = 1;
    let text = wide(OsStr::new(sddl))?;
    let mut descriptor = null_mut();
    ok(
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        },
        "acl_probe_descriptor",
    )?;
    if descriptor.is_null() {
        return Err(Failure::LpacAcl("missing_descriptor"));
    }
    let generic = GENERIC_MAPPING {
        GenericRead: READ_CANARY,
        GenericWrite: 2,
        GenericExecute: 4,
        GenericAll: 7,
    };
    let mut privileges = [0_usize; 32];
    let mut length = size_of::<[usize; 32]>() as u32;
    let (mut granted, mut access) = (0, 0);
    let status = unsafe {
        AccessCheck(
            descriptor,
            token,
            READ_CANARY,
            &generic,
            privileges.as_mut_ptr().cast(),
            &mut length,
            &mut granted,
            &mut access,
        )
    };
    // Capture LastError before freeing the in-memory descriptor.
    let result = ok(status, stage);
    unsafe { LocalFree(descriptor) };
    result?;
    // A failed API call or ambiguous output is not evidence of denial.
    match (access, granted) {
        (0, 0) => Ok(Access::Denied),
        (1, READ_CANARY) => Ok(Access::Granted),
        _ => Err(Failure::LpacAcl("unrecognized_access_result")),
    }
}

// The process-local mode is inherited by children created without
// CREATE_DEFAULT_ERROR_MODE. This standalone synthetic launcher owns the mode;
// it never changes the host registry, system policy or the application process.
pub(crate) fn suppress_critical_error_ui() -> Result<(), Failure> {
    let desired = SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX;
    unsafe {
        SetErrorMode(GetErrorMode() | desired);
        if GetErrorMode() & desired != desired {
            return Err(Failure::Io("error_mode_unverified"));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BootstrapVariant {
    NoWindow,
    AppContainer,
    AppContainerDetached,
    Detached,
    Production,
    NoHandles,
}

fn token_flags(process: HANDLE, profile: &Profile, lpac: bool) -> Result<(), Failure> {
    let mut token = null_mut();
    ok(
        unsafe { OpenProcessToken(process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) },
        "open_token",
    )?;
    let token = Handle::new(token, "token")?;
    let (mut flag, mut written) = (0_u32, 0);
    ok(
        unsafe {
            GetTokenInformation(
                token.0,
                TokenIsAppContainer,
                (&mut flag as *mut u32).cast(),
                4,
                &mut written,
            )
        },
        "inspect_appcontainer_flag",
    )?;
    if flag != 1 || written != 4 {
        return Err(Failure::Token);
    }
    checked_container_sid(token.0, profile.sid)?;
    let (caps, _) = token_info(token.0, TokenCapabilities, "inspect_capabilities")?;
    if caps[0] as u32 != 0 {
        return Err(Failure::Token);
    }

    // Class 46 is not a documented Win32 query contract. Instead check the
    // relevant enforcement property on this actual suspended child token.
    // The duplicate is only supplied to AccessCheck; never impersonate it.
    let mut duplicate = null_mut();
    ok(
        unsafe { DuplicateToken(token.0, SecurityIdentification, &mut duplicate) },
        "duplicate_token_for_acl_proof",
    )?;
    let duplicate = Handle::new(duplicate, "acl_probe_token")?;
    let sid = profile.sid_string()?;
    // Both descriptors grant the ordinary-account half through Everyone.
    // For the AppContainer half, the intended package must still get access,
    // but All Application Packages must not. The ACLs exist only in memory.
    let control = format!("O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;{sid})");
    if access_probe(duplicate.0, &control, "access_check_container_control")? != Access::Granted {
        return Err(Failure::LpacAcl("container_control_denied"));
    }
    let probe = "O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;S-1-15-2-1)";
    let access = access_probe(duplicate.0, probe, "access_check_all_application_packages")?;
    match (lpac, access) {
        (true, Access::Denied) | (false, Access::Granted) => (),
        (true, Access::Granted) => {
            return Err(Failure::LpacAcl("all_application_packages_granted"));
        }
        (false, Access::Denied) => {
            return Err(Failure::LpacAcl("standard_container_control_denied"));
        }
    }
    Ok(())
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

pub(crate) fn run(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    input: &[u8],
    timeout: Duration,
) -> Result<Vec<u8>, Failure> {
    run_inner(
        profile,
        exe,
        argv,
        stage,
        input,
        timeout,
        // No console inheritance. Unlike CREATE_NO_WINDOW, this mode
        // does not request the console initialization path seen to fail
        // for even a Kernel32-only executable with this AppContainer.
        (BootstrapVariant::Detached, None),
    )
}

#[allow(dead_code)] // called by the production library, not the probe binary
pub(crate) fn render_transport(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    input: &[u8],
) -> Result<Vec<u8>, Failure> {
    let output = run_inner(
        profile,
        exe,
        argv,
        stage,
        input,
        Duration::from_secs(8),
        (BootstrapVariant::Production, None),
    )?;
    crate::wfp_observation::bfe_running()?;
    crate::net_policy::verify_no_loopback_exemption(&profile.sid_string()?)?;
    Ok(output)
}

pub(crate) fn run_no_window_diagnostic(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    timeout: Duration,
) -> Result<Vec<u8>, Failure> {
    run_inner(
        profile,
        exe,
        argv,
        stage,
        b"",
        timeout,
        (BootstrapVariant::NoWindow, None),
    )
}

/// Alternate profiles are only reachable through the zero-input synthetic
/// bootstrap matrix, never through the PDFium qualification invocation.
pub(crate) fn run_bootstrap(
    profile: &Profile,
    exe: &Path,
    stage: &Path,
    timeout: Duration,
    variant: BootstrapVariant,
) -> Result<Vec<u8>, Failure> {
    run_inner(profile, exe, &[], stage, b"", timeout, (variant, None))
}

pub(crate) fn run_standard_diagnostic(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    timeout: Duration,
) -> Result<Vec<u8>, Failure> {
    if !matches!(argv, [m, c, _] if m == "--probe" && (c == "net4" || c == "net6"))
        && !matches!(argv, [m, c] if m == "--probe" && c == "winsock_catalog")
    {
        return Err(Failure::Protocol);
    }
    run_inner(
        profile,
        exe,
        argv,
        stage,
        b"",
        timeout,
        (BootstrapVariant::AppContainerDetached, None),
    )
}

pub(crate) fn run_dpapi_canary(
    profile: &Profile,
    exe: &Path,
    stage: &Path,
    timeout: Duration,
    canaries: &BrokerCanaries,
) -> Result<Vec<u8>, Failure> {
    let argv = [
        "--probe".into(),
        "dpapi_blob".into(),
        canaries.blob_path().as_os_str().to_owned(),
    ];
    run_inner(
        profile,
        exe,
        &argv,
        stage,
        b"",
        timeout,
        (BootstrapVariant::Detached, Some(canaries)),
    )
}

fn run_inner(
    profile: &Profile,
    exe: &Path,
    argv: &[OsString],
    stage: &Path,
    input: &[u8],
    timeout: Duration,
    (variant, canaries): (BootstrapVariant, Option<&BrokerCanaries>),
) -> Result<Vec<u8>, Failure> {
    // All exposed callers are analytical tests; buffer fits in a write before
    // resume even when a negative probe deliberately does not read.
    let production = variant == BootstrapVariant::Production;
    let input_max = if production { 16 * 1024 * 1024 } else { 1024 };
    if input.len() > input_max {
        return Err(Failure::Protocol);
    }
    let lpac_required = !matches!(
        variant,
        BootstrapVariant::AppContainer | BootstrapVariant::AppContainerDetached
    );
    let use_handles = variant != BootstrapVariant::NoHandles;
    let console = if matches!(
        variant,
        BootstrapVariant::Production
            | BootstrapVariant::Detached
            | BootstrapVariant::AppContainerDetached
    ) {
        DETACHED_PROCESS
    } else {
        CREATE_NO_WINDOW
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
    token_flags(process.0.0, profile, lpac_required)?;
    // The full explicit allowlist comes only from the three local CreatePipe
    // calls above. Verify the identities in this actual suspended child.
    if use_handles {
        for handle in handles {
            if unsafe { GetFileType(handle) } != FILE_TYPE_PIPE
                || !child_handle_matches(process.0.0, handle)
                    .map_err(|_| Failure::Io("allowed_pipe_compare"))?
            {
                return Err(Failure::Io("allowlisted_pipe_not_inherited"));
            }
        }
    }
    if let Some(canaries) = canaries
        && !canaries
            .handle_not_inherited(process.0.0)
            .map_err(|_| Failure::Io("canary_handle_compare"))?
    {
        return Err(Failure::Io("unexpected_handle_inherited"));
    }

    drop(stdin_r);
    drop(stdout_w);
    drop(stderr_w);
    let mut writer = stdin_w.file();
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
    let out = stdout_r.file();
    let err = stderr_r.file();
    let cap = if production { 6_000_064 } else { STDOUT_CAP };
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
                stop(&job, &process)?;
                return Err(Failure::PipeLimit);
            }
            packets[index] = Some(data?);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let wait_ms = remaining.as_millis().min(15) as u32;
        // Prefer a signalled process over a simultaneously expiring deadline.
        match unsafe { WaitForSingleObject(process.0.0, wait_ms) } {
            WAIT_TIMEOUT if remaining.is_zero() => {
                stop(&job, &process)?;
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

pub(crate) fn is_access_denied(error: io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 10013))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_contains_only_system_and_ephemeral_profile_locations() {
        let profile = Path::new(r"C:\Users\éxample\AppData\Local\Packages\probe.1\AC");
        assert!(profile_local_dir(profile, OsStr::new("Probe.1")));
        assert!(!profile_local_dir(profile, OsStr::new("Probe.2")));
        assert!(!profile_local_dir(
            Path::new(r"C:\Users\éxample\AppData\Local"),
            OsStr::new("Probe.1")
        ));
        assert!(!profile_local_dir(
            Path::new(r"\\host\share\Packages\Probe.1\AC"),
            OsStr::new("Probe.1")
        ));
        let block = environment_block(Path::new(r"C:\Windows"), profile).unwrap();
        assert_eq!(&block[block.len() - 2..], &[0, 0]);
        let pairs = block[..block.len() - 2]
            .split(|c| *c == 0)
            .map(String::from_utf16)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            pairs,
            [
                r"LOCALAPPDATA=C:\Users\éxample\AppData\Local\Packages\probe.1\AC",
                r"SystemRoot=C:\Windows",
                r"TEMP=C:\Users\éxample\AppData\Local\Packages\probe.1\AC\Temp",
                r"TMP=C:\Users\éxample\AppData\Local\Packages\probe.1\AC\Temp",
            ]
        );
    }
}
