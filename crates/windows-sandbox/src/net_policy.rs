//! Read-only corroboration of the fresh LPAC profile's loopback configuration.
//! This is not a dynamic network proof and cannot, by itself, qualify a worker.

use std::{
    mem::{align_of, size_of},
    ptr::null_mut,
    slice,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, GetLastError, HANDLE, HMODULE, LocalFree},
    Security::{
        Authorization::ConvertStringSidToSidW, EqualSid, IsValidSid, PSID, SID_AND_ATTRIBUTES,
    },
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        Memory::{GetProcessHeap, HeapFree, HeapSize},
    },
};

use crate::launch::Failure;

type GetAppContainerConfig =
    unsafe extern "system" fn(*mut u32, *mut *mut SID_AND_ATTRIBUTES) -> u32;
const MAX_CONFIGURED_ENTRIES: usize = 65_536;

struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

struct LocalSid(PSID);
impl Drop for LocalSid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

struct Config {
    heap: HANDLE,
    ptr: *mut SID_AND_ATTRIBUTES,
    initialized: usize,
}

impl Drop for Config {
    fn drop(&mut self) {
        if self.ptr.is_null() {
            return;
        }
        // Microsoft's API example frees each SID and then the outer array
        // with HeapFree(GetProcessHeap()). Never read entries of an array
        // whose layout was not returned as a successful valid result.
        for index in 0..self.initialized {
            let sid = unsafe { (*self.ptr.add(index)).Sid };
            if !sid.is_null() {
                unsafe { HeapFree(self.heap, 0, sid) };
            }
        }
        unsafe { HeapFree(self.heap, 0, self.ptr.cast()) };
    }
}

/// Require the exact newly created package SID to be absent from the queried
/// list. Log only stable failure labels and Win32 status; do not emit SIDs.
pub(crate) fn verify_no_loopback_exemption(fresh_sid: &str) -> Result<(), Failure> {
    if !fresh_sid.starts_with("S-1-15-2-")
        || fresh_sid.len() > 184
        || !fresh_sid
            .bytes()
            .all(|b| matches!(b, b'S' | b'-' | b'0'..=b'9'))
    {
        return Err(Failure::Io("loopback_profile_sid_shape"));
    }
    let wide: Vec<u16> = fresh_sid.encode_utf16().chain([0]).collect();
    let mut profile = LocalSid(null_mut());
    if unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut profile.0) } == 0 {
        return Err(Failure::Win32("loopback_profile_sid_parse", unsafe {
            GetLastError()
        }));
    }
    if profile.0.is_null() || unsafe { IsValidSid(profile.0) } == 0 {
        return Err(Failure::Io("loopback_profile_sid_invalid"));
    }

    let dll: Vec<u16> = "FirewallAPI.dll".encode_utf16().chain([0]).collect();
    let module = unsafe { LoadLibraryExW(dll.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(Failure::Win32("load_system_firewall_api", unsafe {
            GetLastError()
        }));
    }
    let module = Module(module);
    let Some(symbol) = (unsafe {
        GetProcAddress(
            module.0,
            c"NetworkIsolationGetAppContainerConfig".as_ptr().cast(),
        )
    }) else {
        return Err(Failure::Win32("resolve_loopback_exemption_query", unsafe {
            GetLastError()
        }));
    };
    // Signature from the Windows SDK netfw.h. The only resolved function is
    // the read-only getter; no policy-writing entry point is imported.
    let get_config = unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, GetAppContainerConfig>(symbol)
    };
    let heap = unsafe { GetProcessHeap() };
    if heap.is_null() {
        return Err(Failure::Win32("loopback_query_process_heap", unsafe {
            GetLastError()
        }));
    }
    let mut config = Config {
        heap,
        ptr: null_mut(),
        initialized: 0,
    };
    let mut count = 0u32;
    let code = unsafe { get_config(&mut count, &mut config.ptr) };
    if code != 0 {
        return Err(Failure::Win32("query_loopback_exemptions", code));
    }
    let count = count as usize;
    if count == 0 {
        return Ok(());
    }
    let bytes = count
        .checked_mul(size_of::<SID_AND_ATTRIBUTES>())
        .ok_or(Failure::Io("loopback_exemptions_layout"))?;
    if config.ptr.is_null()
        || !config
            .ptr
            .addr()
            .is_multiple_of(align_of::<SID_AND_ATTRIBUTES>())
        || bytes > isize::MAX as usize
    {
        return Err(Failure::Io("loopback_exemptions_layout"));
    }
    let allocated = unsafe { HeapSize(heap, 0, config.ptr.cast()) };
    if allocated == usize::MAX || allocated < bytes {
        return Err(Failure::Io("loopback_exemptions_layout"));
    }
    config.initialized = count;
    if count > MAX_CONFIGURED_ENTRIES {
        return Err(Failure::Io("loopback_exemptions_count"));
    }
    let entries = unsafe { slice::from_raw_parts(config.ptr, count) };
    for entry in entries {
        if entry.Sid.is_null() || unsafe { IsValidSid(entry.Sid) } == 0 {
            return Err(Failure::Io("loopback_exemption_sid_invalid"));
        }
        if unsafe { EqualSid(profile.0, entry.Sid) } != 0 {
            return Err(Failure::Io("loopback_profile_exemption_present"));
        }
    }
    Ok(())
}

/// Windows' network-isolation diagnosis for a literal loopback address.
/// This is advisory, never equivalent to observing a packet denied by WFP.
#[cfg(feature = "probe")]
pub(crate) fn diagnose_loopback(v4: bool) -> Result<u32, Failure> {
    type Diagnose = unsafe extern "system" fn(*const u16, *mut i32) -> u32;
    let dll: Vec<u16> = "FirewallAPI.dll".encode_utf16().chain([0]).collect();
    let module = unsafe { LoadLibraryExW(dll.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(Failure::Win32("load_system_firewall_api", unsafe {
            GetLastError()
        }));
    }
    let module = Module(module);
    let symbol = unsafe {
        GetProcAddress(
            module.0,
            c"NetworkIsolationDiagnoseConnectFailureAndGetInfo"
                .as_ptr()
                .cast(),
        )
    }
    .ok_or(Failure::Io("network_diagnose_export_unavailable"))?;
    let diagnose =
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Diagnose>(symbol) };
    let literal: Vec<u16> = (if v4 { "127.0.0.1" } else { "::1" })
        .encode_utf16()
        .chain([0])
        .collect();
    let mut kind = -1;
    let status = unsafe { diagnose(literal.as_ptr(), &mut kind) };
    if status != 0 {
        return Err(Failure::Win32("network_diagnose_query", status));
    }
    u32::try_from(kind).map_err(|_| Failure::Protocol)
}
