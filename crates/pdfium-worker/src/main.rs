//! Research-only PDFium renderer. Windows accepts only pinned analytical fixtures.
//! A qualified parent OS sandbox is mandatory for any other input.
use std::{
    env,
    ffi::{c_char, c_int, c_ulong, c_void},
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    ptr,
};

use libloading::Library;
use sha2::{Digest, Sha256};

#[cfg(any(
    test,
    all(
        windows,
        target_arch = "x86_64",
        target_env = "msvc",
        feature = "windows-confined"
    )
))]
mod geometry;
#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(
        windows,
        target_arch = "x86_64",
        target_env = "msvc",
        feature = "windows-confined"
    )
))]
mod native;
mod seal;
#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
mod windows;

const WINDOWS_SMOKE_ONLY: bool = cfg!(all(
    target_os = "windows",
    target_arch = "x86_64",
    target_env = "msvc"
));

const ENGINE: &str = "pdfium-159.0.8149.0";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const LIB_SHA256: &str = "c76dc0f7839644bfa7c3e3107a6068df714e339c861bb7d4519907b821d427f9";
const MAX_LIBRARY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PAGES: c_int = 32;
const MAX_SIDE_PT: f32 = 4096.0;
const MAX_SIDE_PX: usize = 3000;
const MAX_AREA_PX: usize = 6_000_000;
const MIN_DPI: u16 = 36;
const MAX_DPI: u16 = 200;
const DEFAULT_DPI: u16 = 200;
const PDFIUM_BITMAP_GRAY: c_int = 1;
const PDFIUM_RENDER_DONE: c_int = 2;
const PDFIUM_MACHINE_TIME_POLICY: c_ulong = 0;
const PDFIUM_PASSWORD_ERROR: c_ulong = 4;
const PDFIUM_SECURITY_ERROR: c_ulong = 5;

type Handle = *mut c_void;
type VoidFn = unsafe extern "system" fn();
type CloseFn = unsafe extern "system" fn(Handle);
type IntFn = unsafe extern "system" fn(Handle) -> c_int;
type SizeFn = unsafe extern "system" fn(Handle) -> f32;
type LoadFn = unsafe extern "system" fn(*const c_void, usize, *const c_char) -> Handle;
type OpenPageFn = unsafe extern "system" fn(Handle, c_int) -> Handle;
type BitmapFn = unsafe extern "system" fn(c_int, c_int, c_int, *mut c_void, c_int) -> Handle;
type RenderFn = unsafe extern "system" fn(
    Handle,
    Handle,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    *mut Pause,
) -> c_int;

// IFSDK_PAUSE (fpdf_progressive.h). No capabilities or document input are
// passed to the callback. A watchdog outside PDFium provides the time limit.
#[repr(C)]
struct Pause {
    version: c_int,
    need_to_pause_now: unsafe extern "C" fn(*mut Pause) -> c_int,
    user: *mut c_void,
}

unsafe extern "C" fn never_pause(_: *mut Pause) -> c_int {
    0
}

struct Api {
    destroy: VoidFn,
    load: LoadFn,
    error: unsafe extern "system" fn() -> c_ulong,
    security_revision: IntFn,
    close_doc: CloseFn,
    page_count: IntFn,
    load_page: OpenPageFn,
    close_page: CloseFn,
    width: SizeFn,
    height: SizeFn,
    create_bitmap: BitmapFn,
    destroy_bitmap: CloseFn,
    render: RenderFn,
    close_render: CloseFn,
    _lib: Library,
}

fn sha256_matches_library(file: &mut File, expected: &str) -> bool {
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= MAX_LIBRARY_BYTES)
    {
        return false;
    }
    let mut sha = Sha256::new();
    let mut input = file.take(MAX_LIBRARY_BYTES + 1);
    let mut bytes = [0; 32 * 1024];
    loop {
        let Ok(count) = input.read(&mut bytes) else {
            return false;
        };
        if count == 0 {
            break;
        }
        sha.update(&bytes[..count]);
    }
    input.limit() != 0 && format!("{:x}", sha.finalize()) == expected
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn open_library(path: &Path) -> Result<Library, Failure> {
    if !path.is_absolute() {
        return Err(Failure::LibraryPin);
    }
    let mut file = File::open(path).map_err(|_| Failure::LibraryPin)?;
    if !sha256_matches_library(&mut file, LIB_SHA256) {
        return Err(Failure::LibraryPin);
    }
    // SAFETY: parent must bind a trusted read-only, non-swappable library
    // directory and scrub dynamic-loader variables; the pin is checked before dlopen.
    unsafe { Library::new(path) }.map_err(|_| Failure::LibraryLoad)
}

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
fn open_library(path: &Path) -> Result<Library, Failure> {
    windows::open_library(path)
}

#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
)))]
fn open_library(_path: &Path) -> Result<Library, Failure> {
    Err(Failure::Platform)
}

impl Api {
    fn open(path: &Path) -> Result<Self, Failure> {
        let lib = open_library(path)?;
        fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, Failure> {
            // SAFETY: only called for the signed-off ABI symbols below, and
            // pointers are used exclusively while Api keeps Library alive.
            unsafe { lib.get::<T>(name) }
                .map(|symbol| *symbol)
                .map_err(|_| Failure::LibraryLoad)
        }
        let init: VoidFn = sym(&lib, b"FPDF_InitLibrary\0")?;
        let policy: unsafe extern "system" fn(c_ulong, c_int) =
            sym(&lib, b"FPDF_SetSandBoxPolicy\0")?;
        let api = Self {
            destroy: sym(&lib, b"FPDF_DestroyLibrary\0")?,
            load: sym(&lib, b"FPDF_LoadMemDocument64\0")?,
            error: sym(&lib, b"FPDF_GetLastError\0")?,
            security_revision: sym(&lib, b"FPDF_GetSecurityHandlerRevision\0")?,
            close_doc: sym(&lib, b"FPDF_CloseDocument\0")?,
            page_count: sym(&lib, b"FPDF_GetPageCount\0")?,
            load_page: sym(&lib, b"FPDF_LoadPage\0")?,
            close_page: sym(&lib, b"FPDF_ClosePage\0")?,
            width: sym(&lib, b"FPDF_GetPageWidthF\0")?,
            height: sym(&lib, b"FPDF_GetPageHeightF\0")?,
            create_bitmap: sym(&lib, b"FPDFBitmap_CreateEx\0")?,
            destroy_bitmap: sym(&lib, b"FPDFBitmap_Destroy\0")?,
            render: sym(&lib, b"FPDF_RenderPageBitmap_Start\0")?,
            close_render: sym(&lib, b"FPDF_RenderPage_Close\0")?,
            _lib: lib,
        };
        // SAFETY: one initialization per single-threaded worker process.
        // This switches off PDFium's machine-time access policy, not an OS sandbox.
        unsafe {
            init();
            policy(PDFIUM_MACHINE_TIME_POLICY, 0);
        }
        Ok(api)
    }

    fn document<'a>(&'a self, bytes: &'a [u8]) -> Result<Document<'a>, Failure> {
        // SAFETY: lifetime is tied to both engine and input buffer; no password
        // prompt, file access callback, or native path is supplied to PDFium.
        let handle = unsafe { (self.load)(bytes.as_ptr().cast(), bytes.len(), ptr::null()) };
        if handle.is_null() {
            return Err(match unsafe { (self.error)() } {
                PDFIUM_PASSWORD_ERROR | PDFIUM_SECURITY_ERROR => Failure::Protected,
                _ => Failure::Parse,
            });
        }
        let doc = Document {
            api: self,
            handle,
            _bytes: bytes,
        };
        // Even PDFs protected with an empty password are outside the probe.
        if unsafe { (self.security_revision)(handle) } != -1 {
            return Err(Failure::Protected);
        }
        Ok(doc)
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: document/page borrows are gone; this instance initialized once.
        unsafe { (self.destroy)() }
    }
}

struct Document<'api> {
    api: &'api Api,
    handle: Handle,
    _bytes: &'api [u8],
}

impl Document<'_> {
    fn count(&self) -> Result<c_int, Failure> {
        match unsafe { (self.api.page_count)(self.handle) } {
            count @ 1..=MAX_PAGES => Ok(count),
            count if count > MAX_PAGES => Err(Failure::PageCount),
            _ => Err(Failure::Parse),
        }
    }

    fn page(&self, index: c_int) -> Result<Page<'_>, Failure> {
        // SAFETY: loaded document; caller validated the page index and count.
        let handle = unsafe { (self.api.load_page)(self.handle, index) };
        if handle.is_null() {
            return Err(Failure::PageLoad);
        }
        Ok(Page { doc: self, handle })
    }
}

impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: document once owned; input and engine remain live.
        unsafe { (self.api.close_doc)(self.handle) }
    }
}

struct Page<'a> {
    doc: &'a Document<'a>,
    handle: Handle,
}

impl Page<'_> {
    fn size(&self) -> Result<(f32, f32), Failure> {
        // SAFETY: live page handle belongs to the borrowed loaded document.
        let width = unsafe { (self.doc.api.width)(self.handle) };
        let height = unsafe { (self.doc.api.height)(self.handle) };
        let valid = |v: f32| v.is_finite() && v > 0.0 && v <= MAX_SIDE_PT;
        if !valid(width) || !valid(height) {
            return Err(Failure::Geometry);
        }
        Ok((width, height))
    }

    fn render(&self, dpi: u16, output: &mut impl Write) -> Result<(), Failure> {
        let (width, height) = self.size()?;
        let (w, h) = dimensions(width, height, dpi)?;
        let stride = (w + 3) & !3;
        let mut pixels = vec![255_u8; stride * h];
        let api = self.doc.api;
        let mut pause = Pause {
            version: 1,
            need_to_pause_now: never_pause,
            user: ptr::null_mut(),
        };
        // SAFETY: writable stride-aligned grayscale buffer stays live for the
        // entire bitmap lifetime; w/h/stride checked well below int max.
        let bitmap = unsafe {
            (api.create_bitmap)(
                w as c_int,
                h as c_int,
                PDFIUM_BITMAP_GRAY,
                pixels.as_mut_ptr().cast(),
                stride as c_int,
            )
        };
        if bitmap.is_null() {
            return Err(Failure::Render);
        }
        // SAFETY: live temporary handles and compatible C callback; no
        // annotation flag, PDF-defined action, or form-fill environment.
        let status = unsafe {
            let result = (api.render)(
                bitmap,
                self.handle,
                0,
                0,
                w as c_int,
                h as c_int,
                0,
                0,
                &mut pause,
            );
            (api.close_render)(self.handle);
            (api.destroy_bitmap)(bitmap);
            result
        };
        if status != PDFIUM_RENDER_DONE {
            return Err(Failure::Render);
        }
        write!(output, "P5\n{w} {h}\n255\n").map_err(|_| Failure::Io)?;
        for row in pixels.chunks_exact(stride) {
            output.write_all(&row[..w]).map_err(|_| Failure::Io)?;
        }
        output.flush().map_err(|_| Failure::Io)
    }
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        // SAFETY: page once owned; document remains alive.
        unsafe { (self.doc.api.close_page)(self.handle) }
    }
}

fn dimensions(width: f32, height: f32, dpi: u16) -> Result<(usize, usize), Failure> {
    if !(MIN_DPI..=MAX_DPI).contains(&dpi)
        || [width, height]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.0 || *v > MAX_SIDE_PT)
    {
        return Err(Failure::Geometry);
    }
    let px = |pt: f32| (f64::from(pt) * f64::from(dpi) / 72.0).ceil() as usize;
    let (w, h) = (px(width), px(height));
    if w == 0
        || h == 0
        || w > MAX_SIDE_PX
        || h > MAX_SIDE_PX
        || w.checked_mul(h).is_none_or(|area| area > MAX_AREA_PX)
    {
        return Err(Failure::Geometry);
    }
    Ok((w, h))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Usage,
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    Platform,
    LibraryPin,
    LibraryLoad,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Seal,
    InputLimit,
    #[cfg(not(all(
        windows,
        target_arch = "x86_64",
        target_env = "msvc",
        feature = "windows-confined"
    )))]
    SyntheticOnly,
    #[cfg(all(
        windows,
        target_arch = "x86_64",
        target_env = "msvc",
        feature = "windows-confined"
    ))]
    Confinement,
    #[cfg(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        )
    ))]
    NativeLimit,
    Parse,
    Protected,
    PageCount,
    PageLoad,
    Geometry,
    Render,
    Io,
}

impl Failure {
    fn code(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
            Self::Platform => "unsupported_platform",
            Self::LibraryPin => "library_pin",
            Self::LibraryLoad => "library_load",
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            Self::Seal => "exec_seal_failed",
            Self::InputLimit => "input_limit",
            #[cfg(all(
                windows,
                target_arch = "x86_64",
                target_env = "msvc",
                feature = "windows-confined"
            ))]
            Self::Confinement => "windows_confinement_required",
            #[cfg(not(all(
                windows,
                target_arch = "x86_64",
                target_env = "msvc",
                feature = "windows-confined"
            )))]
            Self::SyntheticOnly => "windows_synthetic_only",
            #[cfg(any(
                all(target_os = "linux", target_arch = "x86_64"),
                all(
                    windows,
                    target_arch = "x86_64",
                    target_env = "msvc",
                    feature = "windows-confined"
                )
            ))]
            Self::NativeLimit => "native_work_limit",
            Self::Parse => "parse_refused",
            Self::Protected => "protected_pdf",
            Self::PageCount => "page_count_limit",
            Self::PageLoad => "page_load",
            Self::Geometry => "page_geometry_limit",
            Self::Render => "render_failed",
            Self::Io => "io_failed",
        }
    }
}

enum Mode {
    Inspect,
    Render(c_int, u16),
    #[cfg(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        )
    ))]
    Native(c_int),
    #[cfg(all(
        windows,
        target_arch = "x86_64",
        target_env = "msvc",
        feature = "windows-confined"
    ))]
    Geometry(c_int),
}

fn parse_args() -> Result<(PathBuf, Mode), Failure> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let page_index = |page: &std::ffi::OsStr| {
        page.to_str()
            .and_then(|v| v.parse::<c_int>().ok())
            .filter(|&i| (0..MAX_PAGES).contains(&i))
            .ok_or(Failure::Usage)
    };
    match args.as_slice() {
        [flag, lib, mode] if flag == "--library" && mode == "inspect" => {
            Ok((lib.into(), Mode::Inspect))
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        [flag, lib, mode, page] if flag == "--library" && mode == "native" => {
            if !native::stdout_is_pipe() {
                return Err(Failure::Usage);
            }
            Ok((lib.into(), Mode::Native(page_index(page)?)))
        }
        #[cfg(all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        ))]
        [flag, lib, mode, page] if flag == "--library" && mode == "native-v1" => {
            if !native::stdout_is_pipe() {
                return Err(Failure::Usage);
            }
            Ok((lib.into(), Mode::Native(page_index(page)?)))
        }
        #[cfg(all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        ))]
        [flag, lib, mode, page] if flag == "--library" && mode == "geometry-v1" => {
            if !native::stdout_is_pipe() {
                return Err(Failure::Usage);
            }
            Ok((lib.into(), Mode::Geometry(page_index(page)?)))
        }
        [flag, lib, mode, page, dpi] if flag == "--library" && mode == "render" => {
            let index = page_index(page)?;
            let dpi = dpi
                .to_str()
                .and_then(|v| v.parse::<u16>().ok())
                .filter(|dpi| (MIN_DPI..=MAX_DPI).contains(dpi))
                .ok_or(Failure::Usage)?;
            Ok((lib.into(), Mode::Render(index, dpi)))
        }
        _ => Err(Failure::Usage),
    }
}

fn inspect(doc: &Document<'_>, count: c_int, mut out: impl Write) -> io::Result<()> {
    write!(
        out,
        "{{\"schema\":1,\"engine\":\"{ENGINE}\",\"status\":\"opened\",\"page_count\":{count},\"pages\":["
    )?;
    for index in 0..count {
        if index != 0 {
            write!(out, ",")?;
        }
        match doc.page(index).and_then(|page| page.size()) {
            // Preserve f32 round-trip precision. Three decimal places
            // could cross a raster pixel boundary after outward rounding.
            Ok((w, h)) => write!(
                out,
                "{{\"index\":{index},\"status\":\"geometry_read\",\"width_pt\":{w},\"height_pt\":{h},\"render_budget_200dpi\":{}}}",
                dimensions(w, h, DEFAULT_DPI).is_ok()
            )?,
            Err(err) => write!(out, "{{\"index\":{index},\"status\":\"{}\"}}", err.code())?,
        }
    }
    writeln!(out, "]}}")?;
    out.flush()
}

fn read_input() -> Result<Vec<u8>, Failure> {
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut input)
        .map_err(|_| Failure::Io)?;
    if input.len() as u64 > MAX_INPUT_BYTES {
        return Err(Failure::InputLimit);
    }
    Ok(input)
}

// Generated by smoke.py. Only exact public fixtures are permitted in the
// unqualified Windows research build, not a document marked "synthetic".
#[cfg(any(
    test,
    not(all(
        windows,
        target_arch = "x86_64",
        target_env = "msvc",
        feature = "windows-confined"
    ))
))]
fn is_smoke_fixture(input: &[u8]) -> bool {
    const FIXTURES: &[(usize, &str)] = &[
        (
            468,
            "26d9e068818c1df657db6e45bfe974e1665aafbd2104d4762a1abcbf6e3c37e3",
        ),
        (
            470,
            "ff29f01434f406e7011e5534dded92415f8d671bf47b64b7d9045997a35ba868",
        ),
        (
            4942,
            "73c5244b86c5df96586db9febb42b69a836b9b6cffa5030b839e56f42a28402b",
        ),
        (
            470,
            "188ae0c73cf35a97fb541d8042fa213cd39d93861928b6e9f525b56ef8b1a1f7",
        ),
        (
            7,
            "5e53fecb59fb2924404f6b46970dfd90d6e6d16a791d60047979c7de9083df94",
        ),
    ];
    if !FIXTURES.iter().any(|&(len, _)| input.len() == len) {
        return false;
    }
    let hash = format!("{:x}", Sha256::digest(input));
    FIXTURES
        .iter()
        .any(|&(len, known)| input.len() == len && hash == known)
}

fn run() -> Result<(), Failure> {
    if WINDOWS_SMOKE_ONLY && env::args_os().skip(1).eq(["--startup-canary"]) {
        // Test the production worker image's static imports without loading
        // PDFium, reading a page, or offering another channel for user data.
        return writeln!(io::stdout().lock(), "lpac_worker_started").map_err(|_| Failure::Io);
    }
    if env::args_os().skip(1).eq(["--self-test"]) {
        seal::install()?;
        seal::test_denials()?;
        return writeln!(
            io::stdout().lock(),
            "{{\"schema\":1,\"status\":\"sealed\",\"execve\":\"EPERM\",\"execveat\":\"EPERM\"}}"
        )
        .map_err(|_| Failure::Io);
    }
    let (lib, mode) = parse_args()?;
    let (api, input) = if WINDOWS_SMOKE_ONLY {
        let input = read_input()?;
        // Fixture mode remains available for the non-production build.
        // Production must never reach PDFium without a local token/Job
        // witness, even if its executable is run outside the desktop broker.
        #[cfg(all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        ))]
        windows::require_confined_token(matches!(&mode, Mode::Geometry(_) | Mode::Native(_)))?;
        #[cfg(not(all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        )))]
        if !is_smoke_fixture(&input) {
            return Err(Failure::SyntheticOnly);
        }
        (Api::open(&lib)?, input)
    } else {
        let api = Api::open(&lib)?;
        seal::install()?;
        (api, read_input()?)
    };
    let doc = api.document(&input)?;
    let n = doc.count()?;
    let mut out = io::stdout().lock();
    match mode {
        Mode::Inspect => inspect(&doc, n, &mut out).map_err(|_| Failure::Io),
        Mode::Render(index, dpi) if index < n => doc.page(index)?.render(dpi, &mut out),
        Mode::Render(..) => Err(Failure::PageLoad),
        #[cfg(any(
            all(target_os = "linux", target_arch = "x86_64"),
            all(
                windows,
                target_arch = "x86_64",
                target_env = "msvc",
                feature = "windows-confined"
            )
        ))]
        Mode::Native(index) if index < n => native::extract(&doc.page(index)?, index, &mut out),
        #[cfg(any(
            all(target_os = "linux", target_arch = "x86_64"),
            all(
                windows,
                target_arch = "x86_64",
                target_env = "msvc",
                feature = "windows-confined"
            )
        ))]
        Mode::Native(_) => Err(Failure::PageLoad),
        #[cfg(all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        ))]
        Mode::Geometry(index) if index < n => geometry::extract(&doc.page(index)?, index, &mut out),
        #[cfg(all(
            windows,
            target_arch = "x86_64",
            target_env = "msvc",
            feature = "windows-confined"
        ))]
        Mode::Geometry(_) => Err(Failure::PageLoad),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            // Fixed schema/codes only, no source path, PDF content, or library errors.
            let _ = writeln!(
                io::stderr().lock(),
                "{{\"schema\":1,\"engine\":\"{ENGINE}\",\"status\":\"{}\"}}",
                err.code()
            );
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_gate_rejects_even_similar_documents() {
        assert!(is_smoke_fixture(b"not PDF"));
        assert!(!is_smoke_fixture(b"not pdf"));
        assert!(!is_smoke_fixture(b"%PDF-1.4"));
    }

    #[test]
    fn raster_limits_include_dpi_and_area() {
        assert_eq!(dimensions(595.0, 842.0, 200), Ok((1653, 2339)));
        assert_eq!(dimensions(840.0, 1080.0, 200), Err(Failure::Geometry));
        assert_eq!(dimensions(1200.0, 300.0, 200), Err(Failure::Geometry));
        assert_eq!(dimensions(f32::NAN, 1.0, 72), Err(Failure::Geometry));
        assert_eq!(dimensions(10.0, 10.0, 201), Err(Failure::Geometry));
    }
}
