//! Research-only native text candidates from the pinned PDFium.
//! PDFium's text objects do not prove that the rendered content is visible or complete.
use super::{CloseFn, ENGINE, Failure, Handle, IntFn, OpenPageFn, Page};
use libloading::Library;
use std::{
    collections::HashMap,
    ffi::{c_int, c_uint},
    io::Write,
};

const GRID: i32 = 100_000;
// The production broker's native-v1 contract is an integer display grid.
// Keep normalized decimals only for the historical Linux research command.
const INTEGER_WIRE_GRID: bool = cfg!(windows);
const CHAR_CAP: i32 = 32_768;
const OBJECT_CAP: i32 = 2048;
const IMAGE_CAP: usize = 128;
const LINE_CAP: usize = 512;
const OUTPUT_CAP: usize = 512 * 1024;
const TEXT: i32 = 1;
const PATH: i32 = 2;
const IMAGE: i32 = 3;
const SHADING: i32 = 4;
const FORM: i32 = 5;

type Rect = [i32; 4];
type CharInt = unsafe extern "system" fn(Handle, c_int) -> c_int;
type CharBox =
    unsafe extern "system" fn(Handle, c_int, *mut f64, *mut f64, *mut f64, *mut f64) -> c_int;
type ObjBox = unsafe extern "system" fn(Handle, *mut f32, *mut f32, *mut f32, *mut f32) -> c_int;
type PageToDevice = unsafe extern "system" fn(
    Handle,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    f64,
    f64,
    *mut c_int,
    *mut c_int,
) -> c_int;
type CharColor = unsafe extern "system" fn(
    Handle,
    c_int,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
) -> c_int;

struct NativeApi {
    text_open: unsafe extern "system" fn(Handle) -> Handle,
    text_close: CloseFn,
    char_count: IntFn,
    unicode: unsafe extern "system" fn(Handle, c_int) -> c_uint,
    generated: CharInt,
    map_error: CharInt,
    text_object: OpenPageFn,
    char_box: CharBox,
    color: CharColor,
    page_to_device: PageToDevice,
    page_box: unsafe extern "system" fn(Handle, *mut [f32; 4]) -> c_int,
    obj_count: IntFn,
    obj_get: OpenPageFn,
    obj_type: IntFn,
    obj_box: ObjBox,
    marks: IntFn,
    transparency: IntFn,
    render_mode: IntFn,
    clip_get: unsafe extern "system" fn(Handle) -> Handle,
    clip_count: IntFn,
}

impl NativeApi {
    fn load(lib: &Library) -> Result<Self, Failure> {
        fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, Failure> {
            // SAFETY: signatures from fpdf_text/edit/transformpage/view.h of
            // the pinned runtime. The parent keeps the library alive.
            unsafe { lib.get::<T>(name) }
                .map(|f| *f)
                .map_err(|_| Failure::LibraryLoad)
        }
        Ok(Self {
            text_open: sym(lib, b"FPDFText_LoadPage\0")?,
            text_close: sym(lib, b"FPDFText_ClosePage\0")?,
            char_count: sym(lib, b"FPDFText_CountChars\0")?,
            unicode: sym(lib, b"FPDFText_GetUnicode\0")?,
            generated: sym(lib, b"FPDFText_IsGenerated\0")?,
            map_error: sym(lib, b"FPDFText_HasUnicodeMapError\0")?,
            text_object: sym(lib, b"FPDFText_GetTextObject\0")?,
            char_box: sym(lib, b"FPDFText_GetCharBox\0")?,
            color: sym(lib, b"FPDFText_GetFillColor\0")?,
            page_to_device: sym(lib, b"FPDF_PageToDevice\0")?,
            page_box: sym(lib, b"FPDF_GetPageBoundingBox\0")?,
            obj_count: sym(lib, b"FPDFPage_CountObjects\0")?,
            obj_get: sym(lib, b"FPDFPage_GetObject\0")?,
            obj_type: sym(lib, b"FPDFPageObj_GetType\0")?,
            obj_box: sym(lib, b"FPDFPageObj_GetBounds\0")?,
            marks: sym(lib, b"FPDFPageObj_CountMarks\0")?,
            transparency: sym(lib, b"FPDFPageObj_HasTransparency\0")?,
            render_mode: sym(lib, b"FPDFTextObj_GetTextRenderMode\0")?,
            clip_get: sym(lib, b"FPDFPageObj_GetClipPath\0")?,
            clip_count: sym(lib, b"FPDFClipPath_CountPaths\0")?,
        })
    }

    fn display_rect(&self, page: Handle, [x0, y0, x1, y1]: [f64; 4]) -> Option<Rect> {
        if [x0, y0, x1, y1]
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 32768.0)
            || x1 < x0
            || y1 < y0
        {
            return None;
        }
        let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for (x, y) in [(x0, y0), (x0, y1), (x1, y0), (x1, y1)] {
            let (mut dx, mut dy) = (0, 0);
            // SAFETY: live page and valid out parameters; rotate=0 preserves
            // the PDF's declared orientation, same as the pixel renderer.
            if unsafe { (self.page_to_device)(page, 0, 0, GRID, GRID, 0, x, y, &mut dx, &mut dy) }
                == 0
            {
                return None;
            }
            bounds = [
                bounds[0].min(dx),
                bounds[1].min(dy),
                bounds[2].max(dx),
                bounds[3].max(dy),
            ];
        }
        Some(bounds)
    }

    fn obj_rect(&self, page: Handle, obj: Handle) -> Option<Rect> {
        let (mut l, mut b, mut r, mut t) = (0.0, 0.0, 0.0, 0.0);
        // SAFETY: live enumerated object and writable coordinate pointers.
        if unsafe { (self.obj_box)(obj, &mut l, &mut b, &mut r, &mut t) } == 0 {
            return None;
        }
        self.display_rect(page, [l.into(), b.into(), r.into(), t.into()])
    }

    fn glyph_rect(&self, page: Handle, text: Handle, i: c_int) -> Option<Rect> {
        let (mut l, mut b, mut r, mut t) = (0.0, 0.0, 0.0, 0.0);
        // SAFETY: live text page, enumerated index and writable coordinates.
        if unsafe { (self.char_box)(text, i, &mut l, &mut r, &mut b, &mut t) } == 0 {
            return None;
        }
        self.display_rect(page, [l, b, r, t])
    }

    fn clear_clip(&self, obj: Handle) -> bool {
        // SAFETY: valid enumerated object with a borrowed clip-path handle.
        let clip = unsafe { (self.clip_get)(obj) };
        // The pinned implementation returns the live object's clip pointer.
        // On this pointer count=-1 means !HasRef (no clip). Count=0 can
        // still describe a text-only clipping path. Revisit on any pin update.
        !clip.is_null() && unsafe { (self.clip_count)(clip) } == -1
    }
}

fn inside([l, t, r, b]: Rect) -> bool {
    l >= 0 && t >= 0 && r <= GRID && b <= GRID && l < r && t < b
}

fn union(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn near(a: Rect, b: Rect) -> bool {
    // A conservative small guard band for rounding and antialiasing.
    const PAD: i32 = 4;
    i64::from(a[0]) - i64::from(PAD) < i64::from(b[2])
        && i64::from(a[1]) - i64::from(PAD) < i64::from(b[3])
        && i64::from(b[0]) - i64::from(PAD) < i64::from(a[2])
        && i64::from(b[1]) - i64::from(PAD) < i64::from(a[3])
}

struct Text<'a> {
    api: &'a NativeApi,
    handle: Handle,
}
impl Drop for Text<'_> {
    fn drop(&mut self) {
        // SAFETY: one owned text page, closed before the PDFium page.
        unsafe { (self.api.text_close)(self.handle) };
    }
}

struct Object {
    handle: Handle,
    kind: i32,
    bounds: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Paint {
    Candidate,
    Invisible,
    Uncertain,
}

fn object_paint(api: &NativeApi, objects: &[Object], j: usize) -> Paint {
    let obj = &objects[j];
    if obj.kind != TEXT || obj.handle.is_null() {
        return Paint::Uncertain;
    }
    // SAFETY: live borrowed text object.
    let mode = unsafe { (api.render_mode)(obj.handle) };
    if mode == 3 || mode == 7 {
        return Paint::Invisible;
    }
    let Some(bounds) = obj.bounds.filter(|r| inside(*r)) else {
        return Paint::Uncertain;
    };
    // Only plain fill. Stroke, optional content/marks, clipping, inherited
    // drawing state we cannot independently verify, and potential overlays
    // never become trusted text. Conservative whole-object occlusion check.
    if mode != 0
        || !api.clear_clip(obj.handle)
        || unsafe { (api.marks)(obj.handle) } != 0
        || objects[j + 1..]
            .iter()
            .any(|behind| behind.bounds.is_none_or(|b| near(bounds, b)))
    {
        return Paint::Uncertain;
    }
    Paint::Candidate
}

fn glyph_paint(api: &NativeApi, text: Handle, obj: Handle, i: c_int) -> Paint {
    let (mut r, mut g, mut b, mut a) = (0, 0, 0, 0);
    // SAFETY: live text page, valid index and writable color components.
    if unsafe { (api.color)(text, i, &mut r, &mut g, &mut b, &mut a) } == 0 {
        return Paint::Uncertain;
    }
    if a == 0 {
        return Paint::Invisible;
    }
    // White/near-white on a potentially white background cannot be confirmed.
    if a != 255
        || r.min(g).min(b) >= 250
        || r.max(g).max(b) > 255
        || unsafe { (api.transparency)(obj) } != 0
    {
        return Paint::Uncertain;
    }
    Paint::Candidate
}

struct Line {
    object: Handle,
    text: String,
    rect: Rect,
}

fn finish(lines: &mut Vec<Line>, active: &mut Option<Line>) -> Result<(), Failure> {
    if let Some(line) = active.take() {
        if lines.len() == LINE_CAP {
            return Err(Failure::NativeLimit);
        }
        lines.push(line);
    }
    Ok(())
}

/// Native text may leave the worker only via a supervisor-captured pipe.
/// Redirecting to a regular file or terminal is not supported.
#[cfg(target_os = "linux")]
pub(super) fn stdout_is_pipe() -> bool {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: fstat fills stat on success; no filesystem path is traversed.
    unsafe {
        libc::fstat(libc::STDOUT_FILENO, stat.as_mut_ptr()) == 0
            && stat.assume_init().st_mode & libc::S_IFMT == libc::S_IFIFO
    }
}

#[cfg(windows)]
pub(super) fn stdout_is_pipe() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(kind: u32) -> Handle;
        fn GetFileType(handle: Handle) -> u32;
    }
    const STD_OUTPUT_HANDLE: u32 = (-11_i32) as u32;
    const FILE_TYPE_PIPE: u32 = 3;
    // SAFETY: this queries the current process's standard handle without
    // opening a resource or changing the inherited handle allowlist.
    unsafe { GetFileType(GetStdHandle(STD_OUTPUT_HANDLE)) == FILE_TYPE_PIPE }
}

pub(super) fn extract(page: &Page<'_>, index: c_int, mut out: impl Write) -> Result<(), Failure> {
    let api = NativeApi::load(&page.doc.api._lib)?;
    let (w, h) = page.size()?;
    let mut page_box = [0.0_f32; 4];
    // SAFETY: FS_RECTF is four consecutive floats and the page is live.
    // The device conversion quantizes to c_int; cap both page offsets and
    // input coordinates, and reject sub-4-point extents before transforming.
    if w < 4.0
        || h < 4.0
        || unsafe { (api.page_box)(page.handle, &mut page_box) } == 0
        || page_box.iter().any(|v| !v.is_finite() || v.abs() > 32768.0)
    {
        return Err(Failure::Geometry);
    }
    // SAFETY: live borrowed page; validate count before allocating inventory.
    let count = unsafe { (api.obj_count)(page.handle) };
    if !(0..=OBJECT_CAP).contains(&count) {
        return Err(Failure::NativeLimit);
    }
    let mut objects = Vec::with_capacity(count as usize);
    let mut object_indices = HashMap::with_capacity(count as usize);
    let mut image_bounds = Vec::new();
    let mut object_inventory_incomplete = false;
    for i in 0..count {
        // SAFETY: index in validated object count for the live page.
        let handle = unsafe { (api.obj_get)(page.handle, i) };
        let (kind, bounds) = if handle.is_null() {
            (0, None)
        } else {
            (
                unsafe { (api.obj_type)(handle) },
                api.obj_rect(page.handle, handle),
            )
        };
        let bounded = bounds.filter(|r| inside(*r));
        if !matches!(kind, TEXT | PATH | IMAGE)
            || matches!(kind, FORM | SHADING)
            || bounds.is_none()
        {
            object_inventory_incomplete = true;
        }
        if kind == IMAGE {
            if let Some(rect) = bounded.filter(|_| {
                image_bounds.len() < IMAGE_CAP
                    && api.clear_clip(handle)
                    && unsafe { (api.marks)(handle) } == 0
            }) {
                image_bounds.push(rect);
            } else {
                object_inventory_incomplete = true;
            }
        }
        if !handle.is_null() {
            object_indices.insert(handle, objects.len());
        }
        objects.push(Object {
            handle,
            kind,
            bounds,
        });
    }
    let paints: Vec<_> = (0..objects.len())
        .map(|j| object_paint(&api, &objects, j))
        .collect();
    // SAFETY: create one text-page view from the live loaded PDFium page.
    let text_handle = unsafe { (api.text_open)(page.handle) };
    if text_handle.is_null() {
        return Err(Failure::PageLoad);
    }
    let text = Text {
        api: &api,
        handle: text_handle,
    };
    let chars = unsafe { (api.char_count)(text.handle) };
    if !(0..=CHAR_CAP).contains(&chars) {
        return Err(Failure::NativeLimit);
    }
    let (mut invisible, mut uncertain) = (0, 0);
    let mut lines = Vec::new();
    let mut active: Option<Line> = None;
    let mut pending_space = false;
    for i in 0..chars {
        // SAFETY: all character calls use a checked index and live text page.
        let scalar = char::from_u32(unsafe { (api.unicode)(text.handle, i) });
        let generated = unsafe { (api.generated)(text.handle, i) };
        if generated == 1 {
            match scalar {
                Some(' ' | '\t') if active.is_some() => pending_space = true,
                _ => {
                    finish(&mut lines, &mut active)?;
                    pending_space = false;
                }
            }
            continue;
        }
        let obj = unsafe { (api.text_object)(text.handle, i) };
        let paint = match object_indices.get(&obj).map(|&j| paints[j]) {
            Some(Paint::Candidate) => glyph_paint(&api, text.handle, obj, i),
            Some(other) => other,
            None => Paint::Uncertain,
        };
        if paint != Paint::Candidate {
            if paint == Paint::Invisible {
                invisible += 1;
            } else {
                uncertain += 1;
            }
            finish(&mut lines, &mut active)?;
            pending_space = false;
            continue;
        }
        let Some(ch) = scalar.filter(|ch| {
            !ch.is_control()
                && !matches!(*ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{fffd}' | '\u{feff}')
        }).filter(|_| generated == 0 && unsafe { (api.map_error)(text.handle,i) } == 0) else {
            uncertain += 1;
            finish(&mut lines, &mut active)?;
            pending_space = false;
            continue;
        };
        if active.as_ref().is_some_and(|line| line.object != obj) {
            finish(&mut lines, &mut active)?;
            pending_space = false;
        }
        if ch.is_whitespace() {
            pending_space |= active.is_some();
            continue;
        }
        let Some(rect) = api
            .glyph_rect(page.handle, text.handle, i)
            .filter(|r| inside(*r))
        else {
            uncertain += 1;
            finish(&mut lines, &mut active)?;
            pending_space = false;
            continue;
        };
        let line = active.get_or_insert_with(|| Line {
            object: obj,
            text: String::new(),
            rect,
        });
        if pending_space {
            line.text.push(' ');
            pending_space = false;
        }
        line.text.push(ch);
        line.rect = union(line.rect, rect);
    }
    finish(&mut lines, &mut active)?;

    let mut frame = Vec::new();
    write!(
        &mut frame,
        "{{\"schema\":1,\"engine\":\"{ENGINE}\",\"status\":\"native_unverified\",\"index\":{index},\"width_pt\":{w:.3},\"height_pt\":{h:.3},\"coverage\":\"unverified\",\"object_inventory_incomplete\":{object_inventory_incomplete},\"skipped\":{{\"invisible\":{invisible},\"uncertain\":{uncertain}}},\"image_bounds\":["
    ).map_err(|_| Failure::Io)?;
    for (i, rect) in image_bounds.into_iter().enumerate() {
        if i != 0 {
            frame.push(b',');
        }
        json_rect(&mut frame, rect, INTEGER_WIRE_GRID).map_err(|_| Failure::Io)?;
    }
    frame.extend_from_slice(b"],\"lines\":[");
    for (i, line) in lines.into_iter().enumerate() {
        if i != 0 {
            frame.push(b',');
        }
        frame.extend_from_slice(b"{\"visibility\":\"candidate\",\"bounds\":");
        json_rect(&mut frame, line.rect, INTEGER_WIRE_GRID).map_err(|_| Failure::Io)?;
        frame.extend_from_slice(b",\"text\":\"");
        for ch in line.text.chars() {
            match ch {
                '"' => frame.extend_from_slice(b"\\\""),
                '\\' => frame.extend_from_slice(b"\\\\"),
                _ => frame.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }
        frame.extend_from_slice(b"\"}");
    }
    frame.extend_from_slice(b"]}\n");
    if frame.len() > OUTPUT_CAP {
        return Err(Failure::NativeLimit);
    }
    out.write_all(&frame)
        .and_then(|_| out.flush())
        .map_err(|_| Failure::Io)
}

fn json_rect(out: &mut Vec<u8>, [l, t, r, b]: Rect, integer_grid: bool) -> std::io::Result<()> {
    if integer_grid {
        return write!(out, "[{l},{t},{r},{b}]");
    }
    let normalized = |v| f64::from(v) / f64::from(GRID);
    let (l, t, r, b) = (normalized(l), normalized(t), normalized(r), normalized(b));
    write!(out, "[{l:.5},{t:.5},{r:.5},{b:.5}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_wire_and_integer_grid_have_identical_coordinates() {
        for tick in 0..=GRID {
            let from_integer = f64::from(tick) / f64::from(GRID);
            let legacy_wire = format!("{from_integer:.5}");
            assert_eq!(legacy_wire.parse::<f64>().unwrap(), from_integer);
        }
    }

    #[test]
    fn bounds_match_each_platform_wire_contract() {
        let mut frame = Vec::new();
        let bounds = [1, 200, 30_000, GRID];
        json_rect(&mut frame, bounds, true).unwrap();
        assert_eq!(frame, b"[1,200,30000,100000]");
        frame.clear();
        json_rect(&mut frame, bounds, false).unwrap();
        assert_eq!(frame, b"[0.00001,0.00200,0.30000,1.00000]");
    }
}
