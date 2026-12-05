//! Proof on the actual suspended token, before any worker instructions run.
use super::{Failure, Handle, Profile, last, ok, wide};
use std::{ffi::OsStr, mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE, LocalFree},
    Security::{
        AccessCheck,
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        DuplicateToken, EqualSid, GENERIC_MAPPING, GetTokenInformation, PSID,
        SecurityIdentification, TOKEN_APPCONTAINER_INFORMATION, TOKEN_DUPLICATE,
        TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenAppContainerSid, TokenCapabilities,
        TokenIsAppContainer,
    },
    System::Threading::OpenProcessToken,
};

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

pub(super) fn token_flags(process: HANDLE, profile: &Profile, lpac: bool) -> Result<(), Failure> {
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
