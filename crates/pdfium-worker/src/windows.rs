//! Experimental MSVC x64 loading of one exact, allowlisted public DLL.
use libloading::Library;
use std::{
    fs::OpenOptions,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, Prefix},
};

use crate::{Failure, sha256_matches_library};

const PDFIUM_SHA256: &str = "42d87f68957d745ce9377dfb1d8d63691e19082a7ec29ff421d22779d3142b29";
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
}

pub(crate) fn open_library(path: &Path) -> Result<Library, Failure> {
    // No relative, drive-relative, UNC or device path. The offline test runner
    // stages this file in a private local test directory, not beside the PDF.
    if !path.is_absolute()
        || !matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
        || path.file_name().is_none_or(|name| name != "pdfium.dll")
    {
        return Err(Failure::LibraryPin);
    }
    let mut pin = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| Failure::LibraryPin)?;
    if !pin
        .metadata()
        .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
        || !sha256_matches_library(&mut pin, PDFIUM_SHA256)
    {
        return Err(Failure::LibraryPin);
    }
    // SAFETY: a documented Win32 process loader policy. The process is a
    // one-document research worker, never the main desktop process.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return Err(Failure::LibraryLoad);
    }
    // SAFETY: file bytes pinned above; keep the no-write/no-delete handle
    // throughout the load. The caller must stage the DLL in a non-swappable
    // directory; this check does not defend against an untrusted parent path
    // replacement. Audited direct imports are Windows system libraries only;
    // no current directory, application directory, PATH, or other search dir.
    let loaded = unsafe {
        libloading::os::windows::Library::load_with_flags(path, LOAD_LIBRARY_SEARCH_SYSTEM32)
    }
    .map_err(|_| Failure::LibraryLoad)?;
    drop(pin);
    Ok(loaded.into())
}

#[cfg(feature = "windows-confined")]
pub(crate) fn require_confined_token(check_lpac: bool) -> Result<(), Failure> {
    use std::{mem::size_of, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{
            GetTokenInformation, TOKEN_DUPLICATE, TOKEN_QUERY, TokenCapabilities,
            TokenIsAppContainer,
        },
        System::{
            JobObjects::IsProcessInJob,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };
    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
    let current = unsafe { GetCurrentProcess() };
    let mut in_job = 0;
    if unsafe { IsProcessInJob(current, null_mut(), &mut in_job) } == 0 || in_job != 1 {
        return Err(Failure::Confinement);
    }
    let mut handle = null_mut();
    let access = TOKEN_QUERY | if check_lpac { TOKEN_DUPLICATE } else { 0 };
    if unsafe { OpenProcessToken(current, access, &mut handle) } == 0 || handle.is_null() {
        return Err(Failure::Confinement);
    }
    let token = Token(handle);
    let mut app = 0u32;
    let mut bytes = 0;
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenIsAppContainer,
            (&mut app as *mut u32).cast(),
            size_of::<u32>() as u32,
            &mut bytes,
        )
    } == 0
        || app != 1
        || bytes != size_of::<u32>() as u32
    {
        return Err(Failure::Confinement);
    }
    // A TOKEN_GROUPS with zero capabilities fits here; a large or
    // unrecognized reply is a refusal, not an empty capability set.
    let mut capability_buffer = [0usize; 16];
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenCapabilities,
            capability_buffer.as_mut_ptr().cast(),
            size_of::<[usize; 16]>() as u32,
            &mut bytes,
        )
    } == 0
        || bytes < 4
        || capability_buffer[0] as u32 != 0
    {
        return Err(Failure::Confinement);
    }
    if check_lpac {
        require_lpac_acl(token.0)?;
    }
    Ok(())
}

/// Receiver-side independent witness for extended operations. The broker still
/// validates the suspended token against its intended, fresh container SID,
/// resources and handle policy. This checks the running process's effective
/// LPAC ACL behavior without undocumented token classes or filesystem changes.
#[cfg(feature = "windows-confined")]
fn require_lpac_acl(token: windows_sys::Win32::Foundation::HANDLE) -> Result<(), Failure> {
    use std::{mem::size_of, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, LocalFree},
        Security::{
            AccessCheck,
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            DuplicateToken, GENERIC_MAPPING, GetTokenInformation, SecurityIdentification,
            TOKEN_APPCONTAINER_INFORMATION, TokenAppContainerSid,
        },
    };

    let fail = Failure::Confinement;
    // The returned SID pointer is owned by this small aligned buffer.
    let mut buffer = [0_usize; 32];
    let mut bytes = 0;
    if unsafe {
        GetTokenInformation(
            token,
            TokenAppContainerSid,
            buffer.as_mut_ptr().cast(),
            size_of::<[usize; 32]>() as u32,
            &mut bytes,
        )
    } != 1
        || !(size_of::<TOKEN_APPCONTAINER_INFORMATION>()..=size_of::<[usize; 32]>())
            .contains(&(bytes as usize))
    {
        return Err(fail);
    }
    let sid =
        unsafe { (*buffer.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer };
    let offset = (sid as usize)
        .checked_sub(buffer.as_ptr() as usize)
        .ok_or(fail)?;
    let available = (bytes as usize).checked_sub(offset).ok_or(fail)?;
    if available < 8 {
        return Err(fail);
    }
    let head = sid.cast::<u8>();
    let (version, subauthorities) = unsafe { (*head, usize::from(*head.add(1))) };
    if version != 1 || subauthorities > 15 || available < 8 + subauthorities * 4 {
        return Err(fail);
    }
    let mut name = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut name) } != 1 || name.is_null() {
        return Err(fail);
    }
    // A validated SID has at most 15 u32 subauthorities, so the system
    // conversion must terminate well inside 256 UTF-16 code units.
    let mut len = 0;
    while len < 256 && unsafe { *name.add(len) } != 0 {
        len += 1;
    }
    let sid_string =
        (len < 256).then(|| String::from_utf16(unsafe { std::slice::from_raw_parts(name, len) }));
    unsafe { LocalFree(name.cast()) };
    let sid_string = sid_string.ok_or(fail)?.map_err(|_| fail)?;
    if !sid_string.starts_with("S-1-15-2-")
        || !sid_string[2..]
            .bytes()
            .all(|c| c.is_ascii_digit() || c == b'-')
    {
        return Err(fail);
    }

    let mut duplicate = null_mut();
    if unsafe { DuplicateToken(token, SecurityIdentification, &mut duplicate) } != 1
        || duplicate.is_null()
    {
        return Err(fail);
    }
    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
    let duplicate = Token(duplicate);

    let access = |sddl: &str| -> Result<bool, Failure> {
        let wire: Vec<_> = sddl.encode_utf16().chain([0]).collect();
        let mut descriptor = null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wire.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        } != 1
            || descriptor.is_null()
        {
            return Err(fail);
        }
        let mapping = GENERIC_MAPPING {
            GenericRead: 1,
            GenericWrite: 2,
            GenericExecute: 4,
            GenericAll: 7,
        };
        let mut privileges = [0_usize; 32];
        let mut length = size_of::<[usize; 32]>() as u32;
        let (mut granted, mut status) = (0, 0);
        // Only inquire about an in-memory descriptor. Never impersonate the
        // duplicate or modify an ACL. Identical ordinary-user half on both tests.
        let ok = unsafe {
            AccessCheck(
                descriptor,
                duplicate.0,
                1,
                &mapping,
                privileges.as_mut_ptr().cast(),
                &mut length,
                &mut granted,
                &mut status,
            )
        };
        unsafe { LocalFree(descriptor) };
        match (ok, status, granted) {
            (1, 1, 1) => Ok(true),
            (1, 0, 0) => Ok(false),
            _ => Err(fail),
        }
    };
    let control = format!("O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;{sid_string})");
    if access(&control)? && !access("O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;S-1-15-2-1)")? {
        Ok(())
    } else {
        Err(fail)
    }
}
