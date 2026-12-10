#![cfg(windows)]

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, Win32WindowHandle,
    WindowHandle, WindowsDisplayHandle,
};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::future::Future;
use std::io::{self, Write};
use std::num::NonZeroIsize;
use std::path::PathBuf;
use std::pin::pin;
use std::ptr::null_mut;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostMessageW,
    SW_SHOW, ShowWindow, TranslateMessage, WM_APP, WS_OVERLAPPEDWINDOW,
};

const PDF_HASH: &str = "c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33";
const TARGET: &str = "synthetic-new.anon.md";
const DEFAULT: &str = "synthetic-webview.anon.md";
const TITLE: &str = "Enregistrer le document pseudonymisé / Save pseudonymized document";
const OWNER: &str = "PseudoCraft synthetic Save fixture";
const WITNESS: &[u8] = b"# PseudoCraft synthetic Save witness\n";

struct Parent(HWND);

impl Parent {
    fn new() -> Result<Self, &'static str> {
        let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
        let title: Vec<u16> = OWNER.encode_utf16().chain([0]).collect();
        // Both strings are NUL-terminated, and the window lives on this thread
        // until Parent is dropped after the dialog future has finished.
        let hwnd = unsafe {
            CreateWindowExW(
                0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT, CW_USEDEFAULT, 640, 380, null_mut(), null_mut(),
                GetModuleHandleW(std::ptr::null()), std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("cannot create native fixture owner");
        }
        unsafe { ShowWindow(hwnd, SW_SHOW) };
        Ok(Self(hwnd))
    }
}

impl Drop for Parent {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(hwnd))) })
    }
}

impl HasDisplayHandle for Parent {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe { DisplayHandle::borrow_raw(WindowsDisplayHandle::new().into()) })
    }
}

struct WindowWake(isize);

impl Wake for WindowWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        // Only wakes the fixture's own message loop; this message has no effect
        // on the native dialog and does not simulate or authorize any user input.
        unsafe { PostMessageW(self.0 as HWND, WM_APP, 0, 0) };
    }
}

fn wait_for_dialog<F: Future>(
    parent: &Parent,
    future: F,
) -> Result<F::Output, &'static str> {
    let signal = Waker::from(Arc::new(WindowWake(parent.0 as isize)));
    let mut cx = Context::from_waker(&signal);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return Ok(value);
        }
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        if unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } <= 0 {
            return Err("native owner message loop ended before the dialog");
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn run() -> Result<(), &'static str> {
    let mut args = std::env::args_os().skip(1);
    let target = PathBuf::from(args.next().ok_or("missing synthetic destination")?);
    if args.next().is_some() || !target.is_absolute() || target.file_name() != Some(OsStr::new(TARGET)) {
        return Err("invalid synthetic destination");
    }
    let dir = target.parent().ok_or("missing synthetic directory")?
        .canonicalize().map_err(|_| "invalid synthetic directory")?;
    let runner_temp = PathBuf::from(std::env::var_os("RUNNER_TEMP").ok_or("RUNNER_TEMP required")?)
        .canonicalize().map_err(|_| "invalid RUNNER_TEMP")?;
    if dir == runner_temp || !dir.starts_with(&runner_temp) {
        return Err("destination must be in a subdirectory of RUNNER_TEMP");
    }
    for leaf in [TARGET, DEFAULT] {
        match fs::symlink_metadata(dir.join(leaf)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("synthetic Save names must not exist"),
        }
    }
    let source = fs::read(dir.join("synthetic-webview.pdf")).map_err(|_| "missing synthetic PDF")?;
    if format!("{:x}", Sha256::digest(source)) != PDF_HASH {
        return Err("wrong synthetic PDF SHA-256");
    }

    let parent = Parent::new()?;
    let future = rfd::AsyncFileDialog::new()
        .set_title(TITLE)
        .set_directory(target.parent().ok_or("missing synthetic directory")?)
        .set_file_name(DEFAULT)
        .add_filter("Markdown", &["md"])
        .set_parent(&parent)
        .set_can_create_directories(true)
        .save_file();
    let selected = wait_for_dialog(&parent, future)?.ok_or("native Save did not return a path")?;
    let path = selected.path();
    if path.file_name() != Some(OsStr::new(TARGET))
        || path.parent().and_then(|p| p.canonicalize().ok()).as_ref() != Some(&dir)
    {
        return Err("native Save returned a different destination");
    }

    let mut output = OpenOptions::new().write(true).create_new(true)
        .open(dir.join(TARGET)).map_err(|_| "cannot create new synthetic witness")?;
    output.write_all(WITNESS).map_err(|_| "cannot write synthetic witness")?;
    output.sync_all().map_err(|_| "cannot sync synthetic witness")?;
    println!("selected-path={}", path.display());
    println!("witness-written");
    Ok(())
}

fn main() {
    if let Err(message) = run() {
        eprintln!("synthetic-save: {message}");
        std::process::exit(1);
    }
}
