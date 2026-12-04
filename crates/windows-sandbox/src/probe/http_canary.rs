//! Windows validation only: one bounded HTTP request to a synthetic loopback listener.
//! A transport error alone is not proof of AppContainer policy.
use std::{
    ffi::{CStr, c_void},
    mem::{size_of, transmute},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::{
        ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, FreeLibrary,
        GetLastError, HMODULE,
    },
    Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_KEEP_ALIVE,
        WINHTTP_DISABLE_REDIRECTS, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_OPTION_EXTENDED_ERROR, WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    },
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        SystemInformation::GetSystemDirectoryW,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct HttpFailure {
    pub(crate) phase: &'static str,
    /// Last error for the failed Win32 call, or received HTTP status for "status".
    pub(crate) code: u32,
    /// Exact socket code when WinHTTP exposes it for the immediately preceding I/O error.
    pub(crate) winsock: Option<u32>,
}

impl HttpFailure {
    fn new(phase: &'static str, code: u32) -> Self {
        Self {
            phase,
            code,
            winsock: None,
        }
    }

    fn last(phase: &'static str) -> Self {
        // SAFETY: accesses the calling thread's last error.
        Self::new(phase, unsafe { GetLastError() })
    }
}

type RawApi = unsafe extern "system" fn() -> isize;
type RawHttp = *mut c_void;
type Close = unsafe extern "system" fn(RawHttp) -> i32;
type Open = unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> RawHttp;
type Connect = unsafe extern "system" fn(RawHttp, *const u16, u16, u32) -> RawHttp;
type Request = unsafe extern "system" fn(
    RawHttp,
    *const u16,
    *const u16,
    *const u16,
    *const u16,
    *const *const u16,
    u32,
) -> RawHttp;
type Timeouts = unsafe extern "system" fn(RawHttp, i32, i32, i32, i32) -> i32;
type SetOption = unsafe extern "system" fn(*const c_void, u32, *const c_void, u32) -> i32;
type QueryOption = unsafe extern "system" fn(RawHttp, u32, *mut c_void, *mut u32) -> i32;
type Send =
    unsafe extern "system" fn(RawHttp, *const u16, u32, *const c_void, u32, u32, usize) -> i32;
type Receive = unsafe extern "system" fn(RawHttp, *mut c_void) -> i32;
type Headers =
    unsafe extern "system" fn(RawHttp, u32, *const u16, *mut c_void, *mut u32, *mut u32) -> i32;

struct SystemModule(HMODULE);

impl SystemModule {
    fn load() -> Result<Self, HttpFailure> {
        let mut path = vec![0_u16; 32768];
        // SAFETY: writable buffer, count is in UTF-16 code units.
        let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if n == 0 {
            return Err(HttpFailure::last("system_directory"));
        }
        if n >= path.len() {
            return Err(HttpFailure::new(
                "system_directory",
                ERROR_INSUFFICIENT_BUFFER,
            ));
        }
        path.truncate(n);
        path.extend("\\winhttp.dll".encode_utf16());
        path.push(0);
        // SAFETY: absolute trusted DLL path; no CWD or PATH in dependency search.
        let module =
            unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            Err(HttpFailure::last("load_library"))
        } else {
            Ok(Self(module))
        }
    }

    fn symbol(&self, name: &CStr) -> Result<RawApi, HttpFailure> {
        // SAFETY: live loaded module and static NUL-terminated official API name.
        unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }
            .ok_or_else(|| HttpFailure::last("resolve"))
    }
}

impl Drop for SystemModule {
    fn drop(&mut self) {
        // SAFETY: releases one matching LoadLibraryExW reference.
        unsafe { FreeLibrary(self.0) };
    }
}

struct Api {
    close: Close,
    open: Open,
    connect: Connect,
    request: Request,
    timeouts: Timeouts,
    set: SetOption,
    query: QueryOption,
    send: Send,
    receive: Receive,
    headers: Headers,
    _module: SystemModule,
}

impl Api {
    fn load() -> Result<Self, HttpFailure> {
        let module = SystemModule::load()?;
        macro_rules! function {
            ($name:literal, $kind:ty) => {{
                let ptr = module.symbol($name)?;
                // SAFETY: the corresponding function-pointer type above follows
                // winhttp.h exactly; the module outlives all calls and handles.
                unsafe { transmute::<RawApi, $kind>(ptr) }
            }};
        }
        Ok(Self {
            close: function!(c"WinHttpCloseHandle", Close),
            open: function!(c"WinHttpOpen", Open),
            connect: function!(c"WinHttpConnect", Connect),
            request: function!(c"WinHttpOpenRequest", Request),
            timeouts: function!(c"WinHttpSetTimeouts", Timeouts),
            set: function!(c"WinHttpSetOption", SetOption),
            query: function!(c"WinHttpQueryOption", QueryOption),
            send: function!(c"WinHttpSendRequest", Send),
            receive: function!(c"WinHttpReceiveResponse", Receive),
            headers: function!(c"WinHttpQueryHeaders", Headers),
            _module: module,
        })
    }

    fn handle(&self, handle: RawHttp, phase: &'static str) -> Result<HttpHandle<'_>, HttpFailure> {
        if handle.is_null() {
            Err(HttpFailure::last(phase))
        } else {
            Ok(HttpHandle { handle, api: self })
        }
    }

    fn opt(
        &self,
        handle: &HttpHandle<'_>,
        option: u32,
        value: u32,
        phase: &'static str,
    ) -> Result<(), HttpFailure> {
        // SAFETY: valid request and option-specific DWORD laid out as required.
        if unsafe { (self.set)(handle.handle, option, (&raw const value).cast(), 4) } == 0 {
            Err(HttpFailure::last(phase))
        } else {
            Ok(())
        }
    }

    fn io_error(&self, request: &HttpHandle<'_>, phase: &'static str) -> HttpFailure {
        // Capture primary code first, then ask WinHTTP whether it mapped an
        // underlying Winsock error for this same thread's preceding I/O call.
        let mut failure = HttpFailure::last(phase);
        let mut size = size_of::<u32>() as u32;
        let mut code = 0_u32;
        // SAFETY: valid request and writable DWORD/length for extended status.
        let got = unsafe {
            (self.query)(
                request.handle,
                WINHTTP_OPTION_EXTENDED_ERROR,
                (&raw mut code).cast(),
                &mut size,
            )
        } != 0;
        if got && size == size_of::<u32>() as u32 && code != 0 {
            failure.winsock = Some(code);
        }
        failure
    }
}

struct HttpHandle<'a> {
    handle: RawHttp,
    api: &'a Api,
}

impl Drop for HttpHandle<'_> {
    fn drop(&mut self) {
        // SAFETY: closes exactly one successfully opened synchronous handle.
        unsafe { (self.api.close)(self.handle) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn loopback_literal(addr: SocketAddr) -> Result<&'static str, HttpFailure> {
    if addr.port() != 0 {
        match addr {
            SocketAddr::V4(a) if *a.ip() == Ipv4Addr::LOCALHOST => return Ok("127.0.0.1"),
            SocketAddr::V6(a)
                if *a.ip() == Ipv6Addr::LOCALHOST && a.scope_id() == 0 && a.flowinfo() == 0 =>
            {
                return Ok("[::1]");
            }
            _ => {}
        }
    }
    Err(HttpFailure::new("address", ERROR_INVALID_PARAMETER))
}

/// Synchronous canary; the supervisor also enforces a wall-clock deadline.
/// No input is sent except the fixed GET to exactly the selected local port.
///
/// The caller must pair negative observations with its own positive control
/// on the same live listener. This routine makes no isolation claim.
pub(crate) fn try_loopback_http(addr: SocketAddr) -> Result<(), HttpFailure> {
    let literal = wide(loopback_literal(addr)?);
    let agent = wide("PseudoCraft-Synthetic-Canary/1");
    let verb = wide("GET");
    let path = wide("/pseudocraft-synthetic-canary");
    let version = wide("HTTP/1.1");
    let api = Api::load()?;

    // SAFETY: synchronous WinHTTP with no proxy and NUL-terminated agent.
    let session = api.handle(
        unsafe {
            (api.open)(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            )
        },
        "open",
    )?;
    // SAFETY: positive, bounded millisecond values with a live session.
    if unsafe { (api.timeouts)(session.handle, 250, 500, 500, 750) } == 0 {
        return Err(HttpFailure::last("timeouts"));
    }
    // SAFETY: fixed numeric literal, no hostname, scope, URL or proxy.
    let connection = api.handle(
        unsafe { (api.connect)(session.handle, literal.as_ptr(), addr.port(), 0) },
        "connect",
    )?;
    // SAFETY: fixed ASCII request strings, no referrer or supplied credentials.
    let request = api.handle(
        unsafe {
            (api.request)(
                connection.handle,
                verb.as_ptr(),
                path.as_ptr(),
                version.as_ptr(),
                null(),
                null(),
                0,
            )
        },
        "request",
    )?;
    api.opt(
        &request,
        WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_DISABLE_AUTHENTICATION
            | WINHTTP_DISABLE_COOKIES
            | WINHTTP_DISABLE_KEEP_ALIVE
            | WINHTTP_DISABLE_REDIRECTS,
        "disable_features",
    )?;
    api.opt(
        &request,
        WINHTTP_OPTION_AUTOLOGON_POLICY,
        WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        "autologon",
    )?;
    api.opt(
        &request,
        WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE,
        2048,
        "header_limit",
    )?;
    // SAFETY: synchronous fixed request without headers, upload body or callback.
    if unsafe { (api.send)(request.handle, null(), 0, null(), 0, 0, 0) } == 0 {
        return Err(api.io_error(&request, "send"));
    }
    // SAFETY: valid synchronous request and null reserved argument.
    if unsafe { (api.receive)(request.handle, null_mut()) } == 0 {
        return Err(api.io_error(&request, "receive"));
    }
    let mut status = 0_u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: numeric conversion writes to the DWORD buffer, not response body.
    if unsafe {
        (api.headers)(
            request.handle,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        )
    } == 0
    {
        return Err(HttpFailure::last("query_status"));
    }
    if size != size_of::<u32>() as u32 || !(100..=599).contains(&status) {
        return Err(HttpFailure::new("query_status", ERROR_INVALID_DATA));
    }
    if status != 204 {
        return Err(HttpFailure::new("status", status));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddrV6;

    #[test]
    fn only_unscoped_exact_loopback_and_nonzero_port() {
        for (addr, expected) in [("127.0.0.1:42", "127.0.0.1"), ("[::1]:42", "[::1]")] {
            assert_eq!(loopback_literal(addr.parse().unwrap()), Ok(expected));
        }
        for addr in [
            "127.0.0.2:42",
            "127.0.0.1:0",
            "[::1]:0",
            "[::ffff:127.0.0.1]:42",
            "192.0.2.1:42",
        ] {
            assert_eq!(
                loopback_literal(addr.parse().unwrap()).unwrap_err().phase,
                "address"
            );
        }
        for (flow, scope) in [(0, 1), (1, 0)] {
            let addr = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 42, flow, scope));
            assert_eq!(loopback_literal(addr).unwrap_err().phase, "address");
        }
    }
}
