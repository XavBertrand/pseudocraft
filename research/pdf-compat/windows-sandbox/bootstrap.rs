//! Diagnostic-only PE with no Rust std or CRT; receives no documents.
#![no_std]
#![no_main]

use core::panic::PanicInfo;
#[cfg(not(pc_no_stdio))]
use core::{ffi::c_void, ptr};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    #[cfg(not(pc_no_stdio))]
    fn GetStdHandle(which: u32) -> *mut c_void;
    #[cfg(not(pc_no_stdio))]
    fn WriteFile(
        handle: *mut c_void,
        buffer: *const u8,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn ExitProcess(code: u32) -> !;
}

#[panic_handler]
fn abort(_: &PanicInfo<'_>) -> ! {
    // SAFETY: this branch terminates this process only.
    unsafe { ExitProcess(3) }
}

#[cfg(pc_no_stdio)]
#[unsafe(no_mangle)]
pub extern "system" fn pseudocraft_bootstrap_entry() -> ! {
    // SAFETY: synthetic canary result with no input, output or child.
    unsafe { ExitProcess(138) }
}

#[cfg(not(pc_no_stdio))]
#[unsafe(no_mangle)]
pub extern "system" fn pseudocraft_bootstrap_entry() -> ! {
    let reply = b"lpac_bootstrap_started\n";
    let mut length = 0;
    // SAFETY: the inherited standard handle comes from the same broker;
    // the constant buffer and count remain valid until WriteFile returns.
    unsafe {
        let handle = GetStdHandle((-11_i32) as u32);
        let ok = WriteFile(
            handle,
            reply.as_ptr(),
            reply.len() as u32,
            &mut length,
            ptr::null_mut(),
        );
        ExitProcess(if ok != 0 && length == reply.len() as u32 {
            0
        } else {
            2
        })
    }
}
