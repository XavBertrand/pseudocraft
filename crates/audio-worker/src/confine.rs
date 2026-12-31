//! The process refuses to work unless it is confined, even if the application
//! that started it forgot to confine it.

#[cfg(windows)]
pub(crate) fn require() -> Result<(), ()> {
    use std::{mem::size_of, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, LocalFree},
        Security::{
            AccessCheck,
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            DuplicateToken, GENERIC_MAPPING, GetTokenInformation, SecurityIdentification,
            TOKEN_DUPLICATE, TOKEN_QUERY, TokenCapabilities, TokenIsAppContainer,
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
        return Err(());
    }
    let mut handle = null_mut();
    if unsafe { OpenProcessToken(current, TOKEN_QUERY | TOKEN_DUPLICATE, &mut handle) } == 0 {
        return Err(());
    }
    let token = Token(handle);
    let mut container = 0u32;
    let mut bytes = 0;
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenIsAppContainer,
            (&raw mut container).cast(),
            size_of::<u32>() as u32,
            &mut bytes,
        )
    } == 0
        || container != 1
    {
        return Err(());
    }
    // No capability at all, therefore no network.
    let mut capabilities = [0usize; 16];
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenCapabilities,
            capabilities.as_mut_ptr().cast(),
            size_of::<[usize; 16]>() as u32,
            &mut bytes,
        )
    } == 0
        || capabilities[0] as u32 != 0
    {
        return Err(());
    }
    // Less privileged container: what is granted to all application packages
    // must be denied to this one.
    let mut duplicate = null_mut();
    if unsafe { DuplicateToken(token.0, SecurityIdentification, &mut duplicate) } == 0 {
        return Err(());
    }
    let duplicate = Token(duplicate);
    let sddl: Vec<u16> = "O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;S-1-15-2-1)"
        .encode_utf16()
        .chain([0])
        .collect();
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(());
    }
    let mapping = GENERIC_MAPPING {
        GenericRead: 1,
        GenericWrite: 2,
        GenericExecute: 4,
        GenericAll: 7,
    };
    let mut privileges = [0usize; 32];
    let mut length = size_of::<[usize; 32]>() as u32;
    let (mut granted, mut status) = (0, 0);
    let checked = unsafe {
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
    if checked == 1 && status == 0 && granted == 0 {
        Ok(())
    } else {
        Err(())
    }
}

/// There is no confinement elsewhere; only a measurement build goes on.
#[cfg(not(windows))]
pub(crate) fn require() -> Result<(), ()> {
    if cfg!(feature = "bench") {
        Ok(())
    } else {
        Err(())
    }
}
