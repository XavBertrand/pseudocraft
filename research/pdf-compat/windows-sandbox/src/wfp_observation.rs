//! Optional read-only evidence for a synthetic local TCP attempt. This does
//! not enable WFP logging, alter a policy, or prove general network denial.

use std::{
    ffi::c_void,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
    slice,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, FreeLibrary, HANDLE, HMODULE, LocalFree},
    NetworkManagement::WindowsFilteringPlatform::*,
    Security::{Authorization::ConvertStringSidToSidW, EqualSid, IsValidSid, PSID},
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        Rpc::{RPC_C_AUTHN_WINNT, SEC_WINNT_AUTH_IDENTITY_W},
    },
};

const MAX_OBSERVATION: Duration = Duration::from_secs(30);
const TICKS_PER_SEC: u64 = 10_000_000;
const UNIX_EPOCH_FILETIME: u64 = 116_444_736_000_000_000;
const MAX_APP_ID: usize = 65_536;
const PAGE: u32 = 64;
const PAGES: usize = 8;
const TCP: u8 = 6;
// The classify-drop field is MS_FWP_DIRECTION, not FWP_DIRECTION.
// https://learn.microsoft.com/windows/win32/api/fwpmtypes/ns-fwpmtypes-fwpm_net_event_classify_drop2
const MS_FWP_DIRECTION_OUT: u32 = 0x3901;
const REQUIRED_FLAGS: u32 = FWPM_NET_EVENT_FLAG_IP_PROTOCOL_SET
    | FWPM_NET_EVENT_FLAG_IP_VERSION_SET
    | FWPM_NET_EVENT_FLAG_REMOTE_ADDR_SET
    | FWPM_NET_EVENT_FLAG_REMOTE_PORT_SET
    | FWPM_NET_EVENT_FLAG_APP_ID_SET
    | FWPM_NET_EVENT_FLAG_PACKAGE_ID_SET;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Observation {
    /// An outbound classify-drop for the exact synthetic tuple was visible.
    MatchedDrop,
    /// No qualifying event was visible in the bounded enumeration sample.
    NoMatchedDrop,
    /// Invalid inputs, OS access/API failure, or the sample limit was reached.
    Unavailable,
}

// Use only the broker's System32 copy. Do not statically import any WFP
// entry points: the same broker image is also the synthetic sandbox child.
struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

type EngineOpen = unsafe extern "system" fn(
    *const u16,
    u32,
    *const SEC_WINNT_AUTH_IDENTITY_W,
    *const FWPM_SESSION0,
    *mut HANDLE,
) -> u32;
type EngineClose = unsafe extern "system" fn(HANDLE) -> u32;
type FreeMemory = unsafe extern "system" fn(*mut *mut c_void);
type GetAppId = unsafe extern "system" fn(*const u16, *mut *mut FWP_BYTE_BLOB) -> u32;
type CreateEnum =
    unsafe extern "system" fn(HANDLE, *const FWPM_NET_EVENT_ENUM_TEMPLATE0, *mut HANDLE) -> u32;
type DestroyEnum = unsafe extern "system" fn(HANDLE, HANDLE) -> u32;
type EnumEvents =
    unsafe extern "system" fn(HANDLE, HANDLE, u32, *mut *mut *mut FWPM_NET_EVENT2, *mut u32) -> u32;

struct Wfp {
    open: EngineOpen,
    close: EngineClose,
    free: FreeMemory,
    app_id: GetAppId,
    create: CreateEnum,
    destroy: DestroyEnum,
    enumerate: EnumEvents,
    _module: Module,
}

impl Wfp {
    fn load() -> Option<Self> {
        let name: Vec<_> = "fwpuclnt.dll".encode_utf16().chain([0]).collect();
        let module =
            unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return None;
        }
        let module = Module(module);
        // All signatures are the public Win32 SDK fwpmu.h ABI. A missing
        // export declines observation; never load another library as fallback.
        macro_rules! function {
            ($name:literal, $signature:ty) => {{
                let symbol = unsafe { GetProcAddress(module.0, $name.as_ptr().cast()) }?;
                unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(symbol)
                }
            }};
        }
        Some(Self {
            open: function!(c"FwpmEngineOpen0", EngineOpen),
            close: function!(c"FwpmEngineClose0", EngineClose),
            free: function!(c"FwpmFreeMemory0", FreeMemory),
            app_id: function!(c"FwpmGetAppIdFromFileName0", GetAppId),
            create: function!(c"FwpmNetEventCreateEnumHandle0", CreateEnum),
            destroy: function!(c"FwpmNetEventDestroyEnumHandle0", DestroyEnum),
            enumerate: function!(c"FwpmNetEventEnum2", EnumEvents),
            _module: module,
        })
    }
}

struct Sid(PSID);
impl Drop for Sid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

struct Engine<'a>(HANDLE, &'a Wfp);
impl Drop for Engine<'_> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1.close)(self.0) };
        }
    }
}

struct Enumeration<'a>(&'a Engine<'a>, HANDLE);
impl Drop for Enumeration<'_> {
    fn drop(&mut self) {
        if !self.1.is_null() {
            unsafe { (self.0.1.destroy)(self.0.0, self.1) };
        }
    }
}

// API-owned roots only. Child pointers are part of the owning WFP allocation.
struct WfpMemory<'a, T>(*mut T, &'a Wfp);
impl<T> Drop for WfpMemory<'_, T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let mut raw = self.0.cast::<c_void>();
            unsafe { (self.1.free)(&mut raw) };
        }
    }
}

fn filetime_ticks(time: SystemTime) -> Option<u64> {
    let elapsed = time.duration_since(UNIX_EPOCH).ok()?;
    UNIX_EPOCH_FILETIME
        .checked_add(elapsed.as_secs().checked_mul(TICKS_PER_SEC)?)?
        .checked_add(u64::from(elapsed.subsec_nanos() / 100))
}

fn filetime(ticks: u64) -> FILETIME {
    FILETIME {
        dwHighDateTime: (ticks >> 32) as u32,
        dwLowDateTime: ticks as u32,
    }
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

fn valid_destination(destination: SocketAddr) -> bool {
    destination.port() != 0
        && match destination {
            SocketAddr::V4(addr) => *addr.ip() == Ipv4Addr::LOCALHOST,
            SocketAddr::V6(addr) => *addr.ip() == Ipv6Addr::LOCALHOST && addr.scope_id() == 0,
        }
}

fn same_destination(header: &FWPM_NET_EVENT_HEADER2, destination: SocketAddr) -> bool {
    if header.remotePort != destination.port() {
        return false;
    }
    // WFP integer addresses/ports use host order; the IPv6 byte array holds
    // the network-order bytes. Never accept both endiannesses as a fallback.
    match destination {
        SocketAddr::V4(addr) if header.ipVersion == FWP_IP_VERSION_V4 => {
            (unsafe { header.Anonymous2.remoteAddrV4 }) == u32::from(*addr.ip())
        }
        SocketAddr::V6(addr) if header.ipVersion == FWP_IP_VERSION_V6 => {
            (unsafe { header.Anonymous2.remoteAddrV6.byteArray16 }) == addr.ip().octets()
        }
        _ => false,
    }
}

fn matching_drop(
    event: &FWPM_NET_EVENT2,
    sid: &Sid,
    app_id: &[u8],
    destination: SocketAddr,
    start: u64,
    end: u64,
) -> bool {
    let header = &event.header;
    let timestamp = ticks(header.timeStamp);
    if event.r#type != FWPM_NET_EVENT_TYPE_CLASSIFY_DROP
        || header.flags & REQUIRED_FLAGS != REQUIRED_FLAGS
        || timestamp < start
        || timestamp > end
        || header.ipProtocol != TCP
        || !same_destination(header, destination)
        || header.packageSid.is_null()
        || header.appId.data.is_null()
        || header.appId.size as usize != app_id.len()
    {
        return false;
    }

    // Only inspect these fields after their corresponding validity flags and
    // type discriminant have been checked. Their memory belongs to the event.
    let drop = unsafe { event.Anonymous.classifyDrop.as_ref() };
    if !drop.is_some_and(|drop| {
        drop.msFwpDirection == MS_FWP_DIRECTION_OUT && drop.isLoopback != 0 && drop.filterId != 0
    }) {
        return false;
    }
    let package = header.packageSid.cast::<c_void>();
    if unsafe { IsValidSid(package) == 0 || EqualSid(sid.0, package) == 0 } {
        return false;
    }
    unsafe { slice::from_raw_parts(header.appId.data, app_id.len()) == app_id }
}

/// Take a snapshot after the attempt and before the broker deletes its exact
/// staged executable. Standard-user BFE ACL or collection state may prevent
/// observation. No event fields or identifiers are logged even on failure.
pub(crate) fn observe(
    fresh_sid: &str,
    staged_image: &Path,
    destination: SocketAddr,
    started: SystemTime,
    ended: SystemTime,
) -> Observation {
    if !valid_destination(destination)
        || !staged_image.is_absolute()
        || !fresh_sid.starts_with("S-1-15-2-")
        || fresh_sid.len() > 184
        || !fresh_sid
            .bytes()
            .all(|b| matches!(b, b'S' | b'-' | b'0'..=b'9'))
        || !ended
            .duration_since(started)
            .is_ok_and(|interval| interval <= MAX_OBSERVATION)
    {
        return Observation::Unavailable;
    }
    let (Some(start), Some(end)) = (filetime_ticks(started), filetime_ticks(ended)) else {
        return Observation::Unavailable;
    };
    let wide_sid: Vec<u16> = fresh_sid.encode_utf16().chain([0]).collect();
    let mut sid = Sid(null_mut());
    if unsafe { ConvertStringSidToSidW(wide_sid.as_ptr(), &mut sid.0) } == 0
        || sid.0.is_null()
        || unsafe { IsValidSid(sid.0) } == 0
    {
        return Observation::Unavailable;
    }
    let mut path: Vec<u16> = staged_image.as_os_str().encode_wide().collect();
    if path.len() > 32_767 || path.contains(&0) {
        return Observation::Unavailable;
    }
    path.push(0);
    let Some(wfp) = Wfp::load() else {
        return Observation::Unavailable;
    };
    let mut app = WfpMemory(null_mut(), &wfp);
    if unsafe { (wfp.app_id)(path.as_ptr(), &mut app.0) } != 0 {
        return Observation::Unavailable;
    }
    let Some(app_blob) = (unsafe { app.0.as_ref() }) else {
        return Observation::Unavailable;
    };
    if app_blob.size == 0 || app_blob.size as usize > MAX_APP_ID || app_blob.data.is_null() {
        return Observation::Unavailable;
    }
    let app_id = unsafe { slice::from_raw_parts(app_blob.data, app_blob.size as usize) };

    let mut engine = Engine(null_mut(), &wfp);
    if unsafe { (wfp.open)(null(), RPC_C_AUTHN_WINNT, null(), null(), &mut engine.0) } != 0
        || engine.0.is_null()
    {
        return Observation::Unavailable;
    }
    let template = FWPM_NET_EVENT_ENUM_TEMPLATE0 {
        startTime: filetime(start),
        endTime: filetime(end),
        ..Default::default()
    };
    let mut enumeration = Enumeration(&engine, null_mut());
    if unsafe { (wfp.create)(engine.0, &template, &mut enumeration.1) } != 0
        || enumeration.1.is_null()
    {
        return Observation::Unavailable;
    }
    for _ in 0..PAGES {
        let mut events = WfpMemory(null_mut(), &wfp);
        let mut count = 0;
        if unsafe { (wfp.enumerate)(engine.0, enumeration.1, PAGE, &mut events.0, &mut count) } != 0
            || count > PAGE
            || (count != 0 && events.0.is_null())
        {
            return Observation::Unavailable;
        }
        if count == 0 {
            return Observation::NoMatchedDrop;
        }
        let entries = unsafe { slice::from_raw_parts(events.0, count as usize) };
        for entry in entries {
            let Some(event) = (unsafe { entry.as_ref() }) else {
                return Observation::Unavailable;
            };
            if matching_drop(event, &sid, app_id, destination, start, end) {
                return Observation::MatchedDrop;
            }
        }
        if count < PAGE {
            return Observation::NoMatchedDrop;
        }
    }
    Observation::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_roundtrip_and_epoch() {
        assert_eq!(filetime_ticks(UNIX_EPOCH), Some(UNIX_EPOCH_FILETIME));
        assert_eq!(ticks(filetime(UNIX_EPOCH_FILETIME)), UNIX_EPOCH_FILETIME);
    }

    #[test]
    fn exact_localhost_destination_only() {
        assert!(valid_destination("127.0.0.1:23456".parse().unwrap()));
        assert!(valid_destination("[::1]:23456".parse().unwrap()));
        assert!(!valid_destination("127.0.0.2:23456".parse().unwrap()));
        assert!(!valid_destination("127.0.0.1:0".parse().unwrap()));
        assert!(!valid_destination("[::1%1]:23456".parse().unwrap()));
    }

    #[test]
    fn requires_exact_family_port_and_address() {
        let mut header = FWPM_NET_EVENT_HEADER2 {
            ipVersion: FWP_IP_VERSION_V4,
            remotePort: 23456,
            ..Default::default()
        };
        header.Anonymous2.remoteAddrV4 = u32::from(Ipv4Addr::LOCALHOST);
        assert!(same_destination(
            &header,
            "127.0.0.1:23456".parse().unwrap()
        ));
        assert!(!same_destination(
            &header,
            "127.0.0.1:23457".parse().unwrap()
        ));
        assert!(!same_destination(
            &header,
            "127.0.0.2:23456".parse().unwrap()
        ));
        assert!(!same_destination(&header, "[::1]:23456".parse().unwrap()));
        header.ipVersion = FWP_IP_VERSION_V6;
        header.Anonymous2.remoteAddrV6 = FWP_BYTE_ARRAY16 {
            byteArray16: Ipv6Addr::LOCALHOST.octets(),
        };
        assert!(same_destination(&header, "[::1]:23456".parse().unwrap()));
        assert!(!same_destination(&header, "[::2]:23456".parse().unwrap()));
    }
}
