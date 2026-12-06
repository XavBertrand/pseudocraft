//! Opt-in read-only PDFium qualification. No production import, dictionary,
//! export or OCR recognizer consumes this provisional view.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::Path;

use anonym_core::txt::ByteSpan;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::document_geometry::{self as dg, native_table};

const ENGINE: &str = "pdfium-159.0.8149.0";
const GRID: i32 = 100_000;
const CHAR_CAP: usize = 32_768;
pub(super) const MAX_DOCUMENT_TEXT: usize = 128 * 1024;
const MAX_PAGE: usize = 31;
const MAX_SIDE_PT: f32 = 4096.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    WindowsRequired,
    Source,
    WorkerUnavailable,
    Response,
    TextBudget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PageKind {
    Native,
    Scanned,
    Mixed,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Structured,
    Literal,
    Unavailable,
}

pub struct Page {
    pub kind: PageKind,
    pub status: Status,
    pub text_unverified: bool,
    pub skipped_fragments: usize,
    /// Confidential. Never serialize this type in an aggregate diagnostic.
    pub fragments: Vec<String>,
    /// Logical CropBox-relative points, before the PDF's page rotation.
    /// Element IDs are local to `fragments`; the document-level index uses
    /// displayed points for bounds and owns separate element IDs.
    pub tables: Vec<dg::Table>,
    pub literal: Vec<usize>,
}

pub struct Document {
    pub pages: Vec<Page>,
    /// Exact offsets into the diagnostic projection, not the product projection.
    /// No table on this path is claimed to cover all PDF text.
    pub geometry: dg::Document,
}

type Bounds = [i32; 4];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GeometryV1 {
    version: u8,
    page: usize,
    width_pt: f32,
    height_pt: f32,
    crop: [f32; 4],
    rotation: u16,
    complete: bool,
    strokes: Vec<[[i32; 2]; 2]>,
}

#[cfg(windows)]
impl GeometryV1 {
    pub(super) fn displayed_strokes(&self) -> Vec<[[f32; 2]; 2]> {
        // The zero-rotation coordinate mapping is already shared with the
        // positioned native layer. Do not mix frames on other pages.
        if !self.complete || self.rotation != 0 {
            return Vec::new();
        }
        self.strokes
            .iter()
            .map(|edge| edge.map(|point| point.map(|coord| coord as f32 / GRID as f32)))
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NativeV1 {
    schema: u8,
    engine: String,
    status: String,
    index: usize,
    width_pt: f32,
    height_pt: f32,
    coverage: String,
    object_inventory_incomplete: bool,
    skipped: Skipped,
    image_bounds: Vec<Bounds>,
    lines: Vec<Candidate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Skipped {
    invisible: usize,
    uncertain: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    visibility: String,
    bounds: Bounds,
    text: String,
}

impl NativeV1 {
    #[cfg(windows)]
    pub(super) fn displayed_image_inventory(&self) -> Option<Vec<[f32; 4]>> {
        (!self.object_inventory_incomplete).then(|| {
            self.image_bounds
                .iter()
                .map(|b| b.map(|coord| coord as f32 / GRID as f32))
                .collect()
        })
    }

    #[cfg(windows)]
    pub(super) fn positioned(&self) -> Vec<super::table_review::Text> {
        self.lines
            .iter()
            .map(|line| super::table_review::Text {
                text: line.text.clone(),
                bounds: line.bounds.map(|coord| coord as f32 / GRID as f32),
            })
            .collect()
    }

    #[cfg(windows)]
    pub(super) fn transcript_candidates(&self) -> Vec<super::structure::SourceLine> {
        self.lines
            .iter()
            .map(|line| super::structure::SourceLine {
                text: line.text.clone(),
                bounds: line.bounds.map(|coord| coord as f32 / GRID as f32),
                source: super::structure::Source::Native,
            })
            .collect()
    }

    #[cfg(windows)]
    pub(super) fn text_bytes(&self) -> usize {
        self.lines.iter().map(|l| l.text.len()).sum()
    }
}

fn dims_match(a: [f32; 2], b: [f32; 2]) -> bool {
    a.into_iter().zip(b).all(|(x, y)| {
        x.is_finite()
            && y.is_finite()
            && (4. ..=MAX_SIDE_PT).contains(&x)
            && (4. ..=MAX_SIDE_PT).contains(&y)
            && (x - y).abs() <= 0.02
    })
}

pub(super) fn geometry_frame(
    bytes: &[u8],
    page: usize,
    dims: [f32; 2],
) -> Result<GeometryV1, Error> {
    if bytes.len() > 16 * 1024 {
        return Err(Error::Response);
    }
    let g: GeometryV1 = serde_json::from_slice(bytes).map_err(|_| Error::Response)?;
    let [l, b, r, t] = g.crop;
    let [w, h] = if matches!(g.rotation, 90 | 270) {
        [t - b, r - l]
    } else {
        [r - l, t - b]
    };
    if g.version != 1
        || g.page != page
        || page > MAX_PAGE
        || !dims_match([g.width_pt, g.height_pt], dims)
        || !dims_match([w, h], dims)
        || g.crop
            .into_iter()
            .any(|v| !v.is_finite() || v.abs() > 32768.)
        || !matches!(g.rotation, 0 | 90 | 180 | 270)
        || g.strokes.len() > 128
        || !g.complete && !g.strokes.is_empty()
        || g.strokes.iter().any(|&[[x, y], [a, b]]| {
            ![x, y, a, b].into_iter().all(|v| (0..=GRID).contains(&v))
                || (x != a && y != b)
                || (x == a && y == b)
        })
    {
        return Err(Error::Response);
    }
    Ok(g)
}

fn valid_bounds([l, t, r, b]: Bounds) -> bool {
    0 <= l && l < r && r <= GRID && 0 <= t && t < b && b <= GRID
}

pub(super) fn native_frame(bytes: &[u8], page: usize, dims: [f32; 2]) -> Result<NativeV1, Error> {
    if bytes.len() > 512 * 1024 {
        return Err(Error::Response);
    }
    let n: NativeV1 = serde_json::from_slice(bytes).map_err(|_| Error::Response)?;
    let skipped = n
        .skipped
        .invisible
        .checked_add(n.skipped.uncertain)
        .ok_or(Error::Response)?;
    let mut chars = skipped;
    if n.engine != ENGINE || n.schema != 1 || n.status != "native_unverified"
        || n.coverage != "unverified" || n.index != page || page > MAX_PAGE
        || !dims_match([n.width_pt, n.height_pt], dims)
        || n.lines.len() > 512 || n.image_bounds.len() > 128
        || n.image_bounds.iter().any(|&b| !valid_bounds(b))
        || n.lines.iter().any(|l| {
            chars = chars.saturating_add(l.text.chars().count());
            l.visibility != "candidate" || !valid_bounds(l.bounds) || l.text.trim().is_empty()
                || l.text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{fffd}' | '\u{feff}'))
        })
        || chars > CHAR_CAP
    {
        return Err(Error::Response);
    }
    Ok(n)
}

// Invert the attested PDF display transform on the integer grid before
// scaling. Local text direction is checked by the geometry worker; a page
// rotation alone does not attest that text follows the authored axes.
fn reading_grid([x, y]: [i32; 2], rotation: u16) -> [i32; 2] {
    match rotation {
        90 => [y, GRID - x],
        180 => [GRID - x, GRID - y],
        270 => [GRID - y, x],
        _ => [x, y], // The closed validator has already checked 0/90/180/270.
    }
}

fn rect<T: Copy + PartialOrd>([x, y]: [T; 2], [u, v]: [T; 2]) -> [T; 4] {
    let order = |a, b| if a <= b { (a, b) } else { (b, a) };
    let (l, r) = order(x, u);
    let (t, b) = order(y, v);
    [l, t, r, b]
}

fn displayed_rect([l, t, r, b]: [f32; 4], rotation: u16, [w, h]: [f32; 2]) -> [f32; 4] {
    let display = |[x, y]: [f32; 2]| match rotation {
        90 => [w - y, x],
        180 => [w - x, h - y],
        270 => [y, h - x],
        _ => [x, y],
    };
    rect(display([l, t]), display([r, b]))
}

pub(super) fn page_metrics(geom: GeometryV1, native: NativeV1) -> (Page, dg::Frame, Vec<[f32; 4]>) {
    let candidate = !native.lines.is_empty();
    let raster = !native.image_bounds.is_empty();
    let kind = match (candidate, raster, native.object_inventory_incomplete) {
        (true, true, _) => PageKind::Mixed,
        (true, false, false) => PageKind::Native,
        (false, true, false) if native.skipped.uncertain == 0 => PageKind::Scanned,
        _ => PageKind::Unknown,
    };
    let skipped_fragments = native.skipped.invisible + native.skipped.uncertain;
    let scale = |[x, y]: [i32; 2]| {
        [
            x as f32 * geom.width_pt / GRID as f32,
            y as f32 * geom.height_pt / GRID as f32,
        ]
    };
    let bounds: Vec<_> = native
        .lines
        .iter()
        .map(|line| {
            let [l, t, r, b] = line.bounds;
            let [l, t] = scale([l, t]);
            let [r, b] = scale([r, b]);
            [l, t, r, b]
        })
        .collect();
    let [logical_w, logical_h] = if matches!(geom.rotation, 90 | 270) {
        [geom.height_pt, geom.width_pt]
    } else {
        [geom.width_pt, geom.height_pt]
    };
    let logical = |point| {
        let [x, y] = reading_grid(point, geom.rotation);
        [
            x as f32 * logical_w / GRID as f32,
            y as f32 * logical_h / GRID as f32,
        ]
    };
    let logical_bounds: Vec<_> = native
        .lines
        .iter()
        .map(|line| {
            let [l, t, r, b] = line.bounds;
            rect(logical([l, t]), logical([r, b]))
        })
        .collect();
    // Coincident/overlaid positioned text is retained in literal order. It
    // must not silently become two competing cell owners.
    let overlap = |a: [f32; 4], b: [f32; 4]| {
        let w = a[2].min(b[2]) - a[0].max(b[0]);
        let h = a[3].min(b[3]) - a[1].max(b[1]);
        w > 0.3 && h > 0.3
    };
    let tables = if geom.complete
        && kind == PageKind::Native
        && skipped_fragments == 0
        && !logical_bounds
            .iter()
            .enumerate()
            .any(|(i, &a)| logical_bounds[..i].iter().any(|&b| overlap(a, b)))
    {
        let edges: Vec<_> = geom
            .strokes
            .iter()
            .map(|&[a, b]| native_table::Stroke {
                from: logical(a),
                to: logical(b),
            })
            .collect();
        let runs: Vec<_> = logical_bounds
            .iter()
            .enumerate()
            .map(|(i, &bounds)| native_table::Run {
                bounds,
                elements: vec![i],
                merge_witness: false,
            })
            .collect();
        // Word-level boxes and verifiable missing dividers are not available
        // in this inventory. A large object box is not a merged-cell witness.
        native_table::reconstruct(&edges, &runs, false).tables
    } else {
        Vec::new()
    };
    let covered: std::collections::BTreeSet<_> = tables
        .iter()
        .flat_map(|t| t.cells.iter())
        .filter_map(|cell| {
            if let dg::CellContent::Elements(ids) = &cell.content {
                Some(ids.iter().copied())
            } else {
                None
            }
        })
        .flatten()
        .collect();
    let literal = (0..native.lines.len())
        .filter(|i| !covered.contains(i))
        .collect();
    let frame = dg::Frame {
        pdf_viewport: Some((geom.crop, geom.rotation)),
        displayed_points: Some([geom.width_pt, geom.height_pt]),
        ..dg::Frame::default()
    };
    let status = if !tables.is_empty() {
        Status::Structured
    } else if candidate {
        Status::Literal
    } else {
        Status::Unavailable
    };
    (
        Page {
            kind,
            status,
            text_unverified: true,
            skipped_fragments,
            fragments: native.lines.into_iter().map(|l| l.text).collect(),
            tables,
            literal,
        },
        frame,
        bounds,
    )
}

pub(super) fn assemble(frames: Vec<Option<(GeometryV1, NativeV1)>>) -> Result<Document, Error> {
    let mut pages = Vec::with_capacity(frames.len());
    let mut metadata = Vec::with_capacity(frames.len());
    let mut elements = Vec::new();
    let mut projection = Zeroizing::new(String::new());
    let mut push = |page, text: &str, origin, shape| {
        let start = projection.len();
        if text.len() > MAX_DOCUMENT_TEXT.saturating_sub(start) {
            return Err(Error::TextBudget);
        }
        projection.push_str(text);
        let id = elements.len();
        elements.push(dg::Element {
            bytes: ByteSpan {
                start,
                end: projection.len(),
            },
            page,
            origin,
            shape,
        });
        Ok(id)
    };
    for (index, frame) in frames.into_iter().enumerate() {
        let Some((g, n)) = frame else {
            pages.push(Page {
                kind: PageKind::Unknown,
                status: Status::Unavailable,
                text_unverified: true,
                skipped_fragments: 0,
                fragments: Vec::new(),
                tables: Vec::new(),
                literal: Vec::new(),
            });
            metadata.push(dg::Page {
                anomalies: vec![dg::Anomaly::CoverageUnknown],
                ..dg::Page::default()
            });
            continue;
        };
        let (page, frame, bounds) = page_metrics(g, n);
        let mut roots = Vec::with_capacity(page.fragments.len());
        let mut anomalies = vec![dg::Anomaly::CoverageUnknown];
        if page.status == Status::Literal {
            anomalies.push(dg::Anomaly::TableUnverified);
        }
        // Need the current element ordinal before a text append; every append
        // introduces exactly one element, including synthetic separators.
        if index != 0 && !page.fragments.is_empty() {
            push(
                index,
                "\n\n",
                dg::Origin::Separator(dg::Separator::Page),
                None,
            )?;
        }
        for (i, (text, [l, t, r, b])) in page.fragments.iter().zip(bounds).enumerate() {
            if i != 0 {
                push(
                    index,
                    "\n",
                    dg::Origin::Separator(dg::Separator::Line),
                    None,
                )?;
            }
            let [w, h] = frame.displayed_points.ok_or(Error::Response)?;
            roots.push(push(
                index,
                text,
                dg::Origin::PdfiumNativeCandidate,
                Some(dg::Shape::Line {
                    displayed: [l / w, t / h, r / w, b / h].map(|v| v.clamp(0., 1.)),
                    pdf: None,
                }),
            )?);
        }
        let mut document_tables = page.tables.clone();
        let (_, rotation) = frame.pdf_viewport.ok_or(Error::Response)?;
        let dims = frame.displayed_points.ok_or(Error::Response)?;
        for table in &mut document_tables {
            table.bounds = displayed_rect(table.bounds, rotation, dims);
            for cell in &mut table.cells {
                cell.bounds = displayed_rect(cell.bounds, rotation, dims);
                if let dg::CellContent::Elements(ids) = &mut cell.content {
                    for id in ids {
                        *id = *roots.get(*id).ok_or(Error::Response)?;
                    }
                }
            }
        }
        metadata.push(dg::Page {
            frame,
            anomalies,
            tables: document_tables,
            ..dg::Page::default()
        });
        pages.push(page);
    }
    let geometry =
        dg::Document::new(&projection, metadata, elements).map_err(|_| Error::Response)?;
    Ok(Document { pages, geometry })
}

/// Opens only through the pinned LPAC Windows broker; no fallback PDF engine
/// runs in the host or in WSL. This never updates a dossier or publishes files.
pub fn diagnose_pdfium_geometry(path: &Path, assets: &Path) -> Result<Document, Error> {
    #[cfg(windows)]
    {
        super::pdfium::diagnose(path, assets)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, assets);
        Err(Error::WindowsRequired)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    pub(in crate::ocr_preview) fn ruled_pdf(rotation: i32) -> Vec<u8> {
        use lopdf::{Document, Stream, dictionary};
        let mut d = Document::with_version("1.4");
        let pages = d.new_object_id();
        let font = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1",
        "BaseFont" => "Helvetica" });
        let content = d.add_object(Stream::new(
            dictionary! {},
            b"0 G 0.6 w
            40 45 m 200 45 l S 40 115 m 200 115 l S 40 185 m 200 185 l S
            40 45 m 40 185 l S 120 45 m 120 185 l S 200 45 m 200 185 l S
            BT /F1 12 Tf 1 0 0 1 55 146 Tm (Alias) Tj ET
            BT /F1 12 Tf 1 0 0 1 140 146 Tm (Montant) Tj ET
            BT /F1 12 Tf 1 0 0 1 55 75 Tm (Fictif) Tj ET
            BT /F1 12 Tf 1 0 0 1 140 75 Tm (-19.60) Tj ET"
                .to_vec(),
        ));
        let page = d.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(),0.into(),250.into(),250.into()],
            "CropBox" => vec![20.into(),25.into(),220.into(),205.into()],
            "Rotate" => rotation, "Contents" => content,
            "Resources" => dictionary! {"Font" => dictionary! {"F1" => font}},
        });
        d.objects.insert(pages, dictionary! {"Type" => "Pages", "Count" => 1, "Kids" => vec![lopdf::Object::Reference(page)]}.into());
        let root = d.add_object(dictionary! {"Type" => "Catalog", "Pages" => pages});
        d.trailer.set("Root", root);
        let mut bytes = Vec::new();
        d.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn synthetic_pdf_generator_preserves_declared_viewports() {
        for turn in [0, 90, 180, 270] {
            let bytes = ruled_pdf(turn);
            let d = lopdf::Document::load_mem(&bytes).unwrap();
            let id = d.get_pages()[&1];
            let attributes = d.get_dictionary(id).unwrap();
            assert_eq!(
                attributes.get(b"Rotate").unwrap().as_i64().unwrap(),
                i64::from(turn)
            );
            assert_eq!(
                attributes
                    .get(b"CropBox")
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
        }
    }

    #[test]
    fn reading_grid_and_display_rect_are_inverse_without_changing_authored_axes() {
        let points = [
            (0, [27_000, 63_000]),
            (90, [37_000, 27_000]),
            (180, [73_000, 37_000]),
            (270, [63_000, 73_000]),
        ];
        for (rotation, observed) in points {
            assert_eq!(reading_grid(observed, rotation), [27_000, 63_000]);
        }
        let bounds = [10., 20., 45., 70.];
        assert_eq!(displayed_rect(bounds, 0, [90., 120.]), bounds);
        assert_eq!(
            displayed_rect(bounds, 90, [120., 90.]),
            [50., 10., 100., 45.]
        );
        assert_eq!(
            displayed_rect(bounds, 180, [90., 120.]),
            [45., 50., 80., 100.]
        );
        assert_eq!(
            displayed_rect(bounds, 270, [120., 90.]),
            [20., 45., 70., 80.]
        );
    }

    fn geom() -> serde_json::Value {
        json!({
            "version":1,"page":0,"width_pt":100.,"height_pt":120.,
            "crop":[5.,12.,105.,132.],"rotation":0,"complete":true,
            "strokes":[[[10000,10000],[90000,10000]],[[10000,50000],[90000,50000]],
                [[10000,90000],[90000,90000]],[[10000,10000],[10000,90000]],
                [[50000,10000],[50000,90000]],[[90000,10000],[90000,90000]]],
        })
    }

    fn native() -> serde_json::Value {
        let line = |bounds: Bounds, text: &str| json!({"visibility":"candidate","bounds":bounds,"text":text});
        json!({
            "schema":1,"engine":ENGINE,"status":"native_unverified","index":0,
            "width_pt":100.,"height_pt":120.,"coverage":"unverified",
            "object_inventory_incomplete":false,"skipped":{"invisible":0,"uncertain":0},
            "image_bounds":[],"lines":[line([14000,20000,32000,26000],"Été"),
                line([57000,20000,80000,26000],"Total"),
                line([14000,59000,32000,65000],"Mars"),
                line([57000,59000,80000,65000],"−19,60")],
        })
    }

    fn bytes(v: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn verifies_geometry_wire_version_frame_shape_and_bounds() {
        let good = geom();
        assert!(geometry_frame(&bytes(good.clone()), 0, [100., 120.]).is_ok());
        for (key, value) in [
            ("version", json!(2)),
            ("page", json!(1)),
            ("complete", json!(false)),
            ("rotation", json!(90)),
            ("strokes", json!([[[0, 0], [1, 1]]])),
            ("strokes", json!([[[10, 100001], [10, 0]]])),
            ("strokes", json!([[[1, 1], [1, 1]]])),
            ("strokes", json!(vec![[[0, 0], [0, 20]]; 129])),
            ("crop", json!([0, 0, 120, 100])),
            ("extension", json!({"cmd":"render"})),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(
                geometry_frame(&bytes(bad), 0, [100., 120.]).is_err(),
                "{key}"
            );
        }
        let mut rotated = good;
        rotated["rotation"] = json!(90);
        rotated["crop"] = json!([5, 12, 125, 112]);
        assert!(geometry_frame(&bytes(rotated), 0, [100., 120.]).is_ok());
        assert!(geometry_frame(&vec![b' '; 16 * 1024 + 1], 0, [100., 120.]).is_err());
    }

    #[test]
    fn rejects_bad_native_spans_flags_unknown_fields_and_control_sequences() {
        let good = native();
        assert!(native_frame(&bytes(good.clone()), 0, [100., 120.]).is_ok());
        for (path, value) in [
            ("/lines/0/text", json!("abc\u{202e}def")),
            ("/lines/0/text", json!("a\nb")),
            ("/lines/0/bounds", json!([0, 0, 0, 0])),
            ("/lines/0/visibility", json!("verified")),
            ("/skipped/uncertain", json!(usize::MAX)),
            ("/coverage", json!("exhaustive")),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(
                native_frame(&bytes(bad), 0, [100., 120.]).is_err(),
                "{path}"
            );
        }
        assert!(native_frame(&vec![b' '; 512 * 1024 + 1], 0, [100., 120.]).is_err());
    }

    #[test]
    fn reconstruction_is_unverified_and_does_not_change_byte_offsets_or_merge_an_unknown_cell() {
        let mut n = native();
        let g = || geometry_frame(&bytes(geom()), 0, [100., 120.]).unwrap();
        n["lines"].as_array_mut().unwrap().remove(2);
        // Keep the remaining lower-right run so row and column have evidence.
        let d = assemble(vec![Some((
            g(),
            native_frame(&bytes(n.clone()), 0, [100., 120.]).unwrap(),
        ))])
        .unwrap();
        let p = &d.pages[0];
        assert_eq!(p.kind, PageKind::Native);
        assert!(p.text_unverified);
        assert_eq!(p.status, Status::Structured);
        assert!(p.tables[0].cells[2].content == dg::CellContent::Uncertain);
        assert!(p.tables[0].cells[3].content == dg::CellContent::Elements(vec![2]));
        assert!(
            d.geometry.pages()[0].tables[0].cells[3].content == dg::CellContent::Elements(vec![4])
        );
        assert!(d.geometry.matches("Été\nTotal\n−19,60"));
        n["skipped"]["uncertain"] = json!(1);
        let d = assemble(vec![Some((
            g(),
            native_frame(&bytes(n), 0, [100., 120.]).unwrap(),
        ))])
        .unwrap();
        assert_eq!(d.pages[0].status, Status::Literal);
        assert_eq!(d.pages[0].literal, [0, 1, 2]);
        assert!(d.geometry.matches("Été\nTotal\n−19,60"));
    }
}
