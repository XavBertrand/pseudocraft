//! Bounded profile for tagged, text-only Skia documents with simple table graphics.
use lopdf::{Dictionary, Document, Object};

use super::{DisplayBox, is_type, number, only_keys};

pub(super) fn tagged_catalog(cat: &Dictionary, doc: &Document) -> bool {
    only_keys(cat, &[
        b"Type", b"Pages", b"Lang", b"ViewerPreferences", b"Dests",
        b"Outlines", b"MarkInfo", b"StructTreeRoot",
    ]) && cat.get_deref(b"MarkInfo", doc).and_then(Object::as_dict).is_ok_and(|mark| {
        only_keys(mark, &[b"Type", b"Marked"])
            && mark.get(b"Marked").and_then(Object::as_bool).ok() == Some(true)
    }) && cat.get_deref(b"StructTreeRoot", doc).and_then(Object::as_dict)
        .is_ok_and(|tree| is_type(tree, b"StructTreeRoot"))
        // Do not admit active features or attachments via the newly allowed references.
        && doc.objects.values().all(|obj| {
            let dict = match obj {
                Object::Dictionary(d) => d,
                Object::Stream(s) => &s.dict,
                _ => return true,
            };
            ![b"AA".as_slice(), b"OpenAction", b"JS", b"EmbeddedFiles", b"EF", b"AF", b"URI"]
                .iter().any(|key| dict.has(key))
                && !is_type(dict, b"Action")
                && !dict.get(b"S").and_then(Object::as_name).is_ok_and(|name| {
                    matches!(name, b"Launch" | b"JavaScript" | b"GoToR" | b"GoToE" | b"SubmitForm"
                        | b"ImportData" | b"Rendition" | b"RichMediaExecute" | b"SetOCGState")
                })
        })
}

pub(super) fn stroke_state(d: &Dictionary) -> bool {
    only_keys(
        d,
        &[
            b"Type", b"BM", b"ca", b"CA", b"LC", b"LJ", b"LW", b"ML", b"SA",
        ],
    ) && d.get(b"LC").and_then(Object::as_i64).ok() == Some(0)
        && d.get(b"LJ").and_then(Object::as_i64).ok() == Some(0)
        && d.get(b"LW")
            .ok()
            .and_then(number)
            .is_some_and(|w| (0.25..=4.0).contains(&w))
        && d.get(b"ML").ok().and_then(number) == Some(10.0)
        && d.get(b"SA").and_then(Object::as_bool).is_ok()
}

type Rect = [f32; 4];
type Point = [f32; 2];

pub(super) fn point([sx, sy, tx, ty]: Rect, display: &DisplayBox, [x, y]: Point) -> Point {
    let (x, y) = (sx * x + tx, sy * y + ty);
    let [x, y, ..] = display.project([x, y, x, y]);
    [x, y]
}

fn contains(outer: Rect, inner: Rect) -> bool {
    inner[0] >= outer[0] - 0.02
        && inner[1] >= outer[1] - 0.02
        && inner[2] <= outer[2] + 0.02
        && inner[3] <= outer[3] + 0.02
}

fn intersect(a: Rect, b: Rect) -> Rect {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

#[derive(Clone, Copy)]
pub(in crate::pdf) struct Order {
    pub index: usize,
    pub cell: Option<Rect>,
    pub space: bool,
}

struct Placement {
    text: String,
    anchor: Point,
    clip: Rect,
    order: Order,
}

#[derive(Default)]
pub(in crate::pdf) struct Placements {
    glyphs: Vec<Placement>,
    strokes: Vec<Rect>,
    ruled_strokes: Vec<[Point; 2]>,
    unsupported_stroke: bool,
}

impl Placements {
    /// Complete centerlines for the strict, visible ruled-stroke profile.
    /// Unsupported paint or clipping invalidates this page's entire inventory.
    pub(in crate::pdf) fn ruled_strokes(&self) -> Option<&[[[f32; 2]; 2]]> {
        (!self.unsupported_stroke).then_some(self.ruled_strokes.as_slice())
    }

    pub(in crate::pdf) fn match_glyphs(
        &mut self,
        glyphs: &[pdfcraft_render::TextGlyph],
    ) -> Option<Vec<Option<Order>>> {
        self.glyphs
            .sort_by(|a, b| a.anchor[0].total_cmp(&b.anchor[0]));
        let mut used = vec![false; self.glyphs.len()];
        let mut order = Vec::with_capacity(glyphs.len());
        for glyph in glyphs {
            if matches!(glyph.text.as_str(), " " | "\u{200b}") {
                order.push(None);
                continue;
            }
            let rect = glyph.rect;
            let start = self
                .glyphs
                .partition_point(|g| g.anchor[0] < rect[0] - 0.05);
            let stop = self
                .glyphs
                .partition_point(|g| g.anchor[0] <= rect[0] + 0.05);
            let mut candidates = (start..stop).filter(|&i| {
                let p = &self.glyphs[i];
                let y = p.anchor[1];
                !used[i]
                    && p.text == glyph.text
                    && y >= rect[1] - 0.02
                    && y <= rect[3] + 0.02
                    && contains(p.clip, rect)
            });
            let i = candidates.next()?;
            if candidates.next().is_some()
                || self.strokes.iter().any(|stroke| {
                    let [l, t, r, b] = intersect(*stroke, rect);
                    l < r && t < b
                })
            {
                return None;
            }
            used[i] = true;
            order.push(Some(self.glyphs[i].order));
        }
        used.into_iter().all(|yes| yes).then_some(order)
    }
}

#[derive(Clone, Copy)]
pub(super) struct State {
    pub(super) fill: [f32; 3],
    pub(super) stroke_color: [f32; 3],
    pub(super) width: f32,
    clip: Rect,
}

pub(super) struct Graphics {
    pub(super) state: State,
    stack: Vec<State>,
    marks: Vec<bool>,
    line: Vec<Point>,
    white: bool,
    alt_has_space: bool,
    page: Rect,
    pending_space: bool,
    matrix: Option<(f32, Point)>,
    anchored: bool,
    pub(super) placements: Placements,
}

impl Graphics {
    pub(super) fn new(clip: Rect) -> Self {
        Self {
            state: State {
                fill: [0.0; 3],
                stroke_color: [0.0; 3],
                width: 1.0,
                clip,
            },
            stack: Vec::new(),
            marks: Vec::new(),
            line: Vec::new(),
            white: false,
            alt_has_space: false,
            matrix: None,
            anchored: false,
            placements: Placements::default(),
            page: clip,
            pending_space: false,
        }
    }
    pub(super) fn save(&mut self) {
        self.stack.push(self.state);
    }
    pub(super) fn restore(&mut self) {
        if let Some(state) = self.stack.pop() {
            self.state = state;
        }
    }
    pub(super) fn clip(&mut self, rect: Rect) {
        self.state.clip = intersect(self.state.clip, rect);
    }
    pub(super) fn background(&mut self, rect: Rect, bounds: Rect) -> bool {
        if self.white
            || !self.placements.glyphs.is_empty()
            || !self.placements.strokes.is_empty()
            || self.state.fill != [1.0; 3]
            || !contains(rect, bounds)
            || !contains(self.state.clip, bounds)
        {
            return false;
        }
        self.white = true;
        true
    }
    pub(super) fn line(&mut self, start: bool, p: Point) -> bool {
        if self.line.len() != usize::from(!start) {
            return false;
        }
        self.line.push(p);
        true
    }
    pub(super) fn line_pending(&self) -> bool {
        !self.line.is_empty()
    }
    pub(super) fn stroke(&mut self, [sx, sy, ..]: Rect) -> bool {
        let [[x, y], [a, b]] = self.line.as_slice() else {
            return false;
        };
        if (x != a && y != b) || self.placements.strokes.len() >= 128 {
            return false;
        }
        let width = self.state.width * sx.abs().max(sy.abs());
        if !(0.1..=2.0).contains(&width) {
            return false;
        }
        let ink = [
            x.min(*a) - width / 2.0,
            y.min(*b) - width / 2.0,
            x.max(*a) + width / 2.0,
            y.max(*b) + width / 2.0,
        ];
        self.placements
            .strokes
            .push(intersect(self.state.clip, ink));
        // Preserve the original occlusion check above. The separate table
        // evidence is stricter: a clipped or visually ambiguous stroke may
        // not be treated as an absent internal border of a merged cell.
        if self.state.stroke_color == [0.0; 3]
            && (x != a || y != b)
            && intersect(self.state.clip, ink) == ink
        {
            self.placements.ruled_strokes.push([[*x, *y], [*a, *b]]);
        } else {
            self.placements.unsupported_stroke = true;
        }
        self.line.clear();
        true
    }
    pub(super) fn begin_mark(&mut self, tag: &[u8], props: &Dictionary) -> bool {
        let alt = tag == b"Span"
            && only_keys(props, &[b"ActualText"])
            && props.get(b"ActualText").and_then(Object::as_str).ok()
                == Some(&[0xfe, 0xff, 0x20, 0x0b]);
        let mcid = only_keys(props, &[b"MCID"])
            && props
                .get(b"MCID")
                .and_then(Object::as_i64)
                .is_ok_and(|n| (0..4096).contains(&n));
        if self.marks.len() >= 16 || self.in_alt() || !(alt || mcid) {
            return false;
        }
        if alt {
            self.alt_has_space = false;
        }
        self.marks.push(alt);
        true
    }
    pub(super) fn end_mark(&mut self) -> bool {
        self.marks
            .pop()
            .is_some_and(|alt| !alt || self.alt_has_space)
    }
    fn in_alt(&self) -> bool {
        self.marks.last() == Some(&true)
    }
    pub(super) fn reset_text(&mut self) {
        self.matrix = None;
        self.anchored = false;
    }
    pub(super) fn text_matrix(
        &mut self,
        matrix: [Option<f32>; 4],
        x: Option<f32>,
        y: Option<f32>,
    ) -> bool {
        let ([Some(1.0), Some(0.0), Some(0.0), Some(d @ (1.0 | -1.0))], Some(x), Some(y)) =
            (matrix, x, y)
        else {
            return false;
        };
        self.matrix = Some((d, [x, y]));
        self.anchored = true;
        true
    }
    pub(super) fn translate(&mut self, x: Option<f32>, y: Option<f32>) -> bool {
        let (Some((d, [a, b])), Some(x), Some(y)) = (self.matrix, x, y) else {
            return false;
        };
        self.matrix = Some((d, [a + x, b + d * y]));
        self.anchored = true;
        true
    }
    pub(super) fn glyph(&mut self, text: &str, transform: Rect, display: &DisplayBox) -> bool {
        if !self.anchored
            || self.state.fill.iter().any(|&v| v > 0.55)
            || self.in_alt() && (text != " " || self.alt_has_space)
        {
            return false;
        }
        self.anchored = false;
        if text == " " {
            self.alt_has_space |= self.in_alt();
            self.pending_space |= !self.in_alt();
        } else {
            let Some((_, pos)) = self.matrix else {
                return false;
            };
            self.placements.glyphs.push(Placement {
                text: text.to_owned(),
                anchor: point(transform, display, pos),
                clip: self.state.clip,
                order: Order {
                    index: self.placements.glyphs.len(),
                    cell: (self.state.clip != self.page).then_some(self.state.clip),
                    space: std::mem::take(&mut self.pending_space),
                },
            });
        }
        true
    }
    pub(super) fn finished(&self) -> bool {
        self.marks.is_empty() && self.line.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: Rect = [1.0, 1.0, 0.0, 0.0];

    fn stroke(graphics: &mut Graphics, a: Point, b: Point) {
        assert!(graphics.line(true, a));
        assert!(graphics.line(false, b));
        assert!(graphics.stroke(IDENTITY));
    }

    #[test]
    fn keeps_only_trusted_centerlines_in_display_coordinates() {
        let display = DisplayBox {
            crop: [10.0, 20.0, 110.0, 120.0],
            rotation: 90,
        };
        let mut graphics = Graphics::new(display.project(display.crop));
        graphics.save();
        graphics.state.stroke_color = [1.0; 3];
        graphics.restore();
        let transform = [2.0, -2.0, 20.0, 80.0];
        let a = point(transform, &display, [10.0, 20.0]);
        let b = point(transform, &display, [20.0, 20.0]);
        assert!(graphics.line(true, a));
        assert!(graphics.line(false, b));
        assert!(graphics.stroke(transform));
        assert_eq!(
            graphics.placements.ruled_strokes(),
            Some([[[20.0, 30.0], [20.0, 50.0]]].as_slice())
        );
    }

    #[test]
    fn clipped_colored_or_degenerate_strokes_poison_only_sidecar() {
        for case in 0..3 {
            let mut graphics = Graphics::new([0.0, 0.0, 100.0, 100.0]);
            stroke(&mut graphics, [20.0, 20.0], [80.0, 20.0]);
            assert_eq!(graphics.placements.ruled_strokes().unwrap().len(), 1);
            let mut end = [80.0, 30.0];
            match case {
                0 => graphics.clip([30.0, 0.0, 100.0, 100.0]),
                1 => graphics.state.stroke_color = [1.0; 3],
                _ => end = [20.0, 30.0],
            }
            stroke(&mut graphics, [20.0, 30.0], end);
            assert!(graphics.placements.ruled_strokes().is_none());
            assert_eq!(graphics.placements.strokes.len(), 2);
            assert!(graphics.finished());
        }
    }
}
