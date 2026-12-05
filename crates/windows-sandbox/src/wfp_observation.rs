//! Read-only WFP/BFE policy checks for the production launcher.

use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    slice,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HANDLE, HMODULE, LocalFree},
    NetworkManagement::WindowsFilteringPlatform::*,
    Security::{Authorization::ConvertStringSidToSidW, EqualSid, IsValidSid, PSID},
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        Rpc::{RPC_C_AUTHN_WINNT, SEC_WINNT_AUTH_IDENTITY_W},
    },
};

#[cfg(feature = "probe")]
pub(crate) mod events;
#[cfg(feature = "probe")]
use events::{CreateEnum, EnumEvents, GetAppId};

const PAGE: u32 = 64;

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
type DestroyEnum = unsafe extern "system" fn(HANDLE, HANDLE) -> u32;
type EngineClose = unsafe extern "system" fn(HANDLE) -> u32;
type FreeMemory = unsafe extern "system" fn(*mut *mut c_void);
struct Wfp {
    open: EngineOpen,
    close: EngineClose,
    free: FreeMemory,
    #[cfg(feature = "probe")]
    app_id: GetAppId,
    #[cfg(feature = "probe")]
    create: CreateEnum,
    #[cfg(feature = "probe")]
    destroy: DestroyEnum,
    #[cfg(feature = "probe")]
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
            #[cfg(feature = "probe")]
            app_id: function!(c"FwpmGetAppIdFromFileName0", GetAppId),
            #[cfg(feature = "probe")]
            create: function!(c"FwpmNetEventCreateEnumHandle0", CreateEnum),
            #[cfg(feature = "probe")]
            destroy: function!(c"FwpmNetEventDestroyEnumHandle0", DestroyEnum),
            #[cfg(feature = "probe")]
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

// Configuration snapshot, independent of Winsock and event collection. A
// Windows user may only see a subset; generic conditions and callout logic
// still apply. Only a visible, explicit, equal-SID permit is a review blocker.
use crate::launch::Failure;
use windows_sys::Win32::Foundation::GetLastError;

type CreateFilters =
    unsafe extern "system" fn(HANDLE, *const FWPM_FILTER_ENUM_TEMPLATE0, *mut HANDLE) -> u32;
type EnumFilters =
    unsafe extern "system" fn(HANDLE, HANDLE, u32, *mut *mut *mut FWPM_FILTER0, *mut u32) -> u32;

fn api_error(stage: &'static str, code: u32) -> Result<(), Failure> {
    if code == 0 {
        Ok(())
    } else {
        Err(Failure::Win32(stage, code))
    }
}

macro_rules! policy_export {
    ($wfp:expr, $name:literal, $signature:ty) => {{
        let symbol = unsafe { GetProcAddress($wfp._module.0, $name.as_ptr().cast()) }
            .ok_or_else(|| Failure::Win32("wfp_policy_export", unsafe { GetLastError() }))?;
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(symbol) }
    }};
}

pub(crate) fn bfe_running() -> Result<(), Failure> {
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE,
        SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
    };

    struct ServiceHandle(SC_HANDLE);
    impl Drop for ServiceHandle {
        fn drop(&mut self) {
            unsafe { CloseServiceHandle(self.0) };
        }
    }

    fn queried(raw: SC_HANDLE, stage: &'static str) -> Result<ServiceHandle, Failure> {
        if raw.is_null() {
            Err(Failure::Win32(stage, unsafe { GetLastError() }))
        } else {
            Ok(ServiceHandle(raw))
        }
    }

    // Only the local SCM and only the status of the named service, using
    // the caller's existing rights. FwpmBfeStateGet0 is kernel-mode only.
    let manager = queried(
        unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) },
        "bfe_open_service_manager",
    )?;
    let bfe = [b'B' as u16, b'F' as u16, b'E' as u16, 0];
    let service = queried(
        unsafe { OpenServiceW(manager.0, bfe.as_ptr(), SERVICE_QUERY_STATUS) },
        "bfe_open_service_status",
    )?;
    let mut status = SERVICE_STATUS::default();
    if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
        return Err(Failure::Win32("bfe_query_service_status", unsafe {
            GetLastError()
        }));
    }
    if status.dwCurrentState == SERVICE_RUNNING {
        Ok(())
    } else {
        Err(Failure::Io("base_filtering_engine_not_running"))
    }
}

#[derive(Default)]
pub(crate) struct PolicyCounts {
    pub(crate) visible: u32,
    pub(crate) block: u32,
    pub(crate) permit: u32,
    pub(crate) other: u32,
    pub(crate) other_scope: u32,
}

use windows_sys::core::GUID;
const ALE_LAYERS: [(&str, GUID); 6] = [
    ("connect_v4", FWPM_LAYER_ALE_AUTH_CONNECT_V4),
    ("connect_v6", FWPM_LAYER_ALE_AUTH_CONNECT_V6),
    ("listen_v4", FWPM_LAYER_ALE_AUTH_LISTEN_V4),
    ("listen_v6", FWPM_LAYER_ALE_AUTH_LISTEN_V6),
    ("accept_v4", FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4),
    ("accept_v6", FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6),
];

fn observe_filter(
    counts: &mut PolicyCounts,
    filter: &FWPM_FILTER0,
    sid: PSID,
) -> Result<(), Failure> {
    if filter.flags & (FWPM_FILTER_FLAG_DISABLED | FWPM_FILTER_FLAG_BOOTTIME) != 0 {
        return Ok(());
    }
    let count = filter.numFilterConditions as usize;
    let conditions = if count == 0 {
        &[]
    } else {
        if count > 256 || filter.filterCondition.is_null() {
            return Err(Failure::Io("wfp_condition_layout"));
        }
        // SAFETY: the live read-only WFP result owns its conditions.
        unsafe { slice::from_raw_parts(filter.filterCondition, count) }
    };
    let guid = |id: &GUID| (id.data1, id.data2, id.data3, id.data4);
    let exact = conditions.iter().any(|c| {
        if guid(&c.fieldKey) != guid(&FWPM_CONDITION_ALE_PACKAGE_ID)
            || c.matchType != FWP_MATCH_EQUAL
            || c.conditionValue.r#type != FWP_SID
        {
            return false;
        }
        // SAFETY: FWP_SID determines the active union field.
        let candidate: PSID = unsafe { c.conditionValue.Anonymous.sid.cast() };
        !candidate.is_null()
            && unsafe { IsValidSid(candidate) != 0 && EqualSid(sid, candidate) != 0 }
    });
    counts.visible += 1;
    if !exact {
        counts.other_scope += 1;
    } else {
        match filter.action.r#type {
            FWP_ACTION_BLOCK => counts.block += 1,
            FWP_ACTION_PERMIT => counts.permit += 1,
            _ => counts.other += 1,
        }
    }
    Ok(())
}

fn inspect_layer(sid: PSID, layer: GUID, counts: &mut PolicyCounts) -> Result<(), Failure> {
    let wfp = Wfp::load().ok_or(Failure::Io("load_system_wfp"))?;
    let create = policy_export!(wfp, c"FwpmFilterCreateEnumHandle0", CreateFilters);
    let destroy = policy_export!(wfp, c"FwpmFilterDestroyEnumHandle0", DestroyEnum);
    let enumerate = policy_export!(wfp, c"FwpmFilterEnum0", EnumFilters);
    let mut engine = Engine(null_mut(), &wfp);
    // No transaction, network probe, options or write APIs. Run as the caller.
    api_error("wfp_policy_open", unsafe {
        (wfp.open)(null(), RPC_C_AUTHN_WINNT, null(), null(), &mut engine.0)
    })?;
    let template = FWPM_FILTER_ENUM_TEMPLATE0 {
        layerKey: layer,
        enumType: FWP_FILTER_ENUM_FULLY_CONTAINED,
        actionMask: u32::MAX,
        ..Default::default()
    };
    struct FilterEnum<'a>(&'a Engine<'a>, HANDLE, DestroyEnum);
    impl Drop for FilterEnum<'_> {
        fn drop(&mut self) {
            if !self.1.is_null() {
                unsafe { (self.2)(self.0.0, self.1) };
            }
        }
    }
    let mut it = FilterEnum(&engine, null_mut(), destroy);
    api_error("wfp_policy_create_enum", unsafe {
        create(engine.0, &template, &mut it.1)
    })?;
    if it.1.is_null() {
        return Err(Failure::Io("wfp_policy_missing_enum"));
    }
    for _ in 0..64 {
        let mut entries = WfpMemory(null_mut(), &wfp);
        let mut received = 0;
        api_error("wfp_policy_enum", unsafe {
            enumerate(engine.0, it.1, PAGE, &mut entries.0, &mut received)
        })?;
        if received > PAGE || (received != 0 && entries.0.is_null()) {
            return Err(Failure::Io("wfp_policy_enum_layout"));
        }
        for i in 0..received as usize {
            let item = unsafe { (*entries.0.add(i)).as_ref() }
                .ok_or(Failure::Io("wfp_policy_null_filter"))?;
            observe_filter(counts, item, sid)?;
        }
        if received < PAGE {
            return Ok(());
        }
    }
    Err(Failure::Io("wfp_policy_inventory_limit"))
}

pub(crate) fn inventory(
    sid: &str,
) -> impl Iterator<Item = (&'static str, PolicyCounts, Result<(), Failure>)> {
    let wide: Vec<u16> = sid.encode_utf16().chain([0]).collect();
    let mut exact = Sid(null_mut());
    let valid = unsafe {
        ConvertStringSidToSidW(wide.as_ptr(), &mut exact.0) != 0
            && !exact.0.is_null()
            && IsValidSid(exact.0) != 0
    };
    ALE_LAYERS.into_iter().map(move |(name, layer)| {
        let mut counts = PolicyCounts::default();
        let result = if valid {
            inspect_layer(exact.0, layer, &mut counts)
        } else {
            Err(Failure::Io("wfp_policy_sid"))
        };
        (name, counts, result)
    })
}

#[cfg(test)]
mod policy_tests {
    use super::*;

    fn sid(text: &str) -> Sid {
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let mut sid = Sid(null_mut());
        assert_ne!(
            unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid.0) },
            0
        );
        sid
    }

    #[test]
    fn distinguishes_exact_sid_permit_from_other_sid_or_disabled_rule() {
        let expected = sid("S-1-15-2-111-222");
        let other = sid("S-1-15-2-333-444");
        let mut cond = FWPM_FILTER_CONDITION0 {
            fieldKey: FWPM_CONDITION_ALE_PACKAGE_ID,
            matchType: FWP_MATCH_EQUAL,
            conditionValue: FWP_CONDITION_VALUE0 {
                r#type: FWP_SID,
                Anonymous: FWP_CONDITION_VALUE0_0 {
                    sid: expected.0.cast(),
                },
            },
        };
        let mut rule = FWPM_FILTER0 {
            numFilterConditions: 1,
            filterCondition: &mut cond,
            action: FWPM_ACTION0 {
                r#type: FWP_ACTION_PERMIT,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut counts = PolicyCounts::default();
        observe_filter(&mut counts, &rule, expected.0).unwrap();
        observe_filter(&mut counts, &rule, other.0).unwrap();
        rule.flags = FWPM_FILTER_FLAG_DISABLED;
        observe_filter(&mut counts, &rule, expected.0).unwrap();
        rule.flags = 0;
        rule.action.r#type = FWP_ACTION_BLOCK;
        observe_filter(&mut counts, &rule, expected.0).unwrap();
        assert_eq!(
            (
                counts.visible,
                counts.permit,
                counts.block,
                counts.other_scope
            ),
            (3, 1, 1, 1)
        );
    }
}
