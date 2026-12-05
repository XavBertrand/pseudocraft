//! Synthetic-only Windows controls for file isolation and explicit handle inheritance.
//! These are canaries, not proof that DPAPI APIs are unavailable in AppContainer.
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, Read, Write},
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::{
        CompareObjectHandles, DuplicateHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_HANDLE,
        ERROR_NOT_SAME_OBJECT, FreeLibrary, GetHandleInformation, GetLastError, HANDLE,
        HANDLE_FLAG_INHERIT, HMODULE, LocalFree, SetLastError,
    },
    Security::{
        Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_PROMPTSTRUCT, CRYPTPROTECT_UI_FORBIDDEN},
        SECURITY_ATTRIBUTES,
    },
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        SystemInformation::GetSystemDirectoryW,
        Threading::{CreateEventW, GetCurrentProcess},
    },
};

const NAME: &str = "pseudocraft-dpapi-synthetic-canary.bin";
const MARKER: &[u8] = b"PseudoCraft sandbox: public synthetic DPAPI marker";
const MAX_BLOB: usize = 4096;

struct PrivateBlob(PathBuf);

impl Drop for PrivateBlob {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct OsBlob(CRYPT_INTEGER_BLOB);

impl OsBlob {
    fn empty() -> Self {
        Self(CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        })
    }

    fn bytes(&self) -> io::Result<&[u8]> {
        let len = self.0.cbData as usize;
        if self.0.pbData.is_null() || len == 0 || len > MAX_BLOB {
            return Err(io::Error::other("unexpected DPAPI canary output length"));
        }
        // SAFETY: successful DPAPI call owns an allocation of exactly cbData
        // bytes. This view cannot outlive the LocalFree guard.
        Ok(unsafe { std::slice::from_raw_parts(self.0.pbData, len) })
    }
}

impl Drop for OsBlob {
    fn drop(&mut self) {
        if !self.0.pbData.is_null() {
            // SAFETY: CryptProtectData and CryptUnprotectData allocate this
            // output with the local allocator; guard frees it once.
            unsafe { LocalFree(self.0.pbData.cast()) };
        }
    }
}

fn input(bytes: &mut [u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    let len = u32::try_from(bytes.len()).map_err(|_| io::Error::other("invalid DPAPI input"))?;
    Ok(CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: bytes.as_mut_ptr(),
    })
}

type Protect = unsafe extern "system" fn(
    *const CRYPT_INTEGER_BLOB,
    *const u16,
    *const CRYPT_INTEGER_BLOB,
    *const c_void,
    *const CRYPTPROTECT_PROMPTSTRUCT,
    u32,
    *mut CRYPT_INTEGER_BLOB,
) -> i32;
type Unprotect = unsafe extern "system" fn(
    *const CRYPT_INTEGER_BLOB,
    *mut *mut u16,
    *const CRYPT_INTEGER_BLOB,
    *const c_void,
    *const CRYPTPROTECT_PROMPTSTRUCT,
    u32,
    *mut CRYPT_INTEGER_BLOB,
) -> i32;

struct SystemModule(HMODULE);

impl Drop for SystemModule {
    fn drop(&mut self) {
        // SAFETY: exactly one matching LoadLibraryExW reference.
        unsafe { FreeLibrary(self.0) };
    }
}

struct Dpapi {
    protect: Protect,
    unprotect: Unprotect,
    _module: SystemModule,
}

impl Dpapi {
    fn load() -> io::Result<Self> {
        let mut path = vec![0_u16; 32768];
        // SAFETY: initialized writable buffer, length is a count of UTF-16 units.
        let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if n == 0 || n >= path.len() {
            return Err(io::Error::other("could not resolve System32 for DPAPI"));
        }
        path.truncate(n);
        path.extend("\\crypt32.dll".encode_utf16());
        path.push(0);
        // SAFETY: trusted absolute System32 path, no caller-chosen location
        // or working directory in the dependency search. Broker code only.
        let module =
            unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        let module = SystemModule(module);
        // SAFETY: exact public export names from this Microsoft module.
        let protect = unsafe { GetProcAddress(module.0, c"CryptProtectData".as_ptr().cast()) }
            .ok_or_else(io::Error::last_os_error)?;
        let unprotect = unsafe { GetProcAddress(module.0, c"CryptUnprotectData".as_ptr().cast()) }
            .ok_or_else(io::Error::last_os_error)?;
        // SAFETY: the official signatures above match the system exports;
        // the module guard outlives both pointers.
        Ok(Self {
            protect: unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Protect>(protect)
            },
            unprotect: unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Unprotect>(unprotect)
            },
            _module: module,
        })
    }

    fn protect_marker(&self) -> io::Result<OsBlob> {
        let mut marker = MARKER.to_vec();
        let input = input(&mut marker)?;
        let mut output = OsBlob::empty();
        // SAFETY: input and output buffers are valid for the duration of the call.
        // No UI, machine-scope flag, supplied secret, or arbitrary data is used.
        if unsafe {
            (self.protect)(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(output)
    }

    fn verify_marker_file(&self, path: &Path) -> io::Result<()> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take((MAX_BLOB + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.is_empty() || bytes.len() > MAX_BLOB {
            return Err(io::Error::other("invalid DPAPI canary file length"));
        }
        let input = input(&mut bytes)?;
        let mut output = OsBlob::empty();
        // SAFETY: valid local input/output from this process's fresh generated
        // file only; no prompts or external entropy.
        if unsafe {
            (self.unprotect)(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if output.bytes()? != MARKER {
            return Err(io::Error::other("DPAPI canary roundtrip mismatch"));
        }
        Ok(())
    }
}

pub(crate) struct BrokerCanaries {
    blob: PrivateBlob,
    event: OwnedHandle,
}

impl BrokerCanaries {
    /// `directory` must be a fresh broker-private scratch directory separate
    /// from the worker allowlist. Successful construction is the positive
    /// broker DPAPI roundtrip/visibility control.
    pub(crate) fn create(directory: &Path) -> io::Result<Self> {
        if !directory.is_absolute() {
            return Err(io::Error::other("canary directory must be absolute"));
        }
        let dpapi = Dpapi::load()?;
        let encrypted = dpapi.protect_marker()?;
        let buffer = encrypted.bytes()?;
        let path = directory.join(NAME);
        let mut file = File::create_new(&path)?;
        let blob = PrivateBlob(path);
        let written = file.write_all(buffer).and_then(|_| file.sync_all());
        drop(file);
        written?;
        dpapi.verify_marker_file(&blob.0)?;

        let inherit = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        // SAFETY: initialized SECURITY_ATTRIBUTES, unnamed nonsignaled event.
        let raw = unsafe { CreateEventW(&inherit, 1, 0, null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: we hold the only returned handle and transfer ownership.
        let event = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut flags = 0;
        // SAFETY: event is live and flags points to writeable storage.
        if unsafe { GetHandleInformation(raw, &mut flags) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if flags & HANDLE_FLAG_INHERIT == 0 {
            return Err(io::Error::other("canary event was not inheritable"));
        }
        Ok(Self { blob, event })
    }

    pub(crate) fn blob_path(&self) -> &Path {
        &self.blob.0
    }

    /// Check before ResumeThread while the child cannot move or close slots.
    /// Always pair with child_handle_matches for the intentionally inherited
    /// handle to prove the cross-process identity check is functioning.
    pub(crate) fn handle_not_inherited(&self, child_process: HANDLE) -> io::Result<bool> {
        child_handle_matches(child_process, self.event.as_raw_handle()).map(|same| !same)
    }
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

/// Run under the candidate token. Only matching the exact Windows denial
/// qualifies; missing paths, invalid names and other errors do not pass.
/// The child never decrypts or otherwise consumes data even if open succeeds.
pub(crate) fn child_blob_denied(blob_path: &Path) -> bool {
    if !blob_path.is_absolute() || blob_path.file_name().is_none_or(|name| name != NAME) {
        return false;
    }
    match File::open(blob_path) {
        Err(error) => error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32),
        Ok(_) => false,
    }
}
