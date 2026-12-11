//! Driver discovery only. No CUDA import-library linkage, no filesystem search
//! outside System32, and no document inputs. GPU runtime packs are separate.

#[cfg(feature = "cuda")]
use anonym_core::inference::device::CpuFallback;
#[cfg(feature = "cuda")]
use anonym_core::inference::device::DevicePreference;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[cfg(feature = "cuda")]
pub(super) struct Adapter {
    pub ordinal: i32,
    pub driver_api: i32,
    pub free_bytes: usize,
    pub total_bytes: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum ProbeStatus {
    #[default]
    Checking,
    ForcedCpu,
    #[cfg(feature = "cuda")]
    Available {
        adapter: Adapter,
    },
    #[cfg(feature = "cuda")]
    Unavailable {
        reason: CpuFallback,
    },
}

/// Compatibility is checked against the selected CUDA user-mode distribution,
/// not just against whether Windows detects a device.
#[cfg(feature = "cuda")]
pub(super) fn probe(preference: DevicePreference) -> ProbeStatus {
    match preference {
        DevicePreference::Cpu => ProbeStatus::ForcedCpu,
        DevicePreference::Auto | DevicePreference::Cuda => match best_adapter(12080) {
            Ok(adapter) => ProbeStatus::Available { adapter },
            Err(reason) => ProbeStatus::Unavailable { reason },
        },
    }
}

#[cfg(feature = "cuda")]
fn best_adapter(min_driver_api: i32) -> Result<Adapter, CpuFallback> {
    #[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
    {
        native::best_adapter(min_driver_api)
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = min_driver_api;
        Err(CpuFallback::Unsupported)
    }
}

#[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
mod native {
    use super::{Adapter, CpuFallback};
    use std::{ffi::c_void, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    };

    type Context = *mut c_void;
    type CudaResult = i32;
    const OK: CudaResult = 0;

    struct Driver(HMODULE);

    impl Drop for Driver {
        fn drop(&mut self) {
            // SAFETY: this is the one reference obtained by this probe.
            unsafe { FreeLibrary(self.0) };
        }
    }

    pub(super) fn best_adapter(min_driver_api: i32) -> Result<Adapter, CpuFallback> {
        if std::env::var_os("CUDA_VISIBLE_DEVICES").is_some_and(|value| !value.is_empty())
            || std::env::var_os("CUDA_DEVICE_ORDER").is_some_and(|value| !value.is_empty())
        {
            return Err(CpuFallback::Unsupported);
        }
        let name: Vec<_> = "nvcuda.dll".encode_utf16().chain([0]).collect();
        // SAFETY: the name is NUL-terminated, the file parameter is reserved,
        // and the search is restricted to the Windows driver DLL in System32.
        let module =
            unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(CpuFallback::DriverUnavailable);
        }
        let driver = Driver(module);
        macro_rules! function {
            ($name:literal, $signature:ty) => {{
                let symbol = concat!($name, "\0").as_bytes();
                // SAFETY: names and ABI signatures below are fixed by the CUDA
                // driver API, and the module outlives every invocation.
                unsafe {
                    let address = GetProcAddress(driver.0, symbol.as_ptr())
                        .ok_or(CpuFallback::DriverUnavailable)?;
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(address)
                }
            }};
        }

        let init = function!("cuInit", unsafe extern "system" fn(u32) -> CudaResult);
        let version = function!(
            "cuDriverGetVersion",
            unsafe extern "system" fn(*mut i32) -> CudaResult
        );
        let count = function!(
            "cuDeviceGetCount",
            unsafe extern "system" fn(*mut i32) -> CudaResult
        );
        let device = function!(
            "cuDeviceGet",
            unsafe extern "system" fn(*mut i32, i32) -> CudaResult
        );
        let retain = function!(
            "cuDevicePrimaryCtxRetain",
            unsafe extern "system" fn(*mut Context, i32) -> CudaResult
        );
        let release = function!(
            "cuDevicePrimaryCtxRelease_v2",
            unsafe extern "system" fn(i32) -> CudaResult
        );
        let push = function!(
            "cuCtxPushCurrent_v2",
            unsafe extern "system" fn(Context) -> CudaResult
        );
        let pop = function!(
            "cuCtxPopCurrent_v2",
            unsafe extern "system" fn(*mut Context) -> CudaResult
        );
        let memory = function!(
            "cuMemGetInfo_v2",
            unsafe extern "system" fn(*mut usize, *mut usize) -> CudaResult
        );

        let mut driver_api = 0;
        let mut devices = 0;
        // SAFETY: all output pointers reference live values of the specified types.
        if unsafe { init(0) != OK || version(&mut driver_api) != OK || count(&mut devices) != OK }
            || driver_api < min_driver_api
            || devices <= 0
        {
            return Err(CpuFallback::DriverUnavailable);
        }

        let mut best: Option<Adapter> = None;
        for ordinal in 0..devices.min(32) {
            let mut handle = 0;
            let mut ctx: Context = null_mut();
            // SAFETY: use only an enumerated device; all pointers are writable.
            if unsafe { device(&mut handle, ordinal) != OK || retain(&mut ctx, handle) != OK } {
                continue;
            }
            let mut free_bytes = 0;
            let mut total_bytes = 0;
            // SAFETY: the retained context is live; push and pop occur on the
            // same thread. Always release the retention, even on a failed call.
            let sampled = unsafe {
                let sampled = if push(ctx) == OK {
                    let result = memory(&mut free_bytes, &mut total_bytes);
                    let mut popped = null_mut();
                    let popped_ok = pop(&mut popped) == OK && popped == ctx;
                    result == OK && popped_ok
                } else {
                    false
                };
                release(handle) == OK && sampled
            };
            if sampled
                && total_bytes > 0
                && free_bytes <= total_bytes
                && best.is_none_or(|current| free_bytes > current.free_bytes)
            {
                best = Some(Adapter {
                    ordinal,
                    driver_api,
                    free_bytes,
                    total_bytes,
                });
            }
        }
        best.ok_or(CpuFallback::DriverUnavailable)
    }
}

#[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
pub(super) fn preload_ort(pack: &super::model_cache::VerifiedAccelerator) -> Option<LoadedDlls> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        LoadLibraryExW,
    };
    let mut loaded = LoadedDlls(Vec::new());
    // ORT initializes its provider host before loading the CUDA provider from
    // the runtime directory. Loading the provider here skips that handshake.
    pack.path("onnxruntime_providers_cuda.dll")?;
    // Preload exact pins for dependencies (including delayed cuDNN submodules).
    // If any fails, release this entire acquisition before selecting ORT.
    for path in pack
        .dll_paths()
        .filter(|path| {
            !path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .starts_with("onnxruntime")
        })
        .chain(
            ["onnxruntime_providers_shared.dll", "onnxruntime.dll"]
                .into_iter()
                .map(|name| pack.path(name))
                .collect::<Option<Vec<_>>>()?,
        )
    {
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: paths are absolute and integrity checked; dependencies are
        // restricted to the same directory and System32, not PATH or cwd.
        let module = unsafe {
            LoadLibraryExW(
                path.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return None;
        }
        loaded.0.push(module as usize);
    }
    let runtime = loaded.0.last()?;
    use std::ffi::{CStr, c_char, c_void};
    #[repr(C)]
    struct OrtApiBase {
        api: Option<unsafe extern "system" fn(u32) -> *const c_void>,
        version: Option<unsafe extern "system" fn() -> *const c_char>,
    }
    // SAFETY: the exact pinned DLL owns both ABI functions and the returned
    // table/constant string. All loaded module references are still live here.
    let compatible = unsafe {
        let address = GetProcAddress(*runtime as _, c"OrtGetApiBase".as_ptr().cast())?;
        let get_base = std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            unsafe extern "system" fn() -> *const OrtApiBase,
        >(address);
        let base = get_base().as_ref()?;
        let version = (base.version?)();
        !version.is_null() && CStr::from_ptr(version) == c"1.24.3" && !(base.api?)(20).is_null() // ort-sys 2.0.0-rc.9
    };
    compatible.then_some(loaded)
}

#[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
pub(super) struct LoadedDlls(Vec<usize>);

#[cfg(all(feature = "cuda", windows, target_arch = "x86_64"))]
impl Drop for LoadedDlls {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::FreeLibrary;
        for handle in self.0.drain(..).rev() {
            // SAFETY: the wrapper owns one reference for each loaded DLL.
            unsafe {
                FreeLibrary(handle as _);
            }
        }
    }
}

#[cfg(all(test, feature = "cuda"))]
mod tests {
    use super::*;

    #[test]
    fn forced_cpu_never_needs_a_driver() {
        assert_eq!(probe(DevicePreference::Cpu), ProbeStatus::ForcedCpu);
    }

    #[cfg(not(all(windows, target_arch = "x86_64")))]
    #[test]
    fn no_cuda_probe_exists_on_other_targets() {
        assert_eq!(
            probe(DevicePreference::Auto),
            ProbeStatus::Unavailable {
                reason: CpuFallback::Unsupported
            }
        );
    }
}
