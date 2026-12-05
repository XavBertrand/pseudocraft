//! Version 1 inventory of conservative, visible PDFium vector strokes.
//! Only enabled for the Windows worker that attests its confinement.
#![cfg_attr(
    all(test, not(all(windows, feature = "windows-confined"))),
    allow(dead_code)
)]
use super::{Failure, Handle, IntFn, OpenPageFn, Page};
use libloading::Library;
use std::{
    ffi::{c_int, c_uint},
    io::Write,
};

const GRID: c_int = 100_000;
const OBJECT_LIMIT: c_int = 2_048;
const STROKE_LIMIT: usize = 128;
const TEXT: c_int = 1;
const PATH: c_int = 2;
const LINE: c_int = 0;
const MOVE: c_int = 2;
const DARK: c_uint = 64;
type Point = [f64; 2];
type Device = [c_int; 2];
type Bounds = [f64; 4];
type Stroke = [Device; 2];
type ObjBounds = unsafe extern "system" fn(Handle, *mut f32, *mut f32, *mut f32, *mut f32) -> c_int;
type Color =
    unsafe extern "system" fn(Handle, *mut c_uint, *mut c_uint, *mut c_uint, *mut c_uint) -> c_int;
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

#[derive(Default)]
#[repr(C)]
struct Matrix {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Matrix {
    fn transform(&self, x: f32, y: f32) -> Option<Point> {
        let [a, b, c, d, e, f, x, y] =
            [self.a, self.b, self.c, self.d, self.e, self.f, x, y].map(f64::from);
        if [a, b, c, d, e, f, x, y].into_iter().any(|v| !bounded(v))
            || !((b == 0. && c == 0. && a != 0. && d != 0.)
                || (a == 0. && d == 0. && b != 0. && c != 0.))
        {
            return None;
        }
        let p = [a * x + c * y + e, b * x + d * y + f];
        p.into_iter().all(bounded).then_some(p)
    }

    fn upright_text(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .into_iter()
            .all(|v| bounded(f64::from(v)))
            && self.a > 0.
            && self.d > 0.
            && self.b == 0.
            && self.c == 0.
    }

    fn max_scale(&self) -> f64 {
        f64::from(
            self.a
                .abs()
                .max(self.b.abs())
                .max(self.c.abs())
                .max(self.d.abs()),
        )
    }
}

fn bounded(value: f64) -> bool {
    value.is_finite() && value.abs() <= 32768.
}

fn normalized_bounds(bounds: Bounds) -> bool {
    bounds.into_iter().all(bounded) && bounds[0] < bounds[2] && bounds[1] < bounds[3]
}

fn intersects(a: Bounds, b: Bounds) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

struct Evidence {
    stroke: Stroke,
    ink: Bounds,
}

struct Api {
    page_box: unsafe extern "system" fn(Handle, *mut [f32; 4]) -> c_int,
    rotation: IntFn,
    page_to_device: PageToDevice,
    obj_count: IntFn,
    obj_get: OpenPageFn,
    obj_type: IntFn,
    active: unsafe extern "system" fn(Handle, *mut c_int) -> c_int,
    obj_bounds: ObjBounds,
    text_mode: IntFn,
    marks: IntFn,
    transparent: IntFn,
    clip_get: unsafe extern "system" fn(Handle) -> Handle,
    clip_count: IntFn,
    draw_mode: unsafe extern "system" fn(Handle, *mut c_int, *mut c_int) -> c_int,
    dash_count: IntFn,
    line_cap: IntFn,
    line_join: IntFn,
    color: Color,
    width: unsafe extern "system" fn(Handle, *mut f32) -> c_int,
    matrix: unsafe extern "system" fn(Handle, *mut Matrix) -> c_int,
    segment_count: IntFn,
    segment_get: OpenPageFn,
    segment_kind: IntFn,
    segment_close: IntFn,
    segment_point: unsafe extern "system" fn(Handle, *mut f32, *mut f32) -> c_int,
}

impl Api {
    fn load(lib: &Library) -> Result<Self, Failure> {
        fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, Failure> {
            // SAFETY: types from the pinned PDFium public headers. The
            // worker keeps the DLL and page live for the complete request.
            unsafe { lib.get::<T>(name) }
                .map(|f| *f)
                .map_err(|_| Failure::LibraryLoad)
        }
        Ok(Self {
            page_box: sym(lib, b"FPDF_GetPageBoundingBox\0")?,
            rotation: sym(lib, b"FPDFPage_GetRotation\0")?,
            page_to_device: sym(lib, b"FPDF_PageToDevice\0")?,
            obj_count: sym(lib, b"FPDFPage_CountObjects\0")?,
            obj_get: sym(lib, b"FPDFPage_GetObject\0")?,
            obj_type: sym(lib, b"FPDFPageObj_GetType\0")?,
            active: sym(lib, b"FPDFPageObj_GetIsActive\0")?,
            obj_bounds: sym(lib, b"FPDFPageObj_GetBounds\0")?,
            text_mode: sym(lib, b"FPDFTextObj_GetTextRenderMode\0")?,
            marks: sym(lib, b"FPDFPageObj_CountMarks\0")?,
            transparent: sym(lib, b"FPDFPageObj_HasTransparency\0")?,
            clip_get: sym(lib, b"FPDFPageObj_GetClipPath\0")?,
            clip_count: sym(lib, b"FPDFClipPath_CountPaths\0")?,
            draw_mode: sym(lib, b"FPDFPath_GetDrawMode\0")?,
            dash_count: sym(lib, b"FPDFPageObj_GetDashCount\0")?,
            line_cap: sym(lib, b"FPDFPageObj_GetLineCap\0")?,
            line_join: sym(lib, b"FPDFPageObj_GetLineJoin\0")?,
            color: sym(lib, b"FPDFPageObj_GetStrokeColor\0")?,
            width: sym(lib, b"FPDFPageObj_GetStrokeWidth\0")?,
            matrix: sym(lib, b"FPDFPageObj_GetMatrix\0")?,
            segment_count: sym(lib, b"FPDFPath_CountSegments\0")?,
            segment_get: sym(lib, b"FPDFPath_GetPathSegment\0")?,
            segment_kind: sym(lib, b"FPDFPathSegment_GetType\0")?,
            segment_close: sym(lib, b"FPDFPathSegment_GetClose\0")?,
            segment_point: sym(lib, b"FPDFPathSegment_GetPoint\0")?,
        })
    }

    fn device(&self, page: Handle, [x, y]: Point) -> Option<Device> {
        let (mut dx, mut dy) = (0, 0);
        // SAFETY: same viewport as native-v1; the extra page rotation is zero.
        let ok =
            unsafe { (self.page_to_device)(page, 0, 0, GRID, GRID, 0, x, y, &mut dx, &mut dy) };
        (ok == 1 && (0..=GRID).contains(&dx) && (0..=GRID).contains(&dy)).then_some([dx, dy])
    }

    fn frame(&self, page: &Page<'_>) -> Result<([f32; 2], Bounds, c_int), Failure> {
        let (w, h) = page.size()?;
        let mut raw = [0.; 4];
        // SAFETY: validated live page; FS_RECTF is left, top, right, bottom.
        if unsafe { (self.page_box)(page.handle, &mut raw) } != 1 {
            return Err(Failure::Geometry);
        }
        let [l, t, r, b] = raw.map(f64::from);
        let crop = [l, b, r, t];
        if !normalized_bounds(crop) {
            return Err(Failure::Geometry);
        }
        let rotation = unsafe { (self.rotation)(page.handle) };
        let dim = match rotation {
            0 | 2 => [r - l, t - b],
            1 | 3 => [t - b, r - l],
            _ => return Err(Failure::Geometry),
        };
        if (f64::from(w) - dim[0]).abs() > 0.02 || (f64::from(h) - dim[1]).abs() > 0.02 {
            return Err(Failure::Geometry);
        }
        let corners = [[0, 0], [GRID, 0], [GRID, GRID], [0, GRID]];
        for (i, p) in [[l, t], [r, t], [r, b], [l, b]].into_iter().enumerate() {
            if self.device(page.handle, p) != Some(corners[(i + rotation as usize) % 4]) {
                return Err(Failure::Geometry);
            }
        }
        Ok(([w, h], crop, rotation * 90))
    }

    fn out_bounds(&self, obj: Handle) -> Option<Bounds> {
        let (mut l, mut b, mut r, mut t) = (0., 0., 0., 0.);
        // SAFETY: live object and four writable out parameters.
        (unsafe { (self.obj_bounds)(obj, &mut l, &mut b, &mut r, &mut t) } == 1)
            .then(|| [l, b, r, t].map(f64::from))
            .filter(|bounds| normalized_bounds(*bounds))
    }

    fn path(
        &self,
        page: Handle,
        obj: Handle,
        crop: Bounds,
        output: &mut Vec<Evidence>,
    ) -> Option<()> {
        let (mut fill, mut strokes) = (-1, -1);
        // SAFETY: live path returned by this page; no mutation or action APIs.
        if unsafe { (self.draw_mode)(obj, &mut fill, &mut strokes) } != 1
            || fill != 0
            || strokes != 1
            || unsafe { (self.marks)(obj) } != 0
            || unsafe { (self.transparent)(obj) } != 0
            || unsafe { (self.dash_count)(obj) } != 0
            || unsafe { (self.line_cap)(obj) } != 0
            || unsafe { (self.line_join)(obj) } != 0
        {
            return None;
        }
        let clip = unsafe { (self.clip_get)(obj) };
        // Same pinned clip interpretation as native-v1: -1 on a live,
        // borrowed clip means no clip reference; zero can be text-only clip.
        if clip.is_null() || unsafe { (self.clip_count)(clip) } != -1 {
            return None;
        }
        let (mut r, mut g, mut b, mut a) = (0, 0, 0, 0);
        if unsafe { (self.color)(obj, &mut r, &mut g, &mut b, &mut a) } != 1
            || a != 255
            || r != g
            || g != b
            || b > DARK
        {
            return None;
        }
        let (mut matrix, mut width) = (Matrix::default(), 0.);
        if unsafe { (self.matrix)(obj, &mut matrix) } != 1
            || unsafe { (self.width)(obj, &mut width) } != 1
        {
            return None;
        }
        let pad = f64::from(width) * matrix.max_scale() * 0.5;
        if !(0.05..=1.5).contains(&pad) {
            return None;
        }
        let count = unsafe { (self.segment_count)(obj) };
        if !matches!(count, 2 | 4 | 5) {
            return None;
        }

        let mut points = Vec::with_capacity(count as usize);
        for i in 0..count {
            let segment = unsafe { (self.segment_get)(obj, i) };
            if segment.is_null() {
                return None;
            }
            let kind = unsafe { (self.segment_kind)(segment) };
            let close = unsafe { (self.segment_close)(segment) };
            // A straight line or a single simple rectangle. Other paths,
            // joins and multiple subpaths are not promoted to structural evidence.
            if (i == 0 && kind != MOVE)
                || (i != 0 && kind != LINE)
                || (close != 0 && i != count - 1)
            {
                return None;
            }
            let (mut x, mut y) = (0., 0.);
            if unsafe { (self.segment_point)(segment, &mut x, &mut y) } != 1 {
                return None;
            }
            points.push(matrix.transform(x, y)?);
            if close != 0 && points.first() != points.last() {
                points.push(points[0]);
            }
        }
        if points.len() != 2 && !rectangle(&points) {
            return None;
        }
        for pair in points.windows(2) {
            if output.len() >= STROKE_LIMIT {
                return None;
            }
            let [a, b] = [pair[0], pair[1]];
            let ink = [
                a[0].min(b[0]) - pad,
                a[1].min(b[1]) - pad,
                a[0].max(b[0]) + pad,
                a[1].max(b[1]) + pad,
            ];
            if !(ink[0] >= crop[0] && ink[1] >= crop[1] && ink[2] <= crop[2] && ink[3] <= crop[3]) {
                return None;
            }
            if (a[0] == b[0]) == (a[1] == b[1]) {
                return None;
            }
            let stroke = [self.device(page, a)?, self.device(page, b)?];
            if stroke[0] == stroke[1] {
                return None;
            }
            output.push(Evidence { stroke, ink });
        }
        Some(())
    }

    fn collect(&self, page: Handle, crop: Bounds) -> Option<Vec<Evidence>> {
        let n = unsafe { (self.obj_count)(page) };
        if !(0..=OBJECT_LIMIT).contains(&n) {
            return None;
        }
        let mut evidence = Vec::new();
        let mut text_bounds = Vec::new();
        for i in 0..n {
            let object = unsafe { (self.obj_get)(page, i) };
            if object.is_null() {
                return None;
            }
            let mut active = -1;
            if unsafe { (self.active)(object, &mut active) } != 1 || active != 1 {
                // Inactive objects can be mixed with optional-content groups.
                return None;
            }
            match unsafe { (self.obj_type)(object) } {
                TEXT => {
                    // A plain fill cannot extend its ink via a text stroke.
                    // Modes that contribute a clipping path or special paint
                    // are not enough to assert that a divider remains clear.
                    if unsafe { (self.text_mode)(object) } != 0
                        || unsafe { (self.transparent)(object) } != 0
                    {
                        return None;
                    }
                    // PDF page rotation is separate from the text object's
                    // matrix. Do not assign logical cells on pages with local
                    // turned, reflected or skewed text. The independent
                    // native inventory still preserves candidate fragments.
                    let mut matrix = Matrix::default();
                    if unsafe { (self.matrix)(object, &mut matrix) } != 1 || !matrix.upright_text()
                    {
                        return None;
                    }
                    text_bounds.push(self.out_bounds(object)?);
                }
                PATH => self.path(page, object, crop, &mut evidence)?,
                // Images, forms/group matrices/clips, shadings, and unknown
                // objects can occlude strokes or contain unobserved dividers.
                _ => return None,
            }
        }
        if evidence
            .iter()
            .any(|s| text_bounds.iter().any(|b| intersects(s.ink, *b)))
        {
            return None;
        }
        Some(evidence)
    }
}

fn rectangle(points: &[Point]) -> bool {
    let [a, b, c, d, end] = points else {
        return false;
    };
    a == end
        && a[0] != c[0]
        && a[1] != c[1]
        && ((*b == [a[0], c[1]] && *d == [c[0], a[1]])
            || (*d == [a[0], c[1]] && *b == [c[0], a[1]]))
}

pub(super) fn extract(page: &Page<'_>, index: c_int, mut out: impl Write) -> Result<(), Failure> {
    let api = Api::load(&page.doc.api._lib)?;
    let ([w, h], [l, b, r, t], rotation) = api.frame(page)?;
    let evidence = api.collect(page.handle, [l, b, r, t]);
    let complete = evidence.is_some();
    write!(out, "{{\"version\":1,\"page\":{index},\"width_pt\":{w},\"height_pt\":{h},\"crop\":[{l},{b},{r},{t}],\"rotation\":{rotation},\"complete\":{complete},\"strokes\":[").map_err(|_| Failure::Io)?;
    for (i, e) in evidence.unwrap_or_default().into_iter().enumerate() {
        let [[x, y], [a, b]] = e.stroke;
        if i != 0 {
            write!(out, ",").map_err(|_| Failure::Io)?;
        }
        write!(out, "[[{x},{y}],[{a},{b}]]").map_err(|_| Failure::Io)?;
    }
    writeln!(out, "]}}")
        .and_then(|_| out.flush())
        .map_err(|_| Failure::Io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_text_requires_positive_axes_without_local_rotation_or_reflection() {
        let good = || Matrix {
            a: 2.,
            d: 3.,
            e: -13.,
            f: 29.,
            ..Matrix::default()
        };
        assert!(good().upright_text());
        assert!(!Matrix { a: -2., ..good() }.upright_text());
        assert!(!Matrix { d: -3., ..good() }.upright_text());
        assert!(!Matrix { b: 0.001, ..good() }.upright_text());
        assert!(
            !Matrix {
                a: 0.,
                d: 0.,
                b: 1.,
                c: -1.,
                ..good()
            }
            .upright_text()
        );
        assert!(
            !Matrix {
                f: f32::NAN,
                ..good()
            }
            .upright_text()
        );
    }

    #[test]
    fn only_orthogonal_nondegenerate_affine_matrices_are_used() {
        let m = Matrix {
            a: 0.,
            b: 2.,
            c: -3.,
            d: 0.,
            e: 4.,
            f: 5.,
        };
        assert_eq!(m.transform(2., 3.), Some([-5., 9.]));
        assert_eq!(m.max_scale(), 3.);
        let invalid = Matrix { a: 0.01, ..m };
        assert_eq!(invalid.transform(2., 3.), None);
        assert!(Matrix::default().transform(0., 0.).is_none());
    }

    #[test]
    fn rejects_nonrectangular_closed_paths() {
        let path = [[0., 0.], [0., 12.], [20., 12.], [20., 0.], [0., 0.]];
        assert!(rectangle(&path));
        let mut broken = path;
        broken[1][0] = 2.;
        assert!(!rectangle(&broken));
    }
}
